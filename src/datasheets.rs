//! What each stock's manufacturer publishes, or what we chose for an
//! invented stock.
//!
//! Speeds, contrasts, granularities and spectral peaks of real films come
//! from their technical data sheets; each stock's comment names its sheet
//! and says which values are estimates. `soup calibrate` fits the emulsions
//! to these numbers. Names like Portra and Tri-X are the manufacturers'
//! trademarks: these are simulations modelled on the published data, not
//! the films themselves.

use crate::spectral::Lobe;
use crate::stock::{Adjacency, Halation, Kind, Mask};

pub struct Datasheet {
    /// The name used on the command line.
    pub name: &'static str,
    pub description: &'static str,
    pub kind: Kind,
    /// The film's speed as its datasheet measures it. soup calibrates the
    /// emulsions to this.
    pub iso: f32,
    /// The speed the camera meters for. It differs from `iso` when a film is
    /// rated faster than it measures, as Kodak and Ilford sell their ISO
    /// 800–1000 films for EI 3200, or slower, as Kodak rates Vision3 500T.
    pub exposure_index: f32,
    /// Colour temperature of the light the film is balanced for.
    pub balance_kelvin: f32,
    /// One entry per colour record: red, green and blue for colour
    /// negatives, a single one for black and white.
    pub layers: &'static [LayerSheet],
    /// The emulsions coated in every layer, before calibration scales
    /// them.
    pub structure: &'static [EmulsionShape],
    pub halation: Halation,
    pub adjacency: Adjacency,
    /// Gaussian radius of one crystal's dye cloud or silver clump, as a
    /// multiple of its diameter. Only the grain microscope uses it.
    pub dye_cloud_ratio: f32,
    /// The spatial frequency, in cycles per millimetre, at which light
    /// scattering in the emulsion halves the modulation of a pattern, for
    /// the red-, green- and blue-sensitive layers. Black-and-white film
    /// uses the first.
    pub scatter_half_cycles_per_mm: [f32; 3],
    /// Density the scanner reads in each channel (row) from each dye
    /// (column), after the orange mask.
    pub dye_crosstalk: [[f32; 3]; 3],
    /// Density of base, fog and orange mask in each scanner channel.
    pub base_density: [f32; 3],
    /// Whether the couplers are coloured to mask the dyes. The paper print
    /// builds the negative's spectral density from it.
    pub mask: Mask,
}

pub struct LayerSheet {
    pub name: &'static str,
    /// Slope of the characteristic curve in density per decade of
    /// exposure: around middle grey for colour negatives, and the average
    /// gradient (G-bar, close to Kodak's contrast index) for black and
    /// white in the developer the sheet recommends.
    pub gamma: f32,
    /// Diffuse RMS granularity times 1000, at a net density of 1.0 through
    /// a 48 µm aperture.
    pub rms_granularity: f32,
    pub sensitivity: &'static [Lobe],
}

/// One emulsion of a layer, before calibration. Diameters are multiplied
/// by the stock's size scale, counts by the layer's count scale, and so on.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EmulsionShape {
    pub diameter_um: f32,
    /// Standard deviation of ln(diameter).
    pub size_spread: f32,
    pub crystals_per_um2: f32,
    pub sensitivity: f32,
    pub dmax: f32,
}

// ---------------------------------------------------------------------------
// Emulsion structures

/// A fast, a medium and a slow emulsion, three to four stops apart, as most
/// colour negatives coat each layer. Their sensitivities, size spreads and
/// dye were fitted to the sheets' curves for Portra 400 and Vision3 500T by
/// `soup fit --stock portra400`: a short toe, then a straight line to more
/// than seven stops over middle grey.
const COLOUR_NEGATIVE: &[EmulsionShape] = &[
    EmulsionShape {
        diameter_um: 1.25,
        size_spread: 0.46,
        crystals_per_um2: 0.7,
        sensitivity: 1.0,
        dmax: 0.5,
    },
    EmulsionShape {
        diameter_um: 0.8,
        size_spread: 0.45,
        crystals_per_um2: 1.9,
        sensitivity: 0.244,
        dmax: 0.527,
    },
    EmulsionShape {
        diameter_um: 0.52,
        size_spread: 0.5,
        crystals_per_um2: 4.0,
        sensitivity: 0.0302,
        dmax: 0.71,
    },
];

/// Three emulsions close together, so the curve shoulders about four stops
/// over middle grey, like Gold, UltraMax and Superia. None of these stocks'
/// curves has been traced, so this structure is set by hand.
const COLOUR_NEGATIVE_SHORT: &[EmulsionShape] = &[
    EmulsionShape {
        diameter_um: 1.25,
        size_spread: 0.42,
        crystals_per_um2: 0.7,
        sensitivity: 1.0,
        dmax: 0.5,
    },
    EmulsionShape {
        diameter_um: 0.8,
        size_spread: 0.42,
        crystals_per_um2: 1.9,
        sensitivity: 0.4,
        dmax: 0.55,
    },
    EmulsionShape {
        diameter_um: 0.52,
        size_spread: 0.42,
        crystals_per_um2: 4.0,
        sensitivity: 0.16,
        dmax: 0.55,
    },
];

/// Two emulsions close together, for a contrasty film with about five
/// stops of straight line and a hard shoulder, like Harman Phoenix.
const COLOUR_NEGATIVE_CONTRASTY: &[EmulsionShape] = &[
    EmulsionShape {
        diameter_um: 1.25,
        size_spread: 0.35,
        crystals_per_um2: 0.7,
        sensitivity: 1.0,
        dmax: 0.6,
    },
    EmulsionShape {
        diameter_um: 0.8,
        size_spread: 0.35,
        crystals_per_um2: 1.9,
        sensitivity: 0.45,
        dmax: 0.7,
    },
];

/// Black-and-white film with conventional, roughly cubic crystals of
/// widely varying size, which gives a long toe. Fitted to the Tri-X sheet's
/// curves by `soup fit --stock trix400`.
const SILVER_CUBIC: &[EmulsionShape] = &[
    EmulsionShape {
        diameter_um: 1.35,
        size_spread: 0.41,
        crystals_per_um2: 0.8,
        sensitivity: 1.0,
        dmax: 0.61,
    },
    EmulsionShape {
        diameter_um: 0.85,
        size_spread: 0.445,
        crystals_per_um2: 2.0,
        sensitivity: 0.311,
        dmax: 0.662,
    },
    EmulsionShape {
        diameter_um: 0.55,
        size_spread: 0.49,
        crystals_per_um2: 4.0,
        sensitivity: 0.0596,
        dmax: 0.78,
    },
];

/// Black-and-white film with flat tabular crystals (Kodak T-Max, Ilford
/// Delta). They are more even in size, which gives a shorter toe and a
/// straighter curve. Fitted to the T-Max 100 sheet's curves by
/// `soup fit --stock tmax100`.
const SILVER_TABULAR: &[EmulsionShape] = &[
    EmulsionShape {
        diameter_um: 1.3,
        size_spread: 0.375,
        crystals_per_um2: 0.8,
        sensitivity: 1.0,
        dmax: 0.6,
    },
    EmulsionShape {
        diameter_um: 0.85,
        size_spread: 0.46,
        crystals_per_um2: 2.0,
        sensitivity: 0.334,
        dmax: 0.662,
    },
    EmulsionShape {
        diameter_um: 0.55,
        size_spread: 0.4,
        crystals_per_um2: 4.0,
        sensitivity: 0.0861,
        dmax: 0.78,
    },
];

// ---------------------------------------------------------------------------
// Halation

const NO_GLOW: [[f32; 3]; 3] = [[0.0; 3]; 3];

/// No anti-halation layer at all, as on CineStill (motion picture film with
/// its rem-jet backing removed): a strong red glow round every light, with
/// a little orange where it reaches the green layer.
const NO_ANTI_HALATION: Halation = Halation {
    near_um: 90.0,
    far_um: 320.0,
    near: [[0.050, 0.010, 0.0], [0.010, 0.004, 0.0], [0.0, 0.0, 0.0]],
    far: [[0.070, 0.014, 0.0], [0.012, 0.004, 0.0], [0.0, 0.0, 0.0]],
};

/// The dyed anti-halation layer of still colour negatives, which leaves a
/// faint red glow only round the brightest lights.
const ANTI_HALATION_LAYER: Halation = Halation {
    near_um: 60.0,
    far_um: 250.0,
    near: [[0.006, 0.001, 0.0], [0.001, 0.001, 0.0], [0.0, 0.0, 0.0]],
    far: NO_GLOW,
};

/// Motion picture film with its rem-jet backing intact, which absorbs
/// nearly all the light that reaches the base.
const REM_JET: Halation = Halation {
    near_um: 60.0,
    far_um: 250.0,
    near: [[0.002, 0.0, 0.0], [0.0, 0.0, 0.0], [0.0, 0.0, 0.0]],
    far: NO_GLOW,
};

/// Harman Phoenix's "limited" anti-halation in the base: a clear glow, a
/// little weaker than none at all.
const LIMITED_ANTI_HALATION: Halation = Halation {
    near_um: 80.0,
    far_um: 280.0,
    near: [[0.030, 0.008, 0.0], [0.008, 0.004, 0.0], [0.0, 0.0, 0.0]],
    far: [[0.040, 0.010, 0.0], [0.008, 0.003, 0.0], [0.0, 0.0, 0.0]],
};

/// The grey base or dyed backing of black-and-white film.
const SILVER_BACKING: Halation = Halation {
    near_um: 70.0,
    far_um: 260.0,
    near: [[0.010, 0.0, 0.0], [0.0, 0.0, 0.0], [0.0, 0.0, 0.0]],
    far: [[0.006, 0.0, 0.0], [0.0, 0.0, 0.0], [0.0, 0.0, 0.0]],
};

// ---------------------------------------------------------------------------
// Development effects

// Datasheets describe saturation only in words, so these three strengths
// are estimates. The diagonal sharpens edges; the rest, where one layer's
// development slows another's, separates colours.

/// Strong inter-image effects, for the films sold on vivid colour (Ektar,
/// Gold, UltraMax) and for sodium500t.
const STRONG_INTERIMAGE: Adjacency = Adjacency {
    diffusion_um: 60.0,
    inhibition: [[0.16, 0.06, 0.03], [0.05, 0.16, 0.05], [0.03, 0.06, 0.16]],
};

/// Gentle inter-image effects, for the films sold on natural skin and soft
/// colour (Portra, Fujifilm Pro, Vision3).
const GENTLE_INTERIMAGE: Adjacency = Adjacency {
    diffusion_um: 50.0,
    inhibition: [[0.12, 0.03, 0.01], [0.03, 0.12, 0.03], [0.01, 0.03, 0.12]],
};

/// Moderate inter-image effects, as in most still colour negatives.
const MODERATE_INTERIMAGE: Adjacency = Adjacency {
    diffusion_um: 50.0,
    inhibition: [[0.12, 0.05, 0.02], [0.04, 0.12, 0.04], [0.02, 0.05, 0.12]],
};

/// Developer exhaustion at edges in black-and-white film.
const SILVER_ADJACENCY: Adjacency = Adjacency {
    diffusion_um: 45.0,
    inhibition: [[0.22, 0.0, 0.0], [0.0, 0.0, 0.0], [0.0, 0.0, 0.0]],
};

// ---------------------------------------------------------------------------
// Scanning

const MASKED_CROSSTALK: [[f32; 3]; 3] = [[1.00, 0.06, 0.01], [0.07, 1.00, 0.05], [0.02, 0.09, 1.00]];
/// Dyes with no masking couplers to cancel their unwanted absorptions, as
/// on Harman Phoenix: muddier, less saturated colour from the scanner.
const UNMASKED_CROSSTALK: [[f32; 3]; 3] = [[1.00, 0.15, 0.05], [0.20, 1.00, 0.15], [0.05, 0.25, 1.00]];
const NO_CROSSTALK: [[f32; 3]; 3] = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];

// ---------------------------------------------------------------------------
// Building blocks for the stocks below

const fn lobe(peak_nm: f32, width_nm: f32, weight: f32) -> Lobe {
    Lobe {
        peak_nm,
        width_nm,
        weight,
    }
}

const fn red(gamma: f32, rms_granularity: f32, sensitivity: &'static [Lobe]) -> LayerSheet {
    LayerSheet {
        name: "red-sensitive (cyan dye)",
        gamma,
        rms_granularity,
        sensitivity,
    }
}

const fn green(gamma: f32, rms_granularity: f32, sensitivity: &'static [Lobe]) -> LayerSheet {
    LayerSheet {
        name: "green-sensitive (magenta dye)",
        gamma,
        rms_granularity,
        sensitivity,
    }
}

const fn blue(gamma: f32, rms_granularity: f32, sensitivity: &'static [Lobe]) -> LayerSheet {
    LayerSheet {
        name: "blue-sensitive (yellow dye)",
        gamma,
        rms_granularity,
        sensitivity,
    }
}

const fn silver(gamma: f32, rms_granularity: f32, sensitivity: &'static [Lobe]) -> LayerSheet {
    LayerSheet {
        name: "panchromatic (silver)",
        gamma,
        rms_granularity,
        sensitivity,
    }
}

/// The negative lobe Fujifilm's fourth, cyan-sensitive layer puts in the
/// red record: it releases inhibitors where it is exposed, which slows the
/// red layer's development in proportion to the blue-green light it saw
/// (Kume et al., Fujifilm, IS&T PICS 1999). Its strength isn't published;
/// 0.3 of the red peak is an estimate.
const FOURTH_LAYER: Lobe = lobe(522.0, 70.0, -0.3);

// The sources below give spectral sensitivities as curves. Each lobe is a
// Gaussian over the band where a layer is within half its peak; where a
// sheet shows a side lobe (Kodak's magenta layers have one at 400 nm), it
// gets a lobe of its own. Kodak and Fujifilm plot equal-energy sensitivity.
// Ilford and Foma plot wedge spectrograms under 2850 K tungsten, which we
// divided by a 2850 K black body; those are the least certain curves here.
//
// Kodak's still films publish a Print Grain Index, not RMS granularity.
// Their RMS values below are estimates: the 4x6 PGI divided by 8, which
// puts Portra 400 near Fujifilm's 400-speed films (RMS 4). Where a sheet
// gives one granularity for the whole film, it is used for the red and
// green layers and the blue layer gets 1.6 times it, the ratio Vision3's
// per-layer measurements show.
//
// `scatter_half_cycles_per_mm` comes from each sheet's MTF: the frequency at
// which the green layer's response is 50%, used for all three layers. Where
// no MTF is published it is estimated from resolving power or similar
// films. For the four stocks whose MTF curves are traced in
// `src/reference.rs` it is, for each layer, the value at which `soup
// validate` shows the model's whole curve closest to the sheet's.

// ---------------------------------------------------------------------------
// Stocks

/// Every stock soup knows, in the order `soup stocks` lists them.
pub const ALL: &[Datasheet] = &[
    PORTRA_160,
    PORTRA_400,
    PORTRA_800,
    EKTAR_100,
    GOLD_200,
    ULTRAMAX_400,
    VISION3_50D,
    VISION3_250D,
    VISION3_200T,
    VISION3_500T,
    CINESTILL_50D,
    CINESTILL_400D,
    CINESTILL_800T,
    FUJICOLOR_C200,
    SUPERIA_400,
    PRO_160NS,
    PRO_400H,
    SUPERIA_1600,
    PHOENIX_200,
    TRI_X_400,
    TMAX_100,
    TMAX_400,
    TMAX_P3200,
    DOUBLE_X,
    HP5_PLUS,
    FP4_PLUS,
    PAN_F_PLUS,
    DELTA_100,
    DELTA_400,
    DELTA_3200,
    FOMAPAN_100,
    FOMAPAN_400,
    SODIUM_500T,
    MEADOW_200,
    SLATE_400,
];

// Kodak still colour negatives -----------------------------------------------

/// Kodak E-4051 (2016). Slopes, D-min, spectral bands and MTF read from
/// the sheet's curves; RMS estimated from PGI 28.
const PORTRA_160: Datasheet = Datasheet {
    name: "portra160",
    description: "Kodak Portra 160: daylight colour negative, very fine grain, soft contrast for skin",
    kind: Kind::ColourNegative,
    iso: 160.0,
    exposure_index: 160.0,
    balance_kelvin: 5500.0,
    layers: &[
        red(0.52, 3.5, &[lobe(619.0, 46.0, 1.0)]),
        green(0.54, 3.5, &[lobe(548.0, 51.0, 1.0), lobe(400.0, 40.0, 0.16)]),
        blue(0.60, 5.6, &[lobe(437.0, 83.0, 1.0)]),
    ],
    structure: COLOUR_NEGATIVE,
    halation: ANTI_HALATION_LAYER,
    adjacency: GENTLE_INTERIMAGE,
    dye_cloud_ratio: 1.4,
    scatter_half_cycles_per_mm: [65.0; 3],
    dye_crosstalk: MASKED_CROSSTALK,
    base_density: [0.22, 0.64, 0.85],
    mask: Mask::Orange,
};

/// Kodak E-4050 (2016). RMS estimated from PGI 37.
const PORTRA_400: Datasheet = Datasheet {
    name: "portra400",
    description: "Kodak Portra 400: daylight colour negative, fine grain, soft contrast, huge overexposure latitude",
    kind: Kind::ColourNegative,
    iso: 400.0,
    exposure_index: 400.0,
    balance_kelvin: 5500.0,
    layers: &[
        red(0.55, 4.6, &[lobe(637.0, 51.0, 1.0)]),
        green(0.55, 4.6, &[lobe(550.0, 55.0, 1.0), lobe(404.0, 40.0, 0.10)]),
        blue(0.64, 7.4, &[lobe(436.0, 87.0, 1.0)]),
    ],
    structure: COLOUR_NEGATIVE,
    halation: ANTI_HALATION_LAYER,
    adjacency: GENTLE_INTERIMAGE,
    dye_cloud_ratio: 1.5,
    scatter_half_cycles_per_mm: [38.0, 58.0, 64.0],
    dye_crosstalk: MASKED_CROSSTALK,
    base_density: [0.22, 0.65, 0.87],
    mask: Mask::Orange,
};

/// Kodak E-4040 (2016). RMS estimated from PGI 48.
const PORTRA_800: Datasheet = Datasheet {
    name: "portra800",
    description: "Kodak Portra 800: daylight colour negative for low light, visible grain, soft contrast",
    kind: Kind::ColourNegative,
    iso: 800.0,
    exposure_index: 800.0,
    balance_kelvin: 5500.0,
    layers: &[
        red(0.52, 6.0, &[lobe(642.0, 45.0, 1.0)]),
        green(0.52, 6.0, &[lobe(550.0, 54.0, 1.0), lobe(405.0, 40.0, 0.10)]),
        blue(0.61, 9.6, &[lobe(438.0, 86.0, 1.0)]),
    ],
    structure: COLOUR_NEGATIVE,
    halation: ANTI_HALATION_LAYER,
    adjacency: GENTLE_INTERIMAGE,
    dye_cloud_ratio: 1.6,
    scatter_half_cycles_per_mm: [56.0; 3],
    dye_crosstalk: MASKED_CROSSTALK,
    base_density: [0.31, 0.71, 1.02],
    mask: Mask::Orange,
};

/// Kodak E-4046 (2016). RMS estimated from PGI under 25.
const EKTAR_100: Datasheet = Datasheet {
    name: "ektar100",
    description: "Kodak Ektar 100: daylight colour negative, finest grain, vivid saturated colour",
    kind: Kind::ColourNegative,
    iso: 100.0,
    exposure_index: 100.0,
    balance_kelvin: 5500.0,
    layers: &[
        red(0.58, 3.0, &[lobe(635.0, 60.0, 1.0)]),
        green(0.59, 3.0, &[lobe(547.0, 59.0, 1.0), lobe(405.0, 40.0, 0.11)]),
        blue(0.67, 4.8, &[lobe(438.0, 82.0, 1.0)]),
    ],
    structure: COLOUR_NEGATIVE_SHORT,
    halation: ANTI_HALATION_LAYER,
    adjacency: STRONG_INTERIMAGE,
    dye_cloud_ratio: 1.4,
    scatter_half_cycles_per_mm: [54.0; 3],
    dye_crosstalk: MASKED_CROSSTALK,
    base_density: [0.21, 0.64, 0.85],
    mask: Mask::Orange,
};

/// Kodak E-7022 (2016). No MTF published. RMS estimated from PGI 44.
const GOLD_200: Datasheet = Datasheet {
    name: "gold200",
    description: "Kodak Gold 200: daylight consumer colour negative, warm saturated colour, shoulders early",
    kind: Kind::ColourNegative,
    iso: 200.0,
    exposure_index: 200.0,
    balance_kelvin: 5500.0,
    layers: &[
        red(0.55, 5.5, &[lobe(648.0, 33.0, 1.0)]),
        green(0.57, 5.5, &[lobe(547.0, 44.0, 1.0), lobe(404.0, 40.0, 0.10)]),
        blue(0.61, 8.8, &[lobe(441.0, 77.0, 1.0)]),
    ],
    structure: COLOUR_NEGATIVE_SHORT,
    halation: ANTI_HALATION_LAYER,
    adjacency: STRONG_INTERIMAGE,
    dye_cloud_ratio: 1.5,
    scatter_half_cycles_per_mm: [50.0; 3],
    dye_crosstalk: MASKED_CROSSTALK,
    base_density: [0.25, 0.66, 0.96],
    mask: Mask::Orange,
};

/// Kodak E-7023 (2016). No MTF published. RMS estimated from PGI 46.
const ULTRAMAX_400: Datasheet = Datasheet {
    name: "ultramax400",
    description: "Kodak UltraMax 400: daylight consumer colour negative, bright vivid colour, visible grain",
    kind: Kind::ColourNegative,
    iso: 400.0,
    exposure_index: 400.0,
    balance_kelvin: 5500.0,
    layers: &[
        red(0.52, 5.75, &[lobe(647.0, 37.0, 1.0)]),
        green(0.55, 5.75, &[lobe(550.0, 52.0, 1.0), lobe(404.0, 40.0, 0.10)]),
        blue(0.59, 9.2, &[lobe(437.0, 85.0, 1.0)]),
    ],
    structure: COLOUR_NEGATIVE_SHORT,
    halation: ANTI_HALATION_LAYER,
    adjacency: STRONG_INTERIMAGE,
    dye_cloud_ratio: 1.6,
    scatter_half_cycles_per_mm: [50.0; 3],
    dye_crosstalk: MASKED_CROSSTALK,
    base_density: [0.29, 0.69, 0.98],
    mask: Mask::Orange,
};

// Kodak Vision3 motion picture negatives, rem-jet intact ----------------------
//
// Vision3 sheets plot granularity per layer, so all three RMS values are
// read from the sheets.

/// Kodak H-1-5203 (2015).
const VISION3_50D: Datasheet = Datasheet {
    name: "vision3-50d",
    description: "Kodak Vision3 50D 5203: daylight motion picture negative, finest grain, low contrast",
    kind: Kind::ColourNegative,
    iso: 50.0,
    exposure_index: 50.0,
    balance_kelvin: 5500.0,
    layers: VISION3_50D_LAYERS,
    structure: COLOUR_NEGATIVE,
    halation: REM_JET,
    adjacency: GENTLE_INTERIMAGE,
    dye_cloud_ratio: 1.4,
    scatter_half_cycles_per_mm: [44.0; 3],
    dye_crosstalk: MASKED_CROSSTALK,
    base_density: [0.17, 0.58, 0.85],
    mask: Mask::Orange,
};
const VISION3_50D_LAYERS: &[LayerSheet] = &[
    red(0.485, 4.6, &[lobe(636.0, 55.0, 1.0)]),
    green(0.58, 4.4, &[lobe(548.0, 45.0, 1.0)]),
    blue(0.565, 8.3, &[lobe(441.0, 74.0, 1.0)]),
];

/// Kodak H-1-5207 (2009).
const VISION3_250D: Datasheet = Datasheet {
    name: "vision3-250d",
    description: "Kodak Vision3 250D 5207: daylight motion picture negative, low contrast, long latitude",
    kind: Kind::ColourNegative,
    iso: 250.0,
    exposure_index: 250.0,
    balance_kelvin: 5500.0,
    layers: VISION3_250D_LAYERS,
    structure: COLOUR_NEGATIVE,
    halation: REM_JET,
    adjacency: GENTLE_INTERIMAGE,
    dye_cloud_ratio: 1.5,
    scatter_half_cycles_per_mm: [52.0; 3],
    dye_crosstalk: MASKED_CROSSTALK,
    base_density: [0.18, 0.58, 0.84],
    mask: Mask::Orange,
};
const VISION3_250D_LAYERS: &[LayerSheet] = &[
    red(0.48, 5.4, &[lobe(640.0, 55.0, 1.0)]),
    green(0.56, 6.4, &[lobe(548.0, 53.0, 1.0)]),
    blue(0.545, 13.5, &[lobe(435.0, 88.0, 1.0)]),
];

/// Kodak H-1-5213 (2010).
const VISION3_200T: Datasheet = Datasheet {
    name: "vision3-200t",
    description: "Kodak Vision3 200T 5213: tungsten motion picture negative, low contrast, long latitude",
    kind: Kind::ColourNegative,
    iso: 200.0,
    exposure_index: 200.0,
    balance_kelvin: 3200.0,
    layers: &[
        red(0.48, 5.3, &[lobe(634.0, 57.0, 1.0)]),
        green(0.565, 6.5, &[lobe(551.0, 50.0, 1.0)]),
        blue(0.54, 15.6, &[lobe(436.0, 86.0, 1.0)]),
    ],
    structure: COLOUR_NEGATIVE,
    halation: REM_JET,
    adjacency: GENTLE_INTERIMAGE,
    dye_cloud_ratio: 1.5,
    scatter_half_cycles_per_mm: [56.0; 3],
    dye_crosstalk: MASKED_CROSSTALK,
    base_density: [0.18, 0.58, 0.85],
    mask: Mask::Orange,
};

/// Kodak H-1-5219 (2015). Kodak rates it at an exposure index of 500 and
/// gives no ISO speed. The sheet's curves reach ISO 5800's speed point, 0.15
/// above unexposed film, at about 0.0017 lux-seconds, which is ISO 800: the
/// speed CineStill sells it at.
const VISION3_500T: Datasheet = Datasheet {
    name: "vision3-500t",
    description: "Kodak Vision3 500T 5219: tungsten motion picture negative for night and interiors",
    kind: Kind::ColourNegative,
    iso: 800.0,
    exposure_index: 500.0,
    balance_kelvin: 3200.0,
    layers: VISION3_500T_LAYERS,
    structure: COLOUR_NEGATIVE,
    halation: REM_JET,
    adjacency: GENTLE_INTERIMAGE,
    dye_cloud_ratio: 1.6,
    scatter_half_cycles_per_mm: [56.0, 47.0, 31.0],
    dye_crosstalk: MASKED_CROSSTALK,
    base_density: [0.19, 0.59, 0.84],
    mask: Mask::Orange,
};
const VISION3_500T_LAYERS: &[LayerSheet] = &[
    red(0.475, 6.5, &[lobe(634.0, 67.0, 1.0)]),
    green(0.555, 7.2, &[lobe(550.0, 55.0, 1.0)]),
    blue(0.545, 19.4, &[lobe(430.0, 97.0, 1.0)]),
];

// CineStill: Vision3 with the rem-jet removed, processed in C-41 --------------
//
// Without rem-jet nothing stops light reflecting off the base, hence the
// red halos. CineStill says 800T and 50D are Vision3 emulsions. 400D's
// origin is unconfirmed; it is widely believed to be 250D, which is what
// soup uses. How C-41 instead of ECN-2 changes the curves isn't published,
// so the Vision3 curves are kept.

const CINESTILL_50D: Datasheet = Datasheet {
    name: "cinestill50d",
    description: "CineStill 50D: Vision3 50D without rem-jet, daylight, fine grain, red halos round highlights",
    halation: NO_ANTI_HALATION,
    ..VISION3_50D
};

const CINESTILL_400D: Datasheet = Datasheet {
    name: "cinestill400d",
    description: "CineStill 400D: modelled as Vision3 250D without rem-jet, rated at 400, red halos",
    exposure_index: 400.0,
    halation: NO_ANTI_HALATION,
    ..VISION3_250D
};

const CINESTILL_800T: Datasheet = Datasheet {
    name: "cinestill800t",
    description: "CineStill 800T: Vision3 500T without rem-jet, rated at 800, tungsten, red halos round lights",
    exposure_index: 800.0,
    halation: NO_ANTI_HALATION,
    ..VISION3_500T
};

// Fujifilm colour negatives ---------------------------------------------------

/// Fujifilm AF3-0249E. RMS 4 published; slopes, D-min and bands read from
/// the curves.
const FUJICOLOR_C200: Datasheet = Datasheet {
    name: "c200",
    description: "Fujicolor C200: daylight consumer colour negative, Fuji greens, slightly cool",
    kind: Kind::ColourNegative,
    iso: 200.0,
    exposure_index: 200.0,
    balance_kelvin: 5500.0,
    layers: &[
        red(0.58, 4.0, &[lobe(630.0, 60.0, 1.0)]),
        green(0.65, 4.0, &[lobe(555.0, 60.0, 1.0)]),
        blue(0.68, 6.4, &[lobe(445.0, 80.0, 1.0)]),
    ],
    structure: COLOUR_NEGATIVE_SHORT,
    halation: ANTI_HALATION_LAYER,
    adjacency: MODERATE_INTERIMAGE,
    dye_cloud_ratio: 1.5,
    scatter_half_cycles_per_mm: [60.0; 3],
    dye_crosstalk: MASKED_CROSSTALK,
    base_density: [0.13, 0.43, 0.73],
    mask: Mask::Orange,
};

/// Fujifilm AF3-0217E, the current three-layer version.
const SUPERIA_400: Datasheet = Datasheet {
    name: "superia400",
    description: "Fujicolor Superia X-TRA 400: daylight consumer colour negative, punchy greens, cool",
    kind: Kind::ColourNegative,
    iso: 400.0,
    exposure_index: 400.0,
    balance_kelvin: 5500.0,
    layers: &[
        red(0.60, 4.0, &[lobe(627.0, 55.0, 1.0)]),
        green(0.66, 4.0, &[lobe(557.0, 55.0, 1.0)]),
        blue(0.68, 6.4, &[lobe(450.0, 80.0, 1.0)]),
    ],
    structure: COLOUR_NEGATIVE_SHORT,
    halation: ANTI_HALATION_LAYER,
    adjacency: MODERATE_INTERIMAGE,
    dye_cloud_ratio: 1.5,
    scatter_half_cycles_per_mm: [58.0; 3],
    dye_crosstalk: MASKED_CROSSTALK,
    base_density: [0.13, 0.45, 0.73],
    mask: Mask::Orange,
};

/// Fujifilm 163AR109A (Japanese). RMS 3 published.
const PRO_160NS: Datasheet = Datasheet {
    name: "pro160ns",
    description: "Fujicolor Pro 160NS: daylight portrait colour negative, fourth colour layer, soft and neutral",
    kind: Kind::ColourNegative,
    iso: 160.0,
    exposure_index: 160.0,
    balance_kelvin: 5500.0,
    layers: &[
        red(0.62, 3.0, &[lobe(625.0, 50.0, 1.0), FOURTH_LAYER]),
        green(0.55, 3.0, &[lobe(553.0, 55.0, 1.0)]),
        blue(0.55, 4.8, &[lobe(450.0, 70.0, 1.0)]),
    ],
    structure: COLOUR_NEGATIVE,
    halation: ANTI_HALATION_LAYER,
    adjacency: GENTLE_INTERIMAGE,
    dye_cloud_ratio: 1.4,
    scatter_half_cycles_per_mm: [77.0; 3],
    dye_crosstalk: MASKED_CROSSTALK,
    base_density: [0.27, 0.82, 0.92],
    mask: Mask::Orange,
};

/// Fujifilm AF3-176E (discontinued film). RMS 4 published.
const PRO_400H: Datasheet = Datasheet {
    name: "pro400h",
    description: "Fujicolor Pro 400H: daylight colour negative, fourth colour layer, pastel and cool",
    kind: Kind::ColourNegative,
    iso: 400.0,
    exposure_index: 400.0,
    balance_kelvin: 5500.0,
    layers: &[
        red(0.62, 4.0, &[lobe(630.0, 55.0, 1.0), FOURTH_LAYER]),
        green(0.56, 4.0, &[lobe(555.0, 60.0, 1.0)]),
        blue(0.57, 6.4, &[lobe(452.0, 75.0, 1.0)]),
    ],
    structure: COLOUR_NEGATIVE,
    halation: ANTI_HALATION_LAYER,
    adjacency: GENTLE_INTERIMAGE,
    dye_cloud_ratio: 1.5,
    scatter_half_cycles_per_mm: [50.0; 3],
    dye_crosstalk: MASKED_CROSSTALK,
    base_density: [0.17, 0.70, 0.95],
    mask: Mask::Orange,
};

/// Fujifilm AF3-145E (discontinued film). RMS 7 published.
const SUPERIA_1600: Datasheet = Datasheet {
    name: "superia1600",
    description: "Fujicolor Superia 1600: daylight colour negative for low light, fourth colour layer, contrasty",
    kind: Kind::ColourNegative,
    iso: 1600.0,
    exposure_index: 1600.0,
    balance_kelvin: 5500.0,
    layers: &[
        red(0.70, 7.0, &[lobe(637.0, 55.0, 1.0), FOURTH_LAYER]),
        green(0.73, 7.0, &[lobe(557.0, 65.0, 1.0)]),
        blue(0.78, 11.2, &[lobe(452.0, 75.0, 1.0)]),
    ],
    structure: COLOUR_NEGATIVE_SHORT,
    halation: ANTI_HALATION_LAYER,
    adjacency: MODERATE_INTERIMAGE,
    dye_cloud_ratio: 1.6,
    scatter_half_cycles_per_mm: [50.0; 3],
    dye_crosstalk: MASKED_CROSSTALK,
    base_density: [0.17, 0.36, 0.75],
    mask: Mask::Orange,
};

/// Harman Technical Information (Sep 2024). Speed, the lack of masking
/// dyes, limited anti-halation and high contrast are published; the curve
/// is plotted against relative exposure, so the gamma (1.2) is read
/// approximately. Granularity isn't published ("strong visible grain"):
/// RMS 12 is an estimate. The red peak is corrected from the sheet's
/// tungsten-lit spectrogram.
const PHOENIX_200: Datasheet = Datasheet {
    name: "phoenix200",
    description: "Harman Phoenix 200: contrasty colour negative, no orange mask, strong grain and halation",
    kind: Kind::ColourNegative,
    iso: 200.0,
    exposure_index: 200.0,
    balance_kelvin: 5500.0,
    layers: &[
        red(1.2, 12.0, &[lobe(655.0, 45.0, 1.0)]),
        green(1.2, 12.0, &[lobe(540.0, 45.0, 1.0)]),
        blue(1.2, 19.0, &[lobe(435.0, 100.0, 1.0)]),
    ],
    structure: COLOUR_NEGATIVE_CONTRASTY,
    halation: LIMITED_ANTI_HALATION,
    adjacency: MODERATE_INTERIMAGE,
    dye_cloud_ratio: 1.8,
    scatter_half_cycles_per_mm: [38.0; 3],
    dye_crosstalk: UNMASKED_CROSSTALK,
    base_density: [0.45, 0.90, 0.50],
    mask: Mask::Absent,
};

// Black and white -------------------------------------------------------------
//
// Kodak publishes RMS granularity (Tri-X 17 and so on, measured as for
// colour). Ilford publishes none, so Ilford values are estimates, ranked
// against Kodak's films of the same speed and grain type. Contrast is
// Kodak's contrast index or Ilford's G-bar at the sheet's standard
// development in D-76 or ID-11.

/// Kodak F-4017 (2016). CI 0.56-0.58 in D-76, RMS 17.
const TRI_X_400: Datasheet = Datasheet {
    name: "trix400",
    description: "Kodak Tri-X 400: classic black-and-white, gritty grain, long toe",
    kind: Kind::BlackAndWhite,
    iso: 400.0,
    exposure_index: 400.0,
    balance_kelvin: 5500.0,
    layers: &[silver(
        0.57,
        17.0,
        &[
            lobe(420.0, 130.0, 1.0),
            lobe(565.0, 70.0, 0.45),
            lobe(628.0, 40.0, 0.42),
        ],
    )],
    structure: SILVER_CUBIC,
    halation: SILVER_BACKING,
    adjacency: SILVER_ADJACENCY,
    dye_cloud_ratio: 0.6,
    scatter_half_cycles_per_mm: [49.0; 3],
    dye_crosstalk: NO_CROSSTALK,
    base_density: [0.27, 0.27, 0.27],
    mask: Mask::Absent,
};

/// Kodak F-4016 (2018). RMS 8, CI about 0.57 at the standard D-76 time.
const TMAX_100: Datasheet = Datasheet {
    name: "tmax100",
    description: "Kodak T-Max 100: tabular-grain black-and-white, very fine grain, sharp, straight curve",
    kind: Kind::BlackAndWhite,
    iso: 100.0,
    exposure_index: 100.0,
    balance_kelvin: 5500.0,
    layers: &[silver(
        0.57,
        8.0,
        &[
            lobe(405.0, 110.0, 1.0),
            lobe(570.0, 70.0, 0.42),
            lobe(635.0, 50.0, 0.30),
        ],
    )],
    structure: SILVER_TABULAR,
    halation: SILVER_BACKING,
    adjacency: SILVER_ADJACENCY,
    dye_cloud_ratio: 0.5,
    scatter_half_cycles_per_mm: [112.0; 3],
    dye_crosstalk: NO_CROSSTALK,
    base_density: [0.22, 0.22, 0.22],
    mask: Mask::Absent,
};

/// Kodak F-4043 (2016). RMS 10, CI about 0.59.
const TMAX_400: Datasheet = Datasheet {
    name: "tmax400",
    description: "Kodak T-Max 400: tabular-grain black-and-white, fine grain for its speed, red-sensitive",
    kind: Kind::BlackAndWhite,
    iso: 400.0,
    exposure_index: 400.0,
    balance_kelvin: 5500.0,
    layers: &[silver(
        0.59,
        10.0,
        &[
            lobe(410.0, 120.0, 0.7),
            lobe(530.0, 80.0, 0.5),
            lobe(618.0, 60.0, 1.0),
        ],
    )],
    structure: SILVER_TABULAR,
    halation: SILVER_BACKING,
    adjacency: SILVER_ADJACENCY,
    dye_cloud_ratio: 0.5,
    scatter_half_cycles_per_mm: [77.0; 3],
    dye_crosstalk: NO_CROSSTALK,
    base_density: [0.22, 0.22, 0.22],
    mask: Mask::Absent,
};

/// Kodak F-4001 (2019). ISO 800 in D-76, sold for EI 3200 with longer
/// development (`--push 2`, as the sheet's times do). RMS 18.
const TMAX_P3200: Datasheet = Datasheet {
    name: "tmax3200",
    description: "Kodak T-Max P3200: ISO 800 black-and-white rated at 3200; develop with --push 2",
    kind: Kind::BlackAndWhite,
    iso: 800.0,
    exposure_index: 3200.0,
    balance_kelvin: 5500.0,
    layers: &[silver(
        0.58,
        18.0,
        &[
            lobe(410.0, 120.0, 1.0),
            lobe(570.0, 80.0, 0.85),
            lobe(645.0, 55.0, 0.5),
        ],
    )],
    structure: SILVER_TABULAR,
    halation: SILVER_BACKING,
    adjacency: SILVER_ADJACENCY,
    dye_cloud_ratio: 0.6,
    scatter_half_cycles_per_mm: [63.0; 3],
    dye_crosstalk: NO_CROSSTALK,
    base_density: [0.35, 0.35, 0.35],
    mask: Mask::Absent,
};

/// Kodak H-1-5222 (2015). EI 250 daylight, gamma 0.65 in D-96, RMS 14.
const DOUBLE_X: Datasheet = Datasheet {
    name: "doublex",
    description: "Kodak Double-X 5222: motion picture black-and-white, contrasty, limited red sensitivity",
    kind: Kind::BlackAndWhite,
    iso: 250.0,
    exposure_index: 250.0,
    balance_kelvin: 5500.0,
    layers: &[silver(
        0.65,
        14.0,
        &[
            lobe(405.0, 100.0, 1.0),
            lobe(575.0, 65.0, 0.7),
            lobe(615.0, 30.0, 0.2),
        ],
    )],
    structure: SILVER_CUBIC,
    halation: SILVER_BACKING,
    adjacency: SILVER_ADJACENCY,
    dye_cloud_ratio: 0.6,
    scatter_half_cycles_per_mm: [50.0; 3],
    dye_crosstalk: NO_CROSSTALK,
    base_density: [0.23, 0.23, 0.23],
    mask: Mask::Absent,
};

/// Harman/Ilford sheet (Nov 2018). Granularity and contrast not
/// published: RMS 16 and G-bar 0.62 are estimates.
const HP5_PLUS: Datasheet = Datasheet {
    name: "hp5",
    description: "Ilford HP5 Plus 400: black-and-white, softer contrast and smoother grain than Tri-X",
    kind: Kind::BlackAndWhite,
    iso: 400.0,
    exposure_index: 400.0,
    balance_kelvin: 5500.0,
    layers: &[silver(
        0.62,
        16.0,
        &[
            lobe(425.0, 90.0, 1.0),
            lobe(560.0, 90.0, 0.25),
            lobe(620.0, 45.0, 0.16),
        ],
    )],
    structure: SILVER_CUBIC,
    halation: SILVER_BACKING,
    adjacency: SILVER_ADJACENCY,
    dye_cloud_ratio: 0.6,
    scatter_half_cycles_per_mm: [58.0; 3],
    dye_crosstalk: NO_CROSSTALK,
    base_density: [0.15, 0.15, 0.15],
    mask: Mask::Absent,
};

/// Harman/Ilford sheet (Nov 2018). RMS 11 and G-bar 0.62 are estimates.
const FP4_PLUS: Datasheet = Datasheet {
    name: "fp4",
    description: "Ilford FP4 Plus 125: medium-speed black-and-white, fine grain, gentle highlights",
    kind: Kind::BlackAndWhite,
    iso: 125.0,
    exposure_index: 125.0,
    balance_kelvin: 5500.0,
    layers: &[silver(
        0.62,
        11.0,
        &[
            lobe(440.0, 100.0, 1.0),
            lobe(555.0, 80.0, 0.5),
            lobe(625.0, 45.0, 0.4),
        ],
    )],
    structure: SILVER_CUBIC,
    halation: SILVER_BACKING,
    adjacency: SILVER_ADJACENCY,
    dye_cloud_ratio: 0.6,
    scatter_half_cycles_per_mm: [72.0; 3],
    dye_crosstalk: NO_CROSSTALK,
    base_density: [0.15, 0.15, 0.15],
    mask: Mask::Absent,
};

/// Harman/Ilford sheet (Dec 2018). RMS 6 and G-bar 0.68 are estimates; the
/// sheet's curve is the most contrasty of Ilford's.
const PAN_F_PLUS: Datasheet = Datasheet {
    name: "panf50",
    description: "Ilford Pan F Plus 50: slow black-and-white, extremely fine grain, contrasty",
    kind: Kind::BlackAndWhite,
    iso: 50.0,
    exposure_index: 50.0,
    balance_kelvin: 5500.0,
    layers: &[silver(
        0.68,
        6.0,
        &[
            lobe(440.0, 90.0, 1.0),
            lobe(545.0, 80.0, 0.35),
            lobe(605.0, 35.0, 0.22),
        ],
    )],
    structure: SILVER_CUBIC,
    halation: SILVER_BACKING,
    adjacency: SILVER_ADJACENCY,
    dye_cloud_ratio: 0.5,
    scatter_half_cycles_per_mm: [94.0; 3],
    dye_crosstalk: NO_CROSSTALK,
    base_density: [0.12, 0.12, 0.12],
    mask: Mask::Absent,
};

/// Harman/Ilford sheet (Nov 2018). RMS 8 and G-bar 0.62 are estimates.
const DELTA_100: Datasheet = Datasheet {
    name: "delta100",
    description: "Ilford Delta 100: modern-grain black-and-white, very fine grain, smooth",
    kind: Kind::BlackAndWhite,
    iso: 100.0,
    exposure_index: 100.0,
    balance_kelvin: 5500.0,
    layers: &[silver(
        0.62,
        8.0,
        &[
            lobe(430.0, 100.0, 1.0),
            lobe(550.0, 80.0, 0.35),
            lobe(615.0, 40.0, 0.23),
        ],
    )],
    structure: SILVER_TABULAR,
    halation: SILVER_BACKING,
    adjacency: SILVER_ADJACENCY,
    dye_cloud_ratio: 0.5,
    scatter_half_cycles_per_mm: [87.0; 3],
    dye_crosstalk: NO_CROSSTALK,
    base_density: [0.12, 0.12, 0.12],
    mask: Mask::Absent,
};

/// Harman/Ilford sheet (Nov 2018). G-bar 0.62 published; RMS 11 is an
/// estimate. Red sensitivity reaches 690 nm.
const DELTA_400: Datasheet = Datasheet {
    name: "delta400",
    description: "Ilford Delta 400: modern-grain black-and-white, fine grain for its speed",
    kind: Kind::BlackAndWhite,
    iso: 400.0,
    exposure_index: 400.0,
    balance_kelvin: 5500.0,
    layers: &[silver(
        0.62,
        11.0,
        &[
            lobe(430.0, 100.0, 1.0),
            lobe(550.0, 80.0, 0.35),
            lobe(640.0, 60.0, 0.24),
        ],
    )],
    structure: SILVER_TABULAR,
    halation: SILVER_BACKING,
    adjacency: SILVER_ADJACENCY,
    dye_cloud_ratio: 0.5,
    scatter_half_cycles_per_mm: [72.0; 3],
    dye_crosstalk: NO_CROSSTALK,
    base_density: [0.30, 0.30, 0.30],
    mask: Mask::Absent,
};

/// Harman/Ilford sheet (Nov 2018). ISO 1000, designed for EI 3200 with
/// longer development (`--push 2`). RMS 20 and G-bar 0.58 are estimates.
const DELTA_3200: Datasheet = Datasheet {
    name: "delta3200",
    description: "Ilford Delta 3200: ISO 1000 black-and-white rated at 3200; develop with --push 2",
    kind: Kind::BlackAndWhite,
    iso: 1000.0,
    exposure_index: 3200.0,
    balance_kelvin: 5500.0,
    layers: &[silver(
        0.58,
        20.0,
        &[
            lobe(430.0, 100.0, 1.0),
            lobe(550.0, 80.0, 0.35),
            lobe(640.0, 60.0, 0.24),
        ],
    )],
    structure: SILVER_TABULAR,
    halation: SILVER_BACKING,
    adjacency: SILVER_ADJACENCY,
    dye_cloud_ratio: 0.6,
    scatter_half_cycles_per_mm: [58.0; 3],
    dye_crosstalk: NO_CROSSTALK,
    base_density: [0.30, 0.30, 0.30],
    mask: Mask::Absent,
};

/// Foma sheet (05/22). RMS 13.5 published (aperture not stated); gamma
/// 0.70 read from the curves at the standard time.
const FOMAPAN_100: Datasheet = Datasheet {
    name: "fomapan100",
    description: "Fomapan 100 Classic: black-and-white, contrasty traditional look",
    kind: Kind::BlackAndWhite,
    iso: 100.0,
    exposure_index: 100.0,
    balance_kelvin: 5500.0,
    layers: &[silver(
        0.70,
        13.5,
        &[
            lobe(440.0, 100.0, 1.0),
            lobe(555.0, 80.0, 0.6),
            lobe(635.0, 40.0, 0.5),
        ],
    )],
    structure: SILVER_CUBIC,
    halation: SILVER_BACKING,
    adjacency: SILVER_ADJACENCY,
    dye_cloud_ratio: 0.6,
    scatter_half_cycles_per_mm: [67.0; 3],
    dye_crosstalk: NO_CROSSTALK,
    base_density: [0.20, 0.20, 0.20],
    mask: Mask::Absent,
};

/// Foma sheet (04/23). RMS 17.5 published; gamma 0.65 is an estimate (the
/// sheet reuses Fomapan 100's curve graphic). Red sensitivity reaches
/// 690 nm.
const FOMAPAN_400: Datasheet = Datasheet {
    name: "fomapan400",
    description: "Fomapan 400 Action: black-and-white, coarse grain, extended red sensitivity",
    kind: Kind::BlackAndWhite,
    iso: 400.0,
    exposure_index: 400.0,
    balance_kelvin: 5500.0,
    layers: &[silver(
        0.65,
        17.5,
        &[
            lobe(440.0, 100.0, 1.0),
            lobe(555.0, 80.0, 0.6),
            lobe(660.0, 45.0, 0.5),
        ],
    )],
    structure: SILVER_CUBIC,
    halation: SILVER_BACKING,
    adjacency: SILVER_ADJACENCY,
    dye_cloud_ratio: 0.6,
    scatter_half_cycles_per_mm: [58.0; 3],
    dye_crosstalk: NO_CROSSTALK,
    base_density: [0.22, 0.22, 0.22],
    mask: Mask::Absent,
};

// soup's own invented stocks ---------------------------------------------------

/// A tungsten-balanced motion-picture-style stock with no anti-halation
/// backing.
const SODIUM_500T: Datasheet = Datasheet {
    name: "sodium500t",
    description: "invented: tungsten colour negative, ISO 500, no anti-halation layer, red halos round lights",
    kind: Kind::ColourNegative,
    iso: 500.0,
    exposure_index: 500.0,
    balance_kelvin: 3200.0,
    layers: &[
        red(0.61, 7.0, &[lobe(645.0, 55.0, 1.0)]),
        green(0.61, 7.0, &[lobe(550.0, 60.0, 1.0)]),
        blue(0.61, 9.0, &[lobe(450.0, 60.0, 1.0)]),
    ],
    structure: COLOUR_NEGATIVE,
    halation: NO_ANTI_HALATION,
    adjacency: STRONG_INTERIMAGE,
    dye_cloud_ratio: 1.6,
    scatter_half_cycles_per_mm: [29.0; 3],
    dye_crosstalk: MASKED_CROSSTALK,
    base_density: [0.22, 0.55, 0.78],
    mask: Mask::Orange,
};

/// A daylight portrait-style stock.
const MEADOW_200: Datasheet = Datasheet {
    name: "meadow200",
    description: "invented: daylight colour negative, ISO 200, fine grain, anti-halation layer",
    kind: Kind::ColourNegative,
    iso: 200.0,
    exposure_index: 200.0,
    balance_kelvin: 5500.0,
    layers: &[
        red(0.62, 5.0, &[lobe(645.0, 55.0, 1.0)]),
        green(0.62, 5.0, &[lobe(550.0, 60.0, 1.0)]),
        blue(0.62, 6.5, &[lobe(450.0, 60.0, 1.0)]),
    ],
    structure: COLOUR_NEGATIVE,
    halation: ANTI_HALATION_LAYER,
    adjacency: MODERATE_INTERIMAGE,
    dye_cloud_ratio: 1.4,
    scatter_half_cycles_per_mm: [38.0; 3],
    dye_crosstalk: MASKED_CROSSTALK,
    base_density: [0.20, 0.52, 0.74],
    mask: Mask::Orange,
};

/// A conventional panchromatic black-and-white stock.
const SLATE_400: Datasheet = Datasheet {
    name: "slate400",
    description: "invented: black-and-white, ISO 400, panchromatic, visible grain",
    kind: Kind::BlackAndWhite,
    iso: 400.0,
    exposure_index: 400.0,
    balance_kelvin: 5500.0,
    layers: &[silver(
        0.62,
        16.0,
        &[
            lobe(430.0, 90.0, 1.0),
            lobe(550.0, 60.0, 0.75),
            lobe(630.0, 50.0, 0.65),
        ],
    )],
    structure: SILVER_CUBIC,
    halation: SILVER_BACKING,
    adjacency: SILVER_ADJACENCY,
    dye_cloud_ratio: 0.6,
    scatter_half_cycles_per_mm: [113.0; 3],
    dye_crosstalk: NO_CROSSTALK,
    base_density: [0.18, 0.18, 0.18],
    mask: Mask::Absent,
};
