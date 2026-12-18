//! Saving prints, with the colour profile of their pixels and soup's notes
//! on how they were made, and reading those notes back for `soup view`.
//!
//! ImageIO writes the files, so the profile and the XMP metadata go in the
//! way every Mac app expects. The notes live in soup's own XMP namespace:
//!
//! - `soup:Stock`, the stock's name, as `soup stocks` lists it;
//! - `soup:Print`, `paper` or `scanner`, as `--print` takes it;
//! - `soup:Illuminance`, for paper prints, the lux of D50 the print is meant
//!   to be seen in.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use objc2_core_foundation::{CFDictionary, CFNumber, CFRetained, CFString, CFType, CFURL};
use objc2_core_graphics::{
    CGBitmapInfo, CGColorRenderingIntent, CGColorSpace, CGDataProvider, CGImage, CGImageAlphaInfo,
    CGImageByteOrderInfo, kCGColorSpaceDisplayP3, kCGColorSpaceSRGB,
};
use objc2_core_foundation::CFData;
use objc2_image_io::{
    CGImageDestination, CGImageSource, CGMutableImageMetadata,
    kCGImageDestinationLossyCompressionQuality,
};

use crate::appearance;
use crate::crop::{self, Crop};
use crate::develop::{Developed, Printing};
use crate::stock::Stock;

const NAMESPACE: &str = "https://github.com/zzhelezc/soup/xmp/1.0/";
const PREFIX: &str = "soup";

/// The colour space a file's pixels are in. Both use the sRGB curve.
#[derive(Clone, Copy, Debug, PartialEq, Eq, clap::ValueEnum)]
pub enum ColourSpace {
    /// Display P3, which holds all the colours colour paper makes.
    #[value(name = "p3")]
    DisplayP3,
    /// sRGB, for software that ignores colour profiles. Clips the paper's
    /// deepest cyans and greens.
    Srgb,
}

/// What soup records in a print's metadata.
#[derive(Clone, Debug, PartialEq)]
pub struct Notes {
    pub stock: String,
    pub printed: Printing,
    /// For a paper print, the lux of D50 it is meant to be seen in.
    pub illuminance: Option<f32>,
}

/// Saves RGBA pixels, encoded with the sRGB curve, as a JPEG, PNG or TIFF,
/// chosen by `path`'s extension. JPEGs have 8 bits a channel; PNGs and
/// TIFFs have 16.
pub fn write(
    path: &Path,
    width: usize,
    height: usize,
    pixels: &[f32],
    colour: ColourSpace,
    notes: Option<&Notes>,
) -> Result<()> {
    let extension = path
        .extension()
        .map(|extension| extension.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    let (format, bits) = match extension.as_str() {
        "jpg" | "jpeg" => ("public.jpeg", 8),
        "png" => ("public.png", 16),
        "tif" | "tiff" => ("public.tiff", 16),
        _ => bail!("can't save {}: use .jpg, .png or .tif", path.display()),
    };

    let image = cg_image(width, height, pixels, colour, bits)
        .with_context(|| format!("could not make an image of {}x{} pixels", width, height))?;
    // The image is written beside `path` under a hidden name and renamed
    // into place, so a write that stops part way never leaves half a file
    // where the image should be.
    let name = path.file_name().with_context(|| format!("{} has no file name", path.display()))?;
    let partial = path.with_file_name(format!(".{}.soup-{}", name.to_string_lossy(), std::process::id()));
    let url =
        CFURL::from_file_path(&partial).with_context(|| format!("{} is not a usable path", path.display()))?;
    // SAFETY: the type is a UTI ImageIO writes, and there are no options.
    let destination = unsafe { CGImageDestination::with_url(&url, &CFString::from_str(format), 1, None) }
        .with_context(|| format!("could not create {}", path.display()))?;
    let metadata = notes.map(xmp).transpose()?;

    let quality = CFNumber::new_f64(0.94);
    let options = CFDictionary::<CFString, CFType>::from_slices(
        // SAFETY: an ImageIO constant, always set.
        &[unsafe { kCGImageDestinationLossyCompressionQuality }],
        &[&quality],
    );
    // SAFETY: the options dictionary holds CFString keys and CFType values,
    // as ImageIO expects.
    unsafe {
        destination.add_image_and_metadata(&image, metadata.as_deref().map(|m| &**m), Some(options.as_ref()));
    }
    // SAFETY: the destination has its one image.
    if !unsafe { destination.finalize() } {
        let _ = std::fs::remove_file(&partial);
        bail!("could not write {}", path.display());
    }
    std::fs::rename(&partial, path).with_context(|| format!("could not write {}", path.display()))
}

/// Saves a developed frame's print at `path`, cut to `crop`, with soup's
/// notes, and its negative, if it has one, cut the same way beside it as
/// `<print>-negative.tif`. Returns the paths saved, the print's first.
pub fn save_print(path: &Path, frame: &Developed, stock: &Stock, crop: Crop) -> Result<Vec<PathBuf>> {
    // A paper print is matched to the light it is seen in; a film print
    // and a scan are made to be seen as they are.
    let illuminance = match frame.printed {
        Printing::Paper => Some(appearance::PRINT_ILLUMINANCE),
        Printing::Film | Printing::Scanner => None,
    };
    let notes = Notes {
        stock: stock.name.to_owned(),
        printed: frame.printed,
        illuminance,
    };
    let area = crop.area(frame.width, frame.height);
    let print = crop::cut(&frame.image, frame.width, area);
    write(path, area.width, area.height, &print, frame.colour, Some(&notes))?;
    let mut saved = vec![path.to_owned()];
    if let Some(pixels) = &frame.negative {
        let stem = path.file_stem().map(|stem| stem.to_string_lossy()).unwrap_or_default();
        let negative_path = path.with_file_name(format!("{stem}-negative.tif"));
        let negative = crop::cut(pixels, frame.width, area);
        write(&negative_path, area.width, area.height, &negative, ColourSpace::Srgb, None)?;
        saved.push(negative_path);
    }
    Ok(saved)
}

/// Reads soup's notes from an image's metadata, if soup made it.
pub fn read_notes(source: &CGImageSource) -> Option<Notes> {
    // SAFETY: index 0 exists in any source that decoded; ImageIO returns
    // None otherwise.
    let metadata = unsafe { source.metadata_at_index(0, None) }?;
    let text = |name: &str| {
        let path = CFString::from_str(&format!("{PREFIX}:{name}"));
        // SAFETY: a plain path with no parent tag.
        unsafe { metadata.string_value_with_path(None, &path) }.map(|value| value.to_string())
    };
    let printed = match text("Print")?.as_str() {
        "paper" => Printing::Paper,
        "film" => Printing::Film,
        "scanner" => Printing::Scanner,
        _ => return None,
    };
    Some(Notes {
        stock: text("Stock")?,
        printed,
        illuminance: text("Illuminance").and_then(|value| value.parse().ok()),
    })
}

fn xmp(notes: &Notes) -> Result<CFRetained<CGMutableImageMetadata>> {
    // SAFETY: makes an empty container.
    let metadata = unsafe { CGMutableImageMetadata::new() };
    // SAFETY: the namespace and prefix are fixed strings; a null error
    // pointer means we only learn whether it worked.
    let registered = unsafe {
        metadata.register_namespace_for_prefix(
            &CFString::from_str(NAMESPACE),
            &CFString::from_str(PREFIX),
            std::ptr::null_mut(),
        )
    };
    if !registered {
        bail!("ImageIO refused soup's XMP namespace");
    }

    let printed = match notes.printed {
        Printing::Paper => "paper",
        Printing::Film => "film",
        Printing::Scanner => "scanner",
    };
    let mut values = vec![
        ("xmp:CreatorTool", format!("soup {}", env!("CARGO_PKG_VERSION"))),
        ("soup:Stock", notes.stock.clone()),
        ("soup:Print", printed.to_owned()),
    ];
    if let Some(illuminance) = notes.illuminance {
        values.push(("soup:Illuminance", format!("{illuminance}")));
    }
    for (path, value) in values {
        let value = CFString::from_str(&value);
        // SAFETY: the path's prefix is registered (xmp is ImageIO's own),
        // and the value is a CFString, which XMP stores as text.
        if !unsafe { metadata.set_value_with_path(None, &CFString::from_str(path), &value) } {
            bail!("ImageIO refused the metadata {path}");
        }
    }
    Ok(metadata)
}

/// A CGImage of `pixels`, quantised to `bits` a channel, in `colour`.
pub(crate) fn cg_image(width: usize, height: usize, pixels: &[f32], colour: ColourSpace, bits: usize) -> Option<CFRetained<CGImage>> {
    // SAFETY: system colour space constants, always set.
    let name = unsafe {
        match colour {
            ColourSpace::DisplayP3 => kCGColorSpaceDisplayP3,
            ColourSpace::Srgb => kCGColorSpaceSRGB,
        }
    };
    let space = CGColorSpace::with_name(Some(name))?;
    let (bytes, byte_order) = if bits == 8 {
        let bytes: Vec<u8> = pixels
            .iter()
            .map(|&value| (value.clamp(0.0, 1.0) * 255.0).round() as u8)
            .collect();
        (bytes, CGImageByteOrderInfo::OrderDefault)
    } else {
        let bytes: Vec<u8> = pixels
            .iter()
            .flat_map(|&value| ((value.clamp(0.0, 1.0) * 65535.0).round() as u16).to_le_bytes())
            .collect();
        (bytes, CGImageByteOrderInfo::Order16Little)
    };
    let data = CFData::from_bytes(&bytes);
    let provider = CGDataProvider::with_cf_data(Some(&data))?;
    let info = CGBitmapInfo(CGImageAlphaInfo::NoneSkipLast.0 | byte_order.0);
    let channels = 4;
    // SAFETY: the provider holds width × height pixels of four `bits`-bit
    // channels, rows packed with no padding.
    unsafe {
        CGImage::new(
            width,
            height,
            bits,
            bits * channels,
            width * channels * bits / 8,
            Some(&space),
            info,
            Some(&provider),
            std::ptr::null(),
            false,
            CGColorRenderingIntent::RenderingIntentDefault,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temporary(name: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!("soup-test-{}-{name}", std::process::id()))
    }

    fn read_back(path: &Path) -> Option<Notes> {
        let url = CFURL::from_file_path(path).unwrap();
        // SAFETY: a file URL and no options.
        let source = unsafe { CGImageSource::with_url(&url, None) }.unwrap();
        read_notes(&source)
    }

    #[test]
    fn notes_come_back_from_each_format() {
        let notes = Notes {
            stock: "portra400".to_owned(),
            printed: Printing::Paper,
            illuminance: Some(500.0),
        };
        let pixels = [0.2, 0.5, 0.8, 1.0].repeat(6);
        for extension in ["jpg", "png", "tif"] {
            let path = temporary(&format!("notes.{extension}"));
            write(&path, 3, 2, &pixels, ColourSpace::DisplayP3, Some(&notes)).unwrap();
            let back = read_back(&path);
            std::fs::remove_file(&path).unwrap();
            assert_eq!(back.as_ref(), Some(&notes), "the {extension} lost soup's notes");
        }
    }

    #[test]
    fn an_image_without_notes_has_none() {
        let path = temporary("plain.png");
        write(&path, 1, 1, &[0.5, 0.5, 0.5, 1.0], ColourSpace::Srgb, None).unwrap();
        let back = read_back(&path);
        std::fs::remove_file(&path).unwrap();
        assert_eq!(back, None);
    }
}
