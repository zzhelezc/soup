//! How a print looks in a room, and how to make a screen show the same.
//!
//! A print file holds colour relative to paper white, the way ICC profiles
//! do: paper is (1, 1, 1), whatever the room. But a print under 500 lux
//! doesn't look like a screen. Paper white is about as bright as a perfect
//! white card in that light, 500 / π ≈ 160 cd/m², often far less than a
//! screen's white. The light is D50, not the screen's D65, and the eye only
//! partly adapts to either. And the room around a print is lit as brightly
//! as the print, where a screen is often the brightest thing in its room.
//!
//! So soup shows paper white at the luminance real paper has in the print's
//! room, or as close as the screen gets, and uses CAM16 (Li et al., 2017,
//! the colour appearance model in CIECAM16) for the rest. CAM16 predicts a
//! colour's lightness, colourfulness and hue from its tristimulus values
//! and the conditions it's seen in. soup works out how each print colour
//! looks in the print's room, then finds the colour that looks the same on
//! the screen in its room:
//!
//! - Lightness (J) is relative to white, so paper stays the lightest thing,
//!   and a dim or dark room around the screen gets the extra contrast it
//!   needs to look as contrasty as a print in a lit room.
//! - Colourfulness (M) grows with luminance (the Hunt effect), so a screen
//!   that can't reach the print's luminance gets more chroma to make up.
//! - The eye adapts only partly to the light, so paper under D50 looks a
//!   little warm, and it is shown a little warm on the D65 screen.
//!
//! Matching CAM16's absolute brightness (Q) instead would let the screen's
//! surround change how bright paper is; in CAM16, a dark room makes
//! everything look brighter, which put paper white at about 40 cd/m² on any
//! screen.
//!
//! The match is a 3D lookup table from the file's Display P3 values to
//! linear Display P3 for the screen, where 1 is the screen's white.

use crate::spectral;

/// The light a print is meant to be seen in: ISO 3664's P2 conditions for
/// judging prints, 500 lux of D50.
pub const PRINT_ILLUMINANCE: f32 = 500.0;

/// Points along each side of the lookup table.
pub const LUT_SIZE: usize = 33;

/// How the room around what's being looked at compares with it. CAM16 takes
/// the three surrounds of CIECAM02.
#[derive(Clone, Copy, Debug, PartialEq, Eq, clap::ValueEnum)]
pub enum Surround {
    /// The room is about as bright as what's in it, like a print on a wall.
    /// CIECAM02 calls this surround average.
    #[value(name = "lit")]
    Average,
    /// The room is dimmer than the screen, like a living room in the
    /// evening.
    Dim,
    /// The room is dark.
    Dark,
}

/// Where a print is looked at: a room lit with D50.
#[derive(Clone, Copy, Debug)]
pub struct PrintRoom {
    /// Light falling on the print, in lux.
    pub illuminance: f32,
}

/// The screen showing the print, and the room it's in.
#[derive(Clone, Copy, Debug)]
pub struct Screen {
    /// Luminance of the screen's white, in cd/m².
    pub white_luminance: f32,
    /// The most the screen can show above its white, as a multiple of it:
    /// 1 on most screens, more on HDR (EDR) screens.
    pub headroom: f32,
    pub surround: Surround,
}

/// A table that turns a print file's Display P3 values into linear Display
/// P3 for a screen, so the print looks there as it would in its room.
pub struct Lut {
    /// `LUT_SIZE`³ entries, red varying fastest.
    entries: Vec<[f32; 3]>,
}

impl Lut {
    pub fn print_to_screen(room: &PrintRoom, screen: &Screen) -> Lut {
        // In both places a mid-grey background, 20% of paper white, sets
        // the eye's adaptation: CIECAM02's usual assumption, and the grey
        // of the mat `soup view` puts around the print.
        const BACKGROUND: f64 = 20.0;
        let paper_luminance = room.illuminance as f64 / std::f64::consts::PI;
        let paper_on_screen = paper_luminance.min(screen.white_luminance as f64 * screen.headroom as f64);
        let print_conditions = Conditions::new(
            white(spectral::D50_WHITE),
            paper_luminance * BACKGROUND / 100.0,
            BACKGROUND,
            Surround::Average,
        );
        // On the screen, paper is the white the eye adapts to, with the
        // screen's D65 chromaticity.
        let screen_conditions = Conditions::new(
            white(spectral::D65_WHITE),
            paper_on_screen * BACKGROUND / 100.0,
            BACKGROUND,
            screen.surround,
        );
        let paper_scale = paper_on_screen / screen.white_luminance as f64;

        // The file's colours were carried from D50 to D65 by a Bradford
        // adaptation (see `print::view_weights`); undo it to get the
        // colours under the print's D50 light.
        let to_d65 = spectral::bradford_to_d65(spectral::D50_WHITE).map(|row| row.map(f64::from));
        let to_d50 = spectral::invert(to_d65);
        let p3_to_xyz = spectral::LINEAR_DISPLAY_P3_TO_XYZ.map(|row| row.map(f64::from));
        let xyz_to_p3 = spectral::XYZ_TO_LINEAR_DISPLAY_P3.map(|row| row.map(f64::from));

        let mut entries = Vec::with_capacity(LUT_SIZE.pow(3));
        for blue in 0..LUT_SIZE {
            for green in 0..LUT_SIZE {
                for red in 0..LUT_SIZE {
                    let encoded = [red, green, blue].map(|step| step as f64 / (LUT_SIZE - 1) as f64);
                    let linear = encoded.map(srgb_decode);
                    let xyz_d65 = multiply(&p3_to_xyz, linear);
                    let xyz_d50 = multiply(&to_d50, xyz_d65).map(|value| value * 100.0);
                    let looks = print_conditions.appearance(xyz_d50);
                    let on_screen = screen_conditions.colour(looks).map(|value| value / 100.0 * paper_scale);
                    let rgb = multiply(&xyz_to_p3, on_screen);
                    entries.push(rgb.map(|value| value.clamp(0.0, screen.headroom as f64) as f32));
                }
            }
        }
        Lut { entries }
    }

    /// Looks up a file's Display P3 values, each from 0 to 1, by trilinear
    /// interpolation.
    pub fn apply(&self, rgb: [f32; 3]) -> [f32; 3] {
        let last = (LUT_SIZE - 1) as f32;
        let position = rgb.map(|value| value.clamp(0.0, 1.0) * last);
        let below = position.map(|value| (value as usize).min(LUT_SIZE - 2));
        let fraction = [0, 1, 2].map(|axis| position[axis] - below[axis] as f32);

        let mut result = [0.0f32; 3];
        for corner in 0..8 {
            let step = [corner & 1, (corner >> 1) & 1, (corner >> 2) & 1];
            let mut weight = 1.0;
            for axis in 0..3 {
                weight *= if step[axis] == 1 { fraction[axis] } else { 1.0 - fraction[axis] };
            }
            let index = (below[0] + step[0])
                + (below[1] + step[1]) * LUT_SIZE
                + (below[2] + step[2]) * LUT_SIZE * LUT_SIZE;
            for channel in 0..3 {
                result[channel] += weight * self.entries[index][channel];
            }
        }
        result
    }
}

/// A white's tristimulus values on CAM16's scale, where white's Y is 100.
fn white(xyz: [f32; 3]) -> [f64; 3] {
    xyz.map(|value| value as f64 * 100.0)
}

/// How a colour looks: CAM16's lightness J (100 is white), colourfulness M
/// and hue angle h in degrees.
#[derive(Clone, Copy, Debug)]
struct Appearance {
    lightness: f64,
    colourfulness: f64,
    hue: f64,
}

/// CAM16's viewing conditions, and the values it derives from them.
struct Conditions {
    /// Degree of adaptation to the white, from 0 to 1, for each of CAM16's
    /// cone responses folded together: `D·Yw/RGBw + 1 − D`.
    adaptation: [f64; 3],
    luminance_level: f64,
    background_ratio: f64,
    exponent: f64,
    brightness_induction: f64,
    chromatic_induction: f64,
    surround_impact: f64,
    white_response: f64,
}

/// CAM16's cone space, from the paper.
const M16: [[f64; 3]; 3] = [
    [0.401_288, 0.650_173, -0.051_461],
    [-0.250_268, 1.204_414, 0.045_854],
    [-0.002_079, 0.048_952, 0.953_127],
];

impl Conditions {
    /// `white` is the adopted white's XYZ with Y = 100, `adapting_luminance`
    /// is in cd/m², and `background` is the background's Y relative to the
    /// white's 100.
    fn new(white: [f64; 3], adapting_luminance: f64, background: f64, surround: Surround) -> Conditions {
        let (factor, surround_impact, chromatic_induction) = match surround {
            Surround::Average => (1.0, 0.69, 1.0),
            Surround::Dim => (0.9, 0.59, 0.9),
            Surround::Dark => (0.8, 0.525, 0.8),
        };
        let k = 1.0 / (5.0 * adapting_luminance + 1.0);
        let k4 = k.powi(4);
        let luminance_level = 0.2 * k4 * (5.0 * adapting_luminance)
            + 0.1 * (1.0 - k4).powi(2) * (5.0 * adapting_luminance).cbrt();
        let background_ratio = background / white[1];
        let exponent = 1.48 + background_ratio.sqrt();
        let brightness_induction = 0.725 * (1.0 / background_ratio).powf(0.2);
        let degree = (factor * (1.0 - (1.0 / 3.6) * ((-adapting_luminance - 42.0) / 92.0).exp())).clamp(0.0, 1.0);

        let white_cones = multiply(&M16, white);
        let adaptation = white_cones.map(|cone| degree * white[1] / cone + 1.0 - degree);
        let mut conditions = Conditions {
            adaptation,
            luminance_level,
            background_ratio,
            exponent,
            brightness_induction,
            chromatic_induction,
            surround_impact,
            white_response: 0.0,
        };
        let white_adapted = conditions.compress(white_cones);
        conditions.white_response = conditions.achromatic(white_adapted);
        conditions
    }

    fn appearance(&self, xyz: [f64; 3]) -> Appearance {
        let adapted = self.compress(multiply(&M16, xyz));
        let [red, green, blue] = adapted;
        let a = red - 12.0 * green / 11.0 + blue / 11.0;
        let b = (red + green - 2.0 * blue) / 9.0;
        let hue = b.atan2(a).to_degrees().rem_euclid(360.0);

        let lightness = 100.0 * (self.achromatic(adapted) / self.white_response).powf(self.surround_impact * self.exponent);

        let eccentricity = 0.25 * ((hue.to_radians() + 2.0).cos() + 3.8);
        let t = (50_000.0 / 13.0 * self.chromatic_induction * self.brightness_induction * eccentricity * a.hypot(b))
            / (red + green + 21.0 / 20.0 * blue);
        let chroma = t.powf(0.9) * (lightness / 100.0).sqrt() * (1.64 - 0.29f64.powf(self.background_ratio)).powf(0.73);
        Appearance {
            lightness,
            colourfulness: chroma * self.luminance_level.powf(0.25),
            hue,
        }
    }

    /// The XYZ that looks like `looks` in these conditions: CAM16 run
    /// backwards.
    fn colour(&self, looks: Appearance) -> [f64; 3] {
        let lightness = looks.lightness;
        let chroma = looks.colourfulness / self.luminance_level.powf(0.25);
        let achromatic = self.white_response * (lightness / 100.0).powf(1.0 / (self.surround_impact * self.exponent));
        let p2 = achromatic / self.brightness_induction + 0.305;

        let (a, b) = if chroma <= 0.0 || lightness <= 0.0 {
            (0.0, 0.0)
        } else {
            let t = (chroma / ((lightness / 100.0).sqrt() * (1.64 - 0.29f64.powf(self.background_ratio)).powf(0.73)))
                .powf(1.0 / 0.9);
            let hue = looks.hue.to_radians();
            let eccentricity = 0.25 * ((hue + 2.0).cos() + 3.8);
            let p1 = 50_000.0 / 13.0 * self.chromatic_induction * self.brightness_induction * eccentricity / t;
            const P3: f64 = 21.0 / 20.0;
            let (sin, cos) = hue.sin_cos();
            if sin.abs() >= cos.abs() {
                let b = p2 * (2.0 + P3) * (460.0 / 1403.0)
                    / (p1 / sin + (2.0 + P3) * (220.0 / 1403.0) * (cos / sin) - 27.0 / 1403.0 + P3 * (6300.0 / 1403.0));
                (b * cos / sin, b)
            } else {
                let a = p2 * (2.0 + P3) * (460.0 / 1403.0)
                    / (p1 / cos + (2.0 + P3) * (220.0 / 1403.0) - (27.0 / 1403.0 - P3 * (6300.0 / 1403.0)) * (sin / cos));
                (a, a * sin / cos)
            }
        };

        let adapted = [
            (460.0 * p2 + 451.0 * a + 288.0 * b) / 1403.0,
            (460.0 * p2 - 891.0 * a - 261.0 * b) / 1403.0,
            (460.0 * p2 - 220.0 * a - 6300.0 * b) / 1403.0,
        ];
        let cones = self.expand(adapted);
        multiply(&spectral::invert(M16), cones)
    }

    /// Adapts cone responses to the white and compresses them as the eye
    /// does.
    fn compress(&self, cones: [f64; 3]) -> [f64; 3] {
        [0, 1, 2].map(|channel| {
            let adapted = self.adaptation[channel] * cones[channel];
            let scaled = (self.luminance_level * adapted.abs() / 100.0).powf(0.42);
            adapted.signum() * 400.0 * scaled / (scaled + 27.13) + 0.1
        })
    }

    /// Undoes `compress`.
    fn expand(&self, compressed: [f64; 3]) -> [f64; 3] {
        [0, 1, 2].map(|channel| {
            let response = compressed[channel] - 0.1;
            let magnitude = response.abs().min(399.999);
            let adapted =
                response.signum() * (100.0 / self.luminance_level) * (27.13 * magnitude / (400.0 - magnitude)).powf(1.0 / 0.42);
            adapted / self.adaptation[channel]
        })
    }

    fn achromatic(&self, [red, green, blue]: [f64; 3]) -> f64 {
        (2.0 * red + green + 0.05 * blue - 0.305) * self.brightness_induction
    }
}

fn multiply(matrix: &[[f64; 3]; 3], vector: [f64; 3]) -> [f64; 3] {
    matrix.map(|row| row[0] * vector[0] + row[1] * vector[1] + row[2] * vector[2])
}

pub(crate) fn srgb_decode(encoded: f64) -> f64 {
    if encoded <= 0.04045 {
        encoded / 12.92
    } else {
        ((encoded + 0.055) / 1.055).powf(2.4)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d65() -> [f64; 3] {
        white(spectral::D65_WHITE)
    }

    /// CAM16's worked example, as computed by the colour-science package
    /// (`colour.XYZ_to_CAM16` with its documented inputs).
    #[test]
    fn cam16_agrees_with_the_published_example() {
        let conditions = Conditions::new([95.05, 100.0, 108.88], 318.31, 20.0, Surround::Average);
        let looks = conditions.appearance([19.01, 20.0, 21.78]);
        assert!((looks.lightness - 41.7312).abs() < 0.001, "J was {}", looks.lightness);
        assert!((looks.colourfulness - 0.107_44).abs() < 0.001, "M was {}", looks.colourfulness);
        assert!((looks.hue - 217.068).abs() < 0.01, "h was {}", looks.hue);
    }

    #[test]
    fn a_colour_comes_back_from_its_appearance() {
        let conditions = Conditions::new(d65(), 40.0, 20.0, Surround::Dim);
        for xyz in [[41.2, 21.3, 1.9], [18.0, 30.0, 8.0], [5.0, 4.0, 30.0], [3.0, 3.1, 3.4]] {
            let back = conditions.colour(conditions.appearance(xyz));
            for channel in 0..3 {
                assert!((back[channel] - xyz[channel]).abs() < 1e-6, "{xyz:?} came back as {back:?}");
            }
        }
    }

    fn table(illuminance: f32, white_luminance: f32) -> Lut {
        Lut::print_to_screen(
            &PrintRoom { illuminance },
            &Screen {
                white_luminance,
                headroom: 4.0,
                surround: Surround::Dim,
            },
        )
    }

    #[test]
    fn paper_is_darker_on_a_brighter_screen() {
        let print = PrintRoom {
            illuminance: PRINT_ILLUMINANCE,
        };
        let paper = |white_luminance| {
            let screen = Screen {
                white_luminance,
                headroom: 4.0,
                surround: Surround::Dim,
            };
            Lut::print_to_screen(&print, &screen).apply([1.0; 3])[1]
        };
        let dim = paper(160.0);
        let bright = paper(500.0);
        assert!(bright < dim, "paper on a 500 cd/m² screen was {bright}, on a 160 cd/m² screen {dim}");
        // 500 lux puts paper at 500 / π ≈ 159 cd/m².
        assert!((bright * 500.0 - 159.0).abs() < 8.0, "paper on a 500 cd/m² screen was {bright} of its white");
    }

    #[test]
    fn more_light_on_the_print_makes_it_brighter_on_screen() {
        let screen_white = 300.0;
        let dim_room = table(250.0, screen_white).apply([1.0; 3])[1];
        let bright_room = table(1000.0, screen_white).apply([1.0; 3])[1];
        assert!(bright_room > dim_room, "paper was {bright_room} at 1000 lux and {dim_room} at 250");
    }

    #[test]
    fn paper_white_stays_close_to_neutral() {
        // The eye adapts most of the way to D50, so paper looks a little
        // warm, but not by much.
        let [red, green, blue] = table(PRINT_ILLUMINANCE, 200.0).apply([1.0; 3]);
        assert!(red >= blue, "paper came out as {:?}", [red, green, blue]);
        assert!((red - blue) / green < 0.15, "paper came out as {:?}", [red, green, blue]);
    }

    #[test]
    fn darker_greys_stay_darker() {
        let lut = table(PRINT_ILLUMINANCE, 200.0);
        let mut previous = -1.0;
        for step in 0..=20 {
            let grey = step as f32 / 20.0;
            let shown = lut.apply([grey; 3])[1];
            assert!(shown > previous, "grey {grey} showed as {shown}, below the grey before it");
            previous = shown;
        }
    }
}
