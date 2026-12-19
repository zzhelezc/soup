//! Fitting each stock's emulsions to its published data.
//!
//! A datasheet gives a film's speed, the contrast of each layer and its
//! granularity. soup's emulsions are described by crystal sizes, counts and
//! dye amounts, so `soup calibrate` develops test patches the way a film
//! lab measures real film and adjusts those three until the measurements
//! match the datasheet:
//!
//! - **Speed** depends on crystal size: a bigger crystal catches more
//!   photons. All crystal diameters are scaled together, and each layer's
//!   sensitivity is nudged so all layers reach the speed point together.
//! - **Contrast** depends on how much dye (or silver) each emulsion makes,
//!   so each layer's `dmax` is scaled.
//! - **Granularity** depends on how many crystals share the density: more,
//!   each making less dye, gives finer grain. Each layer's crystal count is
//!   scaled.
//!
//! The results are written out as Rust source for `src/calibrated.rs`, so
//! soup doesn't have to calibrate every time it starts.

use std::fmt::Write as _;

use crate::datasheets::Datasheet;
use crate::film::{self, Curves, Development, GREY, Site};
use crate::stock::{Calibration, Kind, Stock};

/// The ISO 2720 reflected-light meter constant (K = 12.5) times the usual
/// lens transmission factor (q = 0.65). Middle grey that a meter reads
/// correctly receives this many lux-seconds divided by the film speed.
pub const GREY_EXPOSURE_TIMES_SPEED: f32 = 12.5 * 0.65;

/// Granularity is measured through a 48 µm circular aperture (Kodak and
/// Fujifilm both use it).
const APERTURE_DIAMETER_UM: f32 = 48.0;

/// The net density at which granularity is measured.
const GRANULARITY_DENSITY: f32 = 1.0;

/// How a stock measures, set against what its datasheet asks for.
#[derive(Debug, Clone)]
pub struct Measurement {
    /// ISO speed, measured the way ISO 5800 (colour negative) or ISO 6
    /// (black and white) defines it.
    pub iso: f32,
    pub layers: Vec<LayerMeasurement>,
}

#[derive(Debug, Clone, Copy)]
pub struct LayerMeasurement {
    /// Linear exposure (middle grey is 0.18) at which the layer's density
    /// first rises by the speed criterion above fog.
    pub speed_exposure: f32,
    /// Slope of the characteristic curve, in density per decade of
    /// exposure: around middle grey for colour negatives, and the average
    /// gradient (G-bar) for black and white.
    pub gamma: f32,
    /// Diffuse RMS granularity times 1000, at a net density of 1.0 through
    /// a 48 µm aperture.
    pub rms_granularity: f32,
}

/// How far above fog a film's speed point sits: 0.15 for colour negatives
/// (ISO 5800) and 0.10 for black and white (ISO 6).
pub fn speed_point_density(kind: Kind) -> f32 {
    match kind {
        Kind::ColourNegative => 0.15,
        Kind::BlackAndWhite => 0.10,
    }
}

/// Develops test patches of `stock` and measures it.
pub fn measure(stock: &Stock) -> Measurement {
    let time = film::development_time(stock.kind, 0.0);
    let curves = Curves::measure(stock, time);
    let tables = film::size_tables(stock);

    let speed_density = speed_point_density(stock.kind);

    let layers: Vec<LayerMeasurement> = std::thread::scope(|scope| {
        let workers: Vec<_> = (0..stock.layer_count())
            .map(|layer| {
                let curves = &curves;
                let tables = &tables;
                scope.spawn(move || {
                    let fog = curves.flat[layer][0];
                    let speed_exposure = exposure_for_density(curves, layer, fog + speed_density);
                    let gamma = match stock.kind {
                        Kind::ColourNegative => {
                            let below = curves.flat_density(layer, GREY / 2.0);
                            let above = curves.flat_density(layer, GREY * 2.0);
                            (above - below) / 4f32.log10()
                        }
                        Kind::BlackAndWhite => {
                            // Ilford's G-bar: from the speed point to 1.5 log
                            // units of exposure above it.
                            let start = curves.flat_density(layer, speed_exposure);
                            let end = curves.flat_density(layer, speed_exposure * 10f32.powf(1.5));
                            (end - start) / 1.5
                        }
                    };
                    let rms_granularity = granularity(stock, tables, curves, layer, time);
                    LayerMeasurement {
                        speed_exposure,
                        gamma,
                        rms_granularity,
                    }
                })
            })
            .collect();
        workers
            .into_iter()
            .map(|worker| worker.join().expect("a measuring thread panicked"))
            .collect()
    });

    let speed_exposure = match stock.kind {
        // ISO 5800 takes the geometric mean of the green layer's speed
        // point and the slower of the red and blue ones.
        Kind::ColourNegative => {
            let slowest_other = layers[0].speed_exposure.max(layers[2].speed_exposure);
            (layers[1].speed_exposure * slowest_other).sqrt()
        }
        Kind::BlackAndWhite => layers[0].speed_exposure,
    };
    // The ISO formulas, S = sqrt(2) / H for colour negative and S = 0.8 / H
    // for black and white, with H in lux-seconds. Middle grey (0.18 here)
    // is GREY_EXPOSURE_TIMES_SPEED / exposure_index lux-seconds when the
    // camera meters for the stock's exposure index.
    let speed_constant = match stock.kind {
        Kind::ColourNegative => 2f32.sqrt(),
        Kind::BlackAndWhite => 0.8,
    };
    let lux_seconds = speed_exposure / GREY * GREY_EXPOSURE_TIMES_SPEED / stock.exposure_index;
    Measurement {
        iso: speed_constant / lux_seconds,
        layers,
    }
}

/// The linear exposure at which `layer`'s flat-field curve reaches
/// `density`, interpolated in log exposure.
fn exposure_for_density(curves: &Curves, layer: usize, density: f32) -> f32 {
    let curve = &curves.flat[layer];
    let step = curve
        .iter()
        .position(|&value| value >= density)
        .unwrap_or(film::CURVE_STEPS - 1)
        .max(1);
    let (low, high) = (curve[step - 1], curve[step]);
    let fraction = if high > low {
        ((density - low) / (high - low)).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let stops = film::CURVE_LOWEST_STOP + (step as f32 - 1.0 + fraction) * film::CURVE_STEP_STOPS;
    GREY * 2f32.powf(stops)
}

/// RMS granularity of `layer` at a net density of 1.0.
fn granularity(
    stock: &Stock,
    tables: &[Vec<film::SizeTable>],
    curves: &Curves,
    layer: usize,
    time: f32,
) -> f32 {
    let fog = curves.flat[layer][0];
    let exposure = exposure_for_density(curves, layer, fog + GRANULARITY_DENSITY);
    patch_granularity(stock, tables, time, layer, exposure)
}

/// Diffuse RMS granularity times 1000, through a 48 µm aperture, of a
/// large neutral patch of `layer` developed at `exposure`. The
/// patch is developed as small pixels and their spread converted to the
/// aperture with Selwyn's law (spread falls with the square root of the
/// measuring area), which holds because neighbouring pixels share no
/// crystals.
pub fn patch_granularity(
    stock: &Stock,
    tables: &[Vec<film::SizeTable>],
    time: f32,
    layer: usize,
    exposure: f32,
) -> f32 {
    const PIXEL_AREA_UM2: f32 = 100.0;
    const SIDE: u32 = 64;

    let development = Development {
        time,
        seed: 0x6A41_0001,
        pixel_area_um2: PIXEL_AREA_UM2,
    };
    let mut sum = 0.0f64;
    let mut sum_of_squares = 0.0f64;
    for y in 0..SIDE {
        for x in 0..SIDE {
            let site = Site {
                x,
                y,
                layer,
                exposure,
                inhibition: 0.0,
            };
            let density = film::develop_pixel(stock, tables, &development, &site) as f64;
            sum += density;
            sum_of_squares += density * density;
        }
    }
    let count = (SIDE * SIDE) as f64;
    let mean = sum / count;
    let spread = (sum_of_squares / count - mean * mean).max(0.0).sqrt() as f32;
    let aperture_area = std::f32::consts::PI * (APERTURE_DIAMETER_UM / 2.0).powi(2);
    1000.0 * spread * (PIXEL_AREA_UM2 / aperture_area).sqrt()
}

/// Adjusts `start` until the stock built from `sheet` measures as its
/// datasheet says. Each round measures the stock and corrects each scale
/// by how far its measurement is off; they barely interact, so a few rounds
/// are enough.
pub fn calibrate(sheet: &Datasheet, start: &Calibration) -> (Calibration, Measurement) {
    const ROUNDS: usize = 12;
    const TOLERANCE: f32 = 0.01;

    let mut calibration = start.clone();
    let mut measurement = measure(&Stock::build(sheet, &calibration));
    for _ in 0..ROUNDS {
        if within(sheet, &measurement, TOLERANCE) {
            break;
        }
        // Exposure needed falls with crystal area, the square of the
        // diameter.
        calibration.size_scale *= (sheet.iso / measurement.iso).sqrt();

        let reference = match sheet.kind {
            Kind::ColourNegative => measurement.layers[1].speed_exposure,
            Kind::BlackAndWhite => measurement.layers[0].speed_exposure,
        };
        for ((layer, target), measured) in calibration
            .layers
            .iter_mut()
            .zip(sheet.layers)
            .zip(&measurement.layers)
        {
            layer.sensitivity *= measured.speed_exposure / reference;
            layer.dmax_scale *= target.gamma / measured.gamma;
            // Granularity falls with the square root of the crystal count.
            layer.count_scale *= (measured.rms_granularity / target.rms_granularity).powi(2);
        }
        measurement = measure(&Stock::build(sheet, &calibration));
    }
    (calibration, measurement)
}

fn within(sheet: &Datasheet, measurement: &Measurement, tolerance: f32) -> bool {
    let close = |measured: f32, target: f32| (measured / target - 1.0).abs() <= tolerance;
    // Granularity is measured from a few thousand pixels, so it is noisier
    // than the curves and gets twice the tolerance.
    let close_granularity = |measured: f32, target: f32| (measured / target - 1.0).abs() <= 2.0 * tolerance;
    let speeds: Vec<f32> = measurement
        .layers
        .iter()
        .map(|layer| layer.speed_exposure)
        .collect();
    let fastest = speeds.iter().copied().fold(f32::INFINITY, f32::min);
    let slowest = speeds.iter().copied().fold(0.0, f32::max);
    close(measurement.iso, sheet.iso)
        && close(slowest, fastest)
        && sheet
            .layers
            .iter()
            .zip(&measurement.layers)
            .all(|(target, measured)| {
                close(measured.gamma, target.gamma)
                    && close_granularity(measured.rms_granularity, target.rms_granularity)
            })
}

/// Rust source for `src/calibrated.rs` holding every calibration.
pub fn source(calibrations: &[Calibration]) -> String {
    let mut out = String::new();
    out.push_str("//! Emulsion scales fitted to each stock's datasheet.\n");
    out.push_str("//!\n");
    out.push_str("//! Written by `soup calibrate > src/calibrated.rs`; don't edit by hand.\n\n");
    out.push_str("use crate::stock::{Calibration, LayerCalibration};\n\n");
    out.push_str("pub fn all() -> Vec<Calibration> {\n    vec![\n");
    for calibration in calibrations {
        let _ = writeln!(out, "        Calibration {{");
        let _ = writeln!(out, "            stock: {:?},", calibration.stock);
        let _ = writeln!(out, "            size_scale: {:?},", calibration.size_scale);
        let _ = writeln!(out, "            layers: vec![");
        for layer in &calibration.layers {
            let _ = writeln!(out, "                LayerCalibration {{");
            let _ = writeln!(out, "                    sensitivity: {:?},", layer.sensitivity);
            let _ = writeln!(out, "                    dmax_scale: {:?},", layer.dmax_scale);
            let _ = writeln!(out, "                    count_scale: {:?},", layer.count_scale);
            let _ = writeln!(out, "                }},");
        }
        let _ = writeln!(out, "            ],");
        let _ = writeln!(out, "        }},");
    }
    out.push_str("    ]\n}\n");
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{calibrated, datasheets, stock};

    #[test]
    fn every_stock_has_a_calibration() {
        let calibrations = calibrated::all();
        for sheet in datasheets::ALL {
            assert!(
                calibrations
                    .iter()
                    .any(|calibration| calibration.stock == sheet.name),
                "{} has no calibration; run `soup calibrate > src/calibrated.rs`",
                sheet.name
            );
        }
    }

    /// Fails when a datasheet or the film model changes without the
    /// stocks being recalibrated.
    #[test]
    fn every_stock_measures_as_its_datasheet_says() {
        let stale = "run `soup calibrate > src/calibrated.rs`";
        for sheet in datasheets::ALL {
            let stock = stock::by_name(sheet.name).expect("every datasheet builds a stock");
            let measured = measure(stock);
            let off = |measured: f32, target: f32| (measured / target - 1.0).abs();
            assert!(
                off(measured.iso, sheet.iso) < 0.03,
                "{} measures ISO {}; {stale}",
                sheet.name,
                measured.iso
            );
            for (target, layer) in sheet.layers.iter().zip(&measured.layers) {
                assert!(
                    off(layer.gamma, target.gamma) < 0.03,
                    "{} {} has gamma {}; {stale}",
                    sheet.name,
                    target.name,
                    layer.gamma
                );
                assert!(
                    off(layer.rms_granularity, target.rms_granularity) < 0.06,
                    "{} {} has RMS granularity {}; {stale}",
                    sheet.name,
                    target.name,
                    layer.rms_granularity
                );
            }
        }
    }
}
