//! Emulsion scales fitted to each stock's datasheet.
//!
//! Written by `soup calibrate > src/calibrated.rs`; don't edit by hand.

use crate::stock::{Calibration, LayerCalibration};

pub fn all() -> Vec<Calibration> {
    vec![
        Calibration {
            stock: "portra160",
            size_scale: 0.51031816,
            layers: vec![
                LayerCalibration {
                    sensitivity: 1.0357744,
                    dmax_scale: 1.044951,
                    count_scale: 51.68013,
                },
                LayerCalibration {
                    sensitivity: 1.0,
                    dmax_scale: 1.0868014,
                    count_scale: 54.469997,
                },
                LayerCalibration {
                    sensitivity: 0.90988284,
                    dmax_scale: 1.2131319,
                    count_scale: 25.66436,
                },
            ],
        },
        Calibration {
            stock: "portra400",
            size_scale: 0.8000437,
            layers: vec![
                LayerCalibration {
                    sensitivity: 1.0000087,
                    dmax_scale: 1.1075841,
                    count_scale: 32.695232,
                },
                LayerCalibration {
                    sensitivity: 1.0,
                    dmax_scale: 1.1075844,
                    count_scale: 32.52308,
                },
                LayerCalibration {
                    sensitivity: 0.8755401,
                    dmax_scale: 1.2976922,
                    count_scale: 16.515026,
                },
            ],
        },
        Calibration {
            stock: "portra800",
            size_scale: 1.1612006,
            layers: vec![
                LayerCalibration {
                    sensitivity: 1.0000075,
                    dmax_scale: 1.0447159,
                    count_scale: 17.552288,
                },
                LayerCalibration {
                    sensitivity: 1.0,
                    dmax_scale: 1.0447161,
                    count_scale: 17.45426,
                },
                LayerCalibration {
                    sensitivity: 0.86592704,
                    dmax_scale: 1.2339369,
                    count_scale: 9.210314,
                },
            ],
        },
        Calibration {
            stock: "ektar100",
            size_scale: 0.47598538,
            layers: vec![
                LayerCalibration {
                    sensitivity: 1.0165246,
                    dmax_scale: 0.8703012,
                    count_scale: 48.054264,
                },
                LayerCalibration {
                    sensitivity: 1.0,
                    dmax_scale: 0.8862974,
                    count_scale: 48.874752,
                },
                LayerCalibration {
                    sensitivity: 0.8899874,
                    dmax_scale: 1.0142012,
                    count_scale: 24.020739,
                },
            ],
        },
        Calibration {
            stock: "gold200",
            size_scale: 0.68379843,
            layers: vec![
                LayerCalibration {
                    sensitivity: 1.0348215,
                    dmax_scale: 0.82236683,
                    count_scale: 13.071031,
                },
                LayerCalibration {
                    sensitivity: 1.0,
                    dmax_scale: 0.8541566,
                    count_scale: 13.726703,
                },
                LayerCalibration {
                    sensitivity: 0.9379846,
                    dmax_scale: 0.91744053,
                    count_scale: 6.3866487,
                },
            ],
        },
        Calibration {
            stock: "ultramax400",
            size_scale: 0.98479044,
            layers: vec![
                LayerCalibration {
                    sensitivity: 1.0575315,
                    dmax_scale: 0.7754777,
                    count_scale: 10.607933,
                },
                LayerCalibration {
                    sensitivity: 1.0,
                    dmax_scale: 0.82279116,
                    count_scale: 12.182016,
                },
                LayerCalibration {
                    sensitivity: 0.93519855,
                    dmax_scale: 0.8861535,
                    count_scale: 5.52637,
                },
            ],
        },
        Calibration {
            stock: "vision3-50d",
            size_scale: 0.2758406,
            layers: vec![
                LayerCalibration {
                    sensitivity: 1.1807106,
                    dmax_scale: 0.96518785,
                    count_scale: 26.982496,
                },
                LayerCalibration {
                    sensitivity: 1.0,
                    dmax_scale: 1.1605676,
                    count_scale: 38.745773,
                },
                LayerCalibration {
                    sensitivity: 1.0235801,
                    dmax_scale: 1.1294892,
                    count_scale: 10.7951145,
                },
            ],
        },
        Calibration {
            stock: "vision3-250d",
            size_scale: 0.62641716,
            layers: vec![
                LayerCalibration {
                    sensitivity: 1.1560235,
                    dmax_scale: 0.95501953,
                    count_scale: 18.89653,
                },
                LayerCalibration {
                    sensitivity: 1.0,
                    dmax_scale: 1.1191683,
                    count_scale: 17.873053,
                },
                LayerCalibration {
                    sensitivity: 1.0249052,
                    dmax_scale: 1.0881907,
                    count_scale: 3.767394,
                },
            ],
        },
        Calibration {
            stock: "vision3-200t",
            size_scale: 0.5575412,
            layers: vec![
                LayerCalibration {
                    sensitivity: 1.1652929,
                    dmax_scale: 0.9550161,
                    count_scale: 20.018965,
                },
                LayerCalibration {
                    sensitivity: 1.0,
                    dmax_scale: 1.1295018,
                    count_scale: 17.571135,
                },
                LayerCalibration {
                    sensitivity: 1.0418913,
                    dmax_scale: 1.077881,
                    count_scale: 2.7801807,
                },
            ],
        },
        Calibration {
            stock: "vision3-500t",
            size_scale: 1.1291974,
            layers: vec![
                LayerCalibration {
                    sensitivity: 1.1556704,
                    dmax_scale: 0.9431342,
                    count_scale: 12.775657,
                },
                LayerCalibration {
                    sensitivity: 1.0,
                    dmax_scale: 1.1031532,
                    count_scale: 13.373561,
                },
                LayerCalibration {
                    sensitivity: 1.0164307,
                    dmax_scale: 1.0830481,
                    count_scale: 1.8159077,
                },
            ],
        },
        Calibration {
            stock: "cinestill50d",
            size_scale: 0.2758406,
            layers: vec![
                LayerCalibration {
                    sensitivity: 1.1807106,
                    dmax_scale: 0.96518785,
                    count_scale: 26.982496,
                },
                LayerCalibration {
                    sensitivity: 1.0,
                    dmax_scale: 1.1605676,
                    count_scale: 38.745773,
                },
                LayerCalibration {
                    sensitivity: 1.0235801,
                    dmax_scale: 1.1294892,
                    count_scale: 10.7951145,
                },
            ],
        },
        Calibration {
            stock: "cinestill400d",
            size_scale: 0.6146317,
            layers: vec![
                LayerCalibration {
                    sensitivity: 1.1630481,
                    dmax_scale: 0.99034035,
                    count_scale: 20.221972,
                },
                LayerCalibration {
                    sensitivity: 1.0,
                    dmax_scale: 1.1725752,
                    count_scale: 18.752432,
                },
                LayerCalibration {
                    sensitivity: 1.0259947,
                    dmax_scale: 1.138027,
                    count_scale: 4.0346384,
                },
            ],
        },
        Calibration {
            stock: "cinestill800t",
            size_scale: 1.1215955,
            layers: vec![
                LayerCalibration {
                    sensitivity: 1.1606151,
                    dmax_scale: 0.95288545,
                    count_scale: 12.965106,
                },
                LayerCalibration {
                    sensitivity: 1.0,
                    dmax_scale: 1.1210996,
                    count_scale: 13.731313,
                },
                LayerCalibration {
                    sensitivity: 1.0168763,
                    dmax_scale: 1.099936,
                    count_scale: 1.853872,
                },
            ],
        },
        Calibration {
            stock: "c200",
            size_scale: 0.6444813,
            layers: vec![
                LayerCalibration {
                    sensitivity: 1.1120095,
                    dmax_scale: 0.8700553,
                    count_scale: 27.094395,
                },
                LayerCalibration {
                    sensitivity: 1.0,
                    dmax_scale: 0.9815641,
                    count_scale: 32.64563,
                },
                LayerCalibration {
                    sensitivity: 0.9604355,
                    dmax_scale: 1.0300248,
                    count_scale: 13.9542055,
                },
            ],
        },
        Calibration {
            stock: "superia400",
            size_scale: 0.90459305,
            layers: vec![
                LayerCalibration {
                    sensitivity: 1.0912026,
                    dmax_scale: 0.90150213,
                    count_scale: 28.742582,
                },
                LayerCalibration {
                    sensitivity: 1.0,
                    dmax_scale: 0.99719656,
                    count_scale: 33.53035,
                },
                LayerCalibration {
                    sensitivity: 0.9739465,
                    dmax_scale: 1.0291795,
                    count_scale: 13.97684,
                },
            ],
        },
        Calibration {
            stock: "pro160ns",
            size_scale: 0.50601804,
            layers: vec![
                LayerCalibration {
                    sensitivity: 0.8994897,
                    dmax_scale: 1.255432,
                    count_scale: 93.98507,
                },
                LayerCalibration {
                    sensitivity: 1.0,
                    dmax_scale: 1.1077309,
                    count_scale: 76.49123,
                },
                LayerCalibration {
                    sensitivity: 1.000009,
                    dmax_scale: 1.1077309,
                    count_scale: 30.083855,
                },
            ],
        },
        Calibration {
            stock: "pro400h",
            size_scale: 0.79739034,
            layers: vec![
                LayerCalibration {
                    sensitivity: 0.91483235,
                    dmax_scale: 1.2440768,
                    count_scale: 52.82739,
                },
                LayerCalibration {
                    sensitivity: 1.0,
                    dmax_scale: 1.1193691,
                    count_scale: 44.248627,
                },
                LayerCalibration {
                    sensitivity: 0.984284,
                    dmax_scale: 1.14007,
                    count_scale: 18.48752,
                },
            ],
        },
        Calibration {
            stock: "superia1600",
            size_scale: 1.7292569,
            layers: vec![
                LayerCalibration {
                    sensitivity: 1.0370604,
                    dmax_scale: 1.0624036,
                    count_scale: 12.048468,
                },
                LayerCalibration {
                    sensitivity: 1.0,
                    dmax_scale: 1.1111888,
                    count_scale: 13.123936,
                },
                LayerCalibration {
                    sensitivity: 0.9459777,
                    dmax_scale: 1.1925569,
                    count_scale: 5.965668,
                },
            ],
        },
        Calibration {
            stock: "phoenix200",
            size_scale: 0.6070056,
            layers: vec![
                LayerCalibration {
                    sensitivity: 1.000267,
                    dmax_scale: 1.4409372,
                    count_scale: 7.4142933,
                },
                LayerCalibration {
                    sensitivity: 1.0,
                    dmax_scale: 1.441177,
                    count_scale: 7.7145905,
                },
                LayerCalibration {
                    sensitivity: 1.000267,
                    dmax_scale: 1.4409372,
                    count_scale: 3.0207496,
                },
            ],
        },
        Calibration {
            stock: "trix400",
            size_scale: 0.95482916,
            layers: vec![
                LayerCalibration {
                    sensitivity: 1.0,
                    dmax_scale: 0.86556077,
                    count_scale: 1.8569543,
                },
            ],
        },
        Calibration {
            stock: "tmax100",
            size_scale: 0.5483869,
            layers: vec![
                LayerCalibration {
                    sensitivity: 1.0,
                    dmax_scale: 0.80676097,
                    count_scale: 6.7854958,
                },
            ],
        },
        Calibration {
            stock: "tmax400",
            size_scale: 1.083681,
            layers: vec![
                LayerCalibration {
                    sensitivity: 1.0,
                    dmax_scale: 0.8368093,
                    count_scale: 4.6466947,
                },
            ],
        },
        Calibration {
            stock: "tmax3200",
            size_scale: 1.5416776,
            layers: vec![
                LayerCalibration {
                    sensitivity: 1.0,
                    dmax_scale: 0.821771,
                    count_scale: 1.3946949,
                },
            ],
        },
        Calibration {
            stock: "doublex",
            size_scale: 0.7193794,
            layers: vec![
                LayerCalibration {
                    sensitivity: 1.0,
                    dmax_scale: 1.0007898,
                    count_scale: 3.4473386,
                },
            ],
        },
        Calibration {
            stock: "hp5",
            size_scale: 0.9255595,
            layers: vec![
                LayerCalibration {
                    sensitivity: 1.0,
                    dmax_scale: 0.9497913,
                    count_scale: 2.4229565,
                },
            ],
        },
        Calibration {
            stock: "fp4",
            size_scale: 0.5174036,
            layers: vec![
                LayerCalibration {
                    sensitivity: 1.0,
                    dmax_scale: 0.949791,
                    count_scale: 5.2139854,
                },
            ],
        },
        Calibration {
            stock: "panf50",
            size_scale: 0.3166319,
            layers: vec![
                LayerCalibration {
                    sensitivity: 1.0,
                    dmax_scale: 1.0521196,
                    count_scale: 20.378511,
                },
            ],
        },
        Calibration {
            stock: "delta100",
            size_scale: 0.5326931,
            layers: vec![
                LayerCalibration {
                    sensitivity: 1.0,
                    dmax_scale: 0.88209444,
                    count_scale: 7.894584,
                },
            ],
        },
        Calibration {
            stock: "delta400",
            size_scale: 1.0653863,
            layers: vec![
                LayerCalibration {
                    sensitivity: 1.0,
                    dmax_scale: 0.8820943,
                    count_scale: 4.1855564,
                },
            ],
        },
        Calibration {
            stock: "delta3200",
            size_scale: 1.7263666,
            layers: vec![
                LayerCalibration {
                    sensitivity: 1.0,
                    dmax_scale: 0.82119954,
                    count_scale: 1.1339788,
                },
            ],
        },
        Calibration {
            stock: "fomapan100",
            size_scale: 0.4432943,
            layers: vec![
                LayerCalibration {
                    sensitivity: 1.0,
                    dmax_scale: 1.0865189,
                    count_scale: 4.2143235,
                },
            ],
        },
        Calibration {
            stock: "fomapan400",
            size_scale: 0.90995103,
            layers: vec![
                LayerCalibration {
                    sensitivity: 1.0,
                    dmax_scale: 1.0007898,
                    count_scale: 2.196023,
                },
            ],
        },
        Calibration {
            stock: "sodium500t",
            size_scale: 0.8544891,
            layers: vec![
                LayerCalibration {
                    sensitivity: 0.99999684,
                    dmax_scale: 1.2232931,
                    count_scale: 16.70986,
                },
                LayerCalibration {
                    sensitivity: 1.0,
                    dmax_scale: 1.223301,
                    count_scale: 17.280005,
                },
                LayerCalibration {
                    sensitivity: 0.99999684,
                    dmax_scale: 1.2232931,
                    count_scale: 10.469742,
                },
            ],
        },
        Calibration {
            stock: "meadow200",
            size_scale: 0.5366964,
            layers: vec![
                LayerCalibration {
                    sensitivity: 1.0000014,
                    dmax_scale: 1.2441407,
                    count_scale: 33.892838,
                },
                LayerCalibration {
                    sensitivity: 1.0,
                    dmax_scale: 1.244148,
                    count_scale: 33.66686,
                },
                LayerCalibration {
                    sensitivity: 1.0000014,
                    dmax_scale: 1.2441407,
                    count_scale: 20.263845,
                },
            ],
        },
        Calibration {
            stock: "slate400",
            size_scale: 0.9255595,
            layers: vec![
                LayerCalibration {
                    sensitivity: 1.0,
                    dmax_scale: 0.9497913,
                    count_scale: 2.4229565,
                },
            ],
        },
    ]
}
