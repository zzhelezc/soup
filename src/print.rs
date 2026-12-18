//! The optical print: the negative printed with tungsten light onto colour
//! paper, and the print looked at under D50, the light prints are judged
//! by.
//!
//! Everything here is spectral, sampled every 10 nm from 380 to 730 nm. The
//! negative's three dyes and its orange mask give its density at each
//! wavelength. The printer's light passes through it, and each of the
//! paper's three layers integrates what arrives against its own spectral
//! sensitivity. The paper's characteristic curve turns those exposures into
//! amounts of the paper's dyes, and their spectral densities give the
//! print's reflectance, which the CIE observer turns into colour.
//!
//! The CPU builds the tables and balances the printer for each stock; the
//! `paper_print` kernel does the same arithmetic for every pixel.
//!
//! Sources:
//! - Negative dyes: the separate spectral dye density curves of Kodak's
//!   Vision3 500T sheet (H-1-5219t), the only colour negative sheet we read
//!   that publishes each dye on its own. Every stock uses them.
//! - Printing density, which sets the scale of each negative dye: SMPTE RP
//!   180, table 1. soup's datasheets give Status M densities, which RP 180
//!   approximates.
//! - Paper: Kodak Endura. The dye curves are Endura Premier's (E-4070); the
//!   spectral sensitivity and characteristic curve are from Endura
//!   Metallic's sheet (E-4028), the only Endura sheet we found that still
//!   publishes them.
//!
//! The curves were read off the sheets' plots by eye, so expect errors of a
//! few hundredths in density and a few nanometres in wavelength.

use crate::film::{Curves, GREY};
use crate::image_file::ColourSpace;
use crate::spectral;
use crate::stock::{Mask, Stock};

/// Number of wavelengths, every 10 nm from 380 to 730 nm. This matches
/// PRINT_SAMPLES in shaders.metal.
pub const SAMPLES: usize = 36;
const FIRST_NM: f32 = 380.0;
const STEP_NM: f32 = 10.0;

fn wavelength(index: usize) -> f32 {
    FIRST_NM + index as f32 * STEP_NM
}

/// Colour temperature of the printer's lamp. Kodak's print film sheets
/// expose with 3200 K tungsten; Endura's asks for tungsten or
/// tungsten-halogen.
const PRINTER_KELVIN: f32 = 3200.0;

/// Where the printer's heat-absorbing glass has cut the lamp's light to
/// half, and how gradually, in nanometres. Our estimate: Kodak only says
/// to use one, and this is how a typical one behaves.
const HEAT_GLASS_HALF_NM: f32 = 710.0;
const HEAT_GLASS_SOFTNESS_NM: f32 = 20.0;

/// Reflectance of the paper's black, where full exposure has formed all
/// three dyes, relative to its white. Endura's D-max is about 2.5 over a
/// D-min of about 0.1, a density range of 2.4.
const PAPER_BLACK: f32 = 0.004;

/// Slope of the paper's characteristic curve, a logistic in log exposure,
/// in natural-log units per decade. With a density range of 2.4 this gives
/// a steepest gradient of 2.8, which is what Endura's curve has.
const PAPER_SLOPE: f32 = 4.6;

/// Wavelength below which a magenta dye's absorption is unwanted (it
/// should only absorb green), and below which a cyan dye's is unwanted (it
/// should only absorb red), in nanometres. The masking couplers cancel the
/// dye's absorption on that side.
const MAGENTA_MASK_EDGE_NM: f32 = 495.0;
const CYAN_MASK_EDGE_NM: f32 = 590.0;

/// Wavelengths that separate the blue, green and red bands of the film
/// base's colour, in nanometres. The bands meet where neighbouring
/// channels of RP 180 have almost no response.
const BASE_BLUE_GREEN_NM: f32 = 490.0;
const BASE_GREEN_RED_NM: f32 = 590.0;

/// The tables the `paper_print` kernel integrates over. The layout
/// matches the struct of the same name in shaders.metal.
#[repr(C)]
pub struct PrintParams {
    pub width: u32,
    pub height: u32,
    /// Density of one unit of each negative dye (cyan, magenta, yellow),
    /// including the change it makes to the mask.
    pub dye_density: [[f32; SAMPLES]; 3],
    /// Density of the negative where no dye has formed: base, mask and fog
    /// together.
    pub base_density: [f32; SAMPLES],
    /// How much each paper layer (red-sensitive, green-sensitive,
    /// blue-sensitive) is exposed by each wavelength of the printer's
    /// light. Each row sums to 1, so a clear negative exposes every layer
    /// to a log exposure of 0.
    pub exposure_weight: [[f32; SAMPLES]; 3],
    /// Log exposure at which each paper layer reaches half its density
    /// range. The printer's filtration and exposure time set these.
    pub paper_midpoint: [f32; 3],
    /// Slope of the paper curve, in natural-log units per decade.
    pub paper_slope: f32,
    /// Density of each paper layer's dye at full exposure.
    pub paper_range: [f32; 3],
    /// Density of one unit of each paper dye (cyan, magenta, yellow).
    pub paper_dye: [[f32; SAMPLES]; 3],
    /// Linear Display P3 of each wavelength reflected from the print under
    /// D50, adapted to D65. Each row sums to 1, so paper white is P3 white.
    /// Display P3 holds the paper's deepest cyans and greens, which sRGB
    /// would clip.
    pub view_weight: [[f32; SAMPLES]; 3],
}

/// The spectral tables for one stock printed on Endura.
struct Spectra {
    dye_density: [[f32; SAMPLES]; 3],
    base_density: [f32; SAMPLES],
    exposure_weight: [[f32; SAMPLES]; 3],
    paper_dye: [[f32; SAMPLES]; 3],
    view_weight: [[f32; SAMPLES]; 3],
}

/// Balances the printer for `stock` and returns the kernel's tables. The
/// stock's middle grey prints as a neutral grey of reflectance 0.18, once
/// `print_stops` (positive is brighter) is added to it. `contrast`
/// multiplies the paper's slope.
pub fn print_params(
    stock: &Stock,
    curves: &Curves,
    print_stops: f32,
    contrast: f32,
    colour: ColourSpace,
    width: usize,
    height: usize,
) -> PrintParams {
    assert_eq!(
        stock.layer_count(),
        3,
        "only colour negatives print on colour paper"
    );
    let mut spectra = Spectra::new(stock);
    spectra.match_printing_gammas(curves);
    spectra.cancel_print_crosstalk(curves);
    // The correction moves the grey scale's contrast a little in each
    // layer, so match it again.
    spectra.match_printing_gammas(curves);

    let paper_slope = PAPER_SLOPE * contrast;

    let grey_exposure = spectra.paper_log_exposure(layer_densities(curves, GREY));
    // A stop more at the printer should look like a stop more at the
    // camera, so convert stops into the paper's log exposure through the
    // negative's printing gamma.
    let printing_gamma = spectra.printing_gammas(curves)[1];
    let print_offset = print_stops * 2f32.log10() * printing_gamma;

    // Each layer's dye reaches a different density at full exposure, set
    // so that the paper's black is neutral, as Endura's curves do.
    let paper_range = spectra.neutral_density(PAPER_BLACK);
    let neutral = spectra.neutral_density(GREY);
    let paper_midpoint = [0, 1, 2].map(|layer| {
        let fraction = neutral[layer] / paper_range[layer];
        let logit = (fraction / (1.0 - fraction)).ln();
        grey_exposure[layer] - logit / paper_slope + print_offset
    });

    PrintParams {
        width: width as u32,
        height: height as u32,
        dye_density: spectra.dye_density,
        base_density: spectra.base_density,
        exposure_weight: spectra.exposure_weight,
        paper_midpoint,
        paper_slope,
        paper_range,
        paper_dye: spectra.paper_dye,
        // The balance above works in Display P3, and a neutral is neutral in
        // either space, so only the output changes.
        view_weight: view_weights(colour),
    }
}

impl Spectra {
    fn new(stock: &Stock) -> Spectra {
        // The masking couplers that haven't formed dye are coloured, and
        // each one that forms dye loses its colour. A coupler is coloured
        // like its dye's unwanted absorption, so where a dye forms, the
        // unwanted absorption it adds replaces mask that goes away, and the
        // negative's density at those wavelengths stays put. What is left
        // of each dye is its wanted absorption alone.
        let masking = match stock.mask {
            Mask::Orange => 1.0,
            Mask::Absent => 0.0,
        };
        let [cyan, magenta, yellow] = NEGATIVE_DYES;
        let cyan = subtract_below(&cyan, masking, CYAN_MASK_EDGE_NM);
        let magenta = subtract_below(&magenta, masking, MAGENTA_MASK_EDGE_NM);

        // Scale each dye so one unit reads as a density of 1 in its own
        // channel, the units the stock's curves are in.
        let mut dye_density = [cyan, magenta, yellow];
        for (dye, response) in dye_density.iter_mut().zip(&PRINTING_DENSITY) {
            let reading = weighted_mean(dye, response);
            for value in dye.iter_mut() {
                *value /= reading;
            }
        }

        // The unexposed negative's colour, from the densities the stock's
        // datasheet gives for its base and mask. Each of the three bands is
        // seen by one channel only, so its density reads as itself.
        let [red, green, blue] = stock.base_density;
        let base_density = std::array::from_fn(|i| {
            let nm = wavelength(i);
            let blue_side = step_down(nm, BASE_BLUE_GREEN_NM);
            let red_side = 1.0 - step_down(nm, BASE_GREEN_RED_NM);
            blue * blue_side + green * (1.0 - blue_side - red_side) + red * red_side
        });

        let exposure_weight = PAPER_LOG_SENSITIVITY.map(|log_sensitivity| {
            let mut weights: [f32; SAMPLES] = std::array::from_fn(|i| {
                let nm = wavelength(i);
                let heat_glass = 1.0 / (1.0 + ((nm - HEAT_GLASS_HALF_NM) / HEAT_GLASS_SOFTNESS_NM).exp());
                spectral::planck(nm, PRINTER_KELVIN) * heat_glass * 10f32.powf(log_sensitivity[i])
            });
            normalise(&mut weights);
            weights
        });

        Spectra {
            dye_density,
            base_density,
            exposure_weight,
            paper_dye: PAPER_DYES,
            view_weight: view_weights(ColourSpace::DisplayP3),
        }
    }

    /// Scales the cyan and yellow dyes so that, around middle grey, the
    /// paper's red- and blue-sensitive layers see the negative at the same
    /// contrast as its green-sensitive layer. Without this, highlights
    /// print yellow and shadows blue.
    ///
    /// Manufacturers build their negatives this way: what has to match is
    /// the contrast the paper sees (the printing density), and Status M
    /// sees the dyes differently, which is why datasheets give the three
    /// layers different Status M gammas. A single set of dye curves for
    /// every stock can't carry that difference, so we put it back here.
    fn match_printing_gammas(&mut self, curves: &Curves) {
        // Each dye mostly changes its own layer's exposure, so a few rounds
        // settle the small effect each has on the others.
        for _ in 0..4 {
            let gammas = self.printing_gammas(curves);
            for dye in [0, 2] {
                let scale = gammas[1] / gammas[dye];
                for value in self.dye_density[dye].iter_mut() {
                    *value *= scale;
                }
            }
        }
    }

    /// Mixes the negative's dyes so that, to first order around middle
    /// grey, each colour of the print responds to one dye of the negative
    /// only.
    ///
    /// Printed straight, a negative's colours come out with a third less
    /// chroma than the scene's, because the paper's dyes absorb outside
    /// their own bands and its green layer also sees some blue. Real
    /// negatives make up for this in development: the inter-image effects
    /// of their DIR couplers hold back each layer's dye where the other
    /// layers develop, more than their own dyes need, so that the print
    /// comes out clean. How far each manufacturer takes this isn't
    /// published; we cancel the print's crosstalk fully at middle grey.
    ///
    /// The mixing is linear in dye amounts, so it folds into the dyes'
    /// spectra: each dye's spectrum becomes a blend of all three, with
    /// negative parts where it holds another layer back.
    fn cancel_print_crosstalk(&mut self, curves: &Curves) {
        // How much each paper layer's log exposure falls (row) per unit
        // of each negative dye (column), around middle grey.
        const NUDGE: f32 = 0.05;
        let grey = layer_densities(curves, GREY);
        let grey_exposure = self.paper_log_exposure(grey);
        let mut printing = [[0.0f64; 3]; 3];
        for dye in 0..3 {
            let mut nudged = grey;
            nudged[dye] += NUDGE;
            let exposure = self.paper_log_exposure(nudged);
            for layer in 0..3 {
                printing[layer][dye] = ((grey_exposure[layer] - exposure[layer]) / NUDGE) as f64;
            }
        }

        // How much paper density each layer gains per unit of log
        // exposure at middle grey.
        let paper_range = self.neutral_density(PAPER_BLACK);
        let paper_grey = self.neutral_density(GREY);
        let paper_gamma: [f64; 3] = std::array::from_fn(|layer| {
            let fraction = (paper_grey[layer] / paper_range[layer]) as f64;
            paper_range[layer] as f64 * PAPER_SLOPE as f64 * fraction * (1.0 - fraction)
        });

        // Density of each paper dye (column) at the peak of each dye
        // (row), where the eye judges how much of that dye a colour has.
        let paper_crosstalk: [[f64; 3]; 3] = std::array::from_fn(|row| {
            let peak = PAPER_DYE_PEAKS[row];
            std::array::from_fn(|column| self.paper_dye[column][peak] as f64)
        });

        // Print density per unit of negative dye is
        // `paper_crosstalk · diag(paper_gamma) · printing`. We want only
        // its diagonal, so the mix is the inverse of the whole times the
        // diagonal.
        let mut whole = [[0.0f64; 3]; 3];
        for row in 0..3 {
            for column in 0..3 {
                whole[row][column] = (0..3)
                    .map(|k| paper_crosstalk[row][k] * paper_gamma[k] * printing[k][column])
                    .sum();
            }
        }
        let inverse = spectral::invert(whole);
        let mut mix = [[0.0f64; 3]; 3];
        for row in 0..3 {
            for column in 0..3 {
                mix[row][column] = inverse[row][column] * whole[column][column];
            }
        }
        // A neutral is unchanged: each row sums to 1, so equal amounts of
        // the three dyes stay equal.
        for row in &mut mix {
            let total: f64 = row.iter().sum();
            for value in row.iter_mut() {
                *value /= total;
            }
        }

        // `mix[dye][source]` is how much of `dye` forms per unit of the
        // dye `source` would have formed alone.
        let dyes = self.dye_density;
        for source in 0..3 {
            for i in 0..SAMPLES {
                self.dye_density[source][i] = (0..3).map(|dye| mix[dye][source] as f32 * dyes[dye][i]).sum();
            }
        }
    }

    /// How fast each paper layer's log exposure falls per decade of
    /// exposure at the camera, around middle grey.
    fn printing_gammas(&self, curves: &Curves) -> [f32; 3] {
        let below = self.paper_log_exposure(layer_densities(curves, GREY / 2.0));
        let above = self.paper_log_exposure(layer_densities(curves, GREY * 2.0));
        [0, 1, 2].map(|layer| (below[layer] - above[layer]) / (2.0 * 2f32.log10()))
    }

    /// Log exposure of each paper layer under a negative with these
    /// amounts of cyan, magenta and yellow dye.
    fn paper_log_exposure(&self, dye: [f32; 3]) -> [f32; 3] {
        let mut exposure = [0.0f32; 3];
        for i in 0..SAMPLES {
            let density: f32 =
                self.base_density[i] + (0..3).map(|d| dye[d] * self.dye_density[d][i]).sum::<f32>();
            let transmitted = 10f32.powf(-density);
            for (layer, total) in exposure.iter_mut().enumerate() {
                *total += self.exposure_weight[layer][i] * transmitted;
            }
        }
        exposure.map(f32::log10)
    }

    /// Linear Display P3 of a print with these amounts of cyan, magenta and
    /// yellow paper dye.
    fn print_rgb(&self, paper_density: [f32; 3]) -> [f32; 3] {
        let mut rgb = [0.0f32; 3];
        for i in 0..SAMPLES {
            let density: f32 = (0..3).map(|d| paper_density[d] * self.paper_dye[d][i]).sum();
            let reflected = 10f32.powf(-density);
            for (channel, total) in rgb.iter_mut().enumerate() {
                *total += self.view_weight[channel][i] * reflected;
            }
        }
        rgb
    }

    /// The amounts of paper dye that make a neutral grey of this
    /// reflectance. The paper's dyes aren't perfect, so equal amounts
    /// aren't quite neutral; this finds the mix by Newton's method.
    fn neutral_density(&self, reflectance: f32) -> [f32; 3] {
        const STEP: f32 = 1e-3;
        let mut density = [-reflectance.log10(); 3];
        for _ in 0..20 {
            let rgb = self.print_rgb(density);
            let error = rgb.map(|value| (value - reflectance) as f64);
            let mut jacobian = [[0.0f64; 3]; 3];
            for dye in 0..3 {
                let mut nudged = density;
                nudged[dye] += STEP;
                let moved = self.print_rgb(nudged);
                for channel in 0..3 {
                    jacobian[channel][dye] = ((moved[channel] - rgb[channel]) / STEP) as f64;
                }
            }
            let inverse = spectral::invert(jacobian);
            for dye in 0..3 {
                let change: f64 = (0..3).map(|channel| inverse[dye][channel] * error[channel]).sum();
                density[dye] -= change as f32;
            }
        }
        density
    }
}

/// The density of each layer's dye where the camera gave the film this
/// exposure, on a large uniform patch.
fn layer_densities(curves: &Curves, exposure: f32) -> [f32; 3] {
    [0, 1, 2].map(|layer| curves.flat_density(layer, exposure))
}

/// `dye` with `fraction` of its absorption below `edge_nm` taken away.
fn subtract_below(dye: &[f32; SAMPLES], fraction: f32, edge_nm: f32) -> [f32; SAMPLES] {
    std::array::from_fn(|i| dye[i] * (1.0 - fraction * step_down(wavelength(i), edge_nm)))
}

/// A smooth step from 1 below `edge_nm` to 0 above it, 5 nm wide.
fn step_down(nm: f32, edge_nm: f32) -> f32 {
    1.0 / (1.0 + ((nm - edge_nm) / 5.0).exp())
}

/// The mean of `values`, weighted by a densitometer channel's response.
fn weighted_mean(values: &[f32; SAMPLES], response: &[f32; SAMPLES]) -> f32 {
    let total: f32 = response.iter().sum();
    values
        .iter()
        .zip(response)
        .map(|(value, weight)| value * weight)
        .sum::<f32>()
        / total
}

fn normalise(weights: &mut [f32; SAMPLES]) {
    let total: f32 = weights.iter().sum();
    for weight in weights.iter_mut() {
        *weight /= total;
    }
}

/// Linear RGB in `colour` of each wavelength reflected under D50. The eye
/// adapts to the viewing light, so D50's white is carried to the D65 white
/// both spaces share. This is the convention of ICC profiles: the file holds
/// the colour relative to paper white, and `soup view` works out how it
/// looks in a given room.
fn view_weights(colour: ColourSpace) -> [[f32; SAMPLES]; 3] {
    let to_rgb = match colour {
        ColourSpace::DisplayP3 => spectral::XYZ_TO_LINEAR_DISPLAY_P3,
        ColourSpace::Srgb => spectral::XYZ_TO_LINEAR_SRGB,
    };
    let mut xyz = [[0.0f32; 3]; SAMPLES];
    let mut white = [0.0f32; 3];
    for i in 0..SAMPLES {
        let cmf = spectral::cie_1931(wavelength(i));
        for channel in 0..3 {
            xyz[i][channel] = D50[i] * cmf[channel];
            white[channel] += xyz[i][channel];
        }
    }
    let normalise_y = 1.0 / white[1];
    let adapt = spectral::bradford_to_d65(white.map(|value| value * normalise_y));
    let mut weights = [[0.0f32; SAMPLES]; 3];
    for i in 0..SAMPLES {
        let adapted = spectral::multiply(&adapt, xyz[i].map(|value| value * normalise_y));
        let rgb = spectral::multiply(&to_rgb, adapted);
        for channel in 0..3 {
            weights[channel][i] = rgb[channel];
        }
    }
    // The adaptation lands within a fraction of a percent of D65 white;
    // normalising makes paper white exactly white.
    for row in &mut weights {
        normalise(row);
    }
    weights
}

// ---------------------------------------------------------------------------
// Data, every 10 nm from 380 to 730 nm

/// Spectral density of the negative's cyan, magenta and yellow dyes, each
/// scaled to a peak of 1, read from Kodak's Vision3 500T sheet.
const NEGATIVE_DYES: [[f32; SAMPLES]; 3] = [
    [
        0.20, 0.18, 0.16, 0.14, 0.13, 0.12, 0.11, 0.10, 0.10, 0.10, 0.11, 0.12, 0.13, 0.14, 0.16, 0.18, 0.20,
        0.22, 0.25, 0.28, 0.32, 0.38, 0.45, 0.53, 0.62, 0.70, 0.78, 0.85, 0.91, 0.96, 0.99, 1.00, 0.98, 0.94,
        0.88, 0.80,
    ],
    [
        0.22, 0.24, 0.26, 0.27, 0.28, 0.29, 0.30, 0.30, 0.31, 0.33, 0.36, 0.40, 0.50, 0.66, 0.83, 0.96, 1.00,
        0.96, 0.80, 0.55, 0.32, 0.17, 0.10, 0.07, 0.05, 0.04, 0.04, 0.03, 0.03, 0.02, 0.02, 0.02, 0.02, 0.02,
        0.02, 0.02,
    ],
    [
        0.45, 0.55, 0.68, 0.80, 0.90, 0.97, 1.00, 0.98, 0.88, 0.70, 0.48, 0.28, 0.14, 0.07, 0.04, 0.03, 0.02,
        0.02, 0.01, 0.01, 0.01, 0.01, 0.01, 0.01, 0.01, 0.01, 0.01, 0.01, 0.01, 0.01, 0.01, 0.01, 0.01, 0.01,
        0.01, 0.01,
    ],
];

/// Spectral response of the red, green and blue channels of printing
/// density, from SMPTE RP 180 table 1, each with a peak of 1.
const PRINTING_DENSITY: [[f32; SAMPLES]; 3] = [
    [
        0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0,
        0.0, 0.0, 0.0, 0.0010, 0.0177, 0.0913, 0.2223, 0.4917, 0.8267, 1.0, 0.7937, 0.4487, 0.1907, 0.0752,
        0.0097, 0.0,
    ],
    [
        0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0005, 0.0012, 0.0049, 0.0366, 0.2714, 0.7152, 1.0,
        0.8779, 0.4584, 0.1317, 0.0079, 0.0025, 0.0013, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0,
        0.0, 0.0, 0.0, 0.0,
    ],
    [
        0.0052, 0.0628, 0.1692, 0.4141, 0.7625, 1.0, 0.8754, 0.5512, 0.2619, 0.1075, 0.0262, 0.0018, 0.0,
        0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0,
        0.0, 0.0, 0.0,
    ],
];

/// Log of the paper's spectral sensitivity: the red-sensitive
/// (cyan-forming), green-sensitive (magenta-forming) and blue-sensitive
/// (yellow-forming) layers, read from Endura's sheet. Wavelengths where
/// the sheet draws no curve get `UNMEASURED`. Only each layer's shape
/// matters, because the printer balances the layers.
const PAPER_LOG_SENSITIVITY: [[f32; SAMPLES]; 3] = {
    const U: f32 = UNMEASURED;
    [
        [
            U, U, U, U, U, U, U, U, U, U, U, U, 0.56, 0.60, 0.63, 0.70, 0.82, 0.80, 0.45, 0.55, 0.65, 0.75,
            0.88, 1.00, 1.10, 1.13, 1.12, 1.15, 1.18, 1.30, 1.48, 1.65, 1.75, 1.72, 1.40, 0.90,
        ],
        [
            U, 1.60, 1.52, 1.35, 1.17, 1.25, 1.40, 1.55, 1.72, 1.95, 2.20, 2.40, 2.45, 2.45, 2.65, 2.85,
            3.05, 3.10, 1.20, 0.30, U, U, U, U, U, U, U, U, U, U, U, U, U, U, U, U,
        ],
        [
            2.10, 2.40, 2.62, 2.70, 2.65, 2.80, 3.00, 3.18, 3.40, 3.62, 3.55, 2.60, 1.50, 0.50, U, U, U, U,
            U, U, U, U, U, U, U, U, U, U, U, U, U, U, U, U, U, U,
        ],
    ]
};

/// Log sensitivity standing in for "none": a million times less than the
/// layers' peaks.
const UNMEASURED: f32 = -6.0;

/// Spectral density of the paper's cyan, magenta and yellow dyes, each
/// scaled to a peak of 1, read from Endura Premier's sheet.
const PAPER_DYES: [[f32; SAMPLES]; 3] = [
    [
        0.12, 0.11, 0.10, 0.085, 0.07, 0.06, 0.05, 0.045, 0.04, 0.04, 0.04, 0.045, 0.05, 0.065, 0.08, 0.11,
        0.14, 0.19, 0.25, 0.31, 0.38, 0.45, 0.55, 0.72, 0.88, 0.93, 0.97, 1.00, 0.98, 0.90, 0.78, 0.62, 0.45,
        0.32, 0.22, 0.15,
    ],
    [
        0.16, 0.14, 0.12, 0.09, 0.06, 0.05, 0.05, 0.06, 0.10, 0.15, 0.20, 0.25, 0.30, 0.40, 0.55, 0.74, 0.92,
        1.00, 0.96, 0.87, 0.75, 0.62, 0.48, 0.33, 0.20, 0.12, 0.07, 0.04, 0.02, 0.01, 0.01, 0.01, 0.01, 0.01,
        0.01, 0.01,
    ],
    [
        0.45, 0.52, 0.58, 0.72, 0.85, 0.95, 1.00, 0.98, 0.92, 0.82, 0.70, 0.60, 0.52, 0.42, 0.30, 0.20, 0.12,
        0.08, 0.05, 0.04, 0.03, 0.02, 0.02, 0.01, 0.01, 0.01, 0.01, 0.01, 0.01, 0.01, 0.01, 0.01, 0.01, 0.01,
        0.01, 0.01,
    ],
];

/// Where each paper dye (cyan, magenta, yellow) absorbs most, as indexes
/// into the 10 nm samples: 650, 550 and 440 nm.
const PAPER_DYE_PEAKS: [usize; 3] = [27, 17, 6];

/// CIE standard illuminant D50, relative spectral power.
const D50: [f32; SAMPLES] = [
    24.49, 29.87, 49.31, 56.51, 60.03, 57.82, 74.82, 87.25, 90.61, 91.37, 95.11, 91.96, 95.72, 96.61, 97.13,
    102.10, 100.75, 102.32, 100.00, 97.74, 98.92, 93.50, 97.69, 99.27, 99.04, 95.72, 98.86, 95.67, 98.19,
    103.00, 99.13, 87.38, 91.60, 92.89, 76.85, 86.51,
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stock;

    fn portra400() -> &'static Stock {
        stock::by_name("portra400").expect("portra400 is a stock")
    }

    #[test]
    fn d50_white_has_the_standard_chromaticity() {
        let mut white = [0.0f32; 3];
        for (i, power) in D50.iter().enumerate() {
            let cmf = spectral::cie_1931(wavelength(i));
            for channel in 0..3 {
                white[channel] += power * cmf[channel];
            }
        }
        let x = white[0] / white[1];
        let z = white[2] / white[1];
        // D50 is X = 0.9642, Z = 0.8251 for Y = 1. The colour-matching
        // functions are a fit, good to a few percent.
        assert!((x - 0.9642).abs() < 0.02, "X/Y is {x}");
        assert!((z - 0.8251).abs() < 0.03, "Z/Y is {z}");
    }

    #[test]
    fn each_negative_dye_reads_as_one_in_its_own_channel() {
        let spectra = Spectra::new(portra400());
        for (channel, dye) in spectra.dye_density.iter().enumerate() {
            let reading = weighted_mean(dye, &PRINTING_DENSITY[channel]);
            assert!((reading - 1.0).abs() < 1e-4, "dye {channel} reads {reading}");
        }
    }

    #[test]
    fn the_mask_cancels_most_of_the_dyes_unwanted_density() {
        let masked = Spectra::new(portra400());
        let unmasked = Spectra::new(stock::by_name("phoenix200").expect("phoenix200 is a stock"));
        let crosstalk = |spectra: &Spectra| -> [[f32; 3]; 3] {
            std::array::from_fn(|channel| {
                std::array::from_fn(|dye| {
                    weighted_mean(&spectra.dye_density[dye], &PRINTING_DENSITY[channel])
                })
            })
        };
        let masked = crosstalk(&masked);
        let unmasked = crosstalk(&unmasked);
        // Magenta dye in the blue channel, and cyan dye in green and blue.
        for (channel, dye) in [(2, 1), (1, 0), (2, 0)] {
            assert!(
                masked[channel][dye] < 0.05 && unmasked[channel][dye] > 0.1,
                "channel {channel}, dye {dye}: masked {masked:?}, unmasked {unmasked:?}"
            );
        }
    }

    #[test]
    fn the_base_reads_as_the_datasheet_says() {
        let stock = portra400();
        let spectra = Spectra::new(stock);
        for channel in 0..3 {
            let reading = weighted_mean(&spectra.base_density, &PRINTING_DENSITY[channel]);
            let published = stock.base_density[channel];
            assert!(
                (reading - published).abs() < 0.01,
                "channel {channel}: {reading} against {published}"
            );
        }
    }

    #[test]
    fn an_srgb_print_is_the_p3_print_converted() {
        let p3 = Spectra::new(portra400());
        let mut srgb = Spectra::new(portra400());
        srgb.view_weight = view_weights(ColourSpace::Srgb);
        // A muted orange, inside both spaces.
        let paper_density = [0.3, 0.6, 0.8];
        let xyz = spectral::multiply(&spectral::LINEAR_DISPLAY_P3_TO_XYZ, p3.print_rgb(paper_density));
        let converted = spectral::multiply(&spectral::XYZ_TO_LINEAR_SRGB, xyz);
        let direct = srgb.print_rgb(paper_density);
        for channel in 0..3 {
            assert!(
                (converted[channel] - direct[channel]).abs() < 0.005,
                "the sRGB print was {direct:?}, the P3 print converted {converted:?}"
            );
        }
    }

    #[test]
    fn paper_white_is_white() {
        let rgb = Spectra::new(portra400()).print_rgb([0.0; 3]);
        for channel in rgb {
            assert!((channel - 1.0).abs() < 1e-5, "paper white came out as {rgb:?}");
        }
    }

    /// What the `paper_print` kernel computes for one pixel, before
    /// encoding.
    fn print_pixel(params: &PrintParams, dye: [f32; 3]) -> [f32; 3] {
        let spectra = Spectra {
            dye_density: params.dye_density,
            base_density: params.base_density,
            exposure_weight: params.exposure_weight,
            paper_dye: params.paper_dye,
            view_weight: params.view_weight,
        };
        let exposure = spectra.paper_log_exposure(dye);
        let paper = std::array::from_fn(|layer| {
            let midpoint = params.paper_midpoint[layer];
            params.paper_range[layer] / (1.0 + (-params.paper_slope * (exposure[layer] - midpoint)).exp())
        });
        spectra.print_rgb(paper)
    }

    #[test]
    fn a_grey_scale_prints_neutral() {
        let stock = portra400();
        let curves = Curves::measure(stock, crate::film::development_time(0.0));
        let params = print_params(stock, &curves, 0.0, 1.0, ColourSpace::DisplayP3, 1, 1);
        for stops in [-4.0f32, -2.0, 0.0, 2.0, 4.0] {
            let rgb = print_pixel(&params, layer_densities(&curves, GREY * 2f32.powf(stops)));
            let mean = rgb.iter().sum::<f32>() / 3.0;
            for channel in rgb {
                // Real prints cross over a little at the ends of the scale
                // too; a tenth of the grey's own value is well within what
                // the eye forgives in a shadow.
                assert!(
                    (channel - mean).abs() < 0.1 * mean,
                    "{stops:+} stops printed as {rgb:?}"
                );
            }
            if stops == 0.0 {
                assert!((mean - GREY).abs() < 1e-3, "middle grey printed as {rgb:?}");
            }
        }
    }

    #[test]
    fn a_brighter_print_exposure_prints_lighter() {
        let stock = portra400();
        let curves = Curves::measure(stock, crate::film::development_time(0.0));
        let normal = print_params(stock, &curves, 0.0, 1.0, ColourSpace::DisplayP3, 1, 1);
        let brighter = print_params(stock, &curves, 1.0, 1.0, ColourSpace::DisplayP3, 1, 1);
        let grey = layer_densities(&curves, GREY);
        let half_grey = layer_densities(&curves, GREY / 2.0);
        // A stop more at the printer gives the print of a stop more at the
        // camera.
        let printed = print_pixel(&brighter, half_grey)[1];
        let expected = print_pixel(&normal, grey)[1];
        assert!((printed - expected).abs() < 0.01, "{printed} against {expected}");
    }

    #[test]
    fn the_gpu_prints_as_the_cpu_does() {
        let stock = portra400();
        let curves = Curves::measure(stock, crate::film::development_time(0.0));
        let exposures = [GREY / 16.0, GREY / 2.0, GREY, GREY * 4.0, GREY * 30.0];
        // One pixel per exposure, with the layers pulled apart to give it a
        // colour.
        let pixels: Vec<[f32; 3]> = exposures
            .iter()
            .map(|&exposure| {
                let [cyan, magenta, yellow] = layer_densities(&curves, exposure);
                [cyan * 1.2, magenta, yellow * 0.8]
            })
            .collect();
        let params = print_params(stock, &curves, 0.0, 1.0, ColourSpace::DisplayP3, pixels.len(), 1);

        let gpu = crate::gpu::Gpu::open().expect("this Mac has a GPU");
        let density = gpu.floats(3 * pixels.len()).expect("a density buffer");
        let output = gpu.floats(4 * pixels.len()).expect("an output buffer");
        // SAFETY: new buffer, nothing else is using it.
        let planes = unsafe { crate::gpu::floats_mut(&density) };
        for (index, dye) in pixels.iter().enumerate() {
            for layer in 0..3 {
                planes[layer * pixels.len() + index] = dye[layer];
            }
        }
        let commands = gpu.command_buffer().expect("a command buffer");
        gpu.dispatch(
            &commands,
            &gpu.paper_print,
            &[&density, &output],
            &params,
            [pixels.len(), 1, 1],
        )
        .expect("the kernel dispatches");
        crate::gpu::finish(&commands, "printing").expect("the kernel runs");
        // SAFETY: the GPU has finished.
        let printed = unsafe { crate::gpu::floats(&output) };

        for (index, dye) in pixels.iter().enumerate() {
            let expected = print_pixel(&params, *dye).map(|value| {
                let value = value.clamp(0.0, 1.0);
                if value <= 0.0031308 {
                    12.92 * value
                } else {
                    1.055 * value.powf(1.0 / 2.4) - 0.055
                }
            });
            for channel in 0..3 {
                let got = printed[index * 4 + channel];
                assert!(
                    (got - expected[channel]).abs() < 2e-3,
                    "pixel {index}: GPU {:?}, CPU {expected:?}",
                    &printed[index * 4..index * 4 + 3]
                );
            }
        }
    }

    #[test]
    fn the_neutral_mix_is_grey() {
        let spectra = Spectra::new(portra400());
        let density = spectra.neutral_density(GREY);
        let rgb = spectra.print_rgb(density);
        for channel in rgb {
            assert!((channel - GREY).abs() < 1e-4, "{density:?} printed as {rgb:?}");
        }
    }
}
