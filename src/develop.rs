//! Runs one frame through the whole process: exposure, scattering in the
//! emulsion, halation, the developer's adjacency effects,
//! crystal-by-crystal development, the blur of the scanner's optics, and
//! the print (on paper, or by a scanner).

use std::time::{Duration, Instant};

use anyhow::Result;
use objc2_metal::{MTLBuffer, MTLCommandBuffer};

use crate::crop::Crop;
use crate::decode::Scene;
use crate::film::{self, Curves, GREY, SizeTable};
use crate::gpu::{self, Buffer, Gpu};
use crate::image_file::ColourSpace;
use crate::optics::{Models, Network, Placement};
use crate::print;
use crate::stock::{Kind, Stock};

/// Largest number of pixels (counting each layer) one command buffer
/// develops. A frame splits into bands of rows under this, which keeps each
/// band well inside the GPU watchdog's limit. Each pixel costs the same
/// however many crystals it holds, because crystals are counted by size
/// class.
const PIXELS_PER_BAND: usize = 8_000_000;

/// Slope of the print paper's curve at middle grey, in natural-log units
/// per decade of exposure. 4.2 gives the print about 1.5 times the scene's
/// contrast in the mid-tones, close to a normal-grade paper.
const PRINT_SLOPE: f32 = 4.2;

/// Negative contrast the scanner (or enlarger and paper) is set up for, in
/// density per decade. A negative of this gamma prints at the paper's
/// normal contrast; a softer one, like Portra's, prints softer, and a
/// contrastier or pushed one prints harder.
const REFERENCE_GAMMA: f32 = 0.6;

/// Fraction of a frame's departure from middle grey that the scanner's
/// automatic exposure corrects. Lab scanners stop short of correcting all
/// of it, so night still looks like night and snow still looks bright.
const SCANNER_CORRECTION: f32 = 0.7;

/// Largest correction the scanner's automatic exposure makes, in stops.
const SCANNER_MAX_CORRECTION: f32 = 2.5;

#[derive(Debug, Clone)]
pub struct Settings {
    pub stock: &'static Stock,
    /// Stops of exposure added at the camera.
    pub exposure_stops: f32,
    /// Stops of push (positive) or pull (negative) in development.
    pub push_stops: f32,
    pub seed: u32,
    /// Long side of the film frame, in millimetres.
    pub frame_long_mm: f32,
    /// How much brighter than the clip level clipped lights are taken to be.
    pub clip_boost: f32,
    /// Stops of exposure added when printing the scan.
    pub print_stops: f32,
    /// Multiplier on the print curve's contrast.
    pub print_contrast: f32,
    /// Printer points that time the print warmer (positive) or cooler, by
    /// taking light off the printer's red light and adding it to the blue.
    /// A scanner shifts its channels as far.
    pub warmth: f32,
    /// Printer points that time the print more magenta (positive) or more
    /// green, by adding to the printer's green light.
    pub tint: f32,
    /// Whether the scanner or printer meters the negative and corrects the
    /// print exposure, as labs do frame by frame.
    pub auto_print: bool,
    pub printing: Printing,
    /// The colour space of a print on paper or film. Scans are always
    /// sRGB.
    pub paper_colour: ColourSpace,
    /// Whether to render the negative as well as the print.
    pub negative: bool,
    /// How much a clip's frames weave, as a multiple of a well-kept
    /// camera's and projector's. Photos ignore it.
    pub weave: f32,
    /// How much a clip's frames flicker, as a multiple of a well-kept
    /// camera's. Photos ignore it.
    pub flicker: f32,
    /// The part of the frame the print keeps. The whole frame is developed,
    /// so halation and the lab's metering see all of it; the print and its
    /// negative are cut when they are saved, shown or rendered.
    pub crop: Crop,
}

/// How a colour negative becomes a positive. Black-and-white negatives
/// print on the same curve either way.
#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub enum Printing {
    /// Printed with tungsten light onto colour paper, as an enlarger or a
    /// minilab's optical printer does. The paper's own dyes and spectral
    /// sensitivities shape the colour, and the negative's contrast carries
    /// through to the print.
    Paper,
    /// Printed onto cinema print film modelled on Kodak 2383 and projected
    /// with a xenon lamp, as films were shown before digital cinema. Print
    /// film is far more contrasty than paper, with deep blacks and dense
    /// colours, and middle grey projects at a tenth of white.
    Film,
    /// Scanned and inverted channel by channel, as a lab scanner does,
    /// which takes back some of the negative's contrast and its colour
    /// crossovers.
    Scanner,
}

/// A developed and scanned frame, plus the intermediate fields the grain
/// microscope needs to develop the same crystals again.
pub struct Developed {
    pub width: usize,
    pub height: usize,
    /// Size of one pixel on the film, in micrometres.
    pub pitch_um: f32,
    /// The print, RGBA encoded with the sRGB curve, row by row.
    pub image: Vec<f32>,
    /// The colour space of `image`.
    pub colour: ColourSpace,
    /// How the print was made. Only colour negatives go onto colour paper;
    /// black-and-white negatives always print on the scanner's curve.
    pub printed: Printing,
    /// The negative on a light table, in the same form, if it was asked
    /// for.
    pub negative: Option<Vec<f32>>,
    pub fields: Fields,
    pub report: Report,
}

/// The light and inhibition each pixel's crystals saw, and the density they
/// left.
pub struct Fields {
    /// The stock's curves at this development.
    pub curves: Curves,
    pub exposure: Buffer,
    /// Density of each layer after the scan spread. Only the GPU-vs-CPU test
    /// reads it back.
    #[cfg_attr(not(test), allow(dead_code))]
    pub density: Buffer,
    pub glow: Grid,
    /// Inhibition from the development expected nearby. Development at a
    /// pixel changes with how far this is from the inhibition of a large
    /// neutral patch given the pixel's light.
    pub inhibition: Grid,
    pub time: f32,
    pub seed: u32,
}

impl Developed {
    /// The light and inhibition the crystals of `layer` behind the pixel at
    /// (`x`, `y`) developed under, as the `develop` kernel works them out.
    pub fn site(&self, layer: usize, x: usize, y: usize) -> film::Site {
        let fields = &self.fields;
        // SAFETY: development has finished, so nothing writes the buffer.
        let exposure = unsafe { gpu::floats(&fields.exposure) };
        let light = exposure[(layer * self.height + y) * self.width + x] + fields.glow.sample(layer, x, y);
        film::Site {
            x: x as u32,
            y: y as u32,
            layer,
            exposure: light,
            inhibition: fields.inhibition.sample(layer, x, y)
                - fields.curves.neutral_inhibition(layer, light),
        }
    }
}

/// A reduced-resolution field, `factor` full pixels per cell.
pub struct Grid {
    pub buffer: Buffer,
    pub width: usize,
    pub height: usize,
    pub factor: usize,
}

impl Grid {
    /// Bilinear sample at a full-resolution pixel, matching `sample_plane`
    /// in shaders.metal.
    pub fn sample(&self, layer: usize, x: usize, y: usize) -> f32 {
        // SAFETY: development has finished, so nothing writes this buffer.
        let values = unsafe { gpu::floats(&self.buffer) };
        let plane = &values[layer * self.width * self.height..];
        let x = ((x as f32 + 0.5) / self.factor as f32 - 0.5).clamp(0.0, (self.width - 1) as f32);
        let y = ((y as f32 + 0.5) / self.factor as f32 - 0.5).clamp(0.0, (self.height - 1) as f32);
        let (x0, y0) = (x as usize, y as usize);
        let x1 = (x0 + 1).min(self.width - 1);
        let y1 = (y0 + 1).min(self.height - 1);
        let (fx, fy) = (x - x0 as f32, y - y0 as f32);
        let at = |x: usize, y: usize| plane[y * self.width + x];
        let top = at(x0, y0) + (at(x1, y0) - at(x0, y0)) * fx;
        let bottom = at(x0, y1) + (at(x1, y1) - at(x0, y1)) * fx;
        top + (bottom - top) * fy
    }
}

#[derive(Debug, Default)]
pub struct Report {
    pub crystals: f64,
    /// Average exposure of the frame, in stops from middle grey, as the
    /// scanner measured it from the negative.
    pub metered_stops: f32,
    /// Print exposure the scanner added, in stops.
    pub print_correction_stops: f32,
    pub curves: Duration,
    pub exposure: Duration,
    pub halation: Duration,
    pub inhibition: Duration,
    pub development: Duration,
    pub print: Duration,
    pub halation_placement: Option<Placement>,
    pub inhibition_placement: Option<Placement>,
}

// These mirror the structs of the same names in shaders.metal.

#[repr(C)]
struct ExposeParams {
    width: u32,
    height: u32,
    layers: u32,
    exposure_scale: f32,
    clip_level: f32,
    clip_boost: f32,
    spectral: [f32; 9],
}

#[repr(C)]
struct DownsampleParams {
    source_width: u32,
    source_height: u32,
    width: u32,
    height: u32,
    factor: u32,
    layers: u32,
}

#[repr(C)]
struct ExpectedParams {
    width: u32,
    height: u32,
    layers: u32,
    glow_width: u32,
    glow_height: u32,
    glow_scale: f32,
    curve_steps: u32,
    curve_lowest_stop: f32,
    curve_step_stops: f32,
}

#[repr(C)]
struct GpuEmulsion {
    crystals_per_um2: f32,
    sensitivity: f32,
    dmax: f32,
    mean_area: f32,
    areas: [f32; film::SIZE_CLASSES],
}

const MAX_EMULSIONS: usize = 3;

#[repr(C)]
struct DevelopParams {
    width: u32,
    height: u32,
    layers: u32,
    seed: u32,
    emulsion_counts: [u32; 3],
    latent_threshold: u32,
    photons_per_um2_at_grey: f32,
    develop_rate: f32,
    sub_latent_rate: f32,
    fog_rate: f32,
    growth_rate: f32,
    time: f32,
    pixel_area_um2: f32,
    glow_width: u32,
    glow_height: u32,
    glow_factor: f32,
    inhibition_width: u32,
    inhibition_height: u32,
    inhibition_factor: f32,
    first_row: u32,
    curve_steps: u32,
    curve_lowest_stop: f32,
    curve_step_stops: f32,
}

#[repr(C)]
struct BlurParams {
    width: u32,
    height: u32,
    layers: u32,
    radius: u32,
}

#[repr(C)]
struct NegativeParams {
    width: u32,
    height: u32,
    layers: u32,
    crosstalk: [f32; 9],
    base_density: [f32; 3],
    clearest_base: f32,
}

#[repr(C)]
struct ScanParams {
    width: u32,
    height: u32,
    layers: u32,
    crosstalk: [f32; 9],
    grey_density: [f32; 3],
    gamma: [f32; 3],
    fog_density: [f32; 3],
    print_offset: f32,
    print_slope: f32,
}

pub fn develop(gpu: &Gpu, models: &mut Models, scene: &Scene, settings: &Settings) -> Result<Developed> {
    let stock = settings.stock;
    let mut report = Report::default();
    let (width, height) = (scene.width, scene.height);
    let pixels = width * height;
    let layers = stock.layer_count();
    let pitch_um = settings.frame_long_mm * 1000.0 / width.max(height) as f32;
    let pixel_area_um2 = pitch_um * pitch_um;
    let time = film::development_time(stock.kind, settings.push_stops);

    let started = Instant::now();
    let curves = Curves::measure(stock, time);
    report.curves = started.elapsed();

    // 1. Expose: scene light to per-layer exposure, scattered as the
    //    emulsion scatters it, then two reduced copies for the halation
    //    and inhibition networks.
    let started = Instant::now();
    let scene_buffer = gpu.floats(pixels * 4)?;
    // SAFETY: the buffer is new and no GPU work uses it yet.
    unsafe { gpu::floats_mut(&scene_buffer)[..pixels * 4].copy_from_slice(&scene.pixels) };
    let unscattered = gpu.floats(layers * pixels)?;
    let exposure = gpu.floats(layers * pixels)?;
    let scatter = scatter_weights(stock, pitch_um);
    let scatter_buffer = gpu.floats(scatter.len())?;
    // SAFETY: new buffer.
    unsafe { gpu::floats_mut(&scatter_buffer)[..scatter.len()].copy_from_slice(&scatter) };

    let glow_factor = reduction(stock.halation.near_um, pitch_um);
    let inhibition_factor = reduction(stock.adjacency.diffusion_um, pitch_um);
    let glow = grid(gpu, layers, width, height, glow_factor)?;
    let inhibition = grid(gpu, layers, width, height, inhibition_factor)?;
    let halation_input = gpu.floats(layers * glow.width * glow.height)?;
    let inhibition_exposure = gpu.floats(layers * inhibition.width * inhibition.height)?;

    let commands = gpu.command_buffer()?;
    let mut spectral = [0.0; 9];
    for (row, values) in stock.spectral.iter().enumerate() {
        spectral[row * 3..row * 3 + 3].copy_from_slice(values);
    }
    let expose = ExposeParams {
        width: width as u32,
        height: height as u32,
        layers: layers as u32,
        exposure_scale: 2f32.powf(settings.exposure_stops),
        clip_level: scene.clip_level.unwrap_or(0.0),
        clip_boost: settings.clip_boost,
        spectral,
    };
    gpu.dispatch(
        &commands,
        &gpu.expose,
        &[&scene_buffer, &unscattered],
        &expose,
        [width, height, 1],
    )?;
    let scatter = BlurParams {
        width: width as u32,
        height: height as u32,
        layers: layers as u32,
        // Each layer's weights are a square of 2 * radius + 1 pixels a
        // side.
        radius: ((scatter.len() / layers).isqrt() / 2) as u32,
    };
    gpu.dispatch(
        &commands,
        &gpu.scatter,
        &[&unscattered, &exposure, &scatter_buffer],
        &scatter,
        [width, height, layers],
    )?;
    for (target, reduced) in [(&halation_input, &glow), (&inhibition_exposure, &inhibition)] {
        let params = DownsampleParams {
            source_width: width as u32,
            source_height: height as u32,
            width: reduced.width as u32,
            height: reduced.height as u32,
            factor: reduced.factor as u32,
            layers: layers as u32,
        };
        gpu.dispatch(
            &commands,
            &gpu.downsample,
            &[&exposure, target],
            &params,
            [reduced.width, reduced.height, 1],
        )?;
    }
    gpu::finish(&commands, "exposing the film")?;
    drop(scene_buffer);
    drop(unscattered);
    report.exposure = started.elapsed();

    // 2. Halation, on the Neural Engine.
    let started = Instant::now();
    let glow_pitch = pitch_um * glow.factor as f32;
    let near = stock.halation.near_um / glow_pitch;
    let far = stock.halation.far_um / glow_pitch;
    let mut halation = Network::new("halation", layers, glow.height, glow.width, "exposure", "glow");
    halation.blur("exposure", "near", near);
    halation.blur("near", "far", (far * far - near * near).max(0.0).sqrt());
    halation.mix("near", "near_glow", &stock.halation.near);
    halation.mix("far", "far_glow", &stock.halation.far);
    halation.add("near_glow", "far_glow", "glow");
    let halation = models.load(&halation)?;
    // SAFETY: the GPU work that wrote these buffers has finished, and these
    // are the only slices of them.
    unsafe { halation.run(gpu::floats_mut(&halation_input), gpu::floats_mut(&glow.buffer))? };
    report.halation = started.elapsed();
    report.halation_placement = halation.placement;

    // 3. Expected density, then the inhibition it causes, on the Neural
    //    Engine.
    let started = Instant::now();
    let expected = gpu.floats(layers * inhibition.width * inhibition.height)?;
    let flat_curves = curve_buffer(gpu, &curves.flat)?;
    let commands = gpu.command_buffer()?;
    let params = ExpectedParams {
        width: inhibition.width as u32,
        height: inhibition.height as u32,
        layers: layers as u32,
        glow_width: glow.width as u32,
        glow_height: glow.height as u32,
        glow_scale: inhibition.factor as f32 / glow.factor as f32,
        curve_steps: film::CURVE_STEPS as u32,
        curve_lowest_stop: film::CURVE_LOWEST_STOP,
        curve_step_stops: film::CURVE_STEP_STOPS,
    };
    gpu.dispatch(
        &commands,
        &gpu.expected_density,
        &[&inhibition_exposure, &glow.buffer, &flat_curves, &expected],
        &params,
        [inhibition.width, inhibition.height, 1],
    )?;
    gpu::finish(&commands, "estimating density")?;
    // SAFETY: the kernel that wrote `expected` has finished.
    report.metered_stops = meter(
        stock,
        &curves,
        unsafe { gpu::floats(&expected) },
        inhibition.width * inhibition.height,
    );
    if settings.auto_print {
        report.print_correction_stops = (-SCANNER_CORRECTION * report.metered_stops)
            .clamp(-SCANNER_MAX_CORRECTION, SCANNER_MAX_CORRECTION);
    }

    let diffusion = stock.adjacency.diffusion_um / (pitch_um * inhibition.factor as f32);
    let mut adjacency = Network::new(
        "inhibition",
        layers,
        inhibition.height,
        inhibition.width,
        "density",
        "inhibition",
    );
    adjacency.blur("density", "spread", diffusion);
    adjacency.mix("spread", "inhibition", &stock.adjacency.inhibition);
    let adjacency = models.load(&adjacency)?;
    // SAFETY: as for the halation network.
    unsafe { adjacency.run(gpu::floats_mut(&expected), gpu::floats_mut(&inhibition.buffer))? };
    report.inhibition = started.elapsed();
    report.inhibition_placement = adjacency.placement;

    // 4. Develop every crystal, band by band.
    let started = Instant::now();
    let emulsions = emulsion_buffer(gpu, stock)?;
    let neutral_inhibition = curve_buffer(gpu, &curves.neutral_inhibition)?;
    let density = gpu.floats(layers * pixels)?;
    let mut emulsion_counts = [0u32; 3];
    let mut crystals_per_pixel = 0.0f64;
    for (layer, stock_layer) in stock.layers.iter().enumerate() {
        emulsion_counts[layer] = stock_layer.emulsions.len() as u32;
        for emulsion in &stock_layer.emulsions {
            crystals_per_pixel += f64::from(emulsion.crystals_per_um2 * pixel_area_um2);
        }
    }
    report.crystals = crystals_per_pixel * pixels as f64;
    let rows_per_band = (PIXELS_PER_BAND / (width * layers)).clamp(8, height);

    let mut bands = Vec::new();
    for first_row in (0..height).step_by(rows_per_band) {
        let rows = rows_per_band.min(height - first_row);
        let params = DevelopParams {
            width: width as u32,
            height: height as u32,
            layers: layers as u32,
            seed: settings.seed,
            emulsion_counts,
            latent_threshold: stock.latent_threshold,
            photons_per_um2_at_grey: stock.photons_per_um2_at_grey,
            develop_rate: stock.develop_rate,
            sub_latent_rate: stock.sub_latent_rate,
            fog_rate: stock.fog_rate,
            growth_rate: stock.growth_rate,
            time,
            pixel_area_um2,
            glow_width: glow.width as u32,
            glow_height: glow.height as u32,
            glow_factor: glow.factor as f32,
            inhibition_width: inhibition.width as u32,
            inhibition_height: inhibition.height as u32,
            inhibition_factor: inhibition.factor as f32,
            first_row: first_row as u32,
            curve_steps: film::CURVE_STEPS as u32,
            curve_lowest_stop: film::CURVE_LOWEST_STOP,
            curve_step_stops: film::CURVE_STEP_STOPS,
        };
        let commands = gpu.command_buffer()?;
        gpu.dispatch(
            &commands,
            &gpu.develop,
            &[
                &exposure,
                &glow.buffer,
                &inhibition.buffer,
                &neutral_inhibition,
                &emulsions,
                &density,
            ],
            &params,
            [width, rows, layers],
        )?;
        commands.commit();
        bands.push(commands);
    }
    for band in &bands {
        gpu::finish_committed(band, "developing the film")?;
    }
    report.development = started.elapsed();

    // 5. Blur the density the way the optics that scan or print it do,
    //    then print or scan.
    let started = Instant::now();
    let commands = gpu.command_buffer()?;
    let optics = gaussian_weights(stock.scan_spread_um / pitch_um);
    let weights = gpu.floats(optics.len())?;
    // SAFETY: new buffer.
    unsafe { gpu::floats_mut(&weights)[..optics.len()].copy_from_slice(&optics) };
    let rows_blurred = gpu.floats(layers * pixels)?;
    let blur = BlurParams {
        width: width as u32,
        height: height as u32,
        layers: layers as u32,
        radius: (optics.len() / 2) as u32,
    };
    gpu.dispatch(
        &commands,
        &gpu.blur_rows,
        &[&density, &rows_blurred, &weights],
        &blur,
        [width, height, layers],
    )?;
    gpu.dispatch(
        &commands,
        &gpu.blur_columns,
        &[&rows_blurred, &density, &weights],
        &blur,
        [width, height, layers],
    )?;

    let output = gpu.floats(pixels * 4)?;
    let print_stops = settings.print_stops + report.print_correction_stops;
    // A black-and-white negative has no colours to time.
    let lights = match stock.kind {
        Kind::ColourNegative => print::printer_lights(settings.warmth, settings.tint),
        Kind::BlackAndWhite => [0.0; 3],
    };
    let scan = scan_params(stock, &curves, settings, print_stops, lights, width, height);
    let printed = match (settings.printing, stock.kind) {
        (Printing::Paper, Kind::ColourNegative) => Printing::Paper,
        (Printing::Film, Kind::ColourNegative) => Printing::Film,
        (Printing::Scanner, _) | (_, Kind::BlackAndWhite) => Printing::Scanner,
    };
    match printed {
        Printing::Paper | Printing::Film => {
            let material = if printed == Printing::Film {
                &print::FILM
            } else {
                &print::PAPER
            };
            let params = print::print_params(
                material,
                stock,
                &curves,
                print_stops,
                lights,
                settings.print_contrast,
                settings.paper_colour,
                width,
                height,
            );
            gpu.dispatch(
                &commands,
                &gpu.optical_print,
                &[&density, &output],
                &params,
                [width, height, 1],
            )?;
        }
        Printing::Scanner => {
            gpu.dispatch(
                &commands,
                &gpu.scan,
                &[&density, &output],
                &scan,
                [width, height, 1],
            )?;
        }
    }

    let negative = if settings.negative {
        let buffer = gpu.floats(pixels * 4)?;
        let params = NegativeParams {
            width: width as u32,
            height: height as u32,
            layers: layers as u32,
            crosstalk: scan.crosstalk,
            base_density: stock.base_density,
            clearest_base: stock.base_density.iter().copied().fold(f32::INFINITY, f32::min),
        };
        gpu.dispatch(
            &commands,
            &gpu.negative,
            &[&density, &buffer],
            &params,
            [width, height, 1],
        )?;
        Some(buffer)
    } else {
        None
    };
    gpu::finish(&commands, "scanning the negative")?;
    // SAFETY: the scan has finished.
    let image = unsafe { gpu::floats(&output)[..pixels * 4].to_vec() };
    // SAFETY: as above.
    let negative = negative.map(|buffer| unsafe { gpu::floats(&buffer)[..pixels * 4].to_vec() });
    report.print = started.elapsed();

    Ok(Developed {
        width,
        height,
        pitch_um,
        image,
        colour: match printed {
            Printing::Paper | Printing::Film => settings.paper_colour,
            Printing::Scanner => ColourSpace::Srgb,
        },
        printed,
        negative,
        fields: Fields {
            curves,
            exposure,
            density,
            glow,
            inhibition,
            time,
            seed: settings.seed,
        },
        report,
    })
}

/// Reads the negative's density the way a scanner meters it and returns the
/// frame's typical exposure in stops from middle grey. It reads the green
/// record (or the only record), turns each cell's density back into stops
/// through the flat-field curve, and takes the median, so a night sky or a
/// few lamps don't swing it.
fn meter(stock: &Stock, curves: &Curves, expected: &[f32], cells: usize) -> f32 {
    let layer = if stock.layer_count() == 3 { 1 } else { 0 };
    let curve = &curves.flat[layer];
    let mut stops: Vec<f32> = expected[layer * cells..(layer + 1) * cells]
        .iter()
        .map(|&density| {
            // The curve rises with exposure, so the first step at or above
            // this density brackets it.
            let above = curve
                .iter()
                .position(|&step| step >= density)
                .unwrap_or(film::CURVE_STEPS - 1);
            let below = above.saturating_sub(1);
            let span = curve[above] - curve[below];
            let fraction = if span > 0.0 {
                ((density - curve[below]) / span).clamp(0.0, 1.0)
            } else {
                0.0
            };
            film::CURVE_LOWEST_STOP + (below as f32 + fraction) * film::CURVE_STEP_STOPS
        })
        .collect();
    if stops.is_empty() {
        return 0.0;
    }
    stops.sort_by(f32::total_cmp);
    stops[stops.len() / 2]
}

/// How many full pixels to average into one cell of a reduced grid, so a
/// blur of `sigma_um` spans about one and a half cells.
fn reduction(sigma_um: f32, pitch_um: f32) -> usize {
    ((sigma_um / 1.5 / pitch_um).round() as usize).max(1)
}

fn grid(gpu: &Gpu, layers: usize, width: usize, height: usize, factor: usize) -> Result<Grid> {
    let width = width.div_ceil(factor);
    let height = height.div_ceil(factor);
    Ok(Grid {
        buffer: gpu.floats(layers * width * height)?,
        width,
        height,
        factor,
    })
}

/// A buffer holding one curve per layer, one after another.
fn curve_buffer(gpu: &Gpu, curves: &[[f32; film::CURVE_STEPS]]) -> Result<Buffer> {
    let buffer = gpu.floats(curves.len() * film::CURVE_STEPS)?;
    // SAFETY: the buffer is new and no GPU work uses it yet.
    let values = unsafe { gpu::floats_mut(&buffer) };
    for (layer, curve) in curves.iter().enumerate() {
        values[layer * film::CURVE_STEPS..(layer + 1) * film::CURVE_STEPS].copy_from_slice(curve);
    }
    Ok(buffer)
}

fn emulsion_buffer(gpu: &Gpu, stock: &Stock) -> Result<Buffer> {
    let tables = film::size_tables(stock);
    let buffer = gpu.bytes(stock.layer_count() * MAX_EMULSIONS * size_of::<GpuEmulsion>())?;
    let pointer = buffer.contents().cast::<GpuEmulsion>().as_ptr();
    for (layer, stock_layer) in stock.layers.iter().enumerate() {
        assert!(
            stock_layer.emulsions.len() <= MAX_EMULSIONS,
            "{} layer {layer} has more than {MAX_EMULSIONS} emulsions",
            stock.name
        );
        for (index, emulsion) in stock_layer.emulsions.iter().enumerate() {
            let table: &SizeTable = &tables[layer][index];
            let entry = GpuEmulsion {
                crystals_per_um2: emulsion.crystals_per_um2,
                sensitivity: emulsion.sensitivity,
                dmax: emulsion.dmax,
                mean_area: table.mean_area,
                areas: table.areas,
            };
            // SAFETY: the buffer holds MAX_EMULSIONS entries per layer, and
            // shared buffers are aligned far beyond f32.
            unsafe { pointer.add(layer * MAX_EMULSIONS + index).write(entry) };
        }
    }
    Ok(buffer)
}

/// A normalised Gaussian reaching three sigma either side. Below a tenth
/// of a pixel it is a single tap.
fn gaussian_weights(sigma: f32) -> Vec<f32> {
    if sigma < 0.1 {
        return vec![1.0];
    }
    let radius = (3.0 * sigma).ceil() as i32;
    let mut weights: Vec<f32> = (-radius..=radius)
        .map(|offset| (-(offset * offset) as f32 / (2.0 * sigma * sigma)).exp())
        .collect();
    let total: f32 = weights.iter().sum();
    for weight in &mut weights {
        *weight /= total;
    }
    weights
}

/// The weights with which each layer scatters a pixel's light over the
/// pixels around it. Every layer has a square of the same size, row by row,
/// with the pixel itself in the middle, and each square sums to 1.
fn scatter_weights(stock: &Stock, pitch_um: f32) -> Vec<f32> {
    // The share of each of a layer's Gaussians, and its weights along one
    // axis.
    let layers: Vec<Vec<(f32, Vec<f32>)>> = (0..stock.layer_count())
        .map(|layer| {
            stock
                .scatter(layer)
                .iter()
                .map(|part| (part.share, gaussian_weights(part.sigma_um / pitch_um)))
                .collect()
        })
        .collect();
    let radius = layers
        .iter()
        .flatten()
        .map(|(_, weights)| weights.len() / 2)
        .max()
        .expect("a layer's scatter has at least one Gaussian");
    let side = 2 * radius + 1;
    let mut squares = vec![0.0; layers.len() * side * side];
    for (parts, square) in layers.iter().zip(squares.chunks_mut(side * side)) {
        for (share, weights) in parts {
            // A narrower Gaussian's weights go in the middle of the square.
            let margin = radius - weights.len() / 2;
            for (y, down) in weights.iter().enumerate() {
                for (x, across) in weights.iter().enumerate() {
                    square[(margin + y) * side + margin + x] += share * (down * across);
                }
            }
        }
    }
    squares
}

/// Finds where middle grey lands on each scanner channel and how steep the
/// negative is there, so the scan can balance and invert it the way a lab
/// scanner set up for the stock would. `lights` are printer points, which
/// the scanner turns into a shift of each channel.
fn scan_params(
    stock: &Stock,
    curves: &Curves,
    settings: &Settings,
    print_stops: f32,
    lights: [f32; 3],
    width: usize,
    height: usize,
) -> ScanParams {
    let layers = stock.layer_count();
    let mut grey = [0.0f32; 3];
    let mut slope = [0.0f32; 3];
    let mut fog = [0.0f32; 3];
    for layer in 0..layers {
        grey[layer] = curves.flat_density(layer, GREY);
        fog[layer] = curves.flat[layer][0];
        let below = curves.flat_density(layer, GREY / 2.0);
        let above = curves.flat_density(layer, GREY * 2.0);
        slope[layer] = (above - below) / (2.0 * 2f32.log10());
    }

    let mut crosstalk = [0.0; 9];
    let mut grey_density = [0.0; 3];
    let mut gamma = [0.0; 3];
    let mut fog_density = [0.0; 3];
    match stock.kind {
        Kind::ColourNegative => {
            for channel in 0..3 {
                let row = stock.dye_crosstalk[channel];
                crosstalk[channel * 3..channel * 3 + 3].copy_from_slice(&row);
                grey_density[channel] = (0..3).map(|layer| row[layer] * grey[layer]).sum();
                gamma[channel] = (0..3).map(|layer| row[layer] * slope[layer]).sum();
                fog_density[channel] = (0..3).map(|layer| row[layer] * fog[layer]).sum();
            }
        }
        Kind::BlackAndWhite => {
            for channel in 0..3 {
                crosstalk[channel * 3 + channel] = 1.0;
                grey_density[channel] = grey[0];
                gamma[channel] = slope[0];
                fog_density[channel] = fog[0];
            }
        }
    }
    // Dividing by each channel's own gamma balances the channels, the way a
    // scanner does, so a layer with a steeper curve doesn't tint the
    // highlights. The film's overall contrast still reaches the print, but
    // only partly: a lab scanner's automatic levels take back about half of
    // a negative's departure from normal contrast. "About half" is our
    // estimate; at full strength Phoenix (gamma 1.2) printed at twice normal
    // contrast and lost all its shadows, which scans of it don't show.
    let film_gamma = gamma[1];
    let print_contrast = (film_gamma / REFERENCE_GAMMA).sqrt();
    for channel in &mut gamma {
        *channel /= print_contrast;
    }
    // A printer point moves a print's exposure by `PRINTER_POINT`, which
    // is that much over the negative's gamma at the camera. The scanner
    // moves each channel by as much, darker for more light, as a print
    // would get.
    for channel in 0..3 {
        let shift = print::PRINTER_POINT * lights[channel] / REFERENCE_GAMMA;
        grey_density[channel] += shift * gamma[channel];
    }

    ScanParams {
        width: width as u32,
        height: height as u32,
        layers: layers as u32,
        crosstalk,
        grey_density,
        gamma,
        fog_density,
        print_offset: print_stops * 2f32.log10(),
        print_slope: PRINT_SLOPE * settings.print_contrast,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::crop;
    use crate::optics::Target;
    use crate::stock;

    /// A test stock: sodium500t with no scan blur, so the GPU's density is
    /// each pixel's crystals and nothing else.
    fn without_scan_spread() -> &'static Stock {
        Box::leak(Box::new(Stock {
            scan_spread_um: 0.0,
            ..stock::by_name("sodium500t").expect("sodium500t exists").clone()
        }))
    }

    /// A small frame whose left half is middle grey and right half four
    /// stops brighter, so halation and inhibition have an edge to work on.
    fn test_scene() -> Scene {
        let (width, height) = (96, 64);
        let mut pixels = Vec::with_capacity(width * height * 4);
        for _y in 0..height {
            for x in 0..width {
                let level = if x < width / 2 { GREY } else { GREY * 16.0 };
                pixels.extend_from_slice(&[level, level, level, 1.0]);
            }
        }
        Scene {
            width,
            height,
            pixels,
            raw: true,
            clip_level: None,
        }
    }

    fn settings(stock: &'static Stock) -> Settings {
        Settings {
            stock,
            exposure_stops: 0.0,
            push_stops: 0.0,
            seed: 1234,
            frame_long_mm: 1.0,
            clip_boost: 1.0,
            print_stops: 0.0,
            print_contrast: 1.0,
            warmth: 0.0,
            tint: 0.0,
            auto_print: false,
            printing: Printing::Scanner,
            paper_colour: ColourSpace::DisplayP3,
            negative: true,
            weave: 0.0,
            flicker: 0.0,
            crop: crop::WHOLE,
        }
    }

    #[test]
    fn gpu_develops_the_same_crystals_as_the_cpu_model() {
        let stock = without_scan_spread();
        let gpu = Gpu::open().expect("open GPU");
        let scene = test_scene();
        let mut models = Models::new(Target::Cpu);
        let frame = develop(&gpu, &mut models, &scene, &settings(stock)).expect("develop");

        let tables = film::size_tables(stock);
        let development = film::Development {
            time: frame.fields.time,
            seed: frame.fields.seed,
            pixel_area_um2: frame.pitch_um * frame.pitch_um,
        };
        let plane = frame.width * frame.height;
        // SAFETY: development has finished.
        let density = unsafe { gpu::floats(&frame.fields.density) };

        let mut compared = 0;
        let mut differing = 0;
        for layer in 0..stock.layer_count() {
            for y in 0..frame.height {
                for x in 0..frame.width {
                    let site = frame.site(layer, x, y);
                    let cpu = film::develop_pixel(stock, &tables, &development, &site);
                    let gpu = density[layer * plane + y * frame.width + x];
                    compared += 1;
                    if (cpu - gpu).abs() > 1e-3 {
                        differing += 1;
                    }
                }
            }
        }
        // Fast-math exp() on the GPU can flip a crystal sitting exactly on
        // its development threshold, so allow a few pixels to differ.
        assert!(
            differing * 200 < compared,
            "{differing} of {compared} pixels differ"
        );
    }

    #[test]
    fn scatter_weights_sum_to_one_and_are_symmetric() {
        let stock = stock::by_name("vision3-500t").expect("vision3-500t exists");
        let weights = scatter_weights(stock, 2.0);
        let side = (weights.len() / stock.layer_count()).isqrt();
        assert!(side > 1, "{} weights", weights.len());
        let squares: Vec<&[f32]> = weights.chunks(side * side).collect();
        assert_eq!(squares.len(), stock.layer_count());
        for square in squares {
            let total: f32 = square.iter().sum();
            assert!((total - 1.0).abs() < 1e-5, "{total}");
            for y in 0..side {
                for x in 0..side {
                    let here = square[y * side + x];
                    assert_eq!(here, square[x * side + y]);
                    assert_eq!(here, square[(side - 1 - y) * side + side - 1 - x]);
                }
            }
        }
    }

    /// The test scene has one edge, between columns, so the light at a
    /// pixel is the two levels weighted by how much of its layer's scatter
    /// falls on each side of the edge.
    #[test]
    fn light_scatters_across_an_edge_as_the_weights_say() {
        let stock = stock::by_name("vision3-500t").expect("vision3-500t exists");
        let gpu = Gpu::open().expect("open GPU");
        let scene = test_scene();
        let mut models = Models::new(Target::Cpu);
        let frame = develop(&gpu, &mut models, &scene, &settings(stock)).expect("develop");
        // SAFETY: development has finished.
        let exposure = unsafe { gpu::floats(&frame.fields.exposure) };

        let weights = scatter_weights(stock, frame.pitch_um);
        let side = (weights.len() / stock.layer_count()).isqrt();
        let radius = side / 2;
        assert!(radius > 0, "the scatter is wider than a pixel");
        let level = |x: usize| if x < scene.width / 2 { GREY } else { GREY * 16.0 };
        let row = scene.height / 2;
        for (layer, square) in weights.chunks(side * side).enumerate() {
            for x in radius..scene.width - radius {
                let mut wanted = 0.0;
                for down in 0..side {
                    for across in 0..side {
                        wanted += square[down * side + across] * level(x + across - radius);
                    }
                }
                let scattered = exposure[(layer * scene.height + row) * scene.width + x];
                assert!(
                    (scattered / wanted - 1.0).abs() < 1e-4,
                    "{scattered} in layer {layer} at column {x}, wanted {wanted}"
                );
            }
        }
    }

    #[test]
    fn negative_is_denser_where_the_scene_is_brighter() {
        let gpu = Gpu::open().expect("open GPU");
        let mut models = Models::new(Target::Cpu);
        let frame = develop(
            &gpu,
            &mut models,
            &test_scene(),
            &settings(stock::by_name("sodium500t").expect("sodium500t exists")),
        )
        .expect("develop");
        let negative = frame.negative.expect("negative was asked for");
        let green_at = |x: usize| {
            let row = frame.height / 2;
            negative[(row * frame.width + x) * 4 + 1]
        };
        // Middle grey on the left, four stops brighter on the right.
        let grey = green_at(8);
        let bright = green_at(frame.width - 8);
        assert!(
            bright < grey * 0.8,
            "grey lets through {grey}, bright lets through {bright}"
        );
    }

    #[test]
    fn printer_lights_warm_a_scan() {
        let gpu = Gpu::open().expect("open GPU");
        let mut models = Models::new(Target::Cpu);
        let stock = stock::by_name("portra400").expect("portra400 exists");
        // The red over the blue of the grey half of the scan.
        let mut red_over_blue = |warmth: f32| {
            let settings = Settings {
                warmth,
                negative: false,
                ..settings(stock)
            };
            let frame = develop(&gpu, &mut models, &test_scene(), &settings).expect("develop");
            let (mut red, mut blue) = (0.0, 0.0);
            for y in 0..frame.height {
                for x in 0..frame.width / 2 {
                    let pixel = (y * frame.width + x) * 4;
                    red += frame.image[pixel];
                    blue += frame.image[pixel + 2];
                }
            }
            red / blue
        };
        let neutral = red_over_blue(0.0);
        let warmer = red_over_blue(4.0);
        assert!(
            warmer > 1.1 * neutral,
            "red over blue went from {neutral} to {warmer}"
        );
    }

    #[test]
    fn halation_brightens_the_dark_side_of_an_edge() {
        let gpu = Gpu::open().expect("open GPU");
        let mut models = Models::new(Target::Cpu);
        let frame = develop(
            &gpu,
            &mut models,
            &test_scene(),
            &settings(stock::by_name("sodium500t").expect("sodium500t exists")),
        )
        .expect("develop");
        // Red layer: glow just left of the edge should beat glow far left.
        let near_edge = frame.fields.glow.sample(0, frame.width / 2 - 2, frame.height / 2);
        let far_from_edge = frame.fields.glow.sample(0, 2, frame.height / 2);
        assert!(
            near_edge > far_from_edge * 1.5,
            "near {near_edge}, far {far_from_edge}"
        );
    }
}
