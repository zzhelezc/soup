//! Curves read off manufacturers' data sheets, for `soup validate` to score
//! the model against.
//!
//! `datasheets.rs` holds the three numbers per layer that `soup calibrate`
//! fits: speed, contrast and granularity at one density. A sheet's plots
//! say much more: the whole characteristic curve from toe to shoulder,
//! granularity at every density, sharpness at every spatial frequency and,
//! for black-and-white film, how the curve changes with time in the
//! developer. This file holds those plots for a few stocks whose sheets
//! print them clearly.
//!
//! The values were read by tracing enlarged copies of the plots. They are
//! good to about 0.02 in density and 2% in granularity and response, and a
//! little worse where the curves of a plot run together. Each stock's
//! comment names its sheet and what was traced.
//!
//! As in `datasheets.rs`, the film names are the manufacturers' trademarks,
//! and the stocks are simulations modelled on this published data.

/// The curves one sheet publishes for a stock.
pub struct Reference {
    /// The stock's name, as in `datasheets.rs`.
    pub stock: &'static str,
    /// The sheet the curves were read from.
    pub sheet: &'static str,
    /// The exposure at 0 stops on the curves' exposure axis, in
    /// lux-seconds. Kodak's colour sheets count stops from the exposure
    /// they mark as normal: the 0 of the camera-stops axis, or the "Log H
    /// Ref" printed on the plot. The black-and-white curves here were read
    /// in stops from 8.125 lux-seconds over the film's speed, which is what
    /// a metered middle grey gives the film.
    pub zero_stop_lux_seconds: f32,
    pub sensitometry: Sensitometry,
    /// Granularity against density for each layer. Empty when the sheet
    /// gives a single figure, which `datasheets.rs` already holds.
    pub granularity: &'static [&'static [GrainPoint]],
    /// The modulation transfer function of each layer.
    pub sharpness: &'static [&'static [ResponsePoint]],
}

pub enum Sensitometry {
    /// A colour process runs for one standard time, so the sheet has one
    /// curve for each layer: red, green and blue.
    ColourProcess([CharacteristicCurve; 3]),
    /// A black-and-white sheet plots a curve for each of several times in
    /// one developer, shortest first.
    DevelopmentTimes(&'static [TimedCurve]),
}

pub struct TimedCurve {
    /// Minutes in the developer.
    pub minutes: f32,
    pub curve: CharacteristicCurve,
}

/// One characteristic curve: density against exposure.
pub struct CharacteristicCurve {
    /// Density of unexposed, developed film: the base, fog and, on a colour
    /// negative, the orange mask.
    pub base_density: f32,
    /// Exposure of the first density, in stops from the reference's
    /// `zero_stop_lux_seconds`.
    pub first_stop: f32,
    /// Densities at exposures `STOPS_BETWEEN_DENSITIES` apart.
    pub densities: &'static [f32],
}

pub const STOPS_BETWEEN_DENSITIES: f32 = 0.5;

/// Granularity at one density.
#[derive(Debug, Clone, Copy)]
pub struct GrainPoint {
    /// Density above unexposed film; 0 is unexposed film itself.
    pub net_density: f32,
    /// Diffuse RMS granularity times 1000, through a 48 µm aperture.
    pub rms: f32,
}

const fn grain(net_density: f32, rms: f32) -> GrainPoint {
    GrainPoint { net_density, rms }
}

/// The modulation transfer function at one spatial frequency.
#[derive(Debug, Clone, Copy)]
pub struct ResponsePoint {
    /// Cycles per millimetre on the film.
    pub cycles_per_mm: f32,
    /// Modulation the film records, as a percentage of the modulation of
    /// the exposure. Development effects lift it over 100 at low
    /// frequencies.
    pub percent: f32,
}

const fn response(cycles_per_mm: f32, percent: f32) -> ResponsePoint {
    ResponsePoint {
        cycles_per_mm,
        percent,
    }
}

/// The curves for `stock`, if its sheet's plots have been traced.
pub fn for_stock(stock: &str) -> Option<&'static Reference> {
    ALL.iter().find(|reference| reference.stock == stock)
}

pub const ALL: &[Reference] = &[VISION3_500T, PORTRA_400, TRI_X_400, T_MAX_100];

// ---------------------------------------------------------------------------
// Kodak Vision3 500T

/// Kodak H-1-5219 (2015), process ECN-2. The characteristic curves are the
/// sheet's "Sensitometric Curves" (3200 K tungsten, 1/50 second), read
/// against its camera-stops axis from -8 to +8. The 0 of that axis is at a
/// log exposure of about -1.5 on the plot's lux-seconds axis, which is
/// unevenly marked, so that figure is good to about 0.05. Granularity is
/// its "Diffuse
/// rms Granularity Curves": at each exposure that plot gives a layer's
/// density and its granularity, which are paired here, so no exposure axis
/// is needed. Sharpness is its "Modulation Transfer Function Curves", on
/// which the red and green curves coincide below about 18 cycles/mm.
const VISION3_500T: Reference = Reference {
    stock: "vision3-500t",
    sheet: "Kodak H-1-5219 (2015)",
    zero_stop_lux_seconds: 0.0316,
    sensitometry: Sensitometry::ColourProcess([VISION3_500T_RED, VISION3_500T_GREEN, VISION3_500T_BLUE]),
    granularity: &[
        VISION3_500T_RED_GRAIN,
        VISION3_500T_GREEN_GRAIN,
        VISION3_500T_BLUE_GRAIN,
    ],
    sharpness: &[
        VISION3_500T_RED_MTF,
        VISION3_500T_GREEN_MTF,
        VISION3_500T_BLUE_MTF,
    ],
};

const VISION3_500T_RED: CharacteristicCurve = CharacteristicCurve {
    base_density: 0.19,
    first_stop: -8.0,
    densities: &[
        0.19, 0.19, 0.20, 0.20, 0.22, 0.25, 0.27, 0.31, 0.35, 0.41, 0.48, 0.55, 0.62, 0.69, 0.76, 0.83, 0.90,
        0.97, 1.04, 1.12, 1.19, 1.26, 1.33, 1.40, 1.47, 1.53, 1.59, 1.65, 1.71, 1.76, 1.80, 1.83, 1.86,
    ],
};

const VISION3_500T_GREEN: CharacteristicCurve = CharacteristicCurve {
    base_density: 0.59,
    first_stop: -8.0,
    densities: &[
        0.59, 0.59, 0.59, 0.60, 0.61, 0.64, 0.68, 0.71, 0.77, 0.83, 0.91, 1.00, 1.08, 1.16, 1.25, 1.33, 1.41,
        1.50, 1.58, 1.66, 1.75, 1.83, 1.92, 2.00, 2.08, 2.15, 2.23, 2.30, 2.37, 2.43, 2.48, 2.52, 2.56,
    ],
};

const VISION3_500T_BLUE: CharacteristicCurve = CharacteristicCurve {
    base_density: 0.84,
    first_stop: -8.0,
    densities: &[
        0.84, 0.84, 0.85, 0.85, 0.86, 0.89, 0.92, 0.95, 1.00, 1.07, 1.15, 1.24, 1.32, 1.40, 1.48, 1.56, 1.64,
        1.72, 1.80, 1.88, 1.96, 2.04, 2.13, 2.21, 2.29, 2.36, 2.43, 2.50, 2.57, 2.62, 2.67, 2.71, 2.74,
    ],
};

const VISION3_500T_RED_GRAIN: &[GrainPoint] = &[
    grain(0.00, 5.5),
    grain(0.05, 8.5),
    grain(0.12, 10.1),
    grain(0.23, 10.2),
    grain(0.34, 8.6),
    grain(0.44, 7.4),
    grain(0.54, 7.0),
    grain(0.65, 6.5),
    grain(0.76, 6.1),
    grain(0.87, 6.0),
    grain(0.99, 6.4),
    grain(1.09, 6.5),
    grain(1.20, 6.2),
    grain(1.31, 6.0),
    grain(1.40, 6.0),
    grain(1.50, 5.7),
    grain(1.58, 5.4),
    grain(1.65, 5.3),
    grain(1.71, 5.2),
    grain(1.76, 5.1),
];

const VISION3_500T_GREEN_GRAIN: &[GrainPoint] = &[
    grain(0.00, 7.4),
    grain(0.06, 12.2),
    grain(0.15, 13.6),
    grain(0.27, 12.9),
    grain(0.40, 10.6),
    grain(0.53, 9.3),
    grain(0.66, 9.0),
    grain(0.80, 8.2),
    grain(0.92, 7.3),
    grain(1.03, 7.1),
    grain(1.14, 7.5),
    grain(1.25, 8.0),
    grain(1.39, 8.3),
    grain(1.53, 8.2),
    grain(1.65, 7.8),
    grain(1.77, 7.6),
];

const VISION3_500T_BLUE_GRAIN: &[GrainPoint] = &[
    grain(0.00, 27.2),
    grain(0.10, 30.9),
    grain(0.18, 31.2),
    grain(0.29, 30.3),
    grain(0.41, 28.0),
    grain(0.53, 23.6),
    grain(0.66, 20.8),
    grain(0.78, 19.7),
    grain(0.89, 19.2),
    grain(1.01, 19.2),
    grain(1.13, 19.7),
    grain(1.24, 20.1),
    grain(1.37, 20.1),
    grain(1.49, 19.9),
];

const VISION3_500T_RED_MTF: &[ResponsePoint] = &[
    response(5.0, 104.3),
    response(8.0, 105.9),
    response(10.0, 106.1),
    response(15.0, 105.2),
    response(20.0, 103.9),
    response(30.0, 86.0),
    response(40.0, 70.2),
    response(50.0, 58.7),
    response(60.0, 49.8),
    response(70.0, 43.1),
    response(80.0, 39.2),
];

const VISION3_500T_GREEN_MTF: &[ResponsePoint] = &[
    response(5.0, 104.3),
    response(8.0, 105.9),
    response(10.0, 106.1),
    response(15.0, 105.2),
    response(20.0, 98.3),
    response(30.0, 79.1),
    response(40.0, 63.9),
    response(50.0, 52.5),
    response(60.0, 42.5),
    response(70.0, 34.7),
    response(80.0, 30.4),
];

const VISION3_500T_BLUE_MTF: &[ResponsePoint] = &[
    response(5.0, 104.3),
    response(8.0, 101.2),
    response(10.0, 98.3),
    response(15.0, 88.5),
    response(20.0, 78.3),
    response(30.0, 57.0),
    response(40.0, 42.3),
    response(50.0, 32.5),
    response(60.0, 25.1),
    response(70.0, 19.8),
    response(80.0, 16.7),
];

// ---------------------------------------------------------------------------
// Kodak Portra 400

/// Kodak Alaris E-4050 (2025), process C-41. The characteristic curves
/// (daylight, Status M) are read in stops from the plot's "Log H Ref" of
/// -1.44; they are still straight at +6.5 stops, where the plot ends. The
/// sheet gives no granularity curve. On its "Modulation Transfer Function"
/// the green and blue curves lie on top of each other from 30 to 45
/// cycles/mm; below that the higher one is taken to be blue, as it is above.
const PORTRA_400: Reference = Reference {
    stock: "portra400",
    sheet: "Kodak Alaris E-4050 (2025)",
    zero_stop_lux_seconds: 0.0363,
    sensitometry: Sensitometry::ColourProcess([PORTRA_400_RED, PORTRA_400_GREEN, PORTRA_400_BLUE]),
    granularity: &[],
    sharpness: &[PORTRA_400_RED_MTF, PORTRA_400_GREEN_MTF, PORTRA_400_BLUE_MTF],
};

const PORTRA_400_RED: CharacteristicCurve = CharacteristicCurve {
    base_density: 0.22,
    first_stop: -6.5,
    densities: &[
        0.22, 0.23, 0.23, 0.24, 0.25, 0.29, 0.34, 0.42, 0.50, 0.58, 0.65, 0.73, 0.81, 0.89, 0.97, 1.05, 1.14,
        1.22, 1.30, 1.39, 1.47, 1.56, 1.64, 1.73, 1.81, 1.90, 1.99,
    ],
};

const PORTRA_400_GREEN: CharacteristicCurve = CharacteristicCurve {
    base_density: 0.65,
    first_stop: -6.5,
    densities: &[
        0.65, 0.65, 0.66, 0.67, 0.68, 0.72, 0.78, 0.86, 0.95, 1.03, 1.12, 1.20, 1.28, 1.36, 1.45, 1.53, 1.61,
        1.70, 1.78, 1.86, 1.95, 2.03, 2.11, 2.19, 2.27, 2.35, 2.44,
    ],
};

const PORTRA_400_BLUE: CharacteristicCurve = CharacteristicCurve {
    base_density: 0.87,
    first_stop: -6.5,
    densities: &[
        0.87, 0.87, 0.88, 0.90, 0.94, 1.02, 1.10, 1.20, 1.29, 1.39, 1.48, 1.57, 1.67, 1.76, 1.86, 1.96, 2.05,
        2.15, 2.25, 2.34, 2.44, 2.53, 2.63, 2.73, 2.82, 2.92, 3.02,
    ],
};

const PORTRA_400_RED_MTF: &[ResponsePoint] = &[
    response(5.0, 108.5),
    response(8.0, 108.6),
    response(10.0, 106.3),
    response(15.0, 100.7),
    response(20.0, 90.5),
    response(30.0, 64.8),
    response(40.0, 48.7),
    response(50.0, 39.6),
    response(60.0, 28.8),
    response(70.0, 24.5),
    response(80.0, 21.5),
];

const PORTRA_400_GREEN_MTF: &[ResponsePoint] = &[
    response(5.0, 108.5),
    response(8.0, 111.0),
    response(10.0, 111.6),
    response(15.0, 109.8),
    response(20.0, 105.0),
    response(30.0, 88.6),
    response(40.0, 74.6),
    response(50.0, 61.5),
    response(60.0, 51.2),
    response(70.0, 43.5),
    response(80.0, 38.7),
];

const PORTRA_400_BLUE_MTF: &[ResponsePoint] = &[
    response(5.0, 108.5),
    response(8.0, 114.0),
    response(10.0, 117.5),
    response(15.0, 116.9),
    response(20.0, 111.2),
    response(30.0, 88.6),
    response(40.0, 74.6),
    response(50.0, 64.5),
    response(60.0, 57.2),
    response(70.0, 51.7),
    response(80.0, 46.5),
];

// ---------------------------------------------------------------------------
// Kodak Tri-X 400

/// Kodak Alaris F-4017 (2021). The characteristic curves are those for
/// 400TX in 35 mm, developed in D-76 in a large tank at 20 °C for 6, 8, 10
/// and 12 minutes (diffuse visual density). Sharpness is the sheet's
/// "Modulation Transfer Function", also in D-76.
const TRI_X_400: Reference = Reference {
    stock: "trix400",
    sheet: "Kodak Alaris F-4017 (2021)",
    zero_stop_lux_seconds: 8.125 / 400.0,
    sensitometry: Sensitometry::DevelopmentTimes(&[
        TimedCurve {
            minutes: 6.0,
            curve: TRI_X_400_6_MINUTES,
        },
        TimedCurve {
            minutes: 8.0,
            curve: TRI_X_400_8_MINUTES,
        },
        TimedCurve {
            minutes: 10.0,
            curve: TRI_X_400_10_MINUTES,
        },
        TimedCurve {
            minutes: 12.0,
            curve: TRI_X_400_12_MINUTES,
        },
    ]),
    granularity: &[],
    sharpness: &[TRI_X_400_MTF],
};

const TRI_X_400_6_MINUTES: CharacteristicCurve = CharacteristicCurve {
    base_density: 0.27,
    first_stop: -5.5,
    densities: &[
        0.27, 0.27, 0.28, 0.29, 0.31, 0.34, 0.38, 0.43, 0.48, 0.55, 0.61, 0.68, 0.75, 0.84, 0.92, 1.01, 1.09,
        1.18, 1.25, 1.34, 1.42, 1.49, 1.57, 1.64, 1.70,
    ],
};

const TRI_X_400_8_MINUTES: CharacteristicCurve = CharacteristicCurve {
    base_density: 0.29,
    first_stop: -5.5,
    densities: &[
        0.29, 0.30, 0.31, 0.33, 0.36, 0.41, 0.48, 0.55, 0.63, 0.72, 0.81, 0.90, 0.99, 1.08, 1.18, 1.28, 1.38,
        1.47, 1.57, 1.66, 1.75, 1.83, 1.91, 1.99, 2.06,
    ],
};

const TRI_X_400_10_MINUTES: CharacteristicCurve = CharacteristicCurve {
    base_density: 0.30,
    first_stop: -5.5,
    densities: &[
        0.31, 0.32, 0.33, 0.36, 0.41, 0.48, 0.57, 0.67, 0.77, 0.88, 0.99, 1.10, 1.20, 1.31, 1.43, 1.54, 1.64,
        1.75, 1.86, 1.97, 2.06, 2.15, 2.23, 2.31, 2.38,
    ],
};

const TRI_X_400_12_MINUTES: CharacteristicCurve = CharacteristicCurve {
    base_density: 0.33,
    first_stop: -5.5,
    densities: &[
        0.33, 0.34, 0.36, 0.41, 0.47, 0.57, 0.68, 0.81, 0.95, 1.07, 1.20, 1.33, 1.45, 1.57, 1.70, 1.82, 1.94,
        2.06, 2.17, 2.29, 2.38, 2.48, 2.56, 2.64, 2.71,
    ],
};

const TRI_X_400_MTF: &[ResponsePoint] = &[
    response(3.0, 107.0),
    response(5.0, 108.8),
    response(8.0, 110.6),
    response(10.0, 110.6),
    response(15.0, 107.9),
    response(20.0, 103.6),
    response(30.0, 91.2),
    response(40.0, 73.4),
    response(50.0, 55.1),
    response(60.0, 38.6),
    response(70.0, 26.2),
];

// ---------------------------------------------------------------------------
// Kodak T-Max 100

/// Kodak Alaris F-4016 (2018). The characteristic curves are those for D-76
/// in a small tank at 20 °C for 6, 7.5 and 10 minutes (daylight, diffuse
/// visual density). Sharpness is the sheet's "Modulation Transfer Curves",
/// also in D-76.
const T_MAX_100: Reference = Reference {
    stock: "tmax100",
    sheet: "Kodak Alaris F-4016 (2018)",
    zero_stop_lux_seconds: 8.125 / 100.0,
    sensitometry: Sensitometry::DevelopmentTimes(&[
        TimedCurve {
            minutes: 6.0,
            curve: T_MAX_100_6_MINUTES,
        },
        TimedCurve {
            minutes: 7.5,
            curve: T_MAX_100_7_5_MINUTES,
        },
        TimedCurve {
            minutes: 10.0,
            curve: T_MAX_100_10_MINUTES,
        },
    ]),
    granularity: &[],
    sharpness: &[T_MAX_100_MTF],
};

const T_MAX_100_6_MINUTES: CharacteristicCurve = CharacteristicCurve {
    base_density: 0.21,
    first_stop: -4.5,
    densities: &[
        0.22, 0.23, 0.27, 0.32, 0.38, 0.46, 0.55, 0.63, 0.72, 0.80, 0.89, 0.98, 1.06, 1.14, 1.22, 1.29, 1.38,
        1.47, 1.55, 1.64, 1.73,
    ],
};

const T_MAX_100_7_5_MINUTES: CharacteristicCurve = CharacteristicCurve {
    base_density: 0.21,
    first_stop: -4.5,
    densities: &[
        0.23, 0.26, 0.31, 0.38, 0.47, 0.58, 0.69, 0.81, 0.93, 1.04, 1.16, 1.25, 1.35, 1.45, 1.54, 1.64, 1.74,
        1.83, 1.92, 2.03, 2.12,
    ],
};

const T_MAX_100_10_MINUTES: CharacteristicCurve = CharacteristicCurve {
    base_density: 0.21,
    first_stop: -6.5,
    densities: &[
        0.22, 0.22, 0.22, 0.24, 0.26, 0.29, 0.35, 0.45, 0.57, 0.71, 0.86, 1.01, 1.16, 1.31, 1.44, 1.57, 1.70,
        1.82, 1.94, 2.04, 2.15, 2.26, 2.36, 2.47, 2.59,
    ],
};

const T_MAX_100_MTF: &[ResponsePoint] = &[
    response(3.0, 105.9),
    response(5.0, 108.8),
    response(8.0, 111.5),
    response(10.0, 112.3),
    response(15.0, 113.4),
    response(20.0, 113.8),
    response(30.0, 111.5),
    response(40.0, 107.0),
    response(50.0, 99.9),
    response(60.0, 92.7),
    response(70.0, 85.2),
    response(80.0, 78.1),
    response(100.0, 64.5),
    response(125.0, 49.3),
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stock;

    /// The curves of `reference`, one list for each development.
    fn curves(reference: &Reference) -> Vec<Vec<&CharacteristicCurve>> {
        match &reference.sensitometry {
            Sensitometry::ColourProcess(layers) => vec![layers.iter().collect()],
            Sensitometry::DevelopmentTimes(timed) => timed.iter().map(|timed| vec![&timed.curve]).collect(),
        }
    }

    #[test]
    fn every_reference_has_a_curve_for_each_layer_of_its_stock() {
        for reference in ALL {
            let stock = stock::by_name(reference.stock).expect("every reference names a stock");
            let layers = stock.layer_count();
            for development in curves(reference) {
                assert_eq!(development.len(), layers, "{} curves", reference.stock);
            }
            assert_eq!(reference.sharpness.len(), layers, "{} sharpness", reference.stock);
            assert!(
                reference.granularity.is_empty() || reference.granularity.len() == layers,
                "{} granularity",
                reference.stock
            );
        }
    }

    /// A slip in tracing shows up as a dip in a curve that should only
    /// rise. Readings are good to about 0.02, so a dip that small passes.
    #[test]
    fn characteristic_curves_rise_with_exposure() {
        for reference in ALL {
            for curve in curves(reference).into_iter().flatten() {
                for pair in curve.densities.windows(2) {
                    assert!(
                        pair[1] >= pair[0] - 0.02,
                        "{}: density falls from {} to {}",
                        reference.stock,
                        pair[0],
                        pair[1]
                    );
                }
            }
        }
    }

    #[test]
    fn granularity_and_sharpness_points_are_in_order() {
        for reference in ALL {
            for layer in reference.granularity {
                assert!(
                    layer.is_sorted_by(|low, high| low.net_density < high.net_density),
                    "{} granularity",
                    reference.stock
                );
            }
            for layer in reference.sharpness {
                assert!(
                    layer.is_sorted_by(|low, high| low.cycles_per_mm < high.cycles_per_mm),
                    "{} sharpness",
                    reference.stock
                );
            }
        }
    }
}
