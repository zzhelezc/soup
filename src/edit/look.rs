//! How the editor's controls look, in the manner of Lightroom Classic's
//! Develop panel: dark greys, small grey type, sliders drawn as a thin line
//! with a small pointer, square grey checkboxes, flat buttons, and a
//! histogram of the print.
//!
//! The greys here are the controls' own. The mat around the picture is not
//! one of them: it is the grey the appearance model assumes the print is
//! seen against (see `view::MAT_REFLECTANCE`).

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, Bool, Sel};
use objc2::{AnyThread, DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_app_kit::{
    NSActionCell, NSAutoresizingMaskOptions, NSBezierPath, NSButton, NSButtonType, NSCell,
    NSCellImagePosition, NSColor, NSFont, NSGradient, NSImage, NSLineCapStyle, NSPopUpButton, NSSlider,
    NSSliderCell, NSTextAlignment, NSTextField, NSView,
};
use objc2_core_foundation::{CFRetained, CFType, CGPoint, CGRect, CGSize};
use objc2_core_graphics::{
    CGBitmapInfo, CGColorRenderingIntent, CGColorSpace, CGDataProvider, CGImage, CGImageAlphaInfo,
    CGImageByteOrderInfo, kCGColorSpaceSRGB,
};
use objc2_foundation::{NSObject, NSString};

/// Greys, as NSColor whites from black at 0 to white at 1.
pub(super) const PANEL: f64 = 0.165;
/// The bands behind section names, the button bar and the strip under the
/// picture.
pub(super) const BAND: f64 = 0.12;
/// Lines between sections.
pub(super) const LINE: f64 = 0.085;
/// Behind the histogram.
pub(super) const HISTOGRAM_BACK: f64 = 0.10;
/// Names of settings, and notes.
pub(super) const LABEL: f64 = 0.70;
pub(super) const NOTE: f64 = 0.50;
/// Values, and the names of sections.
pub(super) const VALUE: f64 = 0.86;
const TRACK: f64 = 0.42;
const POINTER: f64 = 0.80;
const BUTTON: f64 = 0.29;
/// The button that saves or renders, a little lighter than the others.
const MAIN_BUTTON: f64 = 0.40;
const BUTTON_TEXT: f64 = 0.90;
/// How much a disabled control's drawing shows.
const DISABLED: f64 = 0.35;

/// The size of the type for names, values and buttons, in points.
pub(super) const TYPE_SIZE: f64 = 11.0;

/// Width of the pointer that marks a slider's value, in points.
const POINTER_WIDTH: f64 = 10.0;
/// Side of a checkbox, in points.
const CHECKBOX: f64 = 11.0;

/// How a slider's line is drawn.
#[derive(Clone, Copy)]
pub(super) enum Track {
    /// A thin grey line.
    Plain,
    /// A band shading from one colour at the left to another at the right,
    /// for a setting that moves a colour, as sRGB.
    Shaded { left: [f64; 3], right: [f64; 3] },
}

define_class!(
    // SAFETY: NSSliderCell can be subclassed, and SliderCell doesn't
    // implement Drop.
    #[unsafe(super(NSSliderCell, NSActionCell, NSCell, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "SoupSliderCell"]
    #[ivars = Track]
    /// Draws a slider as a thin line with a small pointer on it.
    struct SliderCell;

    impl SliderCell {
        #[unsafe(method(drawBarInside:flipped:))]
        fn draw_bar(&self, rect: CGRect, _flipped: bool) {
            let alpha = if self.isEnabled() { 1.0 } else { DISABLED };
            let middle = rect.origin.y + rect.size.height / 2.0;
            match *self.ivars() {
                Track::Plain => {
                    grey(TRACK, alpha).setFill();
                    NSBezierPath::fillRect(rect_of(rect.origin.x, middle - 0.5, rect.size.width, 1.0));
                }
                Track::Shaded { left, right } => {
                    let gradient = NSGradient::initWithStartingColor_endingColor(
                        NSGradient::alloc(),
                        &srgb(left, alpha),
                        &srgb(right, alpha),
                    );
                    if let Some(gradient) = gradient {
                        gradient.drawInRect_angle(rect_of(rect.origin.x, middle - 1.5, rect.size.width, 3.0), 0.0);
                    }
                }
            }
        }

        #[unsafe(method(drawKnob:))]
        fn draw_knob(&self, rect: CGRect) {
            let alpha = if self.isEnabled() { 1.0 } else { DISABLED };
            // SAFETY: the cell belongs to a slider, which is its control view.
            let flipped = unsafe { self.controlView() }.is_some_and(|view| view.isFlipped());
            let x = rect.origin.x + rect.size.width / 2.0;
            let y = rect.origin.y + rect.size.height / 2.0;
            // A small triangle pointing up, its tip just above the line.
            let up = if flipped { -1.0 } else { 1.0 };
            let path = NSBezierPath::bezierPath();
            path.moveToPoint(CGPoint { x, y: y + 3.0 * up });
            path.lineToPoint(CGPoint {
                x: x - POINTER_WIDTH / 2.0,
                y: y - 5.0 * up,
            });
            path.lineToPoint(CGPoint {
                x: x + POINTER_WIDTH / 2.0,
                y: y - 5.0 * up,
            });
            path.closePath();
            grey(POINTER, alpha).setFill();
            path.fill();
        }
    }
);

impl SliderCell {
    fn new(mtm: MainThreadMarker, track: Track) -> Retained<SliderCell> {
        let this = SliderCell::alloc(mtm).set_ivars(track);
        // SAFETY: NSCell's initialiser, on a freshly allocated object.
        unsafe { msg_send![super(this), init] }
    }
}

/// A continuous slider from `min` to `max` at `value`, drawn with `track`,
/// that sends `action` to `target` as it moves.
pub(super) fn slider(
    mtm: MainThreadMarker,
    track: Track,
    range: (f64, f64),
    value: f64,
    target: &AnyObject,
    action: Sel,
) -> Retained<NSSlider> {
    let slider = NSSlider::new(mtm);
    slider.setCell(Some(&SliderCell::new(mtm, track)));
    // The new cell holds the range, value and action, so they are set
    // after it.
    slider.setMinValue(range.0);
    slider.setMaxValue(range.1);
    slider.setDoubleValue(value);
    slider.setContinuous(true);
    // SAFETY: the caller gives a target with the action's method.
    unsafe {
        slider.setTarget(Some(target));
        slider.setAction(Some(action));
    }
    slider
}

/// A checkbox: a small grey square, ticked when on, with `title` beside it.
pub(super) fn checkbox(
    mtm: MainThreadMarker,
    title: &str,
    target: &AnyObject,
    action: Sel,
) -> Retained<NSButton> {
    let title = NSString::from_str(title);
    let off = checkbox_image(false);
    // SAFETY: the caller gives a target with the action's method.
    let checkbox = unsafe {
        NSButton::buttonWithTitle_image_target_action(&title, &off, Some(target), Some(action), mtm)
    };
    checkbox.setButtonType(NSButtonType::Toggle);
    checkbox.setBordered(false);
    checkbox.setAlternateImage(Some(&checkbox_image(true)));
    // A toggle shows its alternate title when on.
    checkbox.setAlternateTitle(&title);
    checkbox.setImagePosition(NSCellImagePosition::ImageLeft);
    checkbox.setAlignment(NSTextAlignment::Left);
    checkbox.setFont(Some(&NSFont::systemFontOfSize(TYPE_SIZE)));
    checkbox.setContentTintColor(Some(&grey(LABEL, 1.0)));
    checkbox
}

/// The checkbox's square, ticked if `on`.
fn checkbox_image(on: bool) -> Retained<NSImage> {
    let size = CGSize {
        width: CHECKBOX + 5.0,
        height: CHECKBOX + 2.0,
    };
    let draw = RcBlock::new(move |_rect: CGRect| -> Bool {
        let square = rect_of(0.5, 1.5, CHECKBOX - 1.0, CHECKBOX - 1.0);
        grey(HISTOGRAM_BACK, 1.0).setFill();
        NSBezierPath::fillRect(square);
        let outline = NSBezierPath::bezierPathWithRect(square);
        outline.setLineWidth(1.0);
        grey(0.45, 1.0).setStroke();
        outline.stroke();
        if on {
            let tick = NSBezierPath::bezierPath();
            tick.moveToPoint(CGPoint { x: 2.5, y: 6.5 });
            tick.lineToPoint(CGPoint { x: 4.8, y: 3.8 });
            tick.lineToPoint(CGPoint { x: 9.0, y: 10.0 });
            tick.setLineWidth(1.6);
            tick.setLineCapStyle(NSLineCapStyle::Round);
            grey(VALUE, 1.0).setStroke();
            tick.stroke();
        }
        Bool::YES
    });
    NSImage::imageWithSize_flipped_drawingHandler(size, false, &draw)
}

/// Makes `button` a flat grey rectangle with light type. The `main` one is
/// lighter.
pub(super) fn flat_button(button: &NSButton, main: bool) {
    button.setBordered(false);
    button.setWantsLayer(true);
    if let Some(layer) = button.layer() {
        let fill = if main { MAIN_BUTTON } else { BUTTON };
        layer.setBackgroundColor(Some(&grey(fill, 1.0).CGColor()));
        layer.setCornerRadius(3.0);
    }
    button.setFont(Some(&NSFont::systemFontOfSize(TYPE_SIZE)));
    button.setContentTintColor(Some(&grey(BUTTON_TEXT, 1.0)));
}

/// Makes `popup` plain light type with its arrows, without a bezel.
pub(super) fn plain_popup(popup: &NSPopUpButton) {
    popup.setBordered(false);
    popup.setFont(Some(&NSFont::systemFontOfSize(TYPE_SIZE)));
    popup.setContentTintColor(Some(&grey(VALUE, 1.0)));
}

/// A label of `text` in grey `white`, at the panel's type size.
pub(super) fn label(mtm: MainThreadMarker, text: &str, white: f64) -> Retained<NSTextField> {
    let label = NSTextField::labelWithString(&NSString::from_str(text), mtm);
    label.setTextColor(Some(&grey(white, 1.0)));
    label.setFont(Some(&NSFont::systemFontOfSize(TYPE_SIZE)));
    label
}

/// A view at `frame` filled with grey `white`.
pub(super) fn grey_view(mtm: MainThreadMarker, frame: CGRect, white: f64) -> Retained<NSView> {
    let view = NSView::initWithFrame(NSView::alloc(mtm), frame);
    view.setWantsLayer(true);
    if let Some(layer) = view.layer() {
        layer.setBackgroundColor(Some(&grey(white, 1.0).CGColor()));
    }
    view
}

/// A band of `BAND` grey along the bottom of `parent`, `height` points
/// high, across its width, for the status line and a clip's timeline to sit
/// on.
pub(super) fn bottom_band(mtm: MainThreadMarker, parent: &NSView, height: f64) -> Retained<NSView> {
    let width = parent.bounds().size.width;
    let band = grey_view(mtm, rect_of(0.0, 0.0, width, height), BAND);
    band.setAutoresizingMask(
        NSAutoresizingMaskOptions::ViewWidthSizable | NSAutoresizingMaskOptions::ViewMaxYMargin,
    );
    parent.addSubview(&band);
    band
}

pub(super) fn grey(white: f64, alpha: f64) -> Retained<NSColor> {
    NSColor::colorWithWhite_alpha(white, alpha)
}

fn srgb([red, green, blue]: [f64; 3], alpha: f64) -> Retained<NSColor> {
    NSColor::colorWithSRGBRed_green_blue_alpha(red, green, blue, alpha)
}

fn rect_of(x: f64, y: f64, width: f64, height: f64) -> CGRect {
    CGRect {
        origin: CGPoint { x, y },
        size: CGSize { width, height },
    }
}

/// The number of bars across a histogram.
pub(super) const HISTOGRAM_BINS: usize = 128;

/// How many of a print's pixels fall in each of `HISTOGRAM_BINS` equal
/// steps of each of its red, green and blue values, from 0 to 1.
pub(super) type Histogram = [[u32; HISTOGRAM_BINS]; 3];

/// The histogram of `pixels`, RGBA from 0 to 1, as they are encoded.
pub(super) fn histogram(pixels: &[f32]) -> Histogram {
    let mut counts = [[0; HISTOGRAM_BINS]; 3];
    for pixel in pixels.as_chunks::<4>().0 {
        for (channel, value) in pixel[..3].iter().enumerate() {
            let bin = (value.clamp(0.0, 1.0) * (HISTOGRAM_BINS - 1) as f32).round() as usize;
            counts[channel][bin] += 1;
        }
    }
    counts
}

/// A picture of `histogram`, `width` by `height` pixels: each channel's
/// counts as a shape of its colour, the shapes added together where they
/// overlap, so all three make grey.
pub(super) fn histogram_image(
    histogram: &Histogram,
    width: usize,
    height: usize,
) -> Option<CFRetained<CGImage>> {
    /// How much of its colour each channel's shape adds, from 0 to 255.
    const SHAPE: u32 = 140;
    let back = (HISTOGRAM_BACK * 255.0).round() as u32;
    // The tallest bar fills the height. The end bars are left out of the
    // scale: clipped shadows or lights would flatten everything else.
    let tallest = histogram
        .iter()
        .flat_map(|counts| &counts[1..HISTOGRAM_BINS - 1])
        .copied()
        .max()
        .unwrap_or(0)
        .max(1);
    let mut pixels = vec![0u8; width * height * 4];
    for x in 0..width {
        let bin = x * HISTOGRAM_BINS / width;
        let heights = histogram.map(|counts| {
            let fraction = (counts[bin] as f64 / tallest as f64).min(1.0);
            (fraction * height as f64).round() as usize
        });
        for y in 0..height {
            // Rows are stored from the top.
            let above_bottom = height - 1 - y;
            let start = (y * width + x) * 4;
            for channel in 0..3 {
                let lit = if above_bottom < heights[channel] { SHAPE } else { 0 };
                pixels[start + channel] = (back + lit).min(255) as u8;
            }
            pixels[start + 3] = 255;
        }
    }
    // SAFETY: a system colour space constant, always set.
    let space = CGColorSpace::with_name(Some(unsafe { kCGColorSpaceSRGB }))?;
    let data = objc2_core_foundation::CFData::from_bytes(&pixels);
    let provider = CGDataProvider::with_cf_data(Some(&data))?;
    let info = CGBitmapInfo(CGImageAlphaInfo::NoneSkipLast.0 | CGImageByteOrderInfo::OrderDefault.0);
    // SAFETY: the provider holds width × height pixels of four bytes, rows
    // packed with no padding.
    unsafe {
        CGImage::new(
            width,
            height,
            8,
            32,
            width * 4,
            Some(&space),
            info,
            Some(&provider),
            std::ptr::null(),
            false,
            CGColorRenderingIntent::RenderingIntentDefault,
        )
    }
}

/// Shows `image` as the contents of `view`'s layer.
pub(super) fn set_contents(view: &NSView, image: Option<&CGImage>) {
    let contents: Option<&AnyObject> = image.map(|image| {
        let image: &CFType = image;
        image.as_ref()
    });
    if let Some(layer) = view.layer() {
        // SAFETY: a layer's contents may be a CGImage.
        unsafe { layer.setContents(contents) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_histogram_counts_each_channel_in_its_bins() {
        let pixels = [0.0, 0.5, 1.0, 1.0, 0.0, 0.0, 1.0, 1.0];
        let histogram = histogram(&pixels);
        assert_eq!(histogram[0][0], 2);
        assert_eq!(histogram[1][64], 1);
        assert_eq!(histogram[1][0], 1);
        assert_eq!(histogram[2][HISTOGRAM_BINS - 1], 2);
        let total: u32 = histogram.iter().flatten().sum();
        assert_eq!(total, 6, "three channels of two pixels");
    }
}
