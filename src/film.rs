//! The crystal model, run on the CPU.
//!
//! `shaders.metal` runs the same model on the GPU for whole frames. This
//! copy calibrates the scan, prints characteristic curves, draws the grain
//! microscope and checks the GPU in tests. The random streams match the
//! shader bit for bit, so a pixel here develops the same crystals as there;
//! the float maths can differ in the last bits, which only matters for a
//! draw right on a boundary.
//!
//! Crystals are scattered at random, and each one's fate depends only on
//! its size and the light and inhibition at its pixel. So instead of
//! visiting every crystal, we split each emulsion into size classes, work
//! out the chance that a crystal of that size starts to develop, and draw
//! how many of the class do from a Poisson distribution. That gives exactly
//! the distribution visiting every crystal would, at a cost that doesn't
//! grow with the crystal count. The grain microscope then places each
//! developed crystal at its own random position.
//!
//! Development is progressive. A crystal that has started goes on reducing
//! its silver for as long as the film is in the developer, so the dye (or
//! silver) it leaves grows with development time, up to all the crystal
//! can give. Standard development stops short of that, which is why longer
//! development raises contrast.

use crate::stock::{Emulsion, Kind, Stock};

/// Equally likely size classes each emulsion's crystals are split into.
pub const SIZE_CLASSES: usize = 32;

/// Quantiles averaged into each size class.
const QUANTILES_PER_CLASS: usize = 8;

/// Below this mean, the chance of a Poisson count reaching a threshold is
/// summed term by term, because taking it from one minus the chance of
/// falling short would lose it to rounding.
const TAIL_SERIES_BELOW: f32 = 2.0;
/// Terms summed below `TAIL_SERIES_BELOW`. The last is under a millionth of
/// the first.
const TAIL_SERIES_TERMS: u32 = 12;

/// Developed-crystal counts are drawn by inverting the Poisson distribution
/// below this mean, and from its normal approximation above it.
const COUNT_EXACT_BELOW: f32 = 30.0;
/// Longest the inverted draw counts up to.
const COUNT_MAX: u32 = 100;

/// Middle grey as a linear scene value.
pub const GREY: f32 = 0.18;

/// Projected crystal areas for one emulsion, in square micrometres: the
/// mean area of each size class, smallest first.
#[derive(Debug, Clone)]
pub struct SizeTable {
    pub areas: [f32; SIZE_CLASSES],
    pub mean_area: f32,
}

impl SizeTable {
    pub fn new(emulsion: &Emulsion) -> SizeTable {
        let quantiles = SIZE_CLASSES * QUANTILES_PER_CLASS;
        let mut areas = [0.0; SIZE_CLASSES];
        for (class, area) in areas.iter_mut().enumerate() {
            let mut total = 0.0;
            for step in class * QUANTILES_PER_CLASS..(class + 1) * QUANTILES_PER_CLASS {
                let quantile = (step as f64 + 0.5) / quantiles as f64;
                let ln_diameter = (emulsion.median_diameter_um as f64).ln()
                    + emulsion.size_spread as f64 * inverse_normal_cdf(quantile);
                let diameter = ln_diameter.exp();
                total += std::f64::consts::PI / 4.0 * diameter * diameter;
            }
            *area = (total / QUANTILES_PER_CLASS as f64) as f32;
        }
        let mean_area = areas.iter().sum::<f32>() / SIZE_CLASSES as f32;
        SizeTable { areas, mean_area }
    }
}

/// Size tables for every emulsion of a stock, indexed `[layer][emulsion]`.
pub fn size_tables(stock: &Stock) -> Vec<Vec<SizeTable>> {
    stock
        .layers
        .iter()
        .map(|layer| layer.emulsions.iter().map(SizeTable::new).collect())
        .collect()
}

/// How long the film sits in the developer, relative to standard
/// development. Kodak's C-41 instructions add 30 seconds to the developer's
/// 3:15 for each stop of push, about 15%. Black-and-white developers are
/// given longer, and each stop adds 45% here.
pub fn development_time(kind: Kind, push_stops: f32) -> f32 {
    let per_stop: f32 = match kind {
        Kind::ColourNegative => 1.15,
        Kind::BlackAndWhite => 1.45,
    };
    per_stop.powf(push_stops)
}

/// The settings that apply to every crystal of one development.
#[derive(Debug, Clone, Copy)]
pub struct Development {
    pub time: f32,
    pub seed: u32,
    /// Area of film behind one output pixel, in square micrometres.
    pub pixel_area_um2: f32,
}

/// The crystals of one layer behind one pixel, and the light and
/// inhibition they develop under.
#[derive(Debug, Clone, Copy)]
pub struct Site {
    pub x: u32,
    pub y: u32,
    pub layer: usize,
    /// The layer's linear exposure; 0.18 is middle grey.
    pub exposure: f32,
    /// Fraction by which development here is slower than in a large
    /// neutral patch given the same exposure. Negative where there is less
    /// inhibitor than in such a patch, as on the dense side of an edge.
    pub inhibition: f32,
}

/// Develops the crystals at `site` and returns the optical density they
/// leave.
pub fn develop_pixel(
    stock: &Stock,
    tables: &[Vec<SizeTable>],
    development: &Development,
    site: &Site,
) -> f32 {
    let mut density = 0.0;
    for_each_size_class(stock, tables, development, site, |class| {
        density += class.developed as f32 * class.density_per_crystal;
    });
    density
}

/// A crystal that developed.
pub struct Developed {
    /// Position inside its pixel, each coordinate in [0, 1).
    pub position: (f32, f32),
    /// Projected area, in square micrometres.
    pub area: f32,
    /// What the crystal adds to its pixel's density.
    pub density: f32,
}

/// Runs the same development as `develop_pixel` and calls `visit` with each
/// crystal that develops, placed at random in its pixel. Only the grain
/// microscope needs single crystals.
pub fn for_each_developed(
    stock: &Stock,
    tables: &[Vec<SizeTable>],
    development: &Development,
    site: &Site,
    mut visit: impl FnMut(Developed),
) {
    for_each_size_class(stock, tables, development, site, |class| {
        for index in 0..class.developed {
            let bits = hash(class.bits ^ index.wrapping_mul(0x9E37_79B9) ^ 0x1B56_C4E9);
            let x = (bits & 0xFFFF) as f32 / 65536.0;
            let y = (bits >> 16) as f32 / 65536.0;
            visit(Developed {
                position: (x, y),
                area: class.area,
                density: class.density_per_crystal,
            });
        }
    });
}

/// The crystals of one size class of one emulsion behind a pixel.
struct SizeClass {
    /// Projected area of each crystal, in square micrometres.
    area: f32,
    /// How many of them started to develop.
    developed: u32,
    /// What each of those adds to the pixel's density.
    density_per_crystal: f32,
    /// The random bits this class's draw used, from which the microscope
    /// places its crystals.
    bits: u32,
}

fn for_each_size_class(
    stock: &Stock,
    tables: &[Vec<SizeTable>],
    development: &Development,
    site: &Site,
    mut visit: impl FnMut(SizeClass),
) {
    let layer = site.layer;
    for (emulsion_index, emulsion) in stock.layers[layer].emulsions.iter().enumerate() {
        let table = &tables[layer][emulsion_index];
        let stream = crystal_stream(development.seed, site.x, site.y, stream_id(layer, emulsion_index));
        let expected_count = emulsion.crystals_per_um2 * development.pixel_area_um2;
        let expected_per_class = expected_count / SIZE_CLASSES as f32;
        let photons_per_um2 = site.exposure / GREY * stock.photons_per_um2_at_grey * emulsion.sensitivity;
        // Every crystal developed gives `dmax` in standard development,
        // whatever the pixel size.
        let density_per_um2 = emulsion.dmax / (table.mean_area * expected_count)
            * relative_growth(stock, development.time, site.inhibition);

        for (class, &area) in table.areas.iter().enumerate() {
            let bits = hash(stream ^ (class as u32).wrapping_mul(0x9E37_79B9));
            let probability =
                starting_probability(stock, development.time, photons_per_um2 * area, site.inhibition);
            visit(SizeClass {
                area,
                developed: poisson_count(expected_per_class * probability, bits),
                density_per_crystal: area * density_per_um2,
                bits,
            });
        }
    }
}

/// Expected density of `layer` at a uniform exposure and inhibition: what
/// `develop_pixel` gives on average, worked out without drawing anything.
/// `inhibition` is relative to a large neutral patch, as in `Site`.
pub fn mean_density(
    stock: &Stock,
    tables: &[Vec<SizeTable>],
    time: f32,
    layer: usize,
    exposure: f32,
    inhibition: f32,
) -> f32 {
    let mut density = 0.0;
    for (emulsion_index, emulsion) in stock.layers[layer].emulsions.iter().enumerate() {
        let table = &tables[layer][emulsion_index];
        let photons_per_um2 = exposure / GREY * stock.photons_per_um2_at_grey * emulsion.sensitivity;
        let mut started_area = 0.0;
        for &area in &table.areas {
            started_area += area * starting_probability(stock, time, photons_per_um2 * area, inhibition);
        }
        density += emulsion.dmax * started_area / (table.mean_area * SIZE_CLASSES as f32);
    }
    density * relative_growth(stock, time, inhibition)
}

/// How fast development runs where inhibitors slow it by the fraction
/// `inhibition`, relative to its speed in a large neutral patch. Development
/// never quite stops, however much inhibitor there is.
fn remaining_speed(inhibition: f32) -> f32 {
    (1.0 - inhibition).max(0.05)
}

/// How much dye a crystal has formed by the end of development, once it
/// has started, as a multiple of what it forms in standard development of
/// a large neutral patch. A started crystal reduces the silver it has
/// left at `growth_rate`, so the multiple rises with time towards a limit.
/// Every started crystal is given the same multiple, however late it
/// started.
pub fn relative_growth(stock: &Stock, time: f32, inhibition: f32) -> f32 {
    let reduced = |pace: f32| 1.0 - (-stock.growth_rate * pace).exp();
    reduced(remaining_speed(inhibition) * time) / reduced(development_time(stock.kind, 0.0))
}

/// Chance that a crystal starts to develop, given the photons it is
/// expected to absorb and the fraction by which inhibitors slow development
/// where it sits.
///
/// A crystal that absorbed n photons starts at the rate
/// `starting_rate(n)`, and n is Poisson distributed. From the latent
/// threshold T up, the chance of not having started is q^(n - T + 1), where
/// q is that chance for a crystal with exactly T photons. A Poisson
/// average of q^n has a closed form, so the average over every n needs only
/// the few terms below T, and is exact however many photons there are.
pub fn starting_probability(stock: &Stock, time: f32, mean_photons: f32, inhibition: f32) -> f32 {
    let threshold = stock.latent_threshold;
    let pace = remaining_speed(inhibition) * time;
    let starts = |rate: f32| 1.0 - (-rate * pace).exp();

    // Crystals that fell short of a latent image: one photon short, and
    // fog.
    let mut fallen_short = 0.0;
    let mut chance_of_count = (-mean_photons).exp();
    for count in 0..threshold {
        fallen_short += chance_of_count * starts(starting_rate(stock, count as f32));
        chance_of_count *= mean_photons / (count + 1) as f32;
    }

    // Crystals with a latent image: all of them, less those yet to start.
    let unstarted = (-stock.develop_rate * pace).exp();
    let yet_to_start = unstarted.powi(1 - threshold as i32)
        * (-mean_photons * (1.0 - unstarted)).exp()
        * poisson_tail(mean_photons * unstarted, threshold);
    (fallen_short + poisson_tail(mean_photons, threshold) - yet_to_start).max(0.0)
}

/// Chance that a Poisson count with the given mean is `threshold` or more.
fn poisson_tail(mean: f32, threshold: u32) -> f32 {
    // The chance of a count of zero; each loop below steps it on to the
    // chance of the next count.
    let mut chance_of_count = (-mean).exp();
    if mean >= TAIL_SERIES_BELOW {
        let mut fallen_short = 0.0;
        for count in 0..threshold {
            fallen_short += chance_of_count;
            chance_of_count *= mean / (count + 1) as f32;
        }
        return 1.0 - fallen_short;
    }
    for count in 1..=threshold {
        chance_of_count *= mean / count as f32;
    }
    let mut tail = 0.0;
    for count in threshold + 1..=threshold + TAIL_SERIES_TERMS {
        tail += chance_of_count;
        chance_of_count *= mean / count as f32;
    }
    tail
}

/// Draws a count from a Poisson distribution with the given mean, using
/// `bits` as the source of randomness.
fn poisson_count(mean: f32, bits: u32) -> u32 {
    if mean < COUNT_EXACT_BELOW {
        let u = uniform(bits);
        let mut chance = (-mean).exp();
        let mut cumulative = chance;
        let mut count = 0;
        while u > cumulative && count < COUNT_MAX {
            count += 1;
            chance *= mean / count as f32;
            cumulative += chance;
        }
        return count;
    }
    // Box-Muller gives a standard normal draw from two uniform ones.
    let first = uniform(hash(bits ^ 0x68E3_1DA4)).max(1e-7);
    let second = uniform(hash(bits ^ 0xB529_7A4D));
    let normal = (-2.0 * first.ln()).sqrt() * (std::f32::consts::TAU * second).cos();
    (mean + mean.sqrt() * normal + 0.5).max(0.0) as u32
}

/// The rate at which a crystal that absorbed `photons` starts to develop,
/// per unit of standard development time. It grows with the size of the
/// latent image, so in standard development a crystal just over the
/// threshold has only about an even chance of starting; pushing gives those
/// crystals time to catch up. Crystals one photon short of a latent image
/// start slowly, and the rest only fog.
fn starting_rate(stock: &Stock, photons: f32) -> f32 {
    let threshold = stock.latent_threshold as f32;
    let relative = if photons >= threshold {
        photons - threshold + 1.0
    } else if photons >= threshold - 1.0 {
        stock.sub_latent_rate
    } else {
        stock.fog_rate
    };
    stock.develop_rate * relative
}

pub fn stream_id(layer: usize, emulsion: usize) -> u32 {
    (layer * 16 + emulsion) as u32
}

/// The first random number of the crystals of one emulsion behind one
/// pixel.
pub fn crystal_stream(seed: u32, x: u32, y: u32, stream_id: u32) -> u32 {
    let mut bits = hash(seed);
    bits = hash(bits ^ x);
    bits = hash(bits ^ y);
    hash(bits ^ stream_id)
}

/// Chris Wellons' "lowbias32" integer hash. The shader has the same one.
pub fn hash(mut x: u32) -> u32 {
    x ^= x >> 16;
    x = x.wrapping_mul(0x7FEB_352D);
    x ^= x >> 15;
    x = x.wrapping_mul(0x846C_A68B);
    x ^= x >> 16;
    x
}

/// Maps the top 24 bits of `bits` to [0, 1).
pub fn uniform(bits: u32) -> f32 {
    (bits >> 8) as f32 * (1.0 / 16_777_216.0)
}

/// Peter Acklam's rational approximation of the inverse normal CDF,
/// accurate to about 1e-9, which is plenty for a 256-step size table.
// The coefficients are Acklam's, digit for digit.
#[allow(clippy::excessive_precision)]
pub fn inverse_normal_cdf(p: f64) -> f64 {
    const A: [f64; 6] = [
        -3.969683028665376e1,
        2.209460984245205e2,
        -2.759285104469687e2,
        1.383577518672690e2,
        -3.066479806614716e1,
        2.506628277459239e0,
    ];
    const B: [f64; 5] = [
        -5.447609879822406e1,
        1.615858368580409e2,
        -1.556989798598866e2,
        6.680131188771972e1,
        -1.328068155288572e1,
    ];
    const C: [f64; 6] = [
        -7.784894002430293e-3,
        -3.223964580411365e-1,
        -2.400758277161838e0,
        -2.549732539343734e0,
        4.374664141464968e0,
        2.938163982698783e0,
    ];
    const D: [f64; 4] = [
        7.784695709041462e-3,
        3.224671290700398e-1,
        2.445134137142996e0,
        3.754408661907416e0,
    ];
    const LOW: f64 = 0.02425;

    if p < LOW {
        let q = (-2.0 * p.ln()).sqrt();
        (((((C[0] * q + C[1]) * q + C[2]) * q + C[3]) * q + C[4]) * q + C[5])
            / ((((D[0] * q + D[1]) * q + D[2]) * q + D[3]) * q + 1.0)
    } else if p <= 1.0 - LOW {
        let q = p - 0.5;
        let r = q * q;
        (((((A[0] * r + A[1]) * r + A[2]) * r + A[3]) * r + A[4]) * r + A[5]) * q
            / (((((B[0] * r + B[1]) * r + B[2]) * r + B[3]) * r + B[4]) * r + 1.0)
    } else {
        -inverse_normal_cdf(1.0 - p)
    }
}

/// Expected density of each layer of a large neutral patch against
/// exposure, sampled at `CURVE_STEPS` points spaced evenly in stops. The GPU
/// reads it to estimate how much inhibitor development will release; the
/// scan reads it to find middle grey.
#[derive(Debug, Clone)]
pub struct Curves {
    /// `[layer][step]` density of a large neutral patch.
    pub flat: Vec<[f32; CURVE_STEPS]>,
    /// `[layer][step]` inhibition of the layer in that patch, from its own
    /// development and that of the other layers.
    pub neutral_inhibition: Vec<[f32; CURVE_STEPS]>,
}

pub const CURVE_STEPS: usize = 64;
/// Exposure of the first curve step, in stops from middle grey.
pub const CURVE_LOWEST_STOP: f32 = -10.0;
/// Width of one curve step, in stops.
pub const CURVE_STEP_STOPS: f32 = 0.25;

pub fn curve_exposure(step: usize) -> f32 {
    GREY * 2f32.powf(CURVE_LOWEST_STOP + step as f32 * CURVE_STEP_STOPS)
}

impl Curves {
    pub fn measure(stock: &Stock, time: f32) -> Curves {
        let tables = size_tables(stock);
        let layers = stock.layer_count();

        // Each step is independent, so spread them over the CPU cores.
        let threads = std::thread::available_parallelism().map_or(4, |count| count.get());
        let steps_per_thread = CURVE_STEPS.div_ceil(threads);
        let mut flat = vec![[0.0; CURVE_STEPS]; layers];
        let mut neutral_inhibition = vec![[0.0; CURVE_STEPS]; layers];
        let measured: Vec<(usize, [f32; 3])> = std::thread::scope(|scope| {
            let workers: Vec<_> = (0..CURVE_STEPS)
                .step_by(steps_per_thread)
                .map(|first| {
                    let tables = &tables;
                    scope.spawn(move || {
                        (first..(first + steps_per_thread).min(CURVE_STEPS))
                            .map(|step| (step, patch_density(stock, tables, time, curve_exposure(step))))
                            .collect::<Vec<_>>()
                    })
                })
                .collect();
            workers
                .into_iter()
                .flat_map(|worker| worker.join().expect("a curve thread panicked"))
                .collect()
        });
        for (step, densities) in measured {
            for layer in 0..layers {
                flat[layer][step] = densities[layer];
                neutral_inhibition[layer][step] = inhibition_from(stock, layer, &densities);
            }
        }
        Curves {
            flat,
            neutral_inhibition,
        }
    }

    /// Interpolated flat-field density of `layer` at a linear exposure.
    pub fn flat_density(&self, layer: usize, exposure: f32) -> f32 {
        interpolate(&self.flat[layer], exposure)
    }

    /// Interpolated inhibition of `layer` in a large neutral patch given a
    /// linear exposure.
    pub fn neutral_inhibition(&self, layer: usize, exposure: f32) -> f32 {
        interpolate(&self.neutral_inhibition[layer], exposure)
    }
}

fn interpolate(curve: &[f32; CURVE_STEPS], exposure: f32) -> f32 {
    let position = (exposure.max(1e-12) / GREY).log2();
    let step = (position - CURVE_LOWEST_STOP) / CURVE_STEP_STOPS;
    let step = step.clamp(0.0, (CURVE_STEPS - 1) as f32);
    let low = step.floor() as usize;
    let high = (low + 1).min(CURVE_STEPS - 1);
    let fraction = step - low as f32;
    curve[low] + (curve[high] - curve[low]) * fraction
}

/// Density of each layer of a large neutral patch given `exposure`, where
/// 0.18 is middle grey. Datasheets measure their curves on such patches, so
/// this is what calibration fits, and inhibition is counted from the level
/// such a patch has.
pub fn patch_density(stock: &Stock, tables: &[Vec<SizeTable>], time: f32, exposure: f32) -> [f32; 3] {
    let mut densities = [0.0f32; 3];
    for (layer, density) in densities[..stock.layer_count()].iter_mut().enumerate() {
        *density = mean_density(stock, tables, time, layer, exposure, 0.0);
    }
    densities
}

/// The fraction by which development in `layer` is slowed where the
/// expected densities of the layers, spread as far as inhibitors diffuse,
/// are `densities`. Development changes with how far this is from its value
/// in a large neutral patch.
pub fn inhibition_from(stock: &Stock, layer: usize, densities: &[f32; 3]) -> f32 {
    let row = stock.adjacency.inhibition[layer];
    row[0] * densities[0] + row[1] * densities[1] + row[2] * densities[2]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stock;

    #[test]
    fn inverse_normal_cdf_matches_known_quantiles() {
        assert!((inverse_normal_cdf(0.5)).abs() < 1e-9);
        assert!((inverse_normal_cdf(0.975) - 1.959_963_985).abs() < 1e-6);
        assert!((inverse_normal_cdf(0.001) + 3.090_232_306).abs() < 1e-6);
    }

    #[test]
    fn size_table_median_matches_emulsion() {
        let emulsion = stock::by_name("sodium500t").expect("sodium500t exists").layers[0].emulsions[0];
        let table = SizeTable::new(&emulsion);
        let middle = SIZE_CLASSES / 2;
        let median_area = (table.areas[middle - 1] + table.areas[middle]) / 2.0;
        let expected = std::f32::consts::PI / 4.0 * emulsion.median_diameter_um.powi(2);
        assert!(
            (median_area - expected).abs() / expected < 0.02,
            "{median_area} against {expected}"
        );
    }

    fn check_poisson_mean_and_variance(mean: f32) {
        let samples = 100_000u32;
        let draws: Vec<f64> = (0..samples)
            .map(|i| poisson_count(mean, hash(i)) as f64)
            .collect();
        let average = draws.iter().sum::<f64>() / samples as f64;
        let variance = draws.iter().map(|draw| (draw - average).powi(2)).sum::<f64>() / samples as f64;
        let mean = mean as f64;
        assert!(
            (average - mean).abs() < 0.02 * mean,
            "mean {average}, wanted {mean}"
        );
        assert!(
            (variance - mean).abs() < 0.05 * mean,
            "variance {variance}, wanted {mean}"
        );
    }

    #[test]
    fn poisson_draws_by_inversion_have_the_right_mean_and_variance() {
        check_poisson_mean_and_variance(3.0);
    }

    #[test]
    fn poisson_draws_by_normal_approximation_have_the_right_mean_and_variance() {
        check_poisson_mean_and_variance(200.0);
    }

    /// The chance of starting, summed over photon counts one by one.
    fn starting_probability_by_summing(stock: &Stock, time: f32, mean_photons: f64, inhibition: f32) -> f64 {
        let pace = (remaining_speed(inhibition) * time) as f64;
        let mut chance_of_count = (-mean_photons).exp();
        let mut total = 0.0;
        for count in 0..2000 {
            let rate = starting_rate(stock, count as f32) as f64;
            total += chance_of_count * (1.0 - (-rate * pace).exp());
            chance_of_count *= mean_photons / (count + 1) as f64;
        }
        total
    }

    #[test]
    fn starting_probability_matches_a_sum_over_photon_counts() {
        let stock = stock::by_name("sodium500t").expect("sodium500t exists");
        for time in [0.5, 1.0, 3.0] {
            for inhibition in [0.0, 0.3] {
                for mean_photons in [0.0, 0.01, 0.3, 1.9, 2.0, 2.1, 4.0, 11.9, 12.1, 40.0, 300.0] {
                    let closed = starting_probability(stock, time, mean_photons, inhibition) as f64;
                    let summed =
                        starting_probability_by_summing(stock, time, mean_photons as f64, inhibition);
                    assert!(
                        (closed - summed).abs() < 2e-6 + 1e-5 * summed,
                        "{closed} against {summed} at {mean_photons} photons, time {time}"
                    );
                }
            }
        }
    }

    #[test]
    fn a_started_crystal_forms_more_dye_given_longer() {
        let stock = stock::by_name("sodium500t").expect("sodium500t exists");
        let standard_time = development_time(stock.kind, 0.0);
        let standard = relative_growth(stock, standard_time, 0.0);
        let twice_as_long = relative_growth(stock, 2.0 * standard_time, 0.0);
        let inhibited = relative_growth(stock, standard_time, 0.3);
        assert_eq!(standard, 1.0);
        assert!(twice_as_long > 1.5, "developed twice as long: {twice_as_long}");
        assert!(inhibited < 0.8, "inhibited by 0.3: {inhibited}");
    }

    #[test]
    fn developed_pixels_average_to_the_expected_density() {
        let stock = stock::by_name("sodium500t").expect("sodium500t exists");
        let tables = size_tables(stock);
        let development = Development {
            time: 1.0,
            seed: 7,
            pixel_area_um2: 30.0,
        };
        let side = 64;
        let mut total = 0.0;
        for y in 0..side {
            for x in 0..side {
                let site = Site {
                    x,
                    y,
                    layer: 1,
                    exposure: GREY,
                    inhibition: 0.1,
                };
                total += develop_pixel(stock, &tables, &development, &site);
            }
        }
        let average = total / (side * side) as f32;
        let expected = mean_density(stock, &tables, 1.0, 1, GREY, 0.1);
        assert!(
            (average - expected).abs() < 0.01 * expected,
            "average {average}, expected {expected}"
        );
    }

    #[test]
    fn density_rises_with_exposure_for_every_stock() {
        for stock in stock::all() {
            let curves = Curves::measure(stock, 1.0);
            for (layer, curve) in curves.flat.iter().enumerate() {
                for step in 1..CURVE_STEPS {
                    assert!(
                        curve[step] >= curve[step - 1],
                        "{} layer {layer}: density falls from {} to {} at step {step}",
                        stock.name,
                        curve[step - 1],
                        curve[step],
                    );
                }
            }
        }
    }

    #[test]
    fn pushing_raises_density_at_middle_grey() {
        let stock = stock::by_name("sodium500t").expect("sodium500t exists");
        let tables = size_tables(stock);
        let normal = mean_density(stock, &tables, development_time(stock.kind, 0.0), 1, GREY, 0.0);
        let pushed = mean_density(stock, &tables, development_time(stock.kind, 2.0), 1, GREY, 0.0);
        assert!(pushed > normal + 0.05, "normal {normal}, pushed {pushed}");
    }
}
