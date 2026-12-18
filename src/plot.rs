//! Line charts drawn in the terminal, for `soup curve --plot`.
//!
//! Each character is a braille pattern of two dots across and four down,
//! so a chart 64 characters wide has 128 dots to draw a line with. Where
//! lines of different colours cross in one character, it takes the colour
//! of the line with the most dots there.

use std::fmt::Write;

/// The colours a line can be drawn in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Colour {
    Red,
    Green,
    Blue,
    /// The terminal's own text colour.
    Plain,
}

impl Colour {
    /// The ANSI escape that starts text in this colour.
    fn escape(self) -> &'static str {
        match self {
            Colour::Red => "\x1b[31m",
            Colour::Green => "\x1b[32m",
            Colour::Blue => "\x1b[34m",
            Colour::Plain => "\x1b[39m",
        }
    }
}

/// One line on a chart: its points, in order along x.
pub struct Line<'a> {
    pub name: &'a str,
    pub colour: Colour,
    pub points: Vec<(f32, f32)>,
}

/// What a chart shows and how big it is.
pub struct Chart<'a> {
    pub lines: Vec<Line<'a>>,
    /// The first and last x, and the step between labelled ticks.
    pub x_range: (f32, f32),
    pub x_tick: f32,
    pub x_label: &'a str,
    /// The highest y; the lowest is 0. Ticks are labelled every `y_tick`.
    pub y_top: f32,
    pub y_tick: f32,
    /// Characters across and down the plotting area.
    pub width: usize,
    pub height: usize,
    /// Whether to colour the lines with ANSI escapes.
    pub coloured: bool,
}

/// Width of the y-axis labels, such as " 1.5".
const LABEL_WIDTH: usize = 5;

/// Dots across and down one braille character.
const DOTS_ACROSS: usize = 2;
const DOTS_DOWN: usize = 4;

impl Chart<'_> {
    /// The chart, as lines of text with a legend under it.
    pub fn draw(&self) -> String {
        let (dots_x, dots_y) = (self.width * DOTS_ACROSS, self.height * DOTS_DOWN);
        // For each character, the dots each line put there.
        let mut cells = vec![vec![0u8; self.lines.len()]; self.width * self.height];
        for (line_index, line) in self.lines.iter().enumerate() {
            let dots: Vec<(i64, i64)> = line
                .points
                .iter()
                .map(|&(x, y)| self.dot(x, y, dots_x, dots_y))
                .collect();
            for pair in dots.windows(2) {
                for (x, y) in dots_between(pair[0], pair[1]) {
                    if x < 0 || y < 0 || x >= dots_x as i64 || y >= dots_y as i64 {
                        continue;
                    }
                    let (x, y) = (x as usize, y as usize);
                    let cell = (y / DOTS_DOWN) * self.width + x / DOTS_ACROSS;
                    cells[cell][line_index] |= braille_bit(x % DOTS_ACROSS, y % DOTS_DOWN);
                }
            }
        }

        let mut text = String::new();
        for row in 0..self.height {
            text.push_str(&self.y_label(row));
            for column in 0..self.width {
                let dots = &cells[row * self.width + column];
                let all = dots.iter().fold(0, |all, line| all | line);
                if all == 0 {
                    text.push(' ');
                    continue;
                }
                let pattern = char::from_u32(0x2800 + u32::from(all)).expect("a braille pattern");
                if self.coloured {
                    // The line with the most dots in this character.
                    let (most, _) = dots
                        .iter()
                        .enumerate()
                        .max_by_key(|(_, line)| line.count_ones())
                        .expect("a chart has lines");
                    let _ = write!(text, "{}{pattern}\x1b[0m", self.lines[most].colour.escape());
                } else {
                    text.push(pattern);
                }
            }
            text.push('\n');
        }
        text.push_str(&self.x_axis());
        text.push_str(&self.legend());
        text
    }

    /// The dot that `(x, y)` lands on, counted from the top left.
    fn dot(&self, x: f32, y: f32, dots_x: usize, dots_y: usize) -> (i64, i64) {
        let (first, last) = self.x_range;
        let across = (x - first) / (last - first) * (dots_x - 1) as f32;
        let up = y / self.y_top * (dots_y - 1) as f32;
        (across.round() as i64, (dots_y - 1) as i64 - up.round() as i64)
    }

    /// The label and axis at the left of character row `row`: the value
    /// of a tick whose dot falls in the row, else blank.
    fn y_label(&self, row: usize) -> String {
        let dots_y = self.height * DOTS_DOWN;
        let ticks = (self.y_top / self.y_tick).round() as usize;
        let in_row = (0..=ticks).map(|tick| tick as f32 * self.y_tick).find(|&value| {
            let (_, dot) = self.dot(self.x_range.0, value, DOTS_ACROSS, dots_y);
            dot as usize / DOTS_DOWN == row
        });
        match in_row {
            Some(value) => format!("{value:>width$.1} ┤", width = LABEL_WIDTH - 1),
            None => format!("{:>LABEL_WIDTH$}│", ""),
        }
    }

    /// The x axis, with a tick and a label every `x_tick`, and its name.
    fn x_axis(&self) -> String {
        let (first, last) = self.x_range;
        let mut axis: Vec<char> = "─".repeat(self.width).chars().collect();
        let mut labels = vec![' '; self.width + LABEL_WIDTH];
        let ticks = ((last - first) / self.x_tick).floor() as usize;
        for tick in 0..=ticks {
            let x = first + tick as f32 * self.x_tick;
            let column = ((x - first) / (last - first) * (self.width - 1) as f32).round() as usize;
            axis[column] = '┬';
            let label = if x == 0.0 {
                "0".to_owned()
            } else {
                format!("{x:+}")
            };
            // Centred under the tick, kept inside the line.
            let start = (column + 1 + LABEL_WIDTH).saturating_sub(label.len().div_ceil(2));
            let start = start.min(labels.len() - label.len());
            for (offset, character) in label.chars().enumerate() {
                labels[start + offset] = character;
            }
        }
        let axis: String = axis.into_iter().collect();
        let labels: String = labels.into_iter().collect();
        let name_indent = LABEL_WIDTH + 1 + self.width.saturating_sub(self.x_label.len()) / 2;
        format!(
            "{:>LABEL_WIDTH$}└{axis}\n{}\n{:name_indent$}{}\n",
            "",
            labels.trim_end(),
            "",
            self.x_label
        )
    }

    /// One entry per line, with a sample of it in its colour.
    fn legend(&self) -> String {
        let entries: Vec<String> = self
            .lines
            .iter()
            .map(|line| {
                if self.coloured {
                    format!("{}━━\x1b[0m {}", line.colour.escape(), line.name)
                } else {
                    line.name.to_owned()
                }
            })
            .collect();
        format!("{:LABEL_WIDTH$} {}\n", "", entries.join("   "))
    }
}

/// The dots on a straight line from `from` to `to`, both included, by
/// Bresenham's algorithm.
fn dots_between(from: (i64, i64), to: (i64, i64)) -> Vec<(i64, i64)> {
    let (mut x, mut y) = from;
    let (dx, dy) = ((to.0 - x).abs(), -(to.1 - y).abs());
    let (step_x, step_y) = ((to.0 - x).signum(), (to.1 - y).signum());
    let mut error = dx + dy;
    let mut dots = vec![(x, y)];
    while (x, y) != to {
        let doubled = 2 * error;
        if doubled >= dy {
            error += dy;
            x += step_x;
        }
        if doubled <= dx {
            error += dx;
            y += step_y;
        }
        dots.push((x, y));
    }
    dots
}

/// The bit of a braille pattern for the dot `across` (0 or 1) and `down`
/// (0 to 3) in its character. Unicode numbers the first six dots down the
/// left column and then the right, and adds the bottom row last.
fn braille_bit(across: usize, down: usize) -> u8 {
    match (across, down) {
        (0, 3) => 0x40,
        (1, 3) => 0x80,
        (0, down) => 1 << down,
        (_, down) => 1 << (down + 3),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chart(points: Vec<(f32, f32)>, coloured: bool) -> Chart<'static> {
        Chart {
            lines: vec![Line {
                name: "test",
                colour: Colour::Red,
                points,
            }],
            x_range: (0.0, 3.0),
            x_tick: 1.0,
            x_label: "x",
            y_top: 1.0,
            y_tick: 0.5,
            width: 2,
            height: 1,
            coloured,
        }
    }

    #[test]
    fn braille_bits_follow_unicode_numbering() {
        // Dots 1 to 8: down the left, down the right, then the bottom row.
        let order = [(0, 0), (0, 1), (0, 2), (1, 0), (1, 1), (1, 2), (0, 3), (1, 3)];
        for (dot, (across, down)) in order.into_iter().enumerate() {
            assert_eq!(braille_bit(across, down), 1 << dot, "dot {}", dot + 1);
        }
    }

    #[test]
    fn a_flat_line_at_the_bottom_fills_the_bottom_dots() {
        let drawn = chart(vec![(0.0, 0.0), (3.0, 0.0)], false).draw();
        let first_row = drawn.lines().next().expect("a row");
        // Both characters have both bottom dots, and nothing else.
        assert!(first_row.ends_with("⣀⣀"), "{first_row}");
    }

    #[test]
    fn a_rising_line_goes_from_bottom_left_to_top_right() {
        let drawn = chart(vec![(0.0, 0.0), (3.0, 1.0)], false).draw();
        let first_row = drawn.lines().next().expect("a row");
        let cells: Vec<char> = first_row.chars().rev().take(2).collect();
        let (right, left) = (cells[0] as u32 - 0x2800, cells[1] as u32 - 0x2800);
        assert_ne!(left & u32::from(braille_bit(0, 3)), 0, "bottom left dot");
        assert_ne!(right & u32::from(braille_bit(1, 0)), 0, "top right dot");
    }

    #[test]
    fn only_a_coloured_chart_has_escapes() {
        let line = vec![(0.0, 0.0), (3.0, 1.0)];
        assert!(!chart(line.clone(), false).draw().contains('\x1b'));
        assert!(chart(line, true).draw().contains("\x1b[31m"));
    }
}
