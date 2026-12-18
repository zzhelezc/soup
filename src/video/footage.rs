//! How cameras encode video, and how soup turns it back into the scene's
//! light: each log format's curve and colour primaries, and the plain
//! Rec.709 and HLG pictures a camera makes when it isn't shooting log.
//!
//! The curves and primaries are the manufacturers' published ones, as the
//! colour-science library gives them.

use crate::spectral;

/// The log format footage was shot in, as `--log` takes it.
// The variants are the formats' own names, some of which end in "Log".
#[allow(clippy::enum_variant_names)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, clap::ValueEnum)]
pub enum Log {
    /// Read it from the file: Apple Log and Apple Log 2 say so in their
    /// metadata; anything else is taken to be Rec.709 or HLG, as the file
    /// is tagged. Other cameras' log files don't say, so name their format.
    Auto,
    /// Not log: Rec.709 or HLG, as the file is tagged.
    None,
    /// Apple Log, Rec.2020 primaries (iPhone 15 Pro and later).
    AppleLog,
    /// Apple Log 2, Apple Wide Gamut primaries (iPhone 17 Pro and later).
    AppleLog2,
    /// Sony S-Log3 with S-Gamut3.Cine, the pairing Sony recommends.
    Slog3,
    /// Sony S-Log3 with S-Gamut3.
    Slog3Sgamut3,
    /// Panasonic V-Log with V-Gamut.
    Vlog,
    /// ARRI LogC3 at EI 800 with ARRI Wide Gamut 3 (ALEXA Mini, Classic,
    /// LF).
    Logc3,
    /// ARRI LogC4 with ARRI Wide Gamut 4 (ALEXA 35).
    Logc4,
    /// Canon Log 3 with Cinema Gamut.
    Clog3,
    /// Fujifilm F-Log with F-Gamut (Rec.2020 primaries), the log of
    /// Fujifilm's cameras before F-Log2, such as the X-T2, X-T3 and X-T4.
    Flog,
    /// Fujifilm F-Log2 with F-Gamut (Rec.2020 primaries).
    Flog2,
    /// Nikon N-Log with Rec.2020 primaries.
    Nlog,
}

/// How a file's pixels encode the scene: a curve and a set of primaries.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Footage {
    pub curve: Curve,
    pub gamut: Gamut,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Curve {
    AppleLog,
    Slog3,
    Vlog,
    Logc3,
    Logc4,
    Clog3,
    Flog,
    Flog2,
    Nlog,
    /// The Rec.709 camera curve (BT.709's OETF), which ordinary video uses.
    Rec709,
    /// Hybrid log-gamma, BT.2100's curve for HDR video.
    Hlg,
}

// The gamuts' own names, some of which end in "Gamut".
#[allow(clippy::enum_variant_names)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gamut {
    Rec709,
    Rec2020,
    DisplayP3,
    AppleWideGamut,
    SGamut3,
    SGamut3Cine,
    VGamut,
    ArriWideGamut3,
    ArriWideGamut4,
    CinemaGamut,
}

/// Whether a file's code values span the whole range or, as nearly all
/// video does, only 64 to 940 of 1023 (in 10 bits).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Levels {
    Video,
    Full,
}

impl Log {
    /// The footage this log format means, or None when the file's tags
    /// decide.
    pub fn footage(self) -> Option<Footage> {
        let (curve, gamut) = match self {
            Log::Auto | Log::None => return None,
            Log::AppleLog => (Curve::AppleLog, Gamut::Rec2020),
            Log::AppleLog2 => (Curve::AppleLog, Gamut::AppleWideGamut),
            Log::Slog3 => (Curve::Slog3, Gamut::SGamut3Cine),
            Log::Slog3Sgamut3 => (Curve::Slog3, Gamut::SGamut3),
            Log::Vlog => (Curve::Vlog, Gamut::VGamut),
            Log::Logc3 => (Curve::Logc3, Gamut::ArriWideGamut3),
            Log::Logc4 => (Curve::Logc4, Gamut::ArriWideGamut4),
            Log::Clog3 => (Curve::Clog3, Gamut::CinemaGamut),
            Log::Flog => (Curve::Flog, Gamut::Rec2020),
            Log::Flog2 => (Curve::Flog2, Gamut::Rec2020),
            Log::Nlog => (Curve::Nlog, Gamut::Rec2020),
        };
        Some(Footage { curve, gamut })
    }
}

impl Footage {
    /// What the status line and the command line call this footage.
    pub fn describe(&self) -> String {
        let curve = match self.curve {
            Curve::AppleLog => "Apple Log",
            Curve::Slog3 => "S-Log3",
            Curve::Vlog => "V-Log",
            Curve::Logc3 => "LogC3",
            Curve::Logc4 => "LogC4",
            Curve::Clog3 => "Canon Log 3",
            Curve::Flog => "F-Log",
            Curve::Flog2 => "F-Log2",
            Curve::Nlog => "N-Log",
            Curve::Rec709 => "Rec.709",
            Curve::Hlg => "HLG",
        };
        let gamut = match self.gamut {
            Gamut::Rec709 => "Rec.709",
            Gamut::Rec2020 => "Rec.2020",
            Gamut::DisplayP3 => "Display P3",
            Gamut::AppleWideGamut => "Apple Wide Gamut",
            Gamut::SGamut3 => "S-Gamut3",
            Gamut::SGamut3Cine => "S-Gamut3.Cine",
            Gamut::VGamut => "V-Gamut",
            Gamut::ArriWideGamut3 => "ARRI Wide Gamut 3",
            Gamut::ArriWideGamut4 => "ARRI Wide Gamut 4",
            Gamut::CinemaGamut => "Cinema Gamut",
        };
        format!("{curve}, {gamut} primaries")
    }

    /// Whether the curve is a camera log curve, which keeps the highlights
    /// a Rec.709 or HLG picture clips.
    pub fn is_log(&self) -> bool {
        !matches!(self.curve, Curve::Rec709 | Curve::Hlg)
    }
}

impl Curve {
    /// The scene light, 0.18 for middle grey, for `value`, a channel of a
    /// decoded pixel: 0 at the lowest legal code value and 1 at the
    /// highest, as macOS decodes video, or 0 to 1 over every code value
    /// for full-range files.
    pub fn decode(self, value: f32, levels: Levels) -> f32 {
        let value = f64::from(value);
        // Most manufacturers define their curves on the 10-bit code value
        // over 1023, counted as the file stores it, so black at 95 means
        // code value 95 of a video-range file.
        let code = match levels {
            Levels::Video => (64.0 + 876.0 * value) / 1023.0,
            Levels::Full => value,
        };
        // Apple Log, Rec.709 and HLG are defined on the signal itself,
        // which a video-range file stores between 64 and 940 and a
        // full-range file between 0 and 1023: either way, `value`.
        let signal = value;
        let light = match self {
            Curve::AppleLog => apple_log(signal),
            Curve::Slog3 => slog3(code),
            Curve::Vlog => vlog(code),
            Curve::Logc3 => logc3(code),
            Curve::Logc4 => logc4(code),
            Curve::Clog3 => clog3(code),
            Curve::Flog => flog(code),
            Curve::Flog2 => flog2(code),
            Curve::Nlog => nlog(code),
            Curve::Rec709 => rec709(signal),
            Curve::Hlg => hlg(signal),
        };
        light as f32
    }
}

impl Gamut {
    /// The CIE xy chromaticities of the red, green and blue primaries. All
    /// of these gamuts have D65 white.
    fn primaries(self) -> [[f64; 2]; 3] {
        match self {
            Gamut::Rec709 => [[0.64, 0.33], [0.30, 0.60], [0.15, 0.06]],
            Gamut::Rec2020 => [[0.708, 0.292], [0.170, 0.797], [0.131, 0.046]],
            Gamut::DisplayP3 => [[0.680, 0.320], [0.265, 0.690], [0.150, 0.060]],
            Gamut::AppleWideGamut => [[0.725, 0.301], [0.221, 0.814], [0.068, -0.076]],
            Gamut::SGamut3 => [[0.730, 0.280], [0.140, 0.855], [0.100, -0.050]],
            Gamut::SGamut3Cine => [[0.766, 0.275], [0.225, 0.800], [0.089, -0.087]],
            Gamut::VGamut => [[0.730, 0.280], [0.165, 0.840], [0.100, -0.030]],
            Gamut::ArriWideGamut3 => [[0.684, 0.313], [0.221, 0.848], [0.0861, -0.102]],
            Gamut::ArriWideGamut4 => [[0.7347, 0.2653], [0.1424, 0.8576], [0.0991, -0.0308]],
            Gamut::CinemaGamut => [[0.740, 0.270], [0.170, 1.140], [0.080, -0.100]],
        }
    }

    /// The matrix from linear light in these primaries to linear sRGB,
    /// the light soup's film is exposed to. Colours outside sRGB come out
    /// with negative channels, which the film's spectral sensitivities
    /// take as they are.
    pub fn to_linear_srgb(self) -> [[f32; 3]; 3] {
        let srgb_to_xyz = rgb_to_xyz(Gamut::Rec709.primaries());
        let to_xyz = rgb_to_xyz(self.primaries());
        let from_xyz = spectral::invert(srgb_to_xyz);
        let mut matrix = [[0.0f32; 3]; 3];
        for row in 0..3 {
            for column in 0..3 {
                let value: f64 = (0..3).map(|k| from_xyz[row][k] * to_xyz[k][column]).sum();
                matrix[row][column] = value as f32;
            }
        }
        matrix
    }
}

/// The matrix from linear RGB in `primaries` to CIE XYZ, scaled so that
/// equal RGB is D65 white with Y = 1.
fn rgb_to_xyz(primaries: [[f64; 2]; 3]) -> [[f64; 3]; 3] {
    const D65: [f64; 2] = [0.3127, 0.3290];
    let xyz = |[x, y]: [f64; 2]| [x / y, 1.0, (1.0 - x - y) / y];
    let columns = primaries.map(xyz);
    let unscaled = [0, 1, 2].map(|row| columns.map(|column| column[row]));
    let white = xyz(D65);
    let inverse = spectral::invert(unscaled);
    let scale = inverse.map(|row| row[0] * white[0] + row[1] * white[1] + row[2] * white[2]);
    unscaled.map(|row| [row[0] * scale[0], row[1] * scale[1], row[2] * scale[2]])
}

// Each curve below takes its input as its manufacturer defines it and
// gives scene reflectance, 0.18 for middle grey.

/// Apple Log, from Apple's Apple Log Profile white paper. Apple Log 2
/// uses the same curve.
fn apple_log(p: f64) -> f64 {
    const R0: f64 = -0.05641088;
    const RT: f64 = 0.01;
    const C: f64 = 47.28711236;
    const BETA: f64 = 0.00964052;
    const GAMMA: f64 = 0.08550479;
    const DELTA: f64 = 0.69336945;
    let pt = C * (RT - R0) * (RT - R0);
    if p >= pt {
        2f64.powf((p - DELTA) / GAMMA) - BETA
    } else if p >= 0.0 {
        (p / C).sqrt() + R0
    } else {
        R0
    }
}

fn slog3(code: f64) -> f64 {
    if code >= 171.2102946929 / 1023.0 {
        10f64.powf((code * 1023.0 - 420.0) / 261.5) * (0.18 + 0.01) - 0.01
    } else {
        (code * 1023.0 - 95.0) * 0.01125 / (171.2102946929 - 95.0)
    }
}

fn vlog(code: f64) -> f64 {
    if code < 0.181 {
        (code - 0.125) / 5.6
    } else {
        10f64.powf((code - 0.598206) / 0.241514) - 0.00873
    }
}

/// LogC3 at EI 800, ARRI's default exposure index.
fn logc3(code: f64) -> f64 {
    if code > 0.149658 {
        (10f64.powf((code - 0.385537) / 0.247190) - 0.052272) / 5.555556
    } else {
        (code - 0.092809) / 5.367655
    }
}

fn logc4(code: f64) -> f64 {
    let a = (2f64.powi(18) - 16.0) / 117.45;
    let b = (1023.0 - 95.0) / 1023.0;
    let c = 95.0 / 1023.0;
    let s = (7.0 * 2f64.ln() * 2f64.powf(7.0 - 14.0 * c / b)) / (a * b);
    let t = (2f64.powf(14.0 * (-c / b) + 6.0) - 64.0) / a;
    if code >= 0.0 {
        (2f64.powf(14.0 * ((code - c) / b) + 6.0) - 64.0) / a
    } else {
        code * s + t
    }
}

/// Canon Log 3, version 1.2. Canon's curve gives 0.2 for middle grey, so
/// it is scaled by 0.9 to reflectance.
fn clog3(code: f64) -> f64 {
    let canon = if code < 0.097465473 {
        -(10f64.powf((0.12783901 - code) / 0.36726845) - 1.0) / 14.98325
    } else if code <= 0.15277891 {
        (code - 0.12512219) / 1.9754798
    } else {
        (10f64.powf((code - 0.12240537) / 0.36726845) - 1.0) / 14.98325
    };
    canon * 0.9
}

fn flog(code: f64) -> f64 {
    if code < 0.100537775223865 {
        (code - 0.092864) / 8.735631
    } else {
        (10f64.powf((code - 0.790453) / 0.344676) - 0.009468) / 0.555556
    }
}

fn flog2(code: f64) -> f64 {
    if code < 0.100686685370811 {
        (code - 0.092864) / 8.799461
    } else {
        10f64.powf((code - 0.384316) / 0.245281) / 5.555556 - 0.064829 / 5.555556
    }
}

fn nlog(code: f64) -> f64 {
    if code < 452.0 / 1023.0 {
        (code / (650.0 / 1023.0)).powi(3) - 0.0075
    } else {
        ((code - 619.0 / 1023.0) / (150.0 / 1023.0)).exp()
    }
}

/// The inverse of BT.709's camera curve. A Rec.709 camera puts middle grey
/// near 41%, which this gives back as 0.18.
fn rec709(signal: f64) -> f64 {
    // BT.709's curve at 0.018, where its straight part ends.
    let knee = 1.099 * 0.018f64.powf(0.45) - 0.099;
    if signal < knee {
        signal / 4.5
    } else {
        ((signal.max(0.0) + 0.099) / 1.099).powf(1.0 / 0.45)
    }
}

/// The inverse of BT.2100's HLG camera curve, scaled so that middle grey
/// comes back as 0.18. BT.2408 puts middle grey at 38% of the HLG signal.
fn hlg(signal: f64) -> f64 {
    const A: f64 = 0.17883277;
    const B: f64 = 0.28466892;
    const C: f64 = 0.55991073;
    let inverse = |signal: f64| {
        if signal <= 0.5 {
            signal.max(0.0).powi(2) / 3.0
        } else {
            (((signal - C) / A).exp() + B) / 12.0
        }
    };
    inverse(signal) * 0.18 / inverse(0.38)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The code value, over 1023, that each manufacturer gives for middle
    /// grey, decodes to 0.18.
    fn grey_at_code(curve: Curve, code: f64) {
        let value = ((code - 64.0 / 1023.0) * 1023.0 / 876.0) as f32;
        let light = curve.decode(value, Levels::Video);
        assert!(
            (light - 0.18).abs() < 0.002,
            "{curve:?} gave {light} for middle grey"
        );
    }

    #[test]
    fn slog3_grey() {
        grey_at_code(Curve::Slog3, 420.0 / 1023.0);
    }

    #[test]
    fn vlog_grey() {
        grey_at_code(Curve::Vlog, 433.0 / 1023.0);
    }

    #[test]
    fn logc3_grey() {
        grey_at_code(Curve::Logc3, 0.3910068);
    }

    #[test]
    fn logc4_grey() {
        grey_at_code(Curve::Logc4, 0.2783958);
    }

    #[test]
    fn clog3_grey() {
        grey_at_code(Curve::Clog3, 0.3433894);
    }

    #[test]
    fn flog_grey() {
        // Fujifilm's F-Log data sheet puts 18% grey at code value 470.
        grey_at_code(Curve::Flog, 470.0 / 1023.0);
    }

    #[test]
    fn flog_black_and_white() {
        // And 0% black at 95 and 90% white at 705, in a full-range file.
        let black = Curve::Flog.decode(95.0 / 1023.0, Levels::Full);
        let white = Curve::Flog.decode(705.0 / 1023.0, Levels::Full);
        assert!(black.abs() < 0.001, "black: {black}");
        assert!((white - 0.9).abs() < 0.005, "white: {white}");
    }

    #[test]
    fn flog2_grey() {
        grey_at_code(Curve::Flog2, 0.3910072);
    }

    #[test]
    fn nlog_grey() {
        grey_at_code(Curve::Nlog, 0.3636677);
    }

    #[test]
    fn apple_log_grey() {
        let light = Curve::AppleLog.decode(0.488_272_45, Levels::Video);
        assert!(
            (light - 0.18).abs() < 0.001,
            "Apple Log gave {light} for middle grey"
        );
    }

    #[test]
    fn rec709_grey() {
        let light = Curve::Rec709.decode(0.4090077, Levels::Video);
        assert!(
            (light - 0.18).abs() < 0.001,
            "Rec.709 gave {light} for middle grey"
        );
    }

    #[test]
    fn white_stays_white_in_every_gamut() {
        let gamuts = [
            Gamut::Rec709,
            Gamut::Rec2020,
            Gamut::DisplayP3,
            Gamut::AppleWideGamut,
            Gamut::SGamut3,
            Gamut::SGamut3Cine,
            Gamut::VGamut,
            Gamut::ArriWideGamut3,
            Gamut::ArriWideGamut4,
            Gamut::CinemaGamut,
        ];
        for gamut in gamuts {
            let white = spectral::multiply(&gamut.to_linear_srgb(), [1.0; 3]);
            for channel in white {
                assert!(
                    (channel - 1.0).abs() < 1e-4,
                    "{gamut:?} turns white into {white:?}"
                );
            }
        }
    }

    #[test]
    fn rec2020_green_is_outside_srgb() {
        let green = spectral::multiply(&Gamut::Rec2020.to_linear_srgb(), [0.0, 1.0, 0.0]);
        assert!(
            green[0] < 0.0 && green[2] < 0.0,
            "Rec.2020 green became {green:?}"
        );
    }
}
