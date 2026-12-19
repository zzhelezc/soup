//! Fits the emulsions a group of stocks share to those stocks' published
//! characteristic curves.
//!
//! `soup calibrate` gives each stock its sheet's speed, contrast around
//! middle grey and granularity by scaling the emulsions its datasheet
//! names. The shape of the curve away from middle grey comes from the
//! emulsions themselves: how far apart in speed they are, how even their
//! crystals are in size, and how much dye each can form. Stocks of one kind
//! share a set of emulsions (a structure in `datasheets.rs`), so fitting
//! that set to the stocks whose curves have been traced into `reference.rs`
//! also improves the stocks that share it and have no traced curves.
//!
//! Each candidate set is calibrated for every traced stock before it is
//! scored, because that is how it would be used.

use std::fmt::Write;

use crate::calibrate;
use crate::datasheets::{Datasheet, EmulsionShape};
use crate::reference::Reference;
use crate::stock::{Calibration, Stock};
use crate::validate;

/// A stock with traced curves, and the calibration to start each candidate
/// from.
pub struct Traced<'a> {
    pub sheet: &'a Datasheet,
    pub reference: &'a Reference,
    pub start: Calibration,
}

pub struct Fitted {
    pub structure: Vec<EmulsionShape>,
    /// How far each stock's curves were from its sheet's with the structure
    /// the fit started from, in the order the stocks were given.
    pub error_before: Vec<f32>,
    /// The same with the fitted structure.
    pub error_after: Vec<f32>,
}

/// The step the search starts with: a factor of e^0.3 in sensitivity and
/// dye, and 0.08 in the spread of ln(diameter).
const FIRST_STEP: f32 = 0.3;
const FIRST_SPREAD_STEP: f32 = 0.08;
/// The search stops once its step has halved this many times.
const HALVINGS: u32 = 4;
/// Narrower than this and a size table's 32 classes are all but one size.
const NARROWEST_SPREAD: f32 = 0.1;
/// Wider than this and an emulsion's crystals are less even in size than
/// any real emulsion's. The search will widen them further if allowed,
/// because that straightens the curve too, at the cost of about twice the
/// crystals for the same granularity.
const WIDEST_SPREAD: f32 = 0.5;

/// One number the search may change.
#[derive(Debug, Clone, Copy)]
enum Parameter {
    /// The natural logarithm of an emulsion's sensitivity.
    Sensitivity(usize),
    /// The spread of an emulsion's crystal sizes.
    Spread(usize),
    /// The natural logarithm of the density an emulsion can form.
    Dye(usize),
}

/// Changes `structure` until the curves of the `traced` stocks are as close
/// to their sheets' as the search can make them, and calls `progress` with
/// the error each time it falls.
///
/// The search moves one number at a time by a fixed step, keeps a move that
/// lowers the error, and halves the step once no move helps. The first
/// emulsion's sensitivity and dye are left alone: calibration scales every
/// emulsion's together, so only their ratios shape the curve. Diameters and
/// crystal counts are left alone too; they set the grain.
pub fn fit(traced: &[Traced], structure: &[EmulsionShape], mut progress: impl FnMut(f32)) -> Fitted {
    let mut parameters = Vec::new();
    for emulsion in 0..structure.len() {
        if emulsion > 0 {
            parameters.push(Parameter::Sensitivity(emulsion));
            parameters.push(Parameter::Dye(emulsion));
        }
        parameters.push(Parameter::Spread(emulsion));
    }

    let mut best = structure.to_vec();
    let error_before = errors(traced, &best);
    let mut best_error = combined(&error_before);
    progress(best_error);

    let mut scale = 1.0;
    for _ in 0..=HALVINGS {
        loop {
            let mut improved = false;
            for &parameter in &parameters {
                for direction in [1.0, -1.0] {
                    let Some(candidate) = moved(&best, parameter, direction * scale) else {
                        continue;
                    };
                    let error = combined(&errors(traced, &candidate));
                    if error < best_error {
                        best = candidate;
                        best_error = error;
                        improved = true;
                        progress(best_error);
                        break;
                    }
                }
            }
            if !improved {
                break;
            }
        }
        scale /= 2.0;
    }

    Fitted {
        error_after: errors(traced, &best),
        error_before,
        structure: best,
    }
}

/// `structure` with one number moved by `steps` first steps, or `None` if
/// that would take it out of range.
fn moved(structure: &[EmulsionShape], parameter: Parameter, steps: f32) -> Option<Vec<EmulsionShape>> {
    let mut structure = structure.to_vec();
    match parameter {
        Parameter::Sensitivity(emulsion) => structure[emulsion].sensitivity *= (steps * FIRST_STEP).exp(),
        Parameter::Dye(emulsion) => structure[emulsion].dmax *= (steps * FIRST_STEP).exp(),
        Parameter::Spread(emulsion) => {
            let spread = structure[emulsion].size_spread + steps * FIRST_SPREAD_STEP;
            if !(NARROWEST_SPREAD..=WIDEST_SPREAD).contains(&spread) {
                return None;
            }
            structure[emulsion].size_spread = spread;
        }
    }
    Some(structure)
}

/// How far each traced stock's characteristic curves are from its sheet's
/// in shape when it is built from `structure` and calibrated: the RMS of
/// `validate::shape_errors` over every curve the sheet plots.
fn errors(traced: &[Traced], structure: &[EmulsionShape]) -> Vec<f32> {
    // A datasheet holds its structure for the life of the program, and the
    // search tries a few hundred of them, so each is leaked.
    let structure: &'static [EmulsionShape] = Box::leak(structure.to_vec().into_boxed_slice());
    std::thread::scope(|scope| {
        let workers: Vec<_> = traced
            .iter()
            .map(|traced| {
                scope.spawn(move || {
                    let sheet = Datasheet {
                        structure,
                        ..*traced.sheet
                    };
                    let (calibration, _) = calibrate::calibrate(&sheet, &traced.start);
                    let stock = Stock::build(&sheet, &calibration);
                    let error = validate::rms(validate::shape_errors(&stock, traced.reference).into_iter());
                    // A structure that calibration can't bring to the
                    // sheet's numbers scores as the worst there is.
                    if error.is_finite() { error } else { f32::INFINITY }
                })
            })
            .collect();
        workers
            .into_iter()
            .map(|worker| worker.join().expect("a fitting thread panicked"))
            .collect()
    })
}

fn combined(errors: &[f32]) -> f32 {
    validate::rms(errors.iter().copied())
}

/// Rust source for `structure`, to paste into `src/datasheets.rs`.
pub fn source(structure: &[EmulsionShape]) -> String {
    let mut out = String::from("&[\n");
    for emulsion in structure {
        let _ = writeln!(out, "    EmulsionShape {{");
        let _ = writeln!(out, "        diameter_um: {:?},", emulsion.diameter_um);
        let _ = writeln!(out, "        size_spread: {:?},", round(emulsion.size_spread));
        let _ = writeln!(out, "        crystals_per_um2: {:?},", emulsion.crystals_per_um2);
        let _ = writeln!(out, "        sensitivity: {:?},", round(emulsion.sensitivity));
        let _ = writeln!(out, "        dmax: {:?},", round(emulsion.dmax));
        let _ = writeln!(out, "    }},");
    }
    out.push_str("];\n");
    out
}

/// `value` to three significant figures, which is finer than the search's
/// last step.
fn round(value: f32) -> f32 {
    let scale = 10f32.powf(2.0 - value.abs().log10().floor());
    (value * scale).round() / scale
}

#[cfg(test)]
mod tests {
    use super::*;

    const EMULSION: EmulsionShape = EmulsionShape {
        diameter_um: 1.0,
        size_spread: 0.46,
        crystals_per_um2: 1.0,
        sensitivity: 0.25,
        dmax: 0.6,
    };

    #[test]
    fn a_move_changes_one_number() {
        let structure = [EMULSION, EMULSION];
        let moved = moved(&structure, Parameter::Sensitivity(1), 1.0).expect("the move is in range");
        assert_eq!(moved[0], EMULSION);
        assert!((moved[1].sensitivity - 0.25 * FIRST_STEP.exp()).abs() < 1e-6);
        assert_eq!(moved[1].dmax, EMULSION.dmax);
        assert_eq!(moved[1].size_spread, EMULSION.size_spread);
    }

    #[test]
    fn spreads_stay_in_range() {
        let structure = [EMULSION];
        assert!(moved(&structure, Parameter::Spread(0), 1.0).is_none());
        assert!(moved(&structure, Parameter::Spread(0), -1.0).is_some());
    }

    #[test]
    fn source_rounds_to_three_figures() {
        let fitted = EmulsionShape {
            sensitivity: 0.030_214,
            dmax: 0.712_49,
            ..EMULSION
        };
        let source = source(&[fitted]);
        assert!(source.contains("sensitivity: 0.0302,"), "{source}");
        assert!(source.contains("dmax: 0.712,"), "{source}");
    }
}
