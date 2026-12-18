//! How unsteady film is from frame to frame: weave, as the film moves in
//! the gates of the camera, the printer and the projector, and flicker, as
//! the exposure each frame gets varies.
//!
//! Both are random, but each frame's share is worked out from the seed and
//! the frame's number alone, so any frame can be developed on its own, as
//! the editor does, and comes out as it does in a render.

use std::f64::consts::TAU;

use crate::develop::Settings;
use crate::film;

/// Root-mean-square weave across the film (left and right on the picture)
/// and along it (up and down) at `--weave 1`, in micrometres on the film.
/// This is our estimate for a well-kept camera, printer and projector
/// together: published steadiness specifications give tolerances, not
/// typical motion. Weave is fixed on the film, so a small frame such as
/// Super 8 weaves more for its size than Super 35.
const WEAVE_ACROSS_UM: f64 = 12.0;
const WEAVE_ALONG_UM: f64 = 8.0;

/// Root-mean-square flicker at `--flicker 1`, in stops of exposure: the
/// camera's shutter and the processing never give two frames quite the
/// same exposure.
const FLICKER_STOPS: f64 = 0.03;

/// Weave is half drift, as the film wanders against its edge guide over a
/// second or two, and half jitter from one frame to the next, as the claw
/// and the sprockets pull it down. The drift is this many slow waves, each
/// with a period, in frames, between these.
const DRIFT_WAVES: u32 = 3;
const SHORTEST_DRIFT_FRAMES: f64 = 8.0;
const LONGEST_DRIFT_FRAMES: f64 = 48.0;

/// Separate random streams, so that weave across, weave along and flicker
/// are unrelated.
const ACROSS: u32 = 1;
const ALONG: u32 = 2;
const FLICKER: u32 = 3;

/// How far a frame has moved, in pixels: right and down.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Offset {
    pub x: f32,
    pub y: f32,
}

/// The settings to develop frame `index` of a clip with: its own crystals,
/// and its exposure moved by its flicker.
pub fn frame_settings(settings: &Settings, index: u64) -> Settings {
    let mut frame = settings.clone();
    // Consecutive seeds give unrelated crystals, because every stream
    // starts by hashing the seed.
    frame.seed = settings.seed.wrapping_add(index as u32);
    let flicker = f64::from(settings.flicker) * FLICKER_STOPS * normal(settings.seed, index, FLICKER, 0);
    frame.exposure_stops += flicker as f32;
    frame
}

/// How far frame `index` of a clip developed with `settings` has woven,
/// in pixels of a frame `width` by `height`.
pub fn weave(settings: &Settings, index: u64, width: usize, height: usize) -> Offset {
    let pitch_um = f64::from(settings.frame_long_mm) * 1000.0 / width.max(height) as f64;
    let amount = f64::from(settings.weave);
    let across = WEAVE_ACROSS_UM * amount * unsteadiness(settings.seed, index, ACROSS);
    let along = WEAVE_ALONG_UM * amount * unsteadiness(settings.seed, index, ALONG);
    Offset {
        x: (across / pitch_um) as f32,
        y: (along / pitch_um) as f32,
    }
}

/// The width and height of a frame, in pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Size {
    pub width: usize,
    pub height: usize,
}

/// `image`, rows of RGBA of size `from`, scaled to `to` and moved by
/// `offset` pixels of `to`. The pixels along each edge are repeated into
/// the gap a move opens, standing in for the picture beyond the
/// projector's aperture, which a real print has.
///
/// The image is resampled with Catmull-Rom's cubic, row by row and then
/// column by column. Unlike a straight line between neighbours, it keeps
/// a frame moved half a pixel as sharp as one moved a whole pixel, so the
/// sharpness doesn't flicker with the weave.
pub fn projected(image: &[f32], from: Size, to: Size, offset: Offset) -> Vec<f32> {
    let columns = taps(from.width, to.width, offset.x);
    let rows = taps(from.height, to.height, offset.y);

    // Across first: each row of `from`, `to.width` wide.
    let mut across = vec![0.0f32; from.height * to.width * 4];
    let threads = crate::video::threads();
    let rows_per_thread = from.height.div_ceil(threads);
    std::thread::scope(|scope| {
        for (chunk, out) in across.chunks_mut(rows_per_thread * to.width * 4).enumerate() {
            let columns = &columns;
            scope.spawn(move || {
                for (row_in_chunk, out_row) in out.chunks_exact_mut(to.width * 4).enumerate() {
                    let y = chunk * rows_per_thread + row_in_chunk;
                    let source = &image[y * from.width * 4..(y + 1) * from.width * 4];
                    for (pixel, tap) in out_row.as_chunks_mut::<4>().0.iter_mut().zip(columns) {
                        for (channel, value) in pixel.iter_mut().enumerate() {
                            *value = (0..4)
                                .map(|i| tap.weights[i] * source[tap.indices[i] * 4 + channel])
                                .sum();
                        }
                    }
                }
            });
        }
    });

    // Then down: each row of the result from four rows of `across`.
    let mut projected = vec![0.0f32; to.height * to.width * 4];
    let row_length = to.width * 4;
    let rows_per_thread = to.height.div_ceil(threads);
    std::thread::scope(|scope| {
        for (chunk, out) in projected.chunks_mut(rows_per_thread * row_length).enumerate() {
            let (rows, across) = (&rows, &across);
            scope.spawn(move || {
                for (row_in_chunk, out_row) in out.chunks_exact_mut(row_length).enumerate() {
                    let tap = &rows[chunk * rows_per_thread + row_in_chunk];
                    let sources = tap
                        .indices
                        .map(|row| &across[row * row_length..(row + 1) * row_length]);
                    for (x, value) in out_row.iter_mut().enumerate() {
                        *value = (0..4).map(|i| tap.weights[i] * sources[i][x]).sum();
                    }
                }
            });
        }
    });
    projected
}

/// The four pixels of a row or column `from` long that one pixel of
/// `to` is read from, and their weights.
struct Tap {
    indices: [usize; 4],
    weights: [f32; 4],
}

/// The taps for each pixel of a row or column `to` long, read from one
/// `from` long and moved by `offset` pixels of `to`.
fn taps(from: usize, to: usize, offset: f32) -> Vec<Tap> {
    let scale = from as f64 / to as f64;
    (0..to)
        .map(|x| {
            // The centre of pixel `x`, before the move, in `from`'s pixels.
            let position = (x as f64 + 0.5 - f64::from(offset)) * scale - 0.5;
            let first = position.floor();
            let t = (position - first) as f32;
            let index = |step: i64| (first as i64 + step).clamp(0, from as i64 - 1) as usize;
            Tap {
                indices: [index(-1), index(0), index(1), index(2)],
                weights: catmull_rom(t),
            }
        })
        .collect()
}

/// Catmull-Rom's weights for the four pixels around a point `t` of the
/// way from the second to the third.
fn catmull_rom(t: f32) -> [f32; 4] {
    let t2 = t * t;
    let t3 = t2 * t;
    [
        0.5 * (-t3 + 2.0 * t2 - t),
        0.5 * (3.0 * t3 - 5.0 * t2 + 2.0),
        0.5 * (-3.0 * t3 + 4.0 * t2 + t),
        0.5 * (t3 - t2),
    ]
}

/// A random displacement with a mean of 0 and a variance of 1 for frame
/// `index` along `axis`: half slow drift, half jitter.
fn unsteadiness(seed: u32, index: u64, axis: u32) -> f64 {
    let mut drift = 0.0;
    for wave in 0..DRIFT_WAVES {
        // The waves' periods and phases belong to the clip, not the frame.
        let period = SHORTEST_DRIFT_FRAMES
            + (LONGEST_DRIFT_FRAMES - SHORTEST_DRIFT_FRAMES) * uniform(seed, u64::MAX, axis, 2 * wave);
        let phase = TAU * uniform(seed, u64::MAX, axis, 2 * wave + 1);
        drift += (TAU * index as f64 / period + phase).sin();
    }
    // A sine wave has a variance of a half, so the waves together have
    // one of `DRIFT_WAVES / 2`.
    let drift = drift / (f64::from(DRIFT_WAVES) / 2.0).sqrt();
    let jitter = normal(seed, index, axis, 0);
    (drift + jitter) / 2f64.sqrt()
}

/// A normally distributed random number for frame `index`, from `stream`.
fn normal(seed: u32, index: u64, stream: u32, draw: u32) -> f64 {
    film::inverse_normal_cdf(uniform(seed, index, stream, draw))
}

/// A random number strictly between 0 and 1 for frame `index`, from
/// `stream`. `draw` tells apart several numbers from one stream and frame.
fn uniform(seed: u32, index: u64, stream: u32, draw: u32) -> f64 {
    let mut bits = film::hash(seed);
    bits = film::hash(bits ^ index as u32);
    bits = film::hash(bits ^ (index >> 32) as u32);
    bits = film::hash(bits ^ stream);
    bits = film::hash(bits ^ draw);
    // The middle of one of 2^24 equal steps, so never 0 or 1.
    (f64::from(bits >> 8) + 0.5) / 16_777_216.0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings(weave: f32, flicker: f32) -> Settings {
        Settings {
            weave,
            flicker,
            ..crate::video::tests::test_settings()
        }
    }

    /// The root-mean-square of `values`.
    fn rms(values: impl Iterator<Item = f64>) -> f64 {
        let (sum, count) = values.fold((0.0, 0), |(sum, count), value| (sum + value * value, count + 1));
        (sum / count as f64).sqrt()
    }

    #[test]
    fn weave_has_the_size_it_is_meant_to() {
        // On a frame 1000 pixels wide, one pixel is a thousandth of the
        // frame's width.
        let settings = Settings {
            frame_long_mm: 1.0,
            ..settings(1.0, 0.0)
        };
        let offsets: Vec<Offset> = (0..20_000)
            .map(|index| weave(&settings, index, 1000, 500))
            .collect();
        let across = rms(offsets.iter().map(|offset| f64::from(offset.x)));
        let along = rms(offsets.iter().map(|offset| f64::from(offset.y)));
        assert!(
            (across - WEAVE_ACROSS_UM).abs() < 0.1 * WEAVE_ACROSS_UM,
            "across: {across} µm"
        );
        assert!(
            (along - WEAVE_ALONG_UM).abs() < 0.1 * WEAVE_ALONG_UM,
            "along: {along} µm"
        );
    }

    #[test]
    fn a_smaller_frame_weaves_more_for_its_size() {
        let super_35 = settings(1.0, 0.0);
        let super_8 = Settings {
            frame_long_mm: 5.79,
            ..super_35.clone()
        };
        let moved = |settings: &Settings| weave(settings, 7, 1920, 1080).x.abs();
        let ratio = moved(&super_8) / moved(&super_35);
        let expected = super_35.frame_long_mm / 5.79;
        assert!(
            (ratio - expected).abs() < 1e-3 * expected,
            "{ratio} against {expected}"
        );
    }

    #[test]
    fn no_weave_and_no_flicker_leave_frames_alone() {
        let settings = settings(0.0, 0.0);
        assert_eq!(weave(&settings, 12, 64, 48), Offset { x: 0.0, y: 0.0 });
        assert_eq!(
            frame_settings(&settings, 12).exposure_stops,
            settings.exposure_stops
        );
    }

    #[test]
    fn flicker_changes_each_frames_exposure_by_its_size() {
        let settings = settings(0.0, 1.0);
        let stops = rms((0..20_000).map(|index| {
            f64::from(frame_settings(&settings, index).exposure_stops - settings.exposure_stops)
        }));
        assert!(
            (stops - FLICKER_STOPS).abs() < 0.1 * FLICKER_STOPS,
            "{stops} stops"
        );
    }

    #[test]
    fn a_frame_weaves_the_same_however_it_is_reached() {
        let settings = settings(1.0, 1.0);
        let first = weave(&settings, 300, 1920, 1080);
        let again = weave(&settings, 300, 1920, 1080);
        assert_eq!(first, again);
        assert_eq!(
            frame_settings(&settings, 300).exposure_stops,
            frame_settings(&settings, 300).exposure_stops
        );
    }

    /// A picture `width` by `height` whose pixels are their column number
    /// in every channel.
    fn columns(width: usize, height: usize) -> Vec<f32> {
        (0..height)
            .flat_map(|_| (0..width).flat_map(|x| [x as f32; 4]))
            .collect()
    }

    /// The red of each pixel of the first row of `image`.
    fn first_row(image: &[f32], width: usize) -> Vec<f32> {
        image[..width * 4]
            .as_chunks::<4>()
            .0
            .iter()
            .map(|pixel| pixel[0])
            .collect()
    }

    #[test]
    fn a_whole_pixel_move_moves_the_picture() {
        let size = Size { width: 4, height: 2 };
        let moved = projected(&columns(4, 2), size, size, Offset { x: 1.0, y: 0.0 });
        // Each row moves right a pixel, and its first pixel repeats.
        assert_eq!(first_row(&moved, 4), [0.0, 0.0, 1.0, 2.0]);
    }

    #[test]
    fn a_half_pixel_move_lands_between_pixels() {
        let size = Size { width: 8, height: 2 };
        let moved = projected(&columns(8, 2), size, size, Offset { x: 0.5, y: 0.0 });
        // Away from the edges, each pixel shows the picture half a pixel to
        // its left.
        for (x, red) in first_row(&moved, 8).into_iter().enumerate().take(6).skip(2) {
            assert!((red - (x as f32 - 0.5)).abs() < 1e-5, "pixel {x} is {red}");
        }
    }

    #[test]
    fn scaling_up_keeps_the_picture_in_place() {
        let from = Size { width: 8, height: 4 };
        let to = Size { width: 16, height: 8 };
        let scaled = projected(&columns(8, 4), from, to, Offset { x: 0.0, y: 0.0 });
        // Pixel x of the larger picture covers half of pixel x / 2 of the
        // smaller one, so its centre is at (x + 0.5) / 2 - 0.5 there.
        for (x, red) in first_row(&scaled, 16).into_iter().enumerate().take(12).skip(4) {
            let expected = (x as f32 + 0.5) / 2.0 - 0.5;
            assert!(
                (red - expected).abs() < 1e-5,
                "pixel {x} is {red}, not {expected}"
            );
        }
        assert_eq!(scaled.len(), 16 * 8 * 4);
    }
}
