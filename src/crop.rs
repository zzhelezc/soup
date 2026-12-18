//! Cropping a print to an aspect ratio, as a printer masks part of the
//! negative. The whole frame is developed, so halation and the lab's
//! metering see all of it, and the print is cut afterwards.
//!
//! The editor shows a crop as a rectangle on the whole frame, which is
//! moved by dragging inside it and resized by dragging its corners and
//! edges (see `Rect::dragged`).

use std::borrow::Cow;

/// Which part of a print to keep.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Crop {
    /// Width over height of the part kept, or None for the whole frame.
    pub aspect: Option<f32>,
    /// Where the middle of the part kept is, as fractions of the frame's
    /// width and height from its top left.
    pub centre: [f32; 2],
    /// How big the part kept is: 1 for the largest of its aspect that fits
    /// in the frame.
    pub size: f32,
}

/// The whole frame.
pub const WHOLE: Crop = Crop {
    aspect: None,
    centre: [0.5, 0.5],
    size: 1.0,
};

/// The smallest a crop's rectangle may be dragged to, along each side, as
/// a fraction of the frame's height.
const SMALLEST: f64 = 0.05;

/// A rectangle on the frame, in fractions of the frame's width and height,
/// from its top left.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    pub left: f64,
    pub top: f64,
    pub width: f64,
    pub height: f64,
}

/// Where a drag took hold of a crop's rectangle, along one side of the
/// frame: at its left or top edge, between its edges, or at its right or
/// bottom edge.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Start,
    Middle,
    End,
}

/// Where a drag took hold of a crop's rectangle: at a corner, at an edge
/// (one side `Middle`), or inside it, to move it (both `Middle`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Grab {
    pub x: Side,
    pub y: Side,
}

/// A rectangle of pixels, from its top left.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Area {
    pub x: usize,
    pub y: usize,
    pub width: usize,
    pub height: usize,
}

impl Crop {
    /// The largest crop of `aspect` that fits, in the middle of the frame.
    pub fn centred(aspect: f32) -> Crop {
        Crop {
            aspect: Some(aspect),
            ..WHOLE
        }
    }

    /// The pixels kept of a frame `width` by `height`. A centre too near
    /// an edge for the crop to fit is moved in until it does.
    pub fn area(&self, width: usize, height: usize) -> Area {
        let Some(aspect) = self.aspect else {
            return Area {
                x: 0,
                y: 0,
                width,
                height,
            };
        };
        let (frame_width, frame_height) = (width as f32, height as f32);
        let (largest_width, largest_height) = if aspect >= frame_width / frame_height {
            (frame_width, frame_width / aspect)
        } else {
            (frame_height * aspect, frame_height)
        };
        let size = self.size.clamp(0.05, 1.0);
        let kept_width = (largest_width * size).round().clamp(1.0, frame_width);
        let kept_height = (largest_height * size).round().clamp(1.0, frame_height);
        let left = (self.centre[0] * frame_width - kept_width / 2.0).clamp(0.0, frame_width - kept_width);
        let top = (self.centre[1] * frame_height - kept_height / 2.0).clamp(0.0, frame_height - kept_height);
        Area {
            x: left.round() as usize,
            y: top.round() as usize,
            width: kept_width as usize,
            height: kept_height as usize,
        }
    }
}

impl Crop {
    /// The crop's rectangle on a frame whose width over its height is
    /// `frame_aspect`. A centre too near an edge for the crop to fit is
    /// moved in until it does, as `area` moves it.
    pub fn rect(&self, frame_aspect: f64) -> Rect {
        let Some(aspect) = self.aspect else {
            return Rect {
                left: 0.0,
                top: 0.0,
                width: 1.0,
                height: 1.0,
            };
        };
        let aspect = aspect as f64;
        let (largest_width, largest_height) = if aspect >= frame_aspect {
            (1.0, frame_aspect / aspect)
        } else {
            (aspect / frame_aspect, 1.0)
        };
        let size = (self.size as f64).clamp(0.05, 1.0);
        let (width, height) = (largest_width * size, largest_height * size);
        Rect {
            left: (self.centre[0] as f64 - width / 2.0).clamp(0.0, 1.0 - width),
            top: (self.centre[1] as f64 - height / 2.0).clamp(0.0, 1.0 - height),
            width,
            height,
        }
    }

    /// The crop that keeps `rect` of a frame whose width over its height
    /// is `frame_aspect`. Its shape is `aspect`, if given, so that a crop
    /// dragged at a chosen shape keeps it exactly; otherwise the
    /// rectangle's own.
    pub fn from_rect(rect: Rect, frame_aspect: f64, aspect: Option<f32>) -> Crop {
        let aspect = aspect.map_or(rect.width * frame_aspect / rect.height, f64::from);
        let size = if aspect >= frame_aspect {
            rect.width
        } else {
            rect.height
        };
        Crop {
            aspect: Some(aspect as f32),
            centre: [
                (rect.left + rect.width / 2.0) as f32,
                (rect.top + rect.height / 2.0) as f32,
            ],
            size: size as f32,
        }
    }
}

impl Rect {
    /// Where a drag that starts at `point`, in fractions of the frame, takes
    /// hold of the rectangle, if it does: within `reach` of an edge,
    /// across and down, takes that edge.
    pub fn grab_at(&self, point: [f64; 2], reach: [f64; 2]) -> Option<Grab> {
        let side = |at: f64, start: f64, length: f64, reach: f64| {
            if (at - start).abs() <= reach {
                Some(Side::Start)
            } else if (at - (start + length)).abs() <= reach {
                Some(Side::End)
            } else if at > start && at < start + length {
                Some(Side::Middle)
            } else {
                None
            }
        };
        Some(Grab {
            x: side(point[0], self.left, self.width, reach[0])?,
            y: side(point[1], self.top, self.height, reach[1])?,
        })
    }

    /// The rectangle after a drag that took hold of it at `grab` has moved
    /// `by`, in fractions of a frame whose width over its height is
    /// `frame_aspect`. It stays in the frame. Its shape stays `aspect`, a
    /// width over a height, if one is given; an edge then moves the edges
    /// across from it too, about the middle.
    pub fn dragged(self, grab: Grab, by: [f64; 2], aspect: Option<f64>, frame_aspect: f64) -> Rect {
        // Work in units of the frame's height, so a shape is the same width
        // over height across and down.
        let frame = [frame_aspect, 1.0];
        let start = [self.left * frame_aspect, self.top];
        let length = [self.width * frame_aspect, self.height];
        let by = [by[0] * frame_aspect, by[1]];
        let sides = [grab.x, grab.y];

        let (start, length) = if sides == [Side::Middle; 2] {
            let start = [0, 1].map(|axis| (start[axis] + by[axis]).clamp(0.0, frame[axis] - length[axis]));
            (start, length)
        } else {
            // The edges moved: each side taken hold of moves with the drag,
            // as far as the frame and the smallest crop allow.
            let mut low = start;
            let mut high = [start[0] + length[0], start[1] + length[1]];
            for axis in 0..2 {
                match sides[axis] {
                    Side::Start => low[axis] = (low[axis] + by[axis]).clamp(0.0, high[axis] - SMALLEST),
                    Side::End => {
                        high[axis] = (high[axis] + by[axis]).clamp(low[axis] + SMALLEST, frame[axis])
                    }
                    Side::Middle => {}
                }
            }
            match aspect {
                None => (low, [high[0] - low[0], high[1] - low[1]]),
                Some(aspect) => fixed_shape(sides, low, high, start, length, aspect, frame),
            }
        };
        Rect {
            left: start[0] / frame_aspect,
            top: start[1],
            width: length[0] / frame_aspect,
            height: length[1],
        }
    }
}

/// The start and length, across and down in units of the frame's height,
/// of a rectangle of shape `aspect` resized from one that started at
/// `start` and was `length` long, where a drag holding `sides` moved its
/// edges to `low` and `high`.
fn fixed_shape(
    sides: [Side; 2],
    low: [f64; 2],
    high: [f64; 2],
    start: [f64; 2],
    length: [f64; 2],
    aspect: f64,
    frame: [f64; 2],
) -> ([f64; 2], [f64; 2]) {
    let shape = [aspect, 1.0];
    // How long the rectangle would be down, for each side that moved, and
    // how far it can grow down from where it is held.
    let mut wanted: f64 = 0.0;
    let mut room = f64::INFINITY;
    let mut anchor = [0.0; 2];
    for axis in 0..2 {
        let moved_length = high[axis] - low[axis];
        match sides[axis] {
            Side::Start => {
                wanted = wanted.max(moved_length / shape[axis]);
                anchor[axis] = high[axis];
                room = room.min(high[axis] / shape[axis]);
            }
            Side::End => {
                wanted = wanted.max(moved_length / shape[axis]);
                anchor[axis] = low[axis];
                room = room.min((frame[axis] - low[axis]) / shape[axis]);
            }
            // An edge's two neighbours grow about the middle, as far as the
            // frame allows on either side.
            Side::Middle => {
                anchor[axis] = start[axis] + length[axis] / 2.0;
                room = room.min(frame[axis] / shape[axis]);
            }
        }
    }
    let height = wanted.clamp(SMALLEST, room);
    let new_length = [height * aspect, height];
    let mut new_start = [0.0; 2];
    for axis in 0..2 {
        new_start[axis] = match sides[axis] {
            Side::Start => anchor[axis] - new_length[axis],
            Side::End => anchor[axis],
            Side::Middle => {
                (anchor[axis] - new_length[axis] / 2.0).clamp(0.0, frame[axis] - new_length[axis])
            }
        };
    }
    (new_start, new_length)
}

impl Area {
    /// The area with an even width and height, a pixel less where they are
    /// odd, as video encoders need.
    pub fn even(self) -> Area {
        Area {
            width: (self.width & !1).max(2),
            height: (self.height & !1).max(2),
            ..self
        }
    }
}

/// The pixels of `area` from `pixels`, rows of RGBA `width` wide. An area
/// that is the whole picture is borrowed rather than copied.
pub fn cut(pixels: &[f32], width: usize, area: Area) -> Cow<'_, [f32]> {
    if area.x == 0 && area.y == 0 && area.width == width && area.width * area.height * 4 == pixels.len() {
        return Cow::Borrowed(pixels);
    }
    let mut kept = Vec::with_capacity(area.width * area.height * 4);
    for y in area.y..area.y + area.height {
        let start = (y * width + area.x) * 4;
        kept.extend_from_slice(&pixels[start..start + area.width * 4]);
    }
    Cow::Owned(kept)
}

/// Parses an aspect ratio, as `3:2`, `2.39:1` or `2.39`, into width over
/// height. `2:3` is upright.
pub fn parse_aspect(text: &str) -> Result<f32, String> {
    let number = |part: &str| -> Result<f32, String> {
        match part.trim().parse::<f32>() {
            Ok(value) if value.is_finite() && value > 0.0 => Ok(value),
            _ => Err(format!("{part} is not a positive number")),
        }
    };
    match text.split_once(':') {
        Some((width, height)) => Ok(number(width)? / number(height)?),
        None => number(text),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_whole_frame_keeps_every_pixel() {
        let area = WHOLE.area(600, 400);
        assert_eq!(
            area,
            Area {
                x: 0,
                y: 0,
                width: 600,
                height: 400
            }
        );
    }

    #[test]
    fn a_wider_crop_takes_the_full_width() {
        // 2:1 from a 3:2 frame keeps every column and the middle rows.
        let area = Crop::centred(2.0).area(600, 400);
        assert_eq!(
            area,
            Area {
                x: 0,
                y: 50,
                width: 600,
                height: 300
            }
        );
    }

    #[test]
    fn a_squarer_crop_takes_the_full_height() {
        let area = Crop::centred(1.0).area(600, 400);
        assert_eq!(
            area,
            Area {
                x: 100,
                y: 0,
                width: 400,
                height: 400
            }
        );
    }

    #[test]
    fn a_crop_moved_past_the_edge_stops_at_it() {
        let crop = Crop {
            centre: [0.0, 1.0],
            size: 0.5,
            ..Crop::centred(1.0)
        };
        assert_eq!(
            crop.area(600, 400),
            Area {
                x: 0,
                y: 200,
                width: 200,
                height: 200
            }
        );
    }

    #[test]
    fn cutting_keeps_the_pixels_of_the_area() {
        // A 3 by 2 picture whose pixels are numbered.
        let pixels: Vec<f32> = (0..6).flat_map(|n| [n as f32; 4]).collect();
        let area = Area {
            x: 1,
            y: 0,
            width: 2,
            height: 2,
        };
        let kept: Vec<f32> = cut(&pixels, 3, area).iter().step_by(4).copied().collect();
        assert_eq!(kept, [1.0, 2.0, 4.0, 5.0]);
    }

    #[test]
    fn aspects_parse_as_ratios_or_numbers() {
        assert_eq!(parse_aspect("3:2"), Ok(1.5));
        assert_eq!(parse_aspect("2.39"), Ok(2.39));
        assert_eq!(parse_aspect("4:5"), Ok(0.8));
        assert!(parse_aspect("3:0").is_err());
        assert!(parse_aspect("wide").is_err());
    }

    fn close(a: Rect, b: Rect) -> bool {
        [
            (a.left, b.left),
            (a.top, b.top),
            (a.width, b.width),
            (a.height, b.height),
        ]
        .iter()
        .all(|(a, b)| (a - b).abs() < 1e-9)
    }

    #[test]
    fn a_crop_and_its_rectangle_agree() {
        let crop = Crop {
            centre: [0.3, 0.6],
            size: 0.5,
            ..Crop::centred(1.0)
        };
        let rect = crop.rect(1.5);
        // A square half the frame's height, on a 3:2 frame.
        assert!(
            (rect.height - 0.5).abs() < 1e-6 && (rect.width - 1.0 / 3.0).abs() < 1e-6,
            "{rect:?}"
        );
        let back = Crop::from_rect(rect, 1.5, crop.aspect);
        assert!(close(back.rect(1.5), rect), "{back:?}");
        // The rectangle matches the pixels the crop keeps.
        let area = crop.area(600, 400);
        assert_eq!((area.x, area.y, area.width, area.height), (80, 140, 200, 200));
        assert!((rect.left * 600.0 - 80.0).abs() < 0.5 && (rect.top * 400.0 - 140.0).abs() < 0.5);
    }

    #[test]
    fn a_drag_inside_moves_the_rectangle_and_stops_at_the_edge() {
        let rect = Crop::centred(1.0).rect(1.5);
        let inside = rect.grab_at([0.5, 0.5], [0.01, 0.01]);
        assert_eq!(
            inside,
            Some(Grab {
                x: Side::Middle,
                y: Side::Middle
            })
        );
        let moved = rect.dragged(inside.unwrap(), [1.0, 0.0], Some(1.0), 1.5);
        assert!((moved.left + moved.width - 1.0).abs() < 1e-9, "{moved:?}");
        assert!(close(
            Rect {
                left: rect.left,
                ..moved
            },
            rect
        ));
    }

    #[test]
    fn a_corner_keeps_the_shape_chosen() {
        let rect = Crop::centred(1.5).rect(1.5);
        let corner = rect.grab_at([1.0, 1.0], [0.01, 0.01]).unwrap();
        assert_eq!(
            corner,
            Grab {
                x: Side::End,
                y: Side::End
            }
        );
        // Drag the bottom right corner up and left, more across than down.
        let smaller = rect.dragged(corner, [-0.5, -0.1], Some(1.5), 1.5);
        assert_eq!((smaller.left, smaller.top), (0.0, 0.0), "the top left stays put");
        assert!(
            (smaller.width * 1.5 / smaller.height - 1.5).abs() < 1e-9,
            "{smaller:?}"
        );
        assert!(
            (smaller.height - 0.9).abs() < 1e-9,
            "the larger of the two moves wins: {smaller:?}"
        );
    }

    #[test]
    fn a_free_edge_moves_alone() {
        let rect = WHOLE.rect(1.5);
        let right = rect.grab_at([1.0, 0.5], [0.01, 0.01]).unwrap();
        assert_eq!(
            right,
            Grab {
                x: Side::End,
                y: Side::Middle
            }
        );
        let narrower = rect.dragged(right, [-0.25, 0.0], None, 1.5);
        assert!(close(
            narrower,
            Rect {
                left: 0.0,
                top: 0.0,
                width: 0.75,
                height: 1.0
            }
        ));
    }

    #[test]
    fn an_edge_of_a_fixed_shape_resizes_it_about_its_middle() {
        let rect = Crop {
            size: 0.5,
            ..Crop::centred(1.0)
        }
        .rect(1.5);
        let right = rect.grab_at([rect.left + rect.width, 0.5], [0.01, 0.01]).unwrap();
        let wider = rect.dragged(right, [1.0 / 6.0, 0.0], Some(1.0), 1.5);
        // Half the frame's height across grows to three quarters, and down
        // as much, about the middle.
        assert!((wider.height - 0.75).abs() < 1e-9, "{wider:?}");
        assert!((wider.top - 0.125).abs() < 1e-9, "{wider:?}");
        assert!((wider.left - rect.left).abs() < 1e-9, "the left edge stays put");
    }

    #[test]
    fn a_drag_outside_takes_no_hold() {
        let rect = Crop {
            size: 0.5,
            ..Crop::centred(1.0)
        }
        .rect(1.5);
        assert_eq!(rect.grab_at([0.05, 0.05], [0.01, 0.01]), None);
    }
}
