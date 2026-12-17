//! Film stocks: the physical parameters of each emulsion.
//!
//! A stock is built from two parts. Its datasheet (`datasheets.rs`) holds
//! what a manufacturer publishes, or what we chose for an invented stock:
//! speed, contrast, granularity, spectral sensitivity and the build of the
//! film. Its calibration (`calibrated.rs`, written by `soup calibrate`)
//! holds the crystal sizes, counts and dye amounts that make the simulated
//! emulsion measure the way the datasheet says.

use std::sync::OnceLock;

use crate::calibrated;
use crate::datasheets::{self, Datasheet};
use crate::spectral;

/// One emulsion within a colour record. Real films coat two or three
/// emulsions per record: a fast one with large crystals and a slow one with
/// small crystals. Their sum gives the long straight part of the
/// characteristic curve.
#[derive(Debug, Clone, Copy)]
pub struct Emulsion {
    /// Median equivalent-circle diameter of the crystals, in micrometres.
    pub median_diameter_um: f32,
    /// Standard deviation of ln(diameter). Wider spreads give lower contrast
    /// and more latitude.
    pub size_spread: f32,
    /// Crystals per square micrometre of film.
    pub crystals_per_um2: f32,
    /// Fraction of incident photons a crystal absorbs (after spectral
    /// sensitising), relative to the stock's `photons_per_um2_at_grey`.
    pub sensitivity: f32,
    /// Optical density this emulsion adds when every crystal develops.
    pub dmax: f32,
}

/// The emulsions that record one colour (or the single record of a
/// black-and-white film).
#[derive(Debug, Clone)]
pub struct Layer {
    pub name: &'static str,
    pub emulsions: Vec<Emulsion>,
}

/// Light that passes through the emulsion, reflects off the back of the
/// film base and exposes the emulsion again on its way back.
#[derive(Debug, Clone, Copy)]
pub struct Halation {
    /// Gaussian radius (sigma) of the near glow, in micrometres on the film.
    pub near_um: f32,
    /// Gaussian radius (sigma) of the far glow, in micrometres on the film.
    pub far_um: f32,
    /// How much of each layer's exposure (column) returns to each layer
    /// (row) through the near glow.
    pub near: [[f32; 3]; 3],
    /// The same for the far glow.
    pub far: [[f32; 3]; 3],
}

/// Development effects that spread through the developer and the emulsion:
/// local exhaustion of the developer (edge effects) and the inhibitors that
/// DIR couplers release where dye forms (inter-image effects).
#[derive(Debug, Clone, Copy)]
pub struct Adjacency {
    /// Gaussian radius (sigma) over which inhibitors diffuse, in
    /// micrometres.
    pub diffusion_um: f32,
    /// How strongly expected density in each layer (column) slows
    /// development in each layer (row).
    pub inhibition: [[f32; 3]; 3],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    ColourNegative,
    BlackAndWhite,
}

/// Whether a colour negative's couplers are coloured to mask its dyes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mask {
    /// Coloured masking couplers, which give the film its orange base. As
    /// dye forms, the couplers it uses lose their colour, which cancels
    /// most of the dye's absorption outside its own band.
    Orange,
    /// No masking couplers, as on Harman Phoenix and black-and-white film.
    Absent,
}

#[derive(Debug, Clone)]
pub struct Stock {
    /// The name used on the command line.
    pub name: &'static str,
    pub description: &'static str,
    pub kind: Kind,
    /// The speed the camera meters for.
    pub exposure_index: f32,
    /// Colour temperature of the light the film is balanced for. A RAW file
    /// is decoded with this white point, so daylight scenes on a tungsten
    /// stock come out blue, as they would on film.
    pub balance_kelvin: f32,
    /// Photons absorbed per square micrometre of crystal at middle grey
    /// (a linear scene value of 0.18), for an emulsion of sensitivity 1.
    /// The same light reaches every stock at the same exposure, so this
    /// only depends on the speed the camera meters for.
    pub photons_per_um2_at_grey: f32,
    /// Photons a crystal must absorb to hold a stable latent image.
    pub latent_threshold: u32,
    /// Development rate of a crystal that just holds a latent image, per
    /// unit of standard development time.
    pub develop_rate: f32,
    /// Development rate of a crystal one photon short of a latent image,
    /// relative to `develop_rate`. Long (pushed) development reaches these.
    pub sub_latent_rate: f32,
    /// Development rate of crystals with no latent image (chemical fog),
    /// relative to `develop_rate`.
    pub fog_rate: f32,
    /// Exposure of each layer (row) from linear scene RGB (columns). Each
    /// row sums to 1, so a neutral grey exposes every layer equally.
    pub spectral: [[f32; 3]; 3],
    pub layers: Vec<Layer>,
    pub halation: Halation,
    pub adjacency: Adjacency,
    /// Gaussian radius (sigma) of the dye cloud each developed crystal
    /// leaves (or of its clump of silver filaments), as a multiple of the
    /// crystal's diameter. Only the grain microscope draws single clouds.
    pub dye_cloud_ratio: f32,
    /// Gaussian radius (sigma), in micrometres, of everything that spreads
    /// the image at scan time beyond the crystals themselves: dye clouds
    /// from crystals at different depths, light scattered in the emulsion,
    /// and the scanner's optics. The full frame is blurred by this.
    pub scan_spread_um: f32,
    /// Density the scanner reads in each channel (row) from each dye
    /// (column), after the orange mask has cancelled most of the dyes'
    /// unwanted absorptions.
    pub dye_crosstalk: [[f32; 3]; 3],
    /// Density of the film base plus orange mask in each scanner channel.
    /// Only the grain microscope shows it; the scan divides it out.
    pub base_density: [f32; 3],
    /// Whether the couplers are coloured to mask the dyes.
    pub mask: Mask,
}

/// Photons absorbed per square micrometre of crystal at middle grey, for
/// an emulsion of sensitivity 1, when the camera meters for ISO 100. Faster
/// film is exposed to proportionally less light.
const PHOTONS_PER_UM2_AT_GREY_AT_ISO_100: f32 = 35.0;

/// The scales `soup calibrate` fits so a stock's emulsions measure the way
/// its datasheet says.
#[derive(Debug, Clone, PartialEq)]
pub struct Calibration {
    pub stock: &'static str,
    /// Multiplies every crystal diameter. This sets the film speed.
    pub size_scale: f32,
    /// One per layer, in the datasheet's order.
    pub layers: Vec<LayerCalibration>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LayerCalibration {
    /// Multiplies the layer's sensitivity, so all layers reach their speed
    /// point at the same exposure.
    pub sensitivity: f32,
    /// Multiplies the dye (or silver) each emulsion makes. This sets the
    /// layer's contrast.
    pub dmax_scale: f32,
    /// Multiplies the number of crystals. This sets the layer's
    /// granularity.
    pub count_scale: f32,
}

impl Calibration {
    /// The calibration a stock starts from before it has been fitted.
    pub fn unfitted(sheet: &Datasheet) -> Calibration {
        let layer = LayerCalibration {
            sensitivity: 1.0,
            dmax_scale: 1.0,
            count_scale: 1.0,
        };
        Calibration {
            stock: sheet.name,
            size_scale: 1.0,
            layers: vec![layer; sheet.layers.len()],
        }
    }
}

impl Stock {
    pub fn layer_count(&self) -> usize {
        self.layers.len()
    }

    /// The stock described by `sheet`, with its emulsions scaled by
    /// `calibration`.
    pub fn build(sheet: &Datasheet, calibration: &Calibration) -> Stock {
        assert_eq!(
            sheet.layers.len(),
            calibration.layers.len(),
            "the calibration of {} has the wrong number of layers",
            sheet.name
        );
        let sensitivities: Vec<&[spectral::Lobe]> =
            sheet.layers.iter().map(|layer| layer.sensitivity).collect();
        let rows = spectral::exposure_matrix(&sensitivities, sheet.balance_kelvin);
        // The GPU always reads three rows; a black-and-white stock repeats
        // its one.
        let spectral = [0, 1, 2].map(|row| rows[row.min(rows.len() - 1)]);

        let layers = sheet
            .layers
            .iter()
            .zip(&calibration.layers)
            .map(|(layer, scale)| Layer {
                name: layer.name,
                emulsions: sheet
                    .structure
                    .iter()
                    .map(|shape| Emulsion {
                        median_diameter_um: shape.diameter_um * calibration.size_scale,
                        size_spread: shape.size_spread,
                        crystals_per_um2: shape.crystals_per_um2 * scale.count_scale,
                        sensitivity: shape.sensitivity * scale.sensitivity,
                        dmax: shape.dmax * scale.dmax_scale,
                    })
                    .collect(),
            })
            .collect();

        Stock {
            name: sheet.name,
            description: sheet.description,
            kind: sheet.kind,
            exposure_index: sheet.exposure_index,
            balance_kelvin: sheet.balance_kelvin,
            photons_per_um2_at_grey: PHOTONS_PER_UM2_AT_GREY_AT_ISO_100 * 100.0 / sheet.exposure_index,
            latent_threshold: 4,
            develop_rate: 0.35,
            sub_latent_rate: 0.12,
            fog_rate: 0.02,
            spectral,
            layers,
            halation: sheet.halation,
            adjacency: sheet.adjacency,
            dye_cloud_ratio: sheet.dye_cloud_ratio,
            scan_spread_um: sheet.scan_spread_um,
            dye_crosstalk: sheet.dye_crosstalk,
            base_density: sheet.base_density,
            mask: sheet.mask,
        }
    }
}

/// Every stock, built from its datasheet and calibration the first time
/// it is asked for.
pub fn all() -> &'static [Stock] {
    static STOCKS: OnceLock<Vec<Stock>> = OnceLock::new();
    STOCKS.get_or_init(|| {
        let calibrations = calibrated::all();
        datasheets::ALL
            .iter()
            .map(|sheet| {
                let calibration = calibrations
                    .iter()
                    .find(|calibration| calibration.stock == sheet.name)
                    .cloned()
                    .unwrap_or_else(|| Calibration::unfitted(sheet));
                Stock::build(sheet, &calibration)
            })
            .collect()
    })
}

/// The stock called `name`. Case and punctuation don't matter, so
/// `Portra 400`, `portra-400` and `portra400` are the same stock.
pub fn by_name(name: &str) -> Option<&'static Stock> {
    let wanted = normalise_name(name);
    all().iter().find(|stock| normalise_name(stock.name) == wanted)
}

pub fn normalise_name(name: &str) -> String {
    name.chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .map(|c| c.to_ascii_lowercase())
        .collect()
}
