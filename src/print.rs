//! The optical print: the negative printed with tungsten light onto colour
//! paper, looked at under D50, the light prints are judged by; or onto
//! cinema print film, projected with a xenon lamp.
//!
//! Everything here is spectral, sampled every 10 nm from 380 to 730 nm. The
//! negative's three dyes and its orange mask give its density at each
//! wavelength. The printer's light passes through it, and each of the
//! print's three layers integrates what arrives against its own spectral
//! sensitivity. The print's characteristic curve turns those exposures into
//! amounts of its dyes, and their spectral densities give the light the
//! print reflects (paper) or lets through (film), which the CIE observer
//! turns into colour.
//!
//! The CPU builds the tables and balances the printer for each stock; the
//! `optical_print` kernel does the same arithmetic for every pixel.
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
//! - Print film: modelled on Kodak Vision Color Print Film 2383's sheet
//!   (H-1-2383): its spectral sensitivity, dye curves and characteristic
//!   curves. Middle grey prints at Kodak's laboratory aim density.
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

/// Transmittance of the print film's black, relative to its clear base:
/// 2383 reaches a density of about 4.1 over a D-min of about 0.05.
const FILM_BLACK: f32 = 1e-4;

/// Slope of the print film's characteristic curve, in the units of
/// `PAPER_SLOPE`. Logistics fitted to 2383's three curves have slopes of
/// 4.2 to 4.6, within a tenth of a density of the curves throughout.
const FILM_SLOPE: f32 = 4.4;

/// What middle grey on the negative prints as on film, relative to the
/// clear base. Kodak's laboratory aim density puts it at a visual density
/// of about 1.0, including a D-min of about 0.06, so it passes 10^-0.94 of
/// the light the base does. On a cinema screen, middle grey is a tenth of
/// the brightness of white, a little under half a paper print's 0.18.
const FILM_GREY: f32 = 0.115;

/// Colour temperature of the projector's xenon arc, taken to be a black
/// body. Xenon's spectrum is close to daylight's; the eye adapts to it, so
/// only how it shares out the light between the dyes matters.
const PROJECTOR_KELVIN: f32 = 5500.0;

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

/// What a negative is printed onto, and how the print is seen.
pub struct Material {
    /// Log of the spectral sensitivity of the red-sensitive (cyan-forming),
    /// green-sensitive (magenta-forming) and blue-sensitive
    /// (yellow-forming) layers. Wavelengths where the sheet draws no curve
    /// get `UNMEASURED`. Only each layer's shape matters, because the
    /// printer balances the layers.
    log_sensitivity: [[f32; SAMPLES]; 3],
    /// Spectral density of the cyan, magenta and yellow dyes, each scaled
    /// to a peak of 1.
    dyes: [[f32; SAMPLES]; 3],
    /// Where each dye absorbs most, as indexes into the 10 nm samples.
    dye_peaks: [usize; 3],
    /// The light the print's black reflects or lets through, relative to
    /// its white.
    black: f32,
    /// Slope of the characteristic curve, a logistic in log exposure, in
    /// natural-log units per decade.
    slope: f32,
    /// What middle grey on the negative prints as, relative to white.
    grey: f32,
    /// The light the print is seen by.
    light: Light,
}

/// Kodak Endura colour paper, looked at under D50.
pub const PAPER: Material = Material {
    log_sensitivity: PAPER_LOG_SENSITIVITY,
    dyes: PAPER_DYES,
    dye_peaks: PAPER_DYE_PEAKS,
    black: PAPER_BLACK,
    slope: PAPER_SLOPE,
    grey: GREY,
    light: Light::D50,
};

/// Print film modelled on Kodak 2383, projected with a xenon lamp.
pub const FILM: Material = Material {
    log_sensitivity: FILM_LOG_SENSITIVITY,
    dyes: FILM_DYES,
    dye_peaks: FILM_DYE_PEAKS,
    black: FILM_BLACK,
    slope: FILM_SLOPE,
    grey: FILM_GREY,
    light: Light::BlackBody(PROJECTOR_KELVIN),
};

/// A light a print is seen by.
#[derive(Clone, Copy)]
enum Light {
    D50,
    BlackBody(f32),
}

impl Light {
    /// Relative spectral power at sample `index`.
    fn power(self, index: usize) -> f32 {
        match self {
            Light::D50 => D50[index],
            Light::BlackBody(kelvin) => spectral::planck(wavelength(index), kelvin),
        }
    }
}

/// The tables the `optical_print` kernel integrates over. The layout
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
    /// How much each print layer (red-sensitive, green-sensitive,
    /// blue-sensitive) is exposed by each wavelength of the printer's
    /// light. Each row sums to 1, so a clear negative exposes every layer
    /// to a log exposure of 0.
    pub exposure_weight: [[f32; SAMPLES]; 3],
    /// Log exposure at which each print layer reaches half its density
    /// range. The printer's filtration and exposure time set these.
    pub print_midpoint: [f32; 3],
    /// Slope of the print's curve, in natural-log units per decade.
    pub print_slope: f32,
    /// Density of each print layer's dye at full exposure.
    pub print_range: [f32; 3],
    /// Density of one unit of each print dye (cyan, magenta, yellow).
    pub print_dye: [[f32; SAMPLES]; 3],
    /// Linear Display P3 of each wavelength reflected from or let through
    /// the print under its light, adapted to D65. Each row sums to 1, so
    /// the print's white is P3 white. Display P3 holds the print's deepest
    /// cyans and greens, which sRGB would clip.
    pub view_weight: [[f32; SAMPLES]; 3],
}

/// The spectral tables for one stock printed on one material.
struct Spectra {
    dye_density: [[f32; SAMPLES]; 3],
    base_density: [f32; SAMPLES],
    exposure_weight: [[f32; SAMPLES]; 3],
    print_dye: [[f32; SAMPLES]; 3],
    view_weight: [[f32; SAMPLES]; 3],
    material: &'static Material,
}

/// Log exposure one printer point adds to a print: the step a lab's
/// printer lights move in.
pub const PRINTER_POINT: f32 = 0.025;

/// Points added to the red, green and blue printer lights to time a print
/// `warmth` points warmer and `tint` points more magenta. A light exposes
/// the print layer that forms the opposite dye, so less red light leaves
/// less cyan and more blue light makes more yellow, as a colour timer
/// warms a print; more green light makes more magenta.
pub fn printer_lights(warmth: f32, tint: f32) -> [f32; 3] {
    [-warmth, tint, warmth]
}

/// Balances the printer for `stock` on `material` and returns the
/// kernel's tables. The stock's middle grey prints as the material's
/// neutral grey, once `print_stops` (positive is brighter) is added to it,
/// and then `lights` printer points to its red, green and blue lights.
/// `contrast` multiplies the print's slope.
#[allow(clippy::too_many_arguments)]
pub fn print_params(
    material: &'static Material,
    stock: &Stock,
    curves: &Curves,
    print_stops: f32,
    lights: [f32; 3],
    contrast: f32,
    colour: ColourSpace,
    width: usize,
    height: usize,
) -> PrintParams {
    assert_eq!(
        stock.layer_count(),
        3,
        "only colour negatives print on colour paper or film"
    );
    let mut spectra = Spectra::new(material, stock);
    spectra.match_printing_gammas(curves);
    spectra.cancel_print_crosstalk(curves);
    // The correction moves the grey scale's contrast a little in each
    // layer, so match it again.
    spectra.match_printing_gammas(curves);

    let print_slope = material.slope * contrast;

    let grey_exposure = spectra.print_log_exposure(layer_densities(curves, GREY));
    // A stop more at the printer should look like a stop more at the
    // camera, so convert stops into the print's log exposure through the
    // negative's printing gamma.
    let printing_gamma = spectra.printing_gammas(curves)[1];
    let print_offset = print_stops * 2f32.log10() * printing_gamma;

    // Each layer's dye reaches a different density at full exposure, set
    // so that the print's black is neutral, as Endura's and 2383's curves
    // do.
    let print_range = spectra.neutral_density(material.black);
    let neutral = spectra.neutral_density(material.grey);
    let print_midpoint = [0, 1, 2].map(|layer| {
        let fraction = neutral[layer] / print_range[layer];
        let logit = (fraction / (1.0 - fraction)).ln();
        // More light through a layer's filter exposes it as if its curve
        // started lower.
        grey_exposure[layer] - logit / print_slope + print_offset - PRINTER_POINT * lights[layer]
    });

    PrintParams {
        width: width as u32,
        height: height as u32,
        dye_density: spectra.dye_density,
        base_density: spectra.base_density,
        exposure_weight: spectra.exposure_weight,
        print_midpoint,
        print_slope,
        print_range,
        print_dye: spectra.print_dye,
        // The balance above works in Display P3, and a neutral is neutral in
        // either space, so only the output changes.
        view_weight: view_weights(material.light, colour),
    }
}

impl Spectra {
    fn new(material: &'static Material, stock: &Stock) -> Spectra {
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

        let exposure_weight = material.log_sensitivity.map(|log_sensitivity| {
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
            print_dye: material.dyes,
            view_weight: view_weights(material.light, ColourSpace::DisplayP3),
            material,
        }
    }

    /// Scales the cyan and yellow dyes so that, around middle grey, the
    /// print's red- and blue-sensitive layers see the negative at the same
    /// contrast as its green-sensitive layer. Without this, highlights
    /// print yellow and shadows blue.
    ///
    /// Manufacturers build their negatives this way: what has to match is
    /// the contrast the print sees (the printing density), and Status M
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
    /// Printed straight on paper, a negative's colours come out with a
    /// third less chroma than the scene's, because the paper's dyes absorb
    /// outside their own bands and its green layer also sees some blue. Real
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
        // How much each print layer's log exposure falls (row) per unit
        // of each negative dye (column), around middle grey.
        const NUDGE: f32 = 0.05;
        let grey = layer_densities(curves, GREY);
        let grey_exposure = self.print_log_exposure(grey);
        let mut printing = [[0.0f64; 3]; 3];
        for dye in 0..3 {
            let mut nudged = grey;
            nudged[dye] += NUDGE;
            let exposure = self.print_log_exposure(nudged);
            for layer in 0..3 {
                printing[layer][dye] = ((grey_exposure[layer] - exposure[layer]) / NUDGE) as f64;
            }
        }

        // How much print density each layer gains per unit of log
        // exposure at middle grey.
        let print_range = self.neutral_density(self.material.black);
        let print_grey = self.neutral_density(self.material.grey);
        let print_gamma: [f64; 3] = std::array::from_fn(|layer| {
            let fraction = (print_grey[layer] / print_range[layer]) as f64;
            print_range[layer] as f64 * self.material.slope as f64 * fraction * (1.0 - fraction)
        });

        // Density of each print dye (column) at the peak of each dye
        // (row), where the eye judges how much of that dye a colour has.
        let print_crosstalk: [[f64; 3]; 3] = std::array::from_fn(|row| {
            let peak = self.material.dye_peaks[row];
            std::array::from_fn(|column| self.print_dye[column][peak] as f64)
        });

        // Print density per unit of negative dye is
        // `print_crosstalk · diag(print_gamma) · printing`. We want only
        // its diagonal, so the mix is the inverse of the whole times the
        // diagonal.
        let mut whole = [[0.0f64; 3]; 3];
        for row in 0..3 {
            for column in 0..3 {
                whole[row][column] = (0..3)
                    .map(|k| print_crosstalk[row][k] * print_gamma[k] * printing[k][column])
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

    /// How fast each print layer's log exposure falls per decade of
    /// exposure at the camera, around middle grey.
    fn printing_gammas(&self, curves: &Curves) -> [f32; 3] {
        let below = self.print_log_exposure(layer_densities(curves, GREY / 2.0));
        let above = self.print_log_exposure(layer_densities(curves, GREY * 2.0));
        [0, 1, 2].map(|layer| (below[layer] - above[layer]) / (2.0 * 2f32.log10()))
    }

    /// Log exposure of each print layer under a negative with these
    /// amounts of cyan, magenta and yellow dye.
    fn print_log_exposure(&self, dye: [f32; 3]) -> [f32; 3] {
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
    /// yellow print dye.
    fn print_rgb(&self, print_density: [f32; 3]) -> [f32; 3] {
        let mut rgb = [0.0f32; 3];
        for i in 0..SAMPLES {
            let density: f32 = (0..3).map(|d| print_density[d] * self.print_dye[d][i]).sum();
            let passed = 10f32.powf(-density);
            for (channel, total) in rgb.iter_mut().enumerate() {
                *total += self.view_weight[channel][i] * passed;
            }
        }
        rgb
    }

    /// The amounts of print dye that make a neutral grey of this level,
    /// relative to the print's white. The dyes aren't perfect, so equal
    /// amounts aren't quite neutral; this finds the mix by Newton's
    /// method.
    fn neutral_density(&self, level: f32) -> [f32; 3] {
        const STEP: f32 = 1e-3;
        let mut density = [-level.log10(); 3];
        for _ in 0..20 {
            let rgb = self.print_rgb(density);
            let error = rgb.map(|value| (value - level) as f64);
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

/// Linear RGB in `colour` of each wavelength of `light`. The eye adapts to
/// the light, so its white is carried to the D65 white both spaces share.
/// This is the convention of ICC profiles: the file holds the colour
/// relative to the print's white, and `soup view` works out how a paper
/// print looks in a given room.
fn view_weights(light: Light, colour: ColourSpace) -> [[f32; SAMPLES]; 3] {
    let to_rgb = match colour {
        ColourSpace::DisplayP3 => spectral::XYZ_TO_LINEAR_DISPLAY_P3,
        ColourSpace::Srgb => spectral::XYZ_TO_LINEAR_SRGB,
    };
    let mut xyz = [[0.0f32; 3]; SAMPLES];
    let mut white = [0.0f32; 3];
    for (i, seen) in xyz.iter_mut().enumerate() {
        let cmf = spectral::cie_1931(wavelength(i));
        for channel in 0..3 {
            seen[channel] = light.power(i) * cmf[channel];
            white[channel] += seen[channel];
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

/// Log of the paper's spectral sensitivity, read from Endura's sheet, as
/// `Material::log_sensitivity` describes.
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

/// Log of the print film's spectral sensitivity, read from 2383's sheet,
/// as `Material::log_sensitivity` describes. Below 400 nm the sheet draws
/// two short curves for the red- and green-sensitive layers without saying
/// which is which; they are small next to the blue-sensitive layer, and
/// the negative's yellow dye takes most of that light anyway.
const FILM_LOG_SENSITIVITY: [[f32; SAMPLES]; 3] = {
    const U: f32 = UNMEASURED;
    [
        [
            -1.05, -1.30, -3.00, U, U, U, U, U, U, U, U, U, U, U, U, U, U, U, U, U, U, -2.45, -2.33, -2.15,
            -2.00, -1.90, -1.80, -1.75, -1.60, -1.43, -1.27, -1.12, -1.07, -1.18, -1.60, -2.80,
        ],
        [
            -1.00, -2.20, U, U, U, U, U, -1.74, -1.60, -1.47, -1.30, -1.12, -1.00, -0.93, -0.90, -0.82,
            -0.65, -0.18, -0.56, -1.13, -1.80, -3.00, U, U, U, U, U, U, U, U, U, U, U, U, U, U,
        ],
        [
            -0.10, -0.22, -0.35, -0.18, -0.07, 0.10, 0.21, 0.32, 0.55, 0.50, -0.25, -0.87, -1.95, -3.00, U,
            U, U, U, U, U, U, U, U, U, U, U, U, U, U, U, U, U, U, U, U, U,
        ],
    ]
};

/// Spectral density of the print film's cyan, magenta and yellow dyes,
/// each scaled to a peak of 1, read from 2383's sheet.
const FILM_DYES: [[f32; SAMPLES]; 3] = [
    [
        0.248, 0.266, 0.257, 0.239, 0.202, 0.156, 0.11, 0.083, 0.064, 0.046, 0.037, 0.032, 0.028, 0.028,
        0.032, 0.055, 0.083, 0.128, 0.183, 0.257, 0.339, 0.45, 0.55, 0.67, 0.771, 0.862, 0.936, 0.982, 1.0,
        0.991, 0.954, 0.89, 0.798, 0.706, 0.596, 0.486,
    ],
    [
        0.046, 0.046, 0.057, 0.069, 0.086, 0.098, 0.086, 0.08, 0.103, 0.184, 0.299, 0.425, 0.575, 0.736,
        0.862, 0.954, 1.0, 0.977, 0.874, 0.713, 0.517, 0.345, 0.23, 0.149, 0.092, 0.057, 0.046, 0.034, 0.023,
        0.023, 0.011, 0.011, 0.011, 0.011, 0.011, 0.011,
    ],
    [
        0.237, 0.312, 0.475, 0.625, 0.8, 0.938, 1.0, 1.0, 0.95, 0.825, 0.65, 0.462, 0.325, 0.2, 0.125, 0.075,
        0.05, 0.037, 0.037, 0.025, 0.025, 0.025, 0.012, 0.012, 0.012, 0.012, 0.012, 0.012, 0.012, 0.012,
        0.012, 0.012, 0.012, 0.012, 0.012, 0.012,
    ],
];

/// Where each print film dye (cyan, magenta, yellow) absorbs most, as
/// indexes into the 10 nm samples: 660, 540 and 450 nm.
const FILM_DYE_PEAKS: [usize; 3] = [28, 16, 7];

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
        let spectra = Spectra::new(&PAPER, portra400());
        for (channel, dye) in spectra.dye_density.iter().enumerate() {
            let reading = weighted_mean(dye, &PRINTING_DENSITY[channel]);
            assert!((reading - 1.0).abs() < 1e-4, "dye {channel} reads {reading}");
        }
    }

    #[test]
    fn the_mask_cancels_most_of_the_dyes_unwanted_density() {
        let masked = Spectra::new(&PAPER, portra400());
        let unmasked = Spectra::new(
            &PAPER,
            stock::by_name("phoenix200").expect("phoenix200 is a stock"),
        );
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
        let spectra = Spectra::new(&PAPER, stock);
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
        let p3 = Spectra::new(&PAPER, portra400());
        let mut srgb = Spectra::new(&PAPER, portra400());
        srgb.view_weight = view_weights(Light::D50, ColourSpace::Srgb);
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
        let rgb = Spectra::new(&PAPER, portra400()).print_rgb([0.0; 3]);
        for channel in rgb {
            assert!((channel - 1.0).abs() < 1e-5, "paper white came out as {rgb:?}");
        }
    }

    #[test]
    fn clear_print_film_is_white() {
        let rgb = Spectra::new(&FILM, portra400()).print_rgb([0.0; 3]);
        for channel in rgb {
            assert!((channel - 1.0).abs() < 1e-5, "clear film came out as {rgb:?}");
        }
    }

    /// What the `optical_print` kernel computes for one pixel, before
    /// encoding.
    fn print_pixel(material: &'static Material, params: &PrintParams, dye: [f32; 3]) -> [f32; 3] {
        let spectra = Spectra {
            dye_density: params.dye_density,
            base_density: params.base_density,
            exposure_weight: params.exposure_weight,
            print_dye: params.print_dye,
            view_weight: params.view_weight,
            material,
        };
        let exposure = spectra.print_log_exposure(dye);
        let print = std::array::from_fn(|layer| {
            let midpoint = params.print_midpoint[layer];
            params.print_range[layer] / (1.0 + (-params.print_slope * (exposure[layer] - midpoint)).exp())
        });
        spectra.print_rgb(print)
    }

    /// Prints a grey scale of portra400 on `material` and checks that it
    /// comes out neutral, with middle grey at the material's grey.
    fn check_grey_scale(material: &'static Material) {
        let stock = portra400();
        let curves = Curves::measure(stock, crate::film::development_time(stock.kind, 0.0));
        let params = one_pixel_params(material, &curves, 0.0, [0.0; 3]);
        for stops in [-4.0f32, -2.0, 0.0, 2.0, 4.0] {
            let rgb = print_pixel(
                material,
                &params,
                layer_densities(&curves, GREY * 2f32.powf(stops)),
            );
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
                assert!(
                    (mean - material.grey).abs() < 1e-3,
                    "middle grey printed as {rgb:?}"
                );
            }
        }
    }

    #[test]
    fn a_grey_scale_prints_neutral_on_paper() {
        check_grey_scale(&PAPER);
    }

    #[test]
    fn a_grey_scale_prints_neutral_on_film() {
        check_grey_scale(&FILM);
    }

    #[test]
    fn print_film_is_more_contrasty_than_paper() {
        let stock = portra400();
        let curves = Curves::measure(stock, crate::film::development_time(stock.kind, 0.0));
        // How many times brighter a stop over grey prints than a stop
        // under, in green.
        let contrast = |material: &'static Material| {
            let params = one_pixel_params(material, &curves, 0.0, [0.0; 3]);
            let over = print_pixel(material, &params, layer_densities(&curves, GREY * 2.0))[1];
            let under = print_pixel(material, &params, layer_densities(&curves, GREY / 2.0))[1];
            over / under
        };
        let (paper, film) = (contrast(&PAPER), contrast(&FILM));
        assert!(
            film > 1.2 * paper,
            "two stops print {film:.2} times apart on film, {paper:.2} on paper"
        );
    }

    #[test]
    fn a_brighter_print_exposure_prints_lighter() {
        let stock = portra400();
        let curves = Curves::measure(stock, crate::film::development_time(stock.kind, 0.0));
        let normal = one_pixel_params(&PAPER, &curves, 0.0, [0.0; 3]);
        let brighter = one_pixel_params(&PAPER, &curves, 1.0, [0.0; 3]);
        let grey = layer_densities(&curves, GREY);
        let half_grey = layer_densities(&curves, GREY / 2.0);
        // A stop more at the printer gives the print of a stop more at the
        // camera.
        let printed = print_pixel(&PAPER, &brighter, half_grey)[1];
        let expected = print_pixel(&PAPER, &normal, grey)[1];
        assert!((printed - expected).abs() < 0.01, "{printed} against {expected}");
    }

    /// The print stage's tables for printing portra400 on `material`, for
    /// one pixel in Display P3.
    fn one_pixel_params(
        material: &'static Material,
        curves: &Curves,
        print_stops: f32,
        lights: [f32; 3],
    ) -> PrintParams {
        print_params(
            material,
            portra400(),
            curves,
            print_stops,
            lights,
            1.0,
            ColourSpace::DisplayP3,
            1,
            1,
        )
    }

    /// Prints middle grey of portra400 on `material` with `warmth` and
    /// `tint` printer points.
    fn timed_grey(material: &'static Material, warmth: f32, tint: f32) -> [f32; 3] {
        let stock = portra400();
        let curves = Curves::measure(stock, crate::film::development_time(stock.kind, 0.0));
        let lights = printer_lights(warmth, tint);
        let params = one_pixel_params(material, &curves, 0.0, lights);
        print_pixel(material, &params, layer_densities(&curves, GREY))
    }

    fn check_timing(material: &'static Material) {
        let [red, _, blue] = timed_grey(material, 4.0, 0.0);
        assert!(red > 1.1 * blue, "warmer grey printed red {red}, blue {blue}");
        let [red, _, blue] = timed_grey(material, -4.0, 0.0);
        assert!(blue > 1.1 * red, "cooler grey printed red {red}, blue {blue}");
        let [red, green, blue] = timed_grey(material, 0.0, 4.0);
        assert!(
            green < 0.9 * red.min(blue),
            "more magenta grey printed {red}, {green}, {blue}"
        );
    }

    #[test]
    fn printer_lights_time_a_paper_print() {
        check_timing(&PAPER);
    }

    #[test]
    fn printer_lights_time_a_film_print() {
        check_timing(&FILM);
    }

    #[test]
    fn the_gpu_prints_paper_as_the_cpu_does() {
        check_gpu_print(&PAPER);
    }

    #[test]
    fn the_gpu_prints_film_as_the_cpu_does() {
        check_gpu_print(&FILM);
    }

    /// Prints a few colours of portra400 on `material` on the GPU and on
    /// the CPU, and checks they agree.
    fn check_gpu_print(material: &'static Material) {
        let stock = portra400();
        let curves = Curves::measure(stock, crate::film::development_time(stock.kind, 0.0));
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
        // Printer lights move the curves, which the GPU should follow too.
        let params = print_params(
            material,
            stock,
            &curves,
            0.0,
            [-2.0, 1.0, 3.0],
            1.0,
            ColourSpace::DisplayP3,
            pixels.len(),
            1,
        );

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
            &gpu.optical_print,
            &[&density, &output],
            &params,
            [pixels.len(), 1, 1],
        )
        .expect("the kernel dispatches");
        crate::gpu::finish(&commands, "printing").expect("the kernel runs");
        // SAFETY: the GPU has finished.
        let printed = unsafe { crate::gpu::floats(&output) };

        for (index, dye) in pixels.iter().enumerate() {
            let expected = print_pixel(material, &params, *dye).map(|value| {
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
        let spectra = Spectra::new(&PAPER, portra400());
        let density = spectra.neutral_density(GREY);
        let rgb = spectra.print_rgb(density);
        for channel in rgb {
            assert!((channel - GREY).abs() < 1e-4, "{density:?} printed as {rgb:?}");
        }
    }
}
