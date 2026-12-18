//! How the editor's controls look, in the manner of Mac OS 9's Platinum
//! appearance: light grey faces with a white edge along their top and left
//! and a grey one along their bottom and right, so they stand out from the
//! window or sink into it; black Geneva type; buttons with rounded black
//! outlines; pop-up menus with their triangle in a box at the right;
//! sliders with a pointed thumb in a sunken groove; and sections whose
//! bands are striped like a window's title bar, which fold away as a window
//! did when it was shaded. A histogram of the print sits in a sunken well.
//!
//! The greys here are the controls' own. The mat around the picture is not
//! one of them: it is the grey the appearance model assumes the print is
//! seen against (see `view::MAT_REFLECTANCE`).

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, Bool, Sel};
use objc2::{AnyThread, DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_app_kit::{
    NSActionCell, NSAutoresizingMaskOptions, NSBezelStyle, NSBezierPath, NSButton, NSButtonCell,
    NSButtonType, NSCell, NSCellImagePosition, NSColor, NSFont, NSGradient, NSImage, NSLineCapStyle,
    NSLineJoinStyle, NSMenuItemCell, NSPopUpArrowPosition, NSPopUpButton, NSPopUpButtonCell, NSResponder,
    NSSlider, NSSliderCell, NSTextAlignment, NSTextField, NSView, NSViewLayerContentsRedrawPolicy,
};
use objc2_core_foundation::{CFRetained, CFType, CGPoint, CGRect, CGSize};
use objc2_core_graphics::{
    CGBitmapInfo, CGColorRenderingIntent, CGColorSpace, CGDataProvider, CGImage, CGImageAlphaInfo,
    CGImageByteOrderInfo, kCGColorSpaceSRGB,
};
use objc2_foundation::{NSObject, NSString};

/// Greys, as NSColor whites from black at 0 to white at 1.
///
/// The face of the window, the panel and every raised control.
pub(super) const FACE: f64 = 0.867;
/// The edge of a raised control that faces the light, at its top and left.
const HIGHLIGHT: f64 = 1.0;
/// The edge of a raised control away from the light, at its bottom and
/// right.
const SHADOW: f64 = 0.533;
/// The face of a button while it is pressed.
const PRESSED: f64 = 0.6;
/// Inside a slider's groove.
const GROOVE: f64 = 0.733;
/// Type, outlines and the triangles of pop-up menus.
pub(super) const TEXT: f64 = 0.0;
/// Notes under settings.
pub(super) const NOTE: f64 = 0.33;
/// How much a disabled control's drawing shows.
const DISABLED: f64 = 0.4;

/// The type of the controls, as Mac OS 9 set small type, with the system's
/// own if it is missing.
const TYPEFACE: &str = "Geneva";
/// The size of the type for names, values and buttons, in points.
pub(super) const TYPE_SIZE: f64 = 11.0;
/// The size of the type in notes.
pub(super) const NOTE_SIZE: f64 = 10.0;

/// Width and height of a slider's thumb, in points.
const THUMB_WIDTH: f64 = 11.0;
const THUMB_HEIGHT: f64 = 15.0;
/// Height of a slider's groove, in points.
const GROOVE_HEIGHT: f64 = 5.0;
/// Side of a checkbox, in points.
const CHECKBOX: f64 = 12.0;
/// Width of the box at the right of a pop-up menu that holds its triangle.
const POPUP_ARROW_WIDTH: f64 = 18.0;
/// Radius of a button's corners.
const BUTTON_RADIUS: f64 = 4.0;

/// How a slider's groove is filled.
#[derive(Clone, Copy)]
pub(super) enum Track {
    /// Plain grey.
    Plain,
    /// Shading from one colour at the left to another at the right, for a
    /// setting that moves a colour, as sRGB.
    Shaded { left: [f64; 3], right: [f64; 3] },
}

/// How a `BevelView` is drawn.
#[derive(Clone, Copy)]
pub(super) enum Bevel {
    /// The face, standing out from what is around it.
    Raised,
    /// Sunk into what is around it, with a black line inside its edge, and
    /// filled with grey `white`.
    Sunken { white: f64 },
    /// Raised, with fine stripes across it, as a window's title bar was.
    Striped,
}

define_class!(
    // SAFETY: NSView can be subclassed, and BevelView doesn't implement
    // Drop.
    #[unsafe(super(NSView, NSResponder, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "SoupBevelView"]
    #[ivars = Bevel]
    /// A view filled with the face, raised or sunk by its edges.
    pub(super) struct BevelView;

    impl BevelView {
        #[unsafe(method(drawRect:))]
        fn draw_rect(&self, _dirty: CGRect) {
            let bounds = self.bounds();
            match *self.ivars() {
                Bevel::Raised => {
                    fill(bounds, FACE, 1.0);
                    edges(bounds, HIGHLIGHT, SHADOW, false, 1.0);
                }
                Bevel::Sunken { white } => {
                    fill(bounds, white, 1.0);
                    edges(bounds, SHADOW, HIGHLIGHT, false, 1.0);
                    let inside = inset(bounds, 1.0, 1.0);
                    let top = inside.origin.y + inside.size.height - 1.0;
                    fill(rect_of(inside.origin.x, top, inside.size.width, 1.0), TEXT, 1.0);
                    fill(rect_of(inside.origin.x, inside.origin.y, 1.0, inside.size.height), TEXT, 1.0);
                }
                Bevel::Striped => {
                    fill(bounds, FACE, 1.0);
                    let mut y = bounds.origin.y + 4.0;
                    let top = bounds.origin.y + bounds.size.height - 4.0;
                    while y + 1.0 < top {
                        fill(rect_of(bounds.origin.x + 3.0, y, bounds.size.width - 6.0, 1.0), SHADOW + 0.15, 1.0);
                        fill(rect_of(bounds.origin.x + 3.0, y + 1.0, bounds.size.width - 6.0, 1.0), HIGHLIGHT, 1.0);
                        y += 3.0;
                    }
                    edges(bounds, HIGHLIGHT, SHADOW, false, 1.0);
                }
            }
        }
    }
);

/// A view at `frame` drawn as `bevel`.
pub(super) fn bevel(mtm: MainThreadMarker, frame: CGRect, bevel: Bevel) -> Retained<BevelView> {
    let this = BevelView::alloc(mtm).set_ivars(bevel);
    // SAFETY: NSView's designated initialiser, on a freshly allocated
    // object.
    let view: Retained<BevelView> = unsafe { msg_send![super(this), initWithFrame: frame] };
    // Its edges move with its size, so it is drawn again as it changes.
    view.setLayerContentsRedrawPolicy(NSViewLayerContentsRedrawPolicy::DuringViewResize);
    view
}

define_class!(
    // SAFETY: NSSliderCell can be subclassed, and SliderCell doesn't
    // implement Drop.
    #[unsafe(super(NSSliderCell, NSActionCell, NSCell, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "SoupSliderCell"]
    #[ivars = Track]
    /// Draws a slider as a sunken groove with a thumb pointing down at it.
    struct SliderCell;

    impl SliderCell {
        #[unsafe(method(drawBarInside:flipped:))]
        fn draw_bar(&self, rect: CGRect, flipped: bool) {
            let alpha = if self.isEnabled() { 1.0 } else { DISABLED };
            let middle = rect.origin.y + rect.size.height / 2.0;
            let groove = rect_of(
                rect.origin.x,
                (middle - GROOVE_HEIGHT / 2.0).round(),
                rect.size.width,
                GROOVE_HEIGHT,
            );
            match *self.ivars() {
                Track::Plain => fill(groove, GROOVE, alpha),
                Track::Shaded { left, right } => {
                    let gradient = NSGradient::initWithStartingColor_endingColor(
                        NSGradient::alloc(),
                        &srgb(left, alpha),
                        &srgb(right, alpha),
                    );
                    if let Some(gradient) = gradient {
                        gradient.drawInRect_angle(groove, 0.0);
                    }
                }
            }
            edges(groove, NOTE, HIGHLIGHT, flipped, alpha);
        }

        #[unsafe(method(drawKnob:))]
        fn draw_knob(&self, rect: CGRect) {
            let alpha = if self.isEnabled() { 1.0 } else { DISABLED };
            // SAFETY: the cell belongs to a slider, which is its control view.
            let flipped = unsafe { self.controlView() }.is_some_and(|view| view.isFlipped());
            let x = (rect.origin.x + rect.size.width / 2.0).round() + 0.5;
            let y = (rect.origin.y + rect.size.height / 2.0).round();
            // A thumb with square shoulders and a point at its bottom, which
            // rests on the groove.
            let down = if flipped { 1.0 } else { -1.0 };
            let half = THUMB_WIDTH / 2.0;
            let top = y - down * (THUMB_HEIGHT / 2.0 - 1.0);
            let shoulder = y + down * 1.5;
            let point = y + down * (THUMB_HEIGHT / 2.0);
            let path = NSBezierPath::bezierPath();
            path.moveToPoint(CGPoint { x: x - half, y: top });
            path.lineToPoint(CGPoint { x: x + half, y: top });
            path.lineToPoint(CGPoint { x: x + half, y: shoulder });
            path.lineToPoint(CGPoint { x, y: point });
            path.lineToPoint(CGPoint { x: x - half, y: shoulder });
            path.closePath();
            path.setLineJoinStyle(NSLineJoinStyle::Miter);
            grey(FACE, alpha).setFill();
            path.fill();
            // Light falls on its top and left.
            let light = NSBezierPath::bezierPath();
            light.moveToPoint(CGPoint { x: x - half + 1.0, y: shoulder });
            light.lineToPoint(CGPoint { x: x - half + 1.0, y: top - down });
            light.lineToPoint(CGPoint { x: x + half - 1.0, y: top - down });
            light.setLineWidth(1.0);
            grey(HIGHLIGHT, alpha).setStroke();
            light.stroke();
            path.setLineWidth(1.0);
            grey(TEXT, alpha).setStroke();
            path.stroke();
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

define_class!(
    // SAFETY: NSButtonCell can be subclassed, and ButtonCell doesn't
    // implement Drop.
    #[unsafe(super(NSButtonCell, NSActionCell, NSCell, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "SoupButtonCell"]
    /// Draws a push button as a raised face with a rounded black outline,
    /// sunk while it is pressed.
    struct ButtonCell;

    impl ButtonCell {
        #[unsafe(method(drawBezelWithFrame:inView:))]
        fn draw_bezel(&self, frame: CGRect, view: &NSView) {
            let alpha = if self.isEnabled() { 1.0 } else { DISABLED };
            let flipped = view.isFlipped();
            let outline = inset(frame, 1.5, 1.5);
            let path = NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(
                outline,
                BUTTON_RADIUS,
                BUTTON_RADIUS,
            );
            let pressed = self.isHighlighted();
            grey(if pressed { PRESSED } else { FACE }, alpha).setFill();
            path.fill();
            // The edges inside the outline, short of its rounded corners.
            let inside = inset(outline, 1.0, 1.0);
            let (light, dark) = if pressed { (SHADOW, PRESSED) } else { (HIGHLIGHT, SHADOW) };
            let straight = inset(inside, BUTTON_RADIUS - 1.0, BUTTON_RADIUS - 1.0);
            let (top, bottom) = if flipped {
                (inside.origin.y, inside.origin.y + inside.size.height - 1.0)
            } else {
                (inside.origin.y + inside.size.height - 1.0, inside.origin.y)
            };
            fill(rect_of(straight.origin.x, top, straight.size.width, 1.0), light, alpha);
            fill(rect_of(inside.origin.x, straight.origin.y, 1.0, straight.size.height), light, alpha);
            fill(rect_of(straight.origin.x, bottom, straight.size.width, 1.0), dark, alpha);
            fill(
                rect_of(inside.origin.x + inside.size.width - 1.0, straight.origin.y, 1.0, straight.size.height),
                dark,
                alpha,
            );
            path.setLineWidth(1.0);
            grey(TEXT, alpha).setStroke();
            path.stroke();
        }
    }
);

/// A push button titled `title` that sends `action` to `target`.
pub(super) fn button(
    mtm: MainThreadMarker,
    title: &str,
    target: &AnyObject,
    action: Sel,
) -> Retained<NSButton> {
    let button = NSButton::initWithFrame(NSButton::alloc(mtm), CGRect::default());
    // SAFETY: NSButtonCell's designated initialiser, on a freshly allocated
    // object.
    let cell: Retained<ButtonCell> = unsafe {
        msg_send![super(ButtonCell::alloc(mtm).set_ivars(())), initTextCell: &*NSString::from_str(title)]
    };
    button.setCell(Some(&cell));
    button.setButtonType(NSButtonType::MomentaryPushIn);
    button.setBezelStyle(NSBezelStyle::SmallSquare);
    button.setBordered(true);
    button.setTitle(&NSString::from_str(title));
    button.setFont(Some(&font(TYPE_SIZE)));
    // SAFETY: the caller gives a target with the action's method.
    unsafe {
        button.setTarget(Some(target));
        button.setAction(Some(action));
    }
    button
}

define_class!(
    // SAFETY: NSPopUpButtonCell can be subclassed, and PopUpCell doesn't
    // implement Drop.
    #[unsafe(super(NSPopUpButtonCell, NSMenuItemCell, NSButtonCell, NSActionCell, NSCell, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "SoupPopUpCell"]
    /// Draws a pop-up menu as a raised box with a black outline, its
    /// choice at the left and a triangle pointing down in a box at the
    /// right.
    struct PopUpCell;

    impl PopUpCell {
        #[unsafe(method(drawWithFrame:inView:))]
        fn draw_with_frame(&self, frame: CGRect, view: &NSView) {
            let alpha = if self.isEnabled() { 1.0 } else { DISABLED };
            let flipped = view.isFlipped();
            let box_frame = inset(frame, 1.0, 2.0);
            fill(box_frame, FACE, alpha);
            edges(inset(box_frame, 1.0, 1.0), HIGHLIGHT, SHADOW, flipped, alpha);
            let outline = NSBezierPath::bezierPathWithRect(inset(box_frame, 0.5, 0.5));
            outline.setLineWidth(1.0);
            grey(TEXT, alpha).setStroke();
            outline.stroke();

            let divider = box_frame.origin.x + box_frame.size.width - POPUP_ARROW_WIDTH;
            fill(rect_of(divider, box_frame.origin.y, 1.0, box_frame.size.height), TEXT, alpha);
            let middle_x = divider + POPUP_ARROW_WIDTH / 2.0;
            let middle_y = box_frame.origin.y + box_frame.size.height / 2.0;
            let down = if flipped { 1.0 } else { -1.0 };
            let triangle = NSBezierPath::bezierPath();
            triangle.moveToPoint(CGPoint { x: middle_x - 4.0, y: middle_y - down * 2.0 });
            triangle.lineToPoint(CGPoint { x: middle_x + 4.0, y: middle_y - down * 2.0 });
            triangle.lineToPoint(CGPoint { x: middle_x, y: middle_y + down * 2.0 });
            triangle.closePath();
            grey(TEXT, alpha).setFill();
            triangle.fill();

            // The choice, drawn by the cell itself, left of the triangle.
            let choice = rect_of(
                box_frame.origin.x + 2.0,
                frame.origin.y,
                divider - box_frame.origin.x - 4.0,
                frame.size.height,
            );
            // SAFETY: NSCell's own method, given a frame inside the cell's
            // and the view it was given.
            let _: () = unsafe { msg_send![self, drawInteriorWithFrame: choice, inView: view] };
        }
    }
);

/// A pop-up menu at `frame`.
pub(super) fn popup(mtm: MainThreadMarker, frame: CGRect) -> Retained<NSPopUpButton> {
    let popup = NSPopUpButton::initWithFrame_pullsDown(NSPopUpButton::alloc(mtm), frame, false);
    // SAFETY: NSPopUpButtonCell's designated initialiser, on a freshly
    // allocated object.
    let cell: Retained<PopUpCell> = unsafe {
        msg_send![
            super(PopUpCell::alloc(mtm).set_ivars(())),
            initTextCell: &*NSString::new(),
            pullsDown: false
        ]
    };
    cell.setArrowPosition(NSPopUpArrowPosition::NoArrow);
    cell.setBordered(false);
    popup.setCell(Some(&cell));
    popup.setFont(Some(&font(TYPE_SIZE)));
    popup
}

/// A checkbox: a small raised box, with a black tick when on, and `title`
/// beside it.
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
    checkbox.setFont(Some(&font(TYPE_SIZE)));
    checkbox.setContentTintColor(Some(&grey(TEXT, 1.0)));
    checkbox
}

/// The checkbox's box, ticked if `on`. The tick reaches out past the box's
/// top right corner, as Mac OS 9's did.
fn checkbox_image(on: bool) -> Retained<NSImage> {
    let size = CGSize {
        width: CHECKBOX + 6.0,
        height: CHECKBOX + 3.0,
    };
    let draw = RcBlock::new(move |_rect: CGRect| -> Bool {
        let square = rect_of(0.0, 1.0, CHECKBOX, CHECKBOX);
        fill(square, 0.93, 1.0);
        edges(inset(square, 1.0, 1.0), HIGHLIGHT, SHADOW, false, 1.0);
        let outline = NSBezierPath::bezierPathWithRect(inset(square, 0.5, 0.5));
        outline.setLineWidth(1.0);
        grey(TEXT, 1.0).setStroke();
        outline.stroke();
        if on {
            let tick = NSBezierPath::bezierPath();
            tick.moveToPoint(CGPoint { x: 3.0, y: 7.5 });
            tick.lineToPoint(CGPoint { x: 5.5, y: 4.0 });
            tick.lineToPoint(CGPoint { x: 13.5, y: 14.5 });
            tick.setLineWidth(2.0);
            tick.setLineCapStyle(NSLineCapStyle::Square);
            grey(TEXT, 1.0).setStroke();
            tick.stroke();
        }
        Bool::YES
    });
    NSImage::imageWithSize_flipped_drawingHandler(size, false, &draw)
}

/// A label of `text` in grey `white`, at `size`.
pub(super) fn label(mtm: MainThreadMarker, text: &str, white: f64, size: f64) -> Retained<NSTextField> {
    let label = NSTextField::labelWithString(&NSString::from_str(text), mtm);
    label.setTextColor(Some(&grey(white, 1.0)));
    label.setFont(Some(&font(size)));
    label
}

/// The controls' type at `size` points.
pub(super) fn font(size: f64) -> Retained<NSFont> {
    NSFont::fontWithName_size(&NSString::from_str(TYPEFACE), size)
        .unwrap_or_else(|| NSFont::systemFontOfSize(size))
}

/// A view at `frame` filled with grey `white`, whose layer can hold a
/// picture.
pub(super) fn grey_view(mtm: MainThreadMarker, frame: CGRect, white: f64) -> Retained<NSView> {
    let view = NSView::initWithFrame(NSView::alloc(mtm), frame);
    view.setWantsLayer(true);
    if let Some(layer) = view.layer() {
        layer.setBackgroundColor(Some(&grey(white, 1.0).CGColor()));
    }
    view
}

/// A raised band along the bottom of `parent`, `height` points high, across
/// its width, for the status line and a clip's timeline to sit on.
pub(super) fn bottom_band(mtm: MainThreadMarker, parent: &NSView, height: f64) -> Retained<BevelView> {
    let width = parent.bounds().size.width;
    let band = bevel(mtm, rect_of(0.0, 0.0, width, height), Bevel::Raised);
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

fn fill(rect: CGRect, white: f64, alpha: f64) {
    grey(white, alpha).setFill();
    NSBezierPath::fillRect(rect);
}

/// Draws a line one point wide inside the edges of `rect`: `top_left` along
/// its top and left, and `bottom_right` along its bottom and right. Its top
/// is at its smallest y if `flipped`.
fn edges(rect: CGRect, top_left: f64, bottom_right: f64, flipped: bool, alpha: f64) {
    let CGRect {
        origin: CGPoint { x, y },
        size: CGSize { width, height },
    } = rect;
    let (top, bottom) = if flipped {
        (y, y + height - 1.0)
    } else {
        (y + height - 1.0, y)
    };
    fill(rect_of(x, bottom, width, 1.0), bottom_right, alpha);
    fill(rect_of(x + width - 1.0, y, 1.0, height), bottom_right, alpha);
    fill(rect_of(x, top, width, 1.0), top_left, alpha);
    fill(rect_of(x, y, 1.0, height), top_left, alpha);
}

fn inset(rect: CGRect, across: f64, down: f64) -> CGRect {
    rect_of(
        rect.origin.x + across,
        rect.origin.y + down,
        rect.size.width - 2.0 * across,
        rect.size.height - 2.0 * down,
    )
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

/// A picture of `histogram`, `width` by `height` pixels, on white: each
/// channel's counts as a shape of its colour, made by taking the other two
/// colours away, so where all three shapes overlap is nearly black.
pub(super) fn histogram_image(
    histogram: &Histogram,
    width: usize,
    height: usize,
) -> Option<CFRetained<CGImage>> {
    /// How much each channel's shape takes from the other two, from 0 to
    /// 255.
    const SHAPE: u32 = 120;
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
                let taken: u32 = (0..3)
                    .filter(|other| *other != channel && above_bottom < heights[*other])
                    .map(|_| SHAPE)
                    .sum();
                pixels[start + channel] = 255u32.saturating_sub(taken) as u8;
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
