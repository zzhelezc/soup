//! Reads photographs into linear scene light with Core Image, which decodes
//! every RAW format macOS supports, Apple ProRAW included.

use std::path::Path;
use std::ptr::NonNull;

use anyhow::{Context, Result, bail};
use objc2::rc::Retained;
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_core_graphics::{CGColorSpace, kCGColorSpaceExtendedLinearSRGB};
use objc2_core_image::{CIContext, CIImage, CIRAWFilter, kCIFormatRGBAf};
use objc2_foundation::{NSString, NSURL};

/// Linear scene light in extended linear sRGB: 0.18 is middle grey and
/// values may exceed 1.
pub struct Scene {
    pub width: usize,
    pub height: usize,
    /// RGBA, row by row.
    pub pixels: Vec<f32>,
    /// Whether the file was RAW, so white balance could still be chosen.
    pub raw: bool,
    /// The value at which the sensor or the file clipped, if enough of the
    /// frame sits there to suggest it did.
    pub clip_level: Option<f32>,
}

/// White balance for a RAW decode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub enum White {
    /// Balance for the stock's own light (3200 K for a tungsten stock), as
    /// film can't change white balance.
    Film,
    /// The camera's as-shot white balance.
    AsShot,
}

pub fn load(path: &Path, white: White, film_kelvin: f32) -> Result<Scene> {
    let path_string = path
        .to_str()
        .with_context(|| format!("{} is not valid UTF-8", path.display()))?;
    if !path.is_file() {
        bail!("{} does not exist or is not a file", path.display());
    }
    let url = NSURL::fileURLWithPath(&NSString::from_str(path_string));

    // SAFETY: plain Core Image calls on objects we own.
    let (image, raw) = unsafe {
        match CIRAWFilter::filterWithImageURL(&url) {
            Some(filter) => {
                configure_raw(&filter, white, film_kelvin);
                let image = filter.outputImage().with_context(|| {
                    format!("Core Image could not develop the RAW file {}", path.display())
                })?;
                (image, true)
            }
            None => {
                let image = CIImage::imageWithContentsOfURL(&url)
                    .with_context(|| format!("Core Image could not read {}", path.display()))?;
                (apply_orientation(image), false)
            }
        }
    };

    let mut scene = render(&image)?;
    scene.raw = raw;
    scene.clip_level = detect_clipping(&scene.pixels);
    Ok(scene)
}

/// Turns off everything in Apple's RAW pipeline that would stand in for
/// what the film does: the tone curve, local tone mapping and sharpening.
/// Noise reduction stays at the camera default, because sensor noise is not
/// film grain.
unsafe fn configure_raw(filter: &CIRAWFilter, white: White, film_kelvin: f32) {
    unsafe {
        filter.setBoostAmount(0.0);
        filter.setBoostShadowAmount(0.0);
        filter.setLocalToneMapAmount(0.0);
        filter.setSharpnessAmount(0.0);
        filter.setExtendedDynamicRangeAmount(1.0);
        if white == White::Film {
            filter.setNeutralTemperature(film_kelvin);
            filter.setNeutralTint(0.0);
        }
    }
}

/// Applies the EXIF orientation of a non-RAW image so portraits stand up.
unsafe fn apply_orientation(image: Retained<CIImage>) -> Retained<CIImage> {
    let orientation = unsafe { image.properties() }
        .objectForKey(&NSString::from_str("Orientation"))
        .and_then(|value| value.downcast::<objc2_foundation::NSNumber>().ok())
        .map(|number| number.as_i32())
        .unwrap_or(1);
    if orientation == 1 {
        return image;
    }
    unsafe { image.imageByApplyingOrientation(orientation) }
}

fn render(image: &CIImage) -> Result<Scene> {
    // SAFETY: plain Core Image calls; the bitmap is sized for the extent.
    unsafe {
        let extent = image.extent();
        let width = extent.size.width.round() as usize;
        let height = extent.size.height.round() as usize;
        if width == 0 || height == 0 || !extent.size.width.is_finite() {
            bail!("the image has no finite size ({extent:?})");
        }
        let color_space = CGColorSpace::with_name(Some(kCGColorSpaceExtendedLinearSRGB))
            .context("Core Graphics has no extended linear sRGB colour space")?;
        let context = CIContext::context();
        let mut pixels = vec![0.0f32; width * height * 4];
        let bounds = CGRect {
            origin: CGPoint {
                x: extent.origin.x,
                y: extent.origin.y,
            },
            size: CGSize {
                width: width as f64,
                height: height as f64,
            },
        };
        context.render_toBitmap_rowBytes_bounds_format_colorSpace(
            image,
            NonNull::from(&mut pixels[0]).cast(),
            (width * 4 * size_of::<f32>()) as isize,
            bounds,
            kCIFormatRGBAf,
            Some(&color_space),
        );
        Ok(Scene {
            width,
            height,
            pixels,
            raw: false,
            clip_level: None,
        })
    }
}

/// Finds the level the sensor or file clipped at. Apple's RAW decoder
/// desaturates clipped lights to neutral, so they pile up at one level with
/// all three channels equal, which real highlights almost never do. The
/// brightest neutral pixel sets the level; at least 16 pixels (and 1 in
/// 200,000) within 2% of it count as clipping.
fn detect_clipping(pixels: &[f32]) -> Option<f32> {
    let is_neutral = |pixel: &[f32; 4]| {
        let peak = pixel[0].max(pixel[1]).max(pixel[2]);
        let low = pixel[0].min(pixel[1]).min(pixel[2]);
        peak > 0.0 && low >= 0.99 * peak
    };
    let level = pixels
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|&pixel| is_neutral(pixel))
        .map(|pixel| pixel[0].max(pixel[1]).max(pixel[2]))
        .fold(0.0f32, f32::max);
    if level <= 0.0 {
        return None;
    }
    let pinned = pixels
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|&pixel| is_neutral(pixel) && pixel[0].max(pixel[1]).max(pixel[2]) >= 0.98 * level)
        .count();
    let pixel_count = pixels.len() / 4;
    (pinned >= 16 && pinned * 200_000 >= pixel_count).then_some(level)
}
