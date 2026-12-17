//! The grain microscope: a small piece of the developed negative, magnified
//! until the dye clouds (or silver grains) of individual crystals show.
//!
//! It develops the same crystals as the full frame, from the same random
//! streams and the same light, so what it shows is what made the grain in
//! the print. It shows the negative as it sits on a light table, orange mask
//! and all, because that is what a microscope would see: fixing dissolves
//! the undeveloped crystals, and in colour film bleaching removes the
//! developed silver, leaving only dye.

use crate::develop::Developed;
use crate::film::{self, Development};
use crate::gpu;
use crate::stock::{Kind, Stock};

/// Length of the scale bar, in micrometres.
const SCALE_BAR_UM: f32 = 10.0;

/// Developed crystals are drawn in groups of similar diameter, each group
/// blurred by the dye cloud of its typical crystal. Diameters from
/// `SMALLEST_UM` to `LARGEST_UM` split into `SIZE_GROUPS` steps on a log
/// scale.
const SIZE_GROUPS: usize = 8;
const SMALLEST_UM: f32 = 0.2;
const LARGEST_UM: f32 = 3.5;

pub struct View {
    /// Centre of the view as a fraction of the frame's width and height.
    pub centre: (f32, f32),
    /// Side of the view in frame pixels.
    pub size: usize,
    /// Output pixels per frame pixel.
    pub magnify: usize,
}

pub struct Picture {
    pub width: usize,
    pub height: usize,
    /// sRGB-encoded RGBA.
    pub pixels: Vec<f32>,
}

pub fn render(stock: &Stock, frame: &Developed, view: &View) -> Picture {
    let size = view.size.min(frame.width).min(frame.height).max(1);
    let magnify = view.magnify.max(1);
    let left = corner(view.centre.0, frame.width, size);
    let top = corner(view.centre.1, frame.height, size);
    let layers = stock.layer_count();

    // Develop a margin around the view too, wide enough for the largest
    // dye cloud, so clouds from just outside spill in as they would.
    let largest_cloud_um = stock.dye_cloud_ratio * LARGEST_UM;
    let margin = (3.0 * largest_cloud_um / frame.pitch_um).ceil() as usize + 1;
    let region_left = left.saturating_sub(margin);
    let region_top = top.saturating_sub(margin);
    let region_right = (left + size + margin).min(frame.width);
    let region_bottom = (top + size + margin).min(frame.height);
    let region_width = (region_right - region_left) * magnify;
    let region_height = (region_bottom - region_top) * magnify;

    let fields = &frame.fields;
    // SAFETY: development has finished, so nothing writes the buffer.
    let exposure = unsafe { gpu::floats(&fields.exposure) };
    let plane = frame.width * frame.height;
    let tables = film::size_tables(stock);
    let development = Development {
        time: fields.time,
        seed: fields.seed,
        pixel_area_um2: frame.pitch_um * frame.pitch_um,
    };

    // Splat each developed crystal's dye at its position into the canvas
    // for its layer and size group, scaled so that a frame pixel's block of
    // output pixels averages to the frame pixel's density.
    let mut groups = vec![vec![vec![0.0f32; region_width * region_height]; SIZE_GROUPS]; layers];
    let splat_scale = (magnify * magnify) as f32;
    for y in region_top..region_bottom {
        for x in region_left..region_right {
            for (layer, canvases) in groups.iter_mut().enumerate() {
                let light = exposure[layer * plane + y * frame.width + x] + fields.glow.sample(layer, x, y);
                let slowing = fields.inhibition.sample(layer, x, y);
                let site = film::Site {
                    x: x as u32,
                    y: y as u32,
                    layer,
                    exposure: light,
                    inhibition: slowing,
                };
                film::for_each_developed(stock, &tables, &development, &site, |developed| {
                    let diameter = (4.0 * developed.area / std::f32::consts::PI).sqrt();
                    let (u, v) = developed.position;
                    let canvas_x = ((x - region_left) as f32 + u) * magnify as f32;
                    let canvas_y = ((y - region_top) as f32 + v) * magnify as f32;
                    let canvas = &mut canvases[size_group(diameter)];
                    splat(
                        canvas,
                        region_width,
                        region_height,
                        canvas_x,
                        canvas_y,
                        developed.density * splat_scale,
                    );
                });
            }
        }
    }

    // Blur each size group by its own dye cloud and add the groups up.
    let output_pixel_um = frame.pitch_um / magnify as f32;
    let mut density = Vec::with_capacity(layers);
    for canvases in &mut groups {
        let mut total = vec![0.0f32; region_width * region_height];
        for (group, canvas) in canvases.iter_mut().enumerate() {
            let cloud_um = stock.dye_cloud_ratio * group_diameter(group);
            blur(canvas, region_width, region_height, cloud_um / output_pixel_um);
            for (sum, value) in total.iter_mut().zip(canvas.iter()) {
                *sum += value;
            }
        }
        density.push(crop(
            &total,
            region_width,
            (left - region_left) * magnify,
            (top - region_top) * magnify,
            size * magnify,
        ));
    }

    let side = size * magnify;
    let mut pixels = light_table(stock, &density, side);
    draw_scale_bar(&mut pixels, side, SCALE_BAR_UM / output_pixel_um);
    Picture {
        width: side,
        height: side,
        pixels,
    }
}

fn size_group(diameter_um: f32) -> usize {
    let position = (diameter_um / SMALLEST_UM).ln() / (LARGEST_UM / SMALLEST_UM).ln();
    ((position * SIZE_GROUPS as f32) as isize).clamp(0, SIZE_GROUPS as isize - 1) as usize
}

/// Typical diameter of a size group: the geometric middle of its range.
fn group_diameter(group: usize) -> f32 {
    SMALLEST_UM * (LARGEST_UM / SMALLEST_UM).powf((group as f32 + 0.5) / SIZE_GROUPS as f32)
}

fn crop(canvas: &[f32], width: usize, left: usize, top: usize, side: usize) -> Vec<f32> {
    let mut cropped = Vec::with_capacity(side * side);
    for y in top..top + side {
        cropped.extend_from_slice(&canvas[y * width + left..y * width + left + side]);
    }
    cropped
}

fn corner(centre: f32, extent: usize, size: usize) -> usize {
    let wanted = (centre.clamp(0.0, 1.0) * extent as f32) as isize - (size / 2) as isize;
    wanted.clamp(0, (extent - size) as isize) as usize
}

/// Adds `amount` at a sub-pixel position, shared bilinearly between the four
/// nearest pixels.
fn splat(canvas: &mut [f32], width: usize, height: usize, x: f32, y: f32, amount: f32) {
    let x = (x - 0.5).max(0.0);
    let y = (y - 0.5).max(0.0);
    let (x0, y0) = (x as usize, y as usize);
    let (fx, fy) = (x - x0 as f32, y - y0 as f32);
    let shares = [
        (x0, y0, (1.0 - fx) * (1.0 - fy)),
        (x0 + 1, y0, fx * (1.0 - fy)),
        (x0, y0 + 1, (1.0 - fx) * fy),
        (x0 + 1, y0 + 1, fx * fy),
    ];
    for (px, py, share) in shares {
        if px < width && py < height {
            canvas[py * width + px] += amount * share;
        }
    }
}

/// Separable Gaussian blur, treating everything outside the canvas as
/// empty.
fn blur(canvas: &mut [f32], width: usize, height: usize, sigma: f32) {
    if sigma < 0.3 {
        return;
    }
    let radius = (3.0 * sigma).ceil() as isize;
    let mut kernel: Vec<f32> = (-radius..=radius)
        .map(|offset| (-(offset * offset) as f32 / (2.0 * sigma * sigma)).exp())
        .collect();
    let total: f32 = kernel.iter().sum();
    for weight in &mut kernel {
        *weight /= total;
    }

    let mut rows_done = vec![0.0f32; canvas.len()];
    for y in 0..height {
        for x in 0..width {
            let mut sum = 0.0;
            for (tap, weight) in kernel.iter().enumerate() {
                let source = x as isize + tap as isize - radius;
                if (0..width as isize).contains(&source) {
                    sum += canvas[y * width + source as usize] * weight;
                }
            }
            rows_done[y * width + x] = sum;
        }
    }
    for y in 0..height {
        for x in 0..width {
            let mut sum = 0.0;
            for (tap, weight) in kernel.iter().enumerate() {
                let source = y as isize + tap as isize - radius;
                if (0..height as isize).contains(&source) {
                    sum += rows_done[source as usize * width + x] * weight;
                }
            }
            canvas[y * width + x] = sum;
        }
    }
}

/// Light through the negative: each channel is dimmed by the dyes it sees
/// plus the film base and mask. The clearest channel of bare base shows as
/// white.
fn light_table(stock: &Stock, density: &[Vec<f32>], side: usize) -> Vec<f32> {
    let base = stock.base_density;
    let clearest = base.iter().copied().fold(f32::INFINITY, f32::min);
    let mut pixels = vec![1.0f32; side * side * 4];
    for index in 0..side * side {
        for channel in 0..3 {
            let dye: f32 = match stock.kind {
                Kind::ColourNegative => (0..3)
                    .map(|layer| stock.dye_crosstalk[channel][layer] * density[layer][index])
                    .sum(),
                Kind::BlackAndWhite => density[0][index],
            };
            let transmitted = 10f32.powf(-(dye + base[channel] - clearest));
            pixels[index * 4 + channel] = srgb_encode(transmitted);
        }
    }
    pixels
}

fn draw_scale_bar(pixels: &mut [f32], side: usize, length: f32) {
    let length = (length.round() as usize).min(side.saturating_sub(16));
    let thickness = (side / 160).max(2);
    let margin = (side / 32).max(4);
    for y in side.saturating_sub(margin + thickness)..side.saturating_sub(margin) {
        for x in margin..margin + length {
            let index = (y * side + x) * 4;
            pixels[index..index + 3].fill(0.0);
        }
    }
}

fn srgb_encode(linear: f32) -> f32 {
    let linear = linear.clamp(0.0, 1.0);
    if linear <= 0.003_130_8 {
        12.92 * linear
    } else {
        1.055 * linear.powf(1.0 / 2.4) - 0.055
    }
}
