//! Emulsion scales fitted to each stock's datasheet.
//!
//! Written by `soup calibrate > src/calibrated.rs`; don't edit by hand.

use crate::stock::{Calibration, LayerCalibration};

pub fn all() -> Vec<Calibration> {
    vec![
        Calibration {
            stock: "portra160",
            size_scale: 0.5734,
            layers: vec![
                LayerCalibration {
                    sensitivity: 1.04419,
                    dmax_scale: 0.83141,
                    count_scale: 38.11422,
                },
                LayerCalibration {
                    sensitivity: 1.0,
                    dmax_scale: 0.86704,
                    count_scale: 40.09853,
                },
                LayerCalibration {
                    sensitivity: 0.91033,
                    dmax_scale: 0.97107,
                    count_scale: 18.96262,
                },
            ],
        },
        Calibration {
            stock: "portra400",
            size_scale: 0.89952,
            layers: vec![
                LayerCalibration {
                    sensitivity: 1.00209,
                    dmax_scale: 0.88305,
                    count_scale: 24.30285,
                },
                LayerCalibration {
                    sensitivity: 1.0,
                    dmax_scale: 0.88626,
                    count_scale: 24.13786,
                },
                LayerCalibration {
                    sensitivity: 0.87649,
                    dmax_scale: 1.04111,
                    count_scale: 12.5709,
                },
            ],
        },
        Calibration {
            stock: "portra800",
            size_scale: 1.29774,
            layers: vec![
                LayerCalibration {
                    sensitivity: 1.00195,
                    dmax_scale: 0.8346,
                    count_scale: 13.19869,
                },
                LayerCalibration {
                    sensitivity: 1.0,
                    dmax_scale: 0.8374,
                    count_scale: 13.09745,
                },
                LayerCalibration {
                    sensitivity: 0.87267,
                    dmax_scale: 0.99097,
                    count_scale: 6.89204,
                },
            ],
        },
        Calibration {
            stock: "ektar100",
            size_scale: 0.47217,
            layers: vec![
                LayerCalibration {
                    sensitivity: 1.01685,
                    dmax_scale: 0.90025,
                    count_scale: 51.14109,
                },
                LayerCalibration {
                    sensitivity: 1.0,
                    dmax_scale: 0.91901,
                    count_scale: 52.11158,
                },
                LayerCalibration {
                    sensitivity: 0.89562,
                    dmax_scale: 1.05356,
                    count_scale: 25.35934,
                },
            ],
        },
        Calibration {
            stock: "gold200",
            size_scale: 0.6783,
            layers: vec![
                LayerCalibration {
                    sensitivity: 1.02158,
                    dmax_scale: 0.8499,
                    count_scale: 13.77899,
                },
                LayerCalibration {
                    sensitivity: 1.0,
                    dmax_scale: 0.88544,
                    count_scale: 14.52058,
                },
                LayerCalibration {
                    sensitivity: 0.94038,
                    dmax_scale: 0.94758,
                    count_scale: 6.70938,
                },
            ],
        },
        Calibration {
            stock: "ultramax400",
            size_scale: 0.97158,
            layers: vec![
                LayerCalibration {
                    sensitivity: 1.05705,
                    dmax_scale: 0.80136,
                    count_scale: 11.37805,
                },
                LayerCalibration {
                    sensitivity: 1.0,
                    dmax_scale: 0.85011,
                    count_scale: 13.03617,
                },
                LayerCalibration {
                    sensitivity: 0.94868,
                    dmax_scale: 0.91509,
                    count_scale: 5.8489,
                },
            ],
        },
        Calibration {
            stock: "vision3-50d",
            size_scale: 0.31229,
            layers: vec![
                LayerCalibration {
                    sensitivity: 1.20178,
                    dmax_scale: 0.7661,
                    count_scale: 19.42611,
                },
                LayerCalibration {
                    sensitivity: 1.0,
                    dmax_scale: 0.93991,
                    count_scale: 28.6776,
                },
                LayerCalibration {
                    sensitivity: 1.02801,
                    dmax_scale: 0.91087,
                    count_scale: 8.08317,
                },
            ],
        },
        Calibration {
            stock: "vision3-250d",
            size_scale: 0.70585,
            layers: vec![
                LayerCalibration {
                    sensitivity: 1.1746,
                    dmax_scale: 0.75779,
                    count_scale: 13.87006,
                },
                LayerCalibration {
                    sensitivity: 1.0,
                    dmax_scale: 0.90298,
                    count_scale: 13.07364,
                },
                LayerCalibration {
                    sensitivity: 1.01307,
                    dmax_scale: 0.87411,
                    count_scale: 2.78035,
                },
            ],
        },
        Calibration {
            stock: "vision3-200t",
            size_scale: 0.62876,
            layers: vec![
                LayerCalibration {
                    sensitivity: 1.18551,
                    dmax_scale: 0.75787,
                    count_scale: 14.40043,
                },
                LayerCalibration {
                    sensitivity: 1.0,
                    dmax_scale: 0.91193,
                    count_scale: 12.87403,
                },
                LayerCalibration {
                    sensitivity: 1.0331,
                    dmax_scale: 0.86544,
                    count_scale: 2.03991,
                },
            ],
        },
        Calibration {
            stock: "vision3-500t",
            size_scale: 1.00266,
            layers: vec![
                LayerCalibration {
                    sensitivity: 1.17558,
                    dmax_scale: 0.74935,
                    count_scale: 9.27679,
                },
                LayerCalibration {
                    sensitivity: 1.0,
                    dmax_scale: 0.89443,
                    count_scale: 10.18368,
                },
                LayerCalibration {
                    sensitivity: 1.00415,
                    dmax_scale: 0.8744,
                    count_scale: 1.35027,
                },
            ],
        },
        Calibration {
            stock: "cinestill50d",
            size_scale: 0.31229,
            layers: vec![
                LayerCalibration {
                    sensitivity: 1.20178,
                    dmax_scale: 0.7661,
                    count_scale: 19.42611,
                },
                LayerCalibration {
                    sensitivity: 1.0,
                    dmax_scale: 0.93991,
                    count_scale: 28.6776,
                },
                LayerCalibration {
                    sensitivity: 1.02801,
                    dmax_scale: 0.91087,
                    count_scale: 8.08317,
                },
            ],
        },
        Calibration {
            stock: "cinestill400d",
            size_scale: 0.68973,
            layers: vec![
                LayerCalibration {
                    sensitivity: 1.19264,
                    dmax_scale: 0.79118,
                    count_scale: 14.86499,
                },
                LayerCalibration {
                    sensitivity: 1.0,
                    dmax_scale: 0.95579,
                    count_scale: 14.00758,
                },
                LayerCalibration {
                    sensitivity: 1.01892,
                    dmax_scale: 0.92353,
                    count_scale: 3.04879,
                },
            ],
        },
        Calibration {
            stock: "cinestill800t",
            size_scale: 0.97693,
            layers: vec![
                LayerCalibration {
                    sensitivity: 1.18578,
                    dmax_scale: 0.78183,
                    count_scale: 9.86032,
                },
                LayerCalibration {
                    sensitivity: 1.0,
                    dmax_scale: 0.94659,
                    count_scale: 11.17174,
                },
                LayerCalibration {
                    sensitivity: 1.00843,
                    dmax_scale: 0.92419,
                    count_scale: 1.47294,
                },
            ],
        },
        Calibration {
            stock: "c200",
            size_scale: 0.64063,
            layers: vec![
                LayerCalibration {
                    sensitivity: 1.11733,
                    dmax_scale: 0.89151,
                    count_scale: 28.12492,
                },
                LayerCalibration {
                    sensitivity: 1.0,
                    dmax_scale: 1.00591,
                    count_scale: 34.3389,
                },
                LayerCalibration {
                    sensitivity: 0.96324,
                    dmax_scale: 1.0608,
                    count_scale: 14.64331,
                },
            ],
        },
        Calibration {
            stock: "superia400",
            size_scale: 0.89945,
            layers: vec![
                LayerCalibration {
                    sensitivity: 1.08725,
                    dmax_scale: 0.92333,
                    count_scale: 30.29433,
                },
                LayerCalibration {
                    sensitivity: 1.0,
                    dmax_scale: 1.02091,
                    count_scale: 35.29432,
                },
                LayerCalibration {
                    sensitivity: 0.97574,
                    dmax_scale: 1.05197,
                    count_scale: 14.60093,
                },
            ],
        },
        Calibration {
            stock: "pro160ns",
            size_scale: 0.56907,
            layers: vec![
                LayerCalibration {
                    sensitivity: 0.89921,
                    dmax_scale: 0.99936,
                    count_scale: 69.30237,
                },
                LayerCalibration {
                    sensitivity: 1.0,
                    dmax_scale: 0.88181,
                    count_scale: 56.6677,
                },
                LayerCalibration {
                    sensitivity: 1.00146,
                    dmax_scale: 0.8785,
                    count_scale: 22.24556,
                },
            ],
        },
        Calibration {
            stock: "pro400h",
            size_scale: 0.89509755,
            layers: vec![
                LayerCalibration {
                    sensitivity: 0.9063596,
                    dmax_scale: 1.004796,
                    count_scale: 39.23176,
                },
                LayerCalibration {
                    sensitivity: 1.0,
                    dmax_scale: 0.9040737,
                    count_scale: 32.8054,
                },
                LayerCalibration {
                    sensitivity: 0.98372436,
                    dmax_scale: 0.9185698,
                    count_scale: 13.244385,
                },
            ],
        },
        Calibration {
            stock: "superia1600",
            size_scale: 1.71552,
            layers: vec![
                LayerCalibration {
                    sensitivity: 1.03709,
                    dmax_scale: 1.10276,
                    count_scale: 13.09684,
                },
                LayerCalibration {
                    sensitivity: 1.0,
                    dmax_scale: 1.15751,
                    count_scale: 14.00328,
                },
                LayerCalibration {
                    sensitivity: 0.94985,
                    dmax_scale: 1.24158,
                    count_scale: 6.31135,
                },
            ],
        },
        Calibration {
            stock: "phoenix200",
            size_scale: 0.59966,
            layers: vec![
                LayerCalibration {
                    sensitivity: 1.00252,
                    dmax_scale: 1.52159,
                    count_scale: 8.08032,
                },
                LayerCalibration {
                    sensitivity: 1.0,
                    dmax_scale: 1.52872,
                    count_scale: 8.50214,
                },
                LayerCalibration {
                    sensitivity: 1.00252,
                    dmax_scale: 1.52159,
                    count_scale: 3.27002,
                },
            ],
        },
        Calibration {
            stock: "trix400",
            size_scale: 0.78642,
            layers: vec![LayerCalibration {
                sensitivity: 1.0,
                dmax_scale: 0.94045,
                count_scale: 2.61795,
            }],
        },
        Calibration {
            stock: "tmax100",
            size_scale: 0.63038,
            layers: vec![LayerCalibration {
                sensitivity: 1.0,
                dmax_scale: 0.76182,
                count_scale: 5.09432,
            }],
        },
        Calibration {
            stock: "tmax400",
            size_scale: 1.24484,
            layers: vec![LayerCalibration {
                sensitivity: 1.0,
                dmax_scale: 0.79263,
                count_scale: 3.53482,
            }],
        },
        Calibration {
            stock: "tmax3200",
            size_scale: 1.77154,
            layers: vec![LayerCalibration {
                sensitivity: 1.0,
                dmax_scale: 0.77719,
                count_scale: 1.05058,
            }],
        },
        Calibration {
            stock: "doublex",
            size_scale: 0.59464,
            layers: vec![LayerCalibration {
                sensitivity: 1.0,
                dmax_scale: 1.09676,
                count_scale: 4.72772,
            }],
        },
        Calibration {
            stock: "hp5",
            size_scale: 0.76372,
            layers: vec![LayerCalibration {
                sensitivity: 1.0,
                dmax_scale: 1.0379,
                count_scale: 3.35807,
            }],
        },
        Calibration {
            stock: "fp4",
            size_scale: 0.42701,
            layers: vec![LayerCalibration {
                sensitivity: 1.0,
                dmax_scale: 1.03782,
                count_scale: 7.14923,
            }],
        },
        Calibration {
            stock: "panf50",
            size_scale: 0.26024,
            layers: vec![LayerCalibration {
                sensitivity: 1.0,
                dmax_scale: 1.16296,
                count_scale: 28.63174,
            }],
        },
        Calibration {
            stock: "delta100",
            size_scale: 0.61136,
            layers: vec![LayerCalibration {
                sensitivity: 1.0,
                dmax_scale: 0.84023,
                count_scale: 6.01064,
            }],
        },
        Calibration {
            stock: "delta400",
            size_scale: 1.22273,
            layers: vec![LayerCalibration {
                sensitivity: 1.0,
                dmax_scale: 0.84023,
                count_scale: 3.19443,
            }],
        },
        Calibration {
            stock: "delta3200",
            size_scale: 1.97983,
            layers: vec![LayerCalibration {
                sensitivity: 1.0,
                dmax_scale: 0.77732,
                count_scale: 0.8509,
            }],
        },
        Calibration {
            stock: "fomapan100",
            size_scale: 0.36411,
            layers: vec![LayerCalibration {
                sensitivity: 1.0,
                dmax_scale: 1.20446,
                count_scale: 6.00021,
            }],
        },
        Calibration {
            stock: "fomapan400",
            size_scale: 0.75204,
            layers: vec![LayerCalibration {
                sensitivity: 1.0,
                dmax_scale: 1.09685,
                count_scale: 2.99897,
            }],
        },
        Calibration {
            stock: "sodium500t",
            size_scale: 0.95764,
            layers: vec![
                LayerCalibration {
                    sensitivity: 0.99923,
                    dmax_scale: 1.00055,
                    count_scale: 12.72464,
                },
                LayerCalibration {
                    sensitivity: 1.0,
                    dmax_scale: 1.0026,
                    count_scale: 13.13757,
                },
                LayerCalibration {
                    sensitivity: 0.99923,
                    dmax_scale: 1.00055,
                    count_scale: 7.70043,
                },
            ],
        },
        Calibration {
            stock: "meadow200",
            size_scale: 0.60242,
            layers: vec![
                LayerCalibration {
                    sensitivity: 1.00102,
                    dmax_scale: 1.01077,
                    count_scale: 25.18228,
                },
                LayerCalibration {
                    sensitivity: 1.0,
                    dmax_scale: 1.01266,
                    count_scale: 25.00717,
                },
                LayerCalibration {
                    sensitivity: 1.00102,
                    dmax_scale: 1.01077,
                    count_scale: 14.89822,
                },
            ],
        },
        Calibration {
            stock: "slate400",
            size_scale: 0.76372,
            layers: vec![LayerCalibration {
                sensitivity: 1.0,
                dmax_scale: 1.0379,
                count_scale: 3.35807,
            }],
        },
    ]
}
