//! How a film's colour records see a scene that a camera recorded.
//!
//! A RAW file gives three channels, not a spectrum, so soup can't integrate
//! the scene against a film's spectral sensitivities directly. Instead we
//! work out, once per stock, the 3x3 matrix that best predicts each film
//! layer's exposure from the camera's linear sRGB values. The prediction is
//! fitted over a few thousand smooth reflectance spectra, lit by the light
//! the film is balanced for. Where the film and the camera see colour
//! differently (a red record that peaks deeper in the red, a cyan-sensitive
//! fourth layer), the matrix carries as much of that as three channels can.

use crate::film;

/// One Gaussian band of a layer's spectral sensitivity.
#[derive(Debug, Clone, Copy)]
pub struct Lobe {
    pub peak_nm: f32,
    /// Full width at half maximum, in nanometres.
    pub width_nm: f32,
    /// Relative height. A negative weight models an inter-layer effect that
    /// takes away from this layer's response, such as the cyan-sensitive
    /// layer some Fujifilm stocks add to their red record.
    pub weight: f32,
}

const FIRST_NM: f32 = 380.0;
const STEP_NM: f32 = 5.0;
const SAMPLES: usize = 71; // 380 to 730 nm

/// Number of reflectance spectra the matrix is fitted over.
const TRAINING_SPECTRA: usize = 4096;

fn wavelength(index: usize) -> f32 {
    FIRST_NM + index as f32 * STEP_NM
}

/// The matrix that turns linear sRGB from the camera into the exposure of
/// each film layer (row), for film whose layers have the given
/// sensitivities. Each row sums to 1, so light of the film's balance
/// exposes every layer equally. A black-and-white film has one layer and
/// gets one row.
pub fn exposure_matrix(layers: &[&[Lobe]], balance_kelvin: f32) -> Vec<[f32; 3]> {
    let illuminant: Vec<f32> = (0..SAMPLES)
        .map(|i| planck(wavelength(i), balance_kelvin))
        .collect();
    let camera = Camera::new(&illuminant);
    let sensitivities: Vec<Vec<f32>> = layers.iter().map(|lobes| sensitivity_curve(lobes)).collect();
    // Exposure of each layer to the illuminant reflected off a perfect
    // white. Dividing by it balances the film for this light.
    let white_exposure: Vec<f32> = sensitivities
        .iter()
        .map(|sensitivity| (0..SAMPLES).map(|i| illuminant[i] * sensitivity[i]).sum())
        .collect();

    // Accumulate the normal equations of a least-squares fit for each row:
    // camera RGB in, film layer exposure out.
    let mut camera_products = [[0.0f64; 3]; 3];
    let mut film_products = vec![[0.0f64; 3]; layers.len()];
    let mut add_sample = |rgb: [f32; 3], film: &[f32], weight: f64| {
        for row in 0..3 {
            for column in 0..3 {
                camera_products[row][column] += weight * rgb[row] as f64 * rgb[column] as f64;
            }
        }
        for (layer, products) in film_products.iter_mut().enumerate() {
            for column in 0..3 {
                products[column] += weight * film[layer] as f64 * rgb[column] as f64;
            }
        }
    };

    for index in 0..TRAINING_SPECTRA {
        let reflectance = training_reflectance(index as u32);
        let rgb = camera.rgb(&reflectance);
        let film: Vec<f32> = sensitivities
            .iter()
            .zip(&white_exposure)
            .map(|(sensitivity, white)| {
                let total: f32 = (0..SAMPLES)
                    .map(|i| reflectance[i] * illuminant[i] * sensitivity[i])
                    .sum();
                total / white
            })
            .collect();
        // Dark colours matter as much as bright ones, so each sample is
        // weighted by the inverse square of its brightness.
        let brightness = 0.2126 * rgb[0] + 0.7152 * rgb[1] + 0.0722 * rgb[2];
        let weight = 1.0 / (brightness as f64 + 0.05).powi(2);
        add_sample(rgb, &film, weight);
    }
    // Grey must stay grey, so a perfect white gets far more weight than
    // any single training colour.
    let white = vec![1.0f32; layers.len()];
    add_sample([1.0; 3], &white, TRAINING_SPECTRA as f64);

    let inverse = invert(camera_products);
    film_products
        .iter()
        .map(|products| {
            let mut row = [0.0f32; 3];
            for (column, value) in row.iter_mut().enumerate() {
                *value = (0..3).map(|k| inverse[column][k] * products[k]).sum::<f64>() as f32;
            }
            // The white sample makes each row sum to 1 within a fraction
            // of a percent; remove what is left so grey is exact.
            let sum: f32 = row.iter().sum();
            row.map(|value| value / sum)
        })
        .collect()
}

/// A layer's sensitivity at each sampled wavelength. A negative lobe can
/// take it below zero: inhibitors from another layer then remove more
/// development than that light adds.
fn sensitivity_curve(lobes: &[Lobe]) -> Vec<f32> {
    (0..SAMPLES)
        .map(|i| {
            lobes
                .iter()
                .map(|lobe| lobe.weight * lobe.at(wavelength(i)))
                .sum()
        })
        .collect()
}

impl Lobe {
    fn at(&self, nm: f32) -> f32 {
        let sigma = self.width_nm / (2.0 * (2.0 * 2f32.ln()).sqrt());
        (-0.5 * ((nm - self.peak_nm) / sigma).powi(2)).exp()
    }
}

/// What the camera records, as soup sees it after decoding: linear sRGB,
/// white-balanced so that the illuminant comes out neutral.
struct Camera {
    /// XYZ of each wavelength's light from the illuminant, adapted to D65.
    adapted_cmf: Vec<[f32; 3]>,
}

impl Camera {
    fn new(illuminant: &[f32]) -> Camera {
        let cmf: Vec<[f32; 3]> = (0..SAMPLES).map(|i| cie_1931(wavelength(i))).collect();
        let mut white = [0.0f32; 3];
        for i in 0..SAMPLES {
            for channel in 0..3 {
                white[channel] += illuminant[i] * cmf[i][channel];
            }
        }
        let normalise = 1.0 / white[1];
        let white = white.map(|value| value * normalise);
        let adapt = bradford_to_d65(white);
        let adapted_cmf = (0..SAMPLES)
            .map(|i| {
                let xyz = cmf[i].map(|value| value * illuminant[i] * normalise);
                multiply(&adapt, xyz)
            })
            .collect();
        Camera { adapted_cmf }
    }

    fn rgb(&self, reflectance: &[f32]) -> [f32; 3] {
        let mut xyz = [0.0f32; 3];
        for i in 0..SAMPLES {
            for channel in 0..3 {
                xyz[channel] += reflectance[i] * self.adapted_cmf[i][channel];
            }
        }
        multiply(&XYZ_TO_LINEAR_SRGB, xyz)
    }
}

pub(crate) const XYZ_TO_LINEAR_SRGB: [[f32; 3]; 3] = [
    [3.2406, -1.5372, -0.4986],
    [-0.9689, 1.8758, 0.0415],
    [0.0557, -0.2040, 1.0570],
];

/// From CIE XYZ to linear Display P3, whose primaries are DCI-P3's and
/// whose white is D65, from Apple's definition of the colour space.
pub(crate) const XYZ_TO_LINEAR_DISPLAY_P3: [[f32; 3]; 3] = [
    [2.493_497, -0.931_383_6, -0.402_710_8],
    [-0.829_489, 1.762_664_1, 0.023_624_7],
    [0.035_845_8, -0.076_172_4, 0.956_884_5],
];

pub(crate) const LINEAR_DISPLAY_P3_TO_XYZ: [[f32; 3]; 3] = [
    [0.486_570_9, 0.265_667_7, 0.198_217_3],
    [0.228_974_6, 0.691_738_5, 0.079_286_9],
    [0.0, 0.045_113_4, 1.043_944_4],
];

pub(crate) const D65_WHITE: [f32; 3] = [0.95047, 1.0, 1.08883];
pub(crate) const D50_WHITE: [f32; 3] = [0.96422, 1.0, 0.82521];

/// The Bradford chromatic adaptation from a white point (XYZ, Y = 1) to
/// D65, the white of sRGB. Camera white balance does much the same.
pub(crate) fn bradford_to_d65(source_white: [f32; 3]) -> [[f32; 3]; 3] {
    const BRADFORD: [[f32; 3]; 3] = [
        [0.8951, 0.2664, -0.1614],
        [-0.7502, 1.7135, 0.0367],
        [0.0389, -0.0685, 1.0296],
    ];
    const BRADFORD_INVERSE: [[f32; 3]; 3] = [
        [0.9870, -0.1471, 0.1600],
        [0.4323, 0.5184, 0.0493],
        [-0.0085, 0.0400, 0.9685],
    ];
    let source = multiply(&BRADFORD, source_white);
    let target = multiply(&BRADFORD, D65_WHITE);
    let mut scaled = BRADFORD;
    for (row, values) in scaled.iter_mut().enumerate() {
        let gain = target[row] / source[row];
        for value in values.iter_mut() {
            *value *= gain;
        }
    }
    let mut result = [[0.0f32; 3]; 3];
    for row in 0..3 {
        for column in 0..3 {
            result[row][column] = (0..3).map(|k| BRADFORD_INVERSE[row][k] * scaled[k][column]).sum();
        }
    }
    result
}

pub(crate) fn multiply(matrix: &[[f32; 3]; 3], vector: [f32; 3]) -> [f32; 3] {
    matrix.map(|row| row[0] * vector[0] + row[1] * vector[1] + row[2] * vector[2])
}

pub(crate) fn invert(m: [[f64; 3]; 3]) -> [[f64; 3]; 3] {
    let cofactor = |r0: usize, r1: usize, c0: usize, c1: usize| m[r0][c0] * m[r1][c1] - m[r0][c1] * m[r1][c0];
    let adjugate = [
        [cofactor(1, 2, 1, 2), -cofactor(0, 2, 1, 2), cofactor(0, 1, 1, 2)],
        [-cofactor(1, 2, 0, 2), cofactor(0, 2, 0, 2), -cofactor(0, 1, 0, 2)],
        [cofactor(1, 2, 0, 1), -cofactor(0, 2, 0, 1), cofactor(0, 1, 0, 1)],
    ];
    let determinant = m[0][0] * adjugate[0][0] + m[0][1] * adjugate[1][0] + m[0][2] * adjugate[2][0];
    adjugate.map(|row| row.map(|value| value / determinant))
}

/// Spectral power of a black body at `kelvin`, in arbitrary units.
pub(crate) fn planck(nm: f32, kelvin: f32) -> f32 {
    const SECOND_RADIATION_CONSTANT_NM_K: f64 = 1.438_777e7;
    let nm = nm as f64;
    let power = 1.0 / (nm.powi(5) * ((SECOND_RADIATION_CONSTANT_NM_K / (nm * kelvin as f64)).exp() - 1.0));
    (power * 1e15) as f32
}

/// The CIE 1931 2° colour-matching functions, from the multi-lobe Gaussian
/// fit of Wyman, Sloan and Shirley (2013), which is within a few percent of
/// the tabulated functions.
pub(crate) fn cie_1931(nm: f32) -> [f32; 3] {
    let lobe = |mean: f32, below: f32, above: f32| {
        let sigma = if nm < mean { below } else { above };
        (-0.5 * ((nm - mean) / sigma).powi(2)).exp()
    };
    let x =
        1.056 * lobe(599.8, 37.9, 31.0) + 0.362 * lobe(442.0, 16.0, 26.7) - 0.065 * lobe(501.1, 20.4, 26.2);
    let y = 0.821 * lobe(568.8, 46.9, 40.5) + 0.286 * lobe(530.9, 16.3, 31.1);
    let z = 1.217 * lobe(437.0, 11.8, 36.0) + 0.681 * lobe(459.0, 26.0, 13.8);
    [x, y, z]
}

/// A smooth reflectance spectrum standing in for a real surface. Half are
/// a few broad bumps and dips, like foliage, skin and fabric; half are a
/// single smooth step, like most yellow, orange and red pigments.
fn training_reflectance(index: u32) -> Vec<f32> {
    let mut draws =
        (0u32..).map(move |draw| film::uniform(film::hash(index.wrapping_mul(64).wrapping_add(draw))));
    let mut next = move || draws.next().expect("the draw sequence is endless");

    let spectrum: Vec<f32> = if index.is_multiple_of(2) {
        let base = 0.05 + 0.5 * next();
        let bumps: Vec<(f32, f32, f32)> = (0..3)
            .map(|_| {
                let centre = 400.0 + 320.0 * next();
                let width = 30.0 + 120.0 * next();
                let height = 1.2 * next() - 0.4;
                (centre, width, height)
            })
            .collect();
        (0..SAMPLES)
            .map(|i| {
                let nm = wavelength(i);
                let bumps: f32 = bumps
                    .iter()
                    .map(|&(centre, width, height)| {
                        height * (-0.5 * ((nm - centre) / (0.5 * width)).powi(2)).exp()
                    })
                    .sum();
                base + bumps
            })
            .collect()
    } else {
        let low = 0.02 + 0.3 * next();
        let high = low + (0.95 - low) * next();
        let edge = 420.0 + 260.0 * next();
        let softness = 8.0 + 40.0 * next();
        let rising = next() < 0.7;
        (0..SAMPLES)
            .map(|i| {
                let step = 1.0 / (1.0 + (-(wavelength(i) - edge) / softness).exp());
                let step = if rising { step } else { 1.0 - step };
                low + (high - low) * step
            })
            .collect()
    };
    spectrum
        .into_iter()
        .map(|value| value.clamp(0.01, 0.98))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const BROAD_RED: [Lobe; 1] = [Lobe {
        peak_nm: 610.0,
        width_nm: 70.0,
        weight: 1.0,
    }];
    const BROAD_GREEN: [Lobe; 1] = [Lobe {
        peak_nm: 545.0,
        width_nm: 70.0,
        weight: 1.0,
    }];
    const BROAD_BLUE: [Lobe; 1] = [Lobe {
        peak_nm: 450.0,
        width_nm: 60.0,
        weight: 1.0,
    }];

    #[test]
    fn camera_sees_white_as_neutral() {
        let illuminant: Vec<f32> = (0..SAMPLES).map(|i| planck(wavelength(i), 3200.0)).collect();
        let rgb = Camera::new(&illuminant).rgb(&[1.0; SAMPLES]);
        for channel in rgb {
            assert!((channel - 1.0).abs() < 0.01, "white came out as {rgb:?}");
        }
    }

    #[test]
    fn each_layer_sees_mostly_its_own_colour() {
        let matrix = exposure_matrix(&[&BROAD_RED, &BROAD_GREEN, &BROAD_BLUE], 5500.0);
        for (layer, row) in matrix.iter().enumerate() {
            let sum: f32 = row.iter().sum();
            assert!((sum - 1.0).abs() < 1e-4, "row {layer} sums to {sum}");
            for (column, &value) in row.iter().enumerate() {
                if column != layer {
                    assert!(value < row[layer], "row {layer} is {row:?}");
                }
            }
        }
    }

    #[test]
    fn a_deeper_red_record_sees_less_of_the_green_channel() {
        let deep_red = [Lobe {
            peak_nm: 650.0,
            width_nm: 50.0,
            weight: 1.0,
        }];
        let broad = exposure_matrix(&[&BROAD_RED, &BROAD_GREEN, &BROAD_BLUE], 5500.0);
        let deep = exposure_matrix(&[&deep_red, &BROAD_GREEN, &BROAD_BLUE], 5500.0);
        assert!(
            deep[0][1] < broad[0][1],
            "broad {:?}, deep {:?}",
            broad[0],
            deep[0]
        );
    }
}
