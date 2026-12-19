//! Scoring the model against the curves in manufacturers' data sheets.
//!
//! `soup calibrate` fits each stock to three numbers from its sheet: speed,
//! contrast around middle grey and granularity at one density. `soup
//! validate` checks the rest. For the stocks in `reference.rs` it measures
//! the model the way each plot on the sheet was made and sets the two side
//! by side:
//!
//! - **Characteristic curves**: density above unexposed film at every
//!   exposure the sheet plots, from the toe to the shoulder. A
//!   black-and-white sheet has a curve for each time in the developer,
//!   which also shows how well pushing and pulling follow the real film.
//! - **Granularity** at every density the sheet plots, measured the way
//!   `soup calibrate` measures it at one.
//! - **Sharpness**: the modulation transfer function, from a sinusoidal
//!   test pattern taken through halation, development and the scan.
//!
//! Nothing here changes a stock. The scores show where the model is wrong,
//! and whether a change to it helped.

use std::f32::consts::{PI, TAU};

use crate::calibrate;
use crate::film::{self, GREY, SizeTable};
use crate::reference::{
    self, CharacteristicCurve, GrainPoint, Reference, ResponsePoint, Sensitometry, TimedCurve,
};
use crate::stock::Stock;

/// What a sheet says and what the model gives for the same thing.
#[derive(Debug, Clone, Copy)]
pub struct Compared {
    pub sheet: f32,
    pub model: f32,
}

impl Compared {
    /// How far the model is above the sheet.
    pub fn error(self) -> f32 {
        self.model - self.sheet
    }

    /// The error as a fraction of the sheet's value.
    pub fn relative_error(self) -> f32 {
        self.model / self.sheet - 1.0
    }
}

/// How one stock compares with its sheet.
pub struct Report {
    /// The characteristic curves: one development for a colour negative,
    /// one for each time the sheet plots for black and white.
    pub developments: Vec<DevelopmentScore>,
    /// `[layer][point]`, or empty if the sheet has no granularity curve.
    pub granularity: Vec<Vec<GrainScore>>,
    /// `[layer][point]`.
    pub sharpness: Vec<Vec<ResponseScore>>,
}

pub struct DevelopmentScore {
    /// Minutes in the sheet's developer, for black-and-white film.
    pub minutes: Option<f32>,
    /// The development time the model was given, relative to its standard
    /// development.
    pub model_time: f32,
    /// One characteristic curve for each layer.
    pub layers: Vec<CurveScore>,
    /// The average gradient (G-bar) of a black-and-white film's curve.
    pub average_gradient: Option<Compared>,
}

pub struct CurveScore {
    /// The curve at each exposure the sheet plots.
    pub points: Vec<DensityScore>,
    pub best_fit: BestFit,
}

/// Density above unexposed film at one exposure.
#[derive(Debug, Clone, Copy)]
pub struct DensityScore {
    /// Stops from the exposure a metered middle grey gives the film.
    pub stops: f32,
    pub density: Compared,
}

/// The exposure shift that brings the model's characteristic curve closest
/// to the sheet's. It separates a difference in speed from a difference in
/// the curve's shape.
#[derive(Debug, Clone, Copy)]
pub struct BestFit {
    /// Stops of exposure to give the model on top of what the sheet's axis
    /// says.
    pub shift_stops: f32,
    /// RMS density error along the curve with that shift.
    pub rms_error: f32,
}

#[derive(Debug, Clone, Copy)]
pub struct GrainScore {
    /// Density above unexposed film.
    pub net_density: f32,
    /// The sheet's RMS granularity times 1000.
    pub sheet: f32,
    /// The model's, or `None` if the model never gets this dense.
    pub model: Option<f32>,
}

#[derive(Debug, Clone, Copy)]
pub struct ResponseScore {
    pub cycles_per_mm: f32,
    /// Modulation recorded, as a percentage of the modulation exposed.
    pub percent: Compared,
}

/// The root of the mean of the squares of `errors`.
pub fn rms(errors: impl Iterator<Item = f32>) -> f32 {
    let mut count = 0;
    let mut sum_of_squares = 0.0;
    for error in errors {
        count += 1;
        sum_of_squares += error * error;
    }
    (sum_of_squares / count as f32).sqrt()
}

/// How far the shape of each of `stock`'s characteristic curves is from
/// the sheet's: the RMS density error along each curve the sheet plots,
/// with the model's curve moved along the exposure axis until the two reach
/// their speed point at the same exposure. `soup calibrate` gives a stock
/// its sheet's speed at that point, so this is the error calibration can't
/// remove.
pub fn shape_errors(stock: &Stock, reference: &Reference) -> Vec<f32> {
    let tables = film::size_tables(stock);
    let standard_curves = model_curves(stock, &tables, film::development_time(stock.kind, 0.0));
    let speed_point = calibrate::speed_point_density(stock.kind);
    let reaches = |curve: &SampledCurve| {
        curve
            .stops_at(speed_point)
            .expect("a characteristic curve passes its speed point")
    };
    developments(stock, &tables, reference, &standard_curves)
        .iter()
        .flat_map(|development| development.sheet.iter().zip(&development.model))
        .map(|(sheet, model)| {
            let shift_stops = reaches(model) - reaches(sheet);
            rms(density_scores(sheet, model, shift_stops)
                .iter()
                .map(|score| score.density.error()))
        })
        .collect()
}

/// Measures `stock` the way the plots of `reference` were made.
pub fn validate(stock: &Stock, reference: &Reference) -> Report {
    let tables = film::size_tables(stock);
    let standard_time = film::development_time(stock.kind, 0.0);
    let standard_curves = model_curves(stock, &tables, standard_time);
    let developments = developments(stock, &tables, reference, &standard_curves);

    let granularity = reference
        .granularity
        .iter()
        .enumerate()
        .map(|(layer, points)| {
            let patch = Patch {
                stock,
                tables: &tables,
                time: standard_time,
                layer,
            };
            grain_scores(&patch, &standard_curves[layer], points)
        })
        .collect();

    let pattern = Pattern {
        stock,
        tables: &tables,
        time: standard_time,
    };
    let gradients = pattern.uniform_gradients();
    let sharpness = reference
        .sharpness
        .iter()
        .enumerate()
        .map(|(layer, points)| response_scores(&pattern, gradients[layer], layer, points))
        .collect();

    Report {
        developments: developments.iter().map(Development::score).collect(),
        granularity,
        sharpness,
    }
}

// ---------------------------------------------------------------------------
// Characteristic curves

/// Density against exposure, sampled at evenly spaced stops and read
/// between the samples by linear interpolation.
struct SampledCurve {
    first_stop: f32,
    step_stops: f32,
    densities: Vec<f32>,
}

impl SampledCurve {
    /// Density at `stops`, or `None` outside the sampled exposures.
    fn density(&self, stops: f32) -> Option<f32> {
        let last = self.densities.len() - 1;
        let position = (stops - self.first_stop) / self.step_stops;
        // The two ends count as inside even when rounding puts `position`
        // a hair past them.
        const SLACK: f32 = 1e-3;
        if position < -SLACK || position > last as f32 + SLACK {
            return None;
        }
        let position = position.clamp(0.0, last as f32);
        let low = position.floor() as usize;
        let high = (low + 1).min(last);
        let fraction = position - low as f32;
        Some(self.densities[low] + (self.densities[high] - self.densities[low]) * fraction)
    }

    /// The lowest exposure, in stops, at which the curve reaches `density`,
    /// or `None` if it never does.
    fn stops_at(&self, density: f32) -> Option<f32> {
        let reached = self.densities.iter().position(|&value| value >= density)?;
        if reached == 0 {
            return Some(self.first_stop);
        }
        let (below, above) = (self.densities[reached - 1], self.densities[reached]);
        let fraction = (density - below) / (above - below);
        Some(self.first_stop + (reached as f32 - 1.0 + fraction) * self.step_stops)
    }

    /// The average gradient (Ilford's G-bar, close to Kodak's contrast
    /// index) of a curve of density above unexposed film: its rise from the
    /// speed point, 0.1 above unexposed film, over the next 1.5 log units
    /// of exposure. `None` if the curve doesn't reach that far.
    fn average_gradient(&self) -> Option<f32> {
        const SPEED_POINT_DENSITY: f32 = 0.10;
        const LOG_EXPOSURE_RANGE: f32 = 1.5;
        let speed_point = self.stops_at(SPEED_POINT_DENSITY)?;
        let end = self.density(speed_point + LOG_EXPOSURE_RANGE / 2f32.log10())?;
        Some((end - SPEED_POINT_DENSITY) / LOG_EXPOSURE_RANGE)
    }
}

/// `film::Curves` stops at +5.75 stops, which is all the GPU needs. Sheets
/// plot further into the shoulder, and the best-fit search shifts the
/// model's curve under them, so the model is measured over this range
/// instead.
const MODEL_LOWEST_STOP: f32 = -12.0;
const MODEL_HIGHEST_STOP: f32 = 12.0;
const MODEL_STEP_STOPS: f32 = 0.125;

/// The model's characteristic curve for each layer, as `soup curve` prints
/// it: the density of a large uniform patch above that of an unexposed one.
fn model_curves(stock: &Stock, tables: &[Vec<SizeTable>], time: f32) -> Vec<SampledCurve> {
    let steps = ((MODEL_HIGHEST_STOP - MODEL_LOWEST_STOP) / MODEL_STEP_STOPS).round() as usize;
    let patches: Vec<[f32; 3]> = (0..=steps)
        .map(|step| {
            let stops = MODEL_LOWEST_STOP + step as f32 * MODEL_STEP_STOPS;
            film::patch_density(stock, tables, time, GREY * 2f32.powf(stops))
        })
        .collect();
    (0..stock.layer_count())
        .map(|layer| {
            let fog = patches[0][layer];
            SampledCurve {
                first_stop: MODEL_LOWEST_STOP,
                step_stops: MODEL_STEP_STOPS,
                densities: patches.iter().map(|patch| patch[layer] - fog).collect(),
            }
        })
        .collect()
}

/// A sheet's curve as density above unexposed film. The model has no film
/// base or mask, so that is what the two have in common.
fn sheet_curve(curve: &CharacteristicCurve) -> SampledCurve {
    SampledCurve {
        first_stop: curve.first_stop,
        step_stops: reference::STOPS_BETWEEN_DENSITIES,
        densities: curve
            .densities
            .iter()
            .map(|density| density - curve.base_density)
            .collect(),
    }
}

/// One development on the sheet and the model's version of it, with a
/// curve for each layer.
struct Development {
    minutes: Option<f32>,
    model_time: f32,
    sheet: Vec<SampledCurve>,
    model: Vec<SampledCurve>,
}

impl Development {
    fn score(&self) -> DevelopmentScore {
        // The average gradient describes a black-and-white negative, which
        // is the kind of sheet that gives a time in the developer.
        let average_gradient = self.minutes.map(|_| Compared {
            sheet: self.sheet[0]
                .average_gradient()
                .expect("the sheet's curve covers its average gradient"),
            model: self.model[0]
                .average_gradient()
                .expect("the model's curve covers its average gradient"),
        });
        DevelopmentScore {
            minutes: self.minutes,
            model_time: self.model_time,
            layers: self
                .sheet
                .iter()
                .zip(&self.model)
                .map(|(sheet, model)| CurveScore {
                    points: density_scores(sheet, model, 0.0),
                    best_fit: best_fit(sheet, model),
                })
                .collect(),
            average_gradient,
        }
    }
}

/// The developments on the sheet, each with the model developed to match.
/// `standard_curves` are the model's curves at its standard development.
fn developments(
    stock: &Stock,
    tables: &[Vec<SizeTable>],
    reference: &Reference,
    standard_curves: &[SampledCurve],
) -> Vec<Development> {
    let standard_time = film::development_time(stock.kind, 0.0);
    // The model's curves count stops from a metered middle grey, so the
    // sheet's are moved onto that axis.
    let metered_grey_lux_seconds = calibrate::GREY_EXPOSURE_TIMES_SPEED / stock.exposure_index;
    let zero_stop = (reference.zero_stop_lux_seconds / metered_grey_lux_seconds).log2();
    let sheet_curve = |curve: &CharacteristicCurve| {
        let curve = sheet_curve(curve);
        SampledCurve {
            first_stop: curve.first_stop + zero_stop,
            ..curve
        }
    };
    match &reference.sensitometry {
        Sensitometry::ColourProcess(layers) => vec![Development {
            minutes: None,
            model_time: standard_time,
            sheet: layers.iter().map(sheet_curve).collect(),
            model: model_curves(stock, tables, standard_time),
        }],
        Sensitometry::DevelopmentTimes(timed) => {
            let standard_minutes = standard_minutes(timed, &standard_curves[0]);
            timed
                .iter()
                .map(|timed| {
                    let model_time = standard_time * timed.minutes / standard_minutes;
                    Development {
                        minutes: Some(timed.minutes),
                        model_time,
                        sheet: vec![sheet_curve(&timed.curve)],
                        model: model_curves(stock, tables, model_time),
                    }
                })
                .collect()
        }
    }
}

/// The time in the sheet's developer that counts as the model's standard
/// development: the one that gives the sheet's film the average gradient
/// the model has at standard development. The stock was calibrated to its
/// datasheet's contrast, so this is the development the datasheet's
/// contrast describes.
///
/// The sheet's average gradients are interpolated against the logarithm of
/// time, and carried past the shortest or longest time along the nearest
/// two.
fn standard_minutes(timed: &[TimedCurve], model_standard: &SampledCurve) -> f32 {
    assert!(timed.len() >= 2, "a sheet plots at least two development times");
    let wanted = model_standard
        .average_gradient()
        .expect("the model's curve covers its average gradient");
    let gradient = |timed: &TimedCurve| {
        sheet_curve(&timed.curve)
            .average_gradient()
            .expect("the sheet's curve covers its average gradient")
    };
    let pair = timed
        .windows(2)
        .find(|pair| gradient(&pair[1]) >= wanted)
        .unwrap_or(&timed[timed.len() - 2..]);
    let (shorter, longer) = (&pair[0], &pair[1]);
    let fraction = (wanted - gradient(shorter)) / (gradient(longer) - gradient(shorter));
    shorter.minutes * (longer.minutes / shorter.minutes).powf(fraction)
}

/// The model against the sheet at each exposure the sheet plots, with the
/// model given `shift_stops` more exposure than the sheet's axis says.
fn density_scores(sheet: &SampledCurve, model: &SampledCurve, shift_stops: f32) -> Vec<DensityScore> {
    sheet
        .densities
        .iter()
        .enumerate()
        .map(|(step, &sheet_density)| {
            let stops = sheet.first_stop + step as f32 * sheet.step_stops;
            let model_density = model
                .density(stops + shift_stops)
                .expect("the model is measured at every exposure a sheet plots");
            DensityScore {
                stops,
                density: Compared {
                    sheet: sheet_density,
                    model: model_density,
                },
            }
        })
        .collect()
}

fn best_fit(sheet: &SampledCurve, model: &SampledCurve) -> BestFit {
    const LARGEST_SHIFT_STOPS: f32 = 3.0;
    const SHIFT_STEP_STOPS: f32 = 0.05;

    let steps = (LARGEST_SHIFT_STOPS / SHIFT_STEP_STOPS).round() as i32;
    (-steps..=steps)
        .map(|step| {
            let shift_stops = step as f32 * SHIFT_STEP_STOPS;
            let scores = density_scores(sheet, model, shift_stops);
            BestFit {
                shift_stops,
                rms_error: rms(scores.iter().map(|score| score.density.error())),
            }
        })
        .min_by(|a, b| a.rms_error.total_cmp(&b.rms_error))
        .expect("there is at least one shift to try")
}

// ---------------------------------------------------------------------------
// Granularity

/// A large uniform patch of one layer.
struct Patch<'a> {
    stock: &'a Stock,
    tables: &'a [Vec<SizeTable>],
    time: f32,
    layer: usize,
}

/// The model's granularity at each density the sheet plots. `curve` is the
/// layer's characteristic curve at the patch's development.
fn grain_scores(patch: &Patch, curve: &SampledCurve, points: &[GrainPoint]) -> Vec<GrainScore> {
    let Patch {
        stock,
        tables,
        time,
        layer,
    } = *patch;
    points
        .iter()
        .map(|point| {
            let model = curve.stops_at(point.net_density).map(|stops| {
                let exposure = GREY * 2f32.powf(stops);
                calibrate::patch_granularity(stock, tables, time, layer, exposure)
            });
            GrainScore {
                net_density: point.net_density,
                sheet: point.rms,
                model,
            }
        })
        .collect()
}

// ---------------------------------------------------------------------------
// Sharpness

/// Samples across one cycle of the test pattern. The count is odd so that
/// no harmonic falls on the Nyquist frequency, where a sampled sine
/// vanishes.
const PATTERN_SAMPLES: usize = 65;

/// How far the pattern's exposure swings either side of middle grey, as a
/// fraction of it. Small enough that the film responds almost linearly,
/// which is the condition a modulation transfer function is defined for.
const PATTERN_MODULATION: f32 = 0.3;

/// Uniform frames are developed at exposures up to this many stops either
/// side of middle grey, to find how steeply density rises with exposure
/// there. The pattern spans about as much.
const GRADIENT_STOPS: f32 = 0.5;
const GRADIENT_STEP_STOPS: f32 = 0.0625;

/// A grey frame whose exposure varies along one direction only, and the
/// development it gets.
struct Pattern<'a> {
    stock: &'a Stock,
    tables: &'a [Vec<SizeTable>],
    time: f32,
}

impl Pattern<'_> {
    /// The density each layer scans at, `[layer][sample]`, for a frame
    /// whose exposure repeats every `cycle_um` micrometres. `exposure` is
    /// one cycle of it.
    ///
    /// These are the steps of `develop::develop`, in its order, with the
    /// expected density of every crystal in place of a random draw: grain
    /// adds noise to the pattern without changing its mean. They stop
    /// before the blur of the scanner's optics, because a sheet's curve is
    /// the film's alone.
    fn develop(&self, exposure: &[f32], cycle_um: f32) -> Vec<Vec<f32>> {
        let Pattern { stock, tables, time } = *self;
        let layers = stock.layer_count();

        // 1. Scattering in each layer's emulsion.
        let scattered: Vec<Vec<f32>> = (0..layers)
            .map(|layer| {
                let mut scattered = vec![0.0; exposure.len()];
                for part in stock.scatter(layer) {
                    let spread = blurred(exposure, part.sigma_um / cycle_um);
                    for (sum, light) in scattered.iter_mut().zip(spread) {
                        *sum += part.share * light;
                    }
                }
                scattered
            })
            .collect();

        // 2. Halation: the glow each layer receives from all of them.
        let halation = &stock.halation;
        let glow = |radius_um: f32| -> Vec<Vec<f32>> {
            scattered
                .iter()
                .map(|light| blurred(light, radius_um / cycle_um))
                .collect()
        };
        let near = glow(halation.near_um);
        let far = glow(halation.far_um);
        let light: Vec<Vec<f32>> = (0..layers)
            .map(|layer| {
                (0..exposure.len())
                    .map(|sample| {
                        let mut light = scattered[layer][sample];
                        for from in 0..layers {
                            light += halation.near[layer][from] * near[from][sample];
                            light += halation.far[layer][from] * far[from][sample];
                        }
                        light
                    })
                    .collect()
            })
            .collect();

        // 3. The density to expect of a large neutral patch, spread as
        //    far as the inhibitors diffuse.
        let spread: Vec<Vec<f32>> = (0..layers)
            .map(|layer| {
                let expected: Vec<f32> = light[layer]
                    .iter()
                    .map(|&light| film::mean_density(stock, tables, time, layer, light, 0.0))
                    .collect();
                blurred(&expected, stock.adjacency.diffusion_um / cycle_um)
            })
            .collect();

        // 4. Development under that inhibition, counted from the
        //    inhibition of a large neutral patch given the same light.
        (0..layers)
            .map(|layer| {
                (0..exposure.len())
                    .map(|sample| {
                        let light_here = light[layer][sample];
                        let mut nearby = [0.0f32; 3];
                        for (other, density) in nearby[..layers].iter_mut().enumerate() {
                            *density = spread[other][sample];
                        }
                        let neutral = film::patch_density(stock, tables, time, light_here);
                        let inhibition = film::inhibition_from(stock, layer, &nearby)
                            - film::inhibition_from(stock, layer, &neutral);
                        film::mean_density(stock, tables, time, layer, light_here, inhibition)
                    })
                    .collect()
            })
            .collect()
    }

    /// How steeply each layer's density rises with the exposure of a
    /// uniform frame around middle grey, in density per stop: the slope of
    /// the least-squares line through frames `GRADIENT_STEP_STOPS` apart.
    fn uniform_gradients(&self) -> Vec<f32> {
        let steps = (GRADIENT_STOPS / GRADIENT_STEP_STOPS).round() as i32;
        let mut stops_times_density = vec![0.0; self.stock.layer_count()];
        let mut stops_squared = 0.0;
        for step in -steps..=steps {
            let stops = step as f32 * GRADIENT_STEP_STOPS;
            // A uniform frame is a pattern of one sample, whatever its
            // cycle.
            let frame = self.develop(&[GREY * 2f32.powf(stops)], 1.0);
            for (sum, layer) in stops_times_density.iter_mut().zip(&frame) {
                *sum += stops * layer[0];
            }
            stops_squared += stops * stops;
        }
        // The stops are symmetric about zero, so the slope of the line is
        // this ratio whatever the densities' mean.
        stops_times_density
            .iter()
            .map(|sum| sum / stops_squared)
            .collect()
    }

    /// The modulation transfer function of `layer` at `cycles_per_mm`, as
    /// a percentage: the modulation of the effective exposure of a
    /// developed sinusoidal pattern over the modulation it was exposed
    /// with. A density's effective exposure is the exposure of the uniform
    /// frame that would have that density, which `gradient`, the layer's
    /// value from `uniform_gradients`, gives.
    fn response(&self, gradient: f32, layer: usize, cycles_per_mm: f32) -> f32 {
        let phase = |sample: usize| TAU * sample as f32 / PATTERN_SAMPLES as f32;
        let exposure: Vec<f32> = (0..PATTERN_SAMPLES)
            .map(|sample| GREY * (1.0 + PATTERN_MODULATION * phase(sample).cos()))
            .collect();
        let density = &self.develop(&exposure, 1000.0 / cycles_per_mm)[layer];

        // The pattern's mean, and the cosine and sine parts of its
        // fundamental.
        let mut mean = 0.0;
        let mut cosine = 0.0;
        let mut sine = 0.0;
        for (sample, &density) in density.iter().enumerate() {
            // The effective exposure up to a constant factor, which
            // modulation doesn't depend on.
            let effective = 2f32.powf(density / gradient);
            mean += effective;
            cosine += effective * phase(sample).cos();
            sine += effective * phase(sample).sin();
        }
        let modulation = 2.0 * cosine.hypot(sine) / mean;
        100.0 * modulation / PATTERN_MODULATION
    }
}

fn response_scores(
    pattern: &Pattern,
    gradient: f32,
    layer: usize,
    points: &[ResponsePoint],
) -> Vec<ResponseScore> {
    points
        .iter()
        .map(|point| ResponseScore {
            cycles_per_mm: point.cycles_per_mm,
            percent: Compared {
                sheet: point.percent,
                model: pattern.response(gradient, layer, point.cycles_per_mm),
            },
        })
        .collect()
}

/// One cycle of a periodic signal after a Gaussian blur whose radius
/// (sigma) is `sigma_cycles` of that cycle. `signal` must have an odd
/// number of samples.
///
/// A Gaussian blur leaves the mean of a periodic signal alone and scales
/// its k-th harmonic by exp(-2 π² σ² k²), so the blur is done on the
/// harmonics. That is exact however wide the blur is, where a convolution
/// would need many cycles of the signal for a wide one.
fn blurred(signal: &[f32], sigma_cycles: f32) -> Vec<f32> {
    let count = signal.len();
    assert!(count % 2 == 1, "the signal has an odd number of samples");
    let mean = signal.iter().sum::<f32>() / count as f32;
    let mut blurred = vec![mean; count];
    for harmonic in 1..=count / 2 {
        let kept = (-2.0 * PI * PI * (sigma_cycles * harmonic as f32).powi(2)).exp();
        if kept < 1e-6 {
            // The higher harmonics are fainter still.
            break;
        }
        let phase = |sample: usize| TAU * (harmonic * sample) as f32 / count as f32;
        let mut cosine = 0.0;
        let mut sine = 0.0;
        for (sample, &value) in signal.iter().enumerate() {
            cosine += value * phase(sample).cos();
            sine += value * phase(sample).sin();
        }
        let scale = kept * 2.0 / count as f32;
        for (sample, value) in blurred.iter_mut().enumerate() {
            *value += scale * (cosine * phase(sample).cos() + sine * phase(sample).sin());
        }
    }
    blurred
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stock::{self, Adjacency, Halation};

    fn ramp() -> SampledCurve {
        SampledCurve {
            first_stop: -2.0,
            step_stops: 0.5,
            densities: vec![0.0, 0.0, 0.1, 0.3, 0.6],
        }
    }

    #[test]
    fn sampled_curve_reads_between_its_samples() {
        let density = ramp().density(-0.75).expect("-0.75 stops is sampled");
        assert!((density - 0.2).abs() < 1e-6, "{density}");
    }

    #[test]
    fn sampled_curve_has_no_density_outside_its_samples() {
        assert!(ramp().density(0.5).is_none());
        assert!(ramp().density(-2.5).is_none());
    }

    #[test]
    fn sampled_curve_finds_where_it_reaches_a_density() {
        let stops = ramp().stops_at(0.2).expect("the ramp reaches 0.2");
        assert!((stops + 0.75).abs() < 1e-6, "{stops}");
        assert!(ramp().stops_at(0.7).is_none());
    }

    fn sinusoid(amplitude: f32) -> Vec<f32> {
        (0..PATTERN_SAMPLES)
            .map(|sample| 1.0 + amplitude * (TAU * sample as f32 / PATTERN_SAMPLES as f32).cos())
            .collect()
    }

    #[test]
    fn a_blur_of_no_width_changes_nothing() {
        let signal: Vec<f32> = (0..PATTERN_SAMPLES)
            .map(|sample| (sample * sample % 7) as f32)
            .collect();
        for (before, after) in signal.iter().zip(blurred(&signal, 0.0)) {
            assert!((before - after).abs() < 1e-4, "{before} became {after}");
        }
    }

    #[test]
    fn a_blur_fades_a_sinusoid_as_a_gaussian_does() {
        let sigma_cycles = 0.2;
        let kept = (-2.0 * PI * PI * sigma_cycles * sigma_cycles).exp();
        for (after, wanted) in blurred(&sinusoid(0.5), sigma_cycles)
            .iter()
            .zip(sinusoid(0.5 * kept))
        {
            assert!((after - wanted).abs() < 1e-5, "{after}, wanted {wanted}");
        }
    }

    /// With nothing to spread light or developer, the film records every
    /// frequency in full.
    #[test]
    fn film_that_spreads_nothing_has_a_flat_response() {
        let stock = Stock {
            halation: Halation {
                near: [[0.0; 3]; 3],
                far: [[0.0; 3]; 3],
                ..stock::by_name("portra400").expect("portra400 exists").halation
            },
            adjacency: Adjacency {
                diffusion_um: 0.0,
                inhibition: [[0.0; 3]; 3],
            },
            scatter_half_cycles_per_mm: [f32::INFINITY; 3],
            ..stock::by_name("portra400").expect("portra400 exists").clone()
        };
        let tables = film::size_tables(&stock);
        let pattern = Pattern {
            stock: &stock,
            tables: &tables,
            time: film::development_time(stock.kind, 0.0),
        };
        let gradients = pattern.uniform_gradients();
        for cycles_per_mm in [5.0, 80.0] {
            let response = pattern.response(gradients[1], 1, cycles_per_mm);
            assert!(
                (response - 100.0).abs() < 2.0,
                "{response}% at {cycles_per_mm} cycles/mm"
            );
        }
    }

    /// Scattering is the only thing that acts at high frequencies, where
    /// halation and inhibitors are spread too wide to follow the pattern,
    /// so the response there falls as its Gaussian does.
    #[test]
    fn response_at_high_frequencies_falls_as_the_scatter_does() {
        let stock = stock::by_name("tmax100").expect("tmax100 exists");
        let tables = film::size_tables(stock);
        let pattern = Pattern {
            stock,
            tables: &tables,
            time: film::development_time(stock.kind, 0.0),
        };
        let gradient = pattern.uniform_gradients()[0];
        let response = |cycles_per_mm: f32| pattern.response(gradient, 0, cycles_per_mm);
        let fade = |cycles_per_mm: f32| {
            let sigma_cycles = stock.scatter_um(0) * cycles_per_mm / 1000.0;
            (-2.0 * PI * PI * sigma_cycles * sigma_cycles).exp()
        };
        let measured = response(100.0) / response(50.0);
        let wanted = fade(100.0) / fade(50.0);
        assert!(
            (measured / wanted - 1.0).abs() < 0.02,
            "{measured}, wanted {wanted}"
        );
    }

    #[test]
    fn standard_minutes_is_where_the_sheet_has_the_models_contrast() {
        let reference = reference::for_stock("trix400").expect("trix400 has reference curves");
        let Sensitometry::DevelopmentTimes(timed) = &reference.sensitometry else {
            panic!("trix400 is black and white");
        };
        // The model's curve is the sheet's own at 8 minutes, so 8 minutes
        // is its standard development.
        let minutes = standard_minutes(timed, &sheet_curve(&timed[1].curve));
        assert!((minutes - 8.0).abs() < 1e-3, "{minutes}");
    }

    /// Every stock with reference curves can be scored, and the model is
    /// measured over every exposure its sheet plots.
    #[test]
    fn every_reference_scores() {
        for reference in reference::ALL {
            let stock = stock::by_name(reference.stock).expect("every reference names a stock");
            let report = validate(stock, reference);
            for curve in report
                .developments
                .iter()
                .flat_map(|development| &development.layers)
            {
                assert!(curve.best_fit.rms_error.is_finite(), "{}", reference.stock);
            }
            for score in report.sharpness.iter().flatten() {
                assert!(
                    (0.0..200.0).contains(&score.percent.model),
                    "{} responds {}% at {} cycles/mm",
                    reference.stock,
                    score.percent.model,
                    score.cycles_per_mm
                );
            }
        }
    }

    /// A curve scored against itself moved along the exposure axis fits
    /// once it is moved back.
    #[test]
    fn best_fit_finds_a_shift_in_exposure() {
        let stock = stock::by_name("trix400").expect("trix400 exists");
        let tables = film::size_tables(stock);
        let model = &model_curves(stock, &tables, film::development_time(stock.kind, 0.0))[0];
        let sheet = SampledCurve {
            first_stop: -5.0,
            step_stops: 0.5,
            densities: (0..20)
                .map(|step| {
                    let stops = -5.0 + step as f32 * 0.5;
                    model
                        .density(stops + 0.75)
                        .expect("the model covers these exposures")
                })
                .collect(),
        };
        let fit = best_fit(&sheet, model);
        assert!((fit.shift_stops - 0.75).abs() < 1e-3, "{}", fit.shift_stops);
        assert!(fit.rms_error < 1e-3, "{}", fit.rms_error);
    }
}
