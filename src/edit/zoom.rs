//! The editor's picture, in a view that zooms: pinch, ⌘+ and ⌘−, or
//! double-click to go between the whole picture and its actual pixels.
//!
//! The picture is laid out at the size of the full-size print, so a
//! magnification of 1 shows one of its pixels on each of the screen's.
//! The preview is smaller and is stretched to that size until the window
//! asks for the full-size print and shows it instead (see `worker`).
//!
//! Dragging the picture pans it when it is zoomed in. While the crop is
//! adjusted, the whole frame is shown with the crop's rectangle over it
//! (see `CropFrame`), and dragging moves and resizes the rectangle.

use std::cell::Cell;

use anyhow::{Context, Result};
use objc2::rc::{Retained, Weak};
use objc2::runtime::AnyObject;
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_app_kit::{
    NSAutoresizingMaskOptions, NSBezierPath, NSClipView, NSColor, NSEvent, NSResponder, NSScrollView, NSView,
};
use objc2_core_foundation::{CFType, CGPoint, CGRect, CGSize};
use objc2_quartz_core::{CALayer, kCAFilterTrilinear, kCAGravityResizeAspect};

use super::Target;
use crate::crop::Rect;
use crate::view::{self, LinearImage};

/// How much each zoom in or out magnifies or shrinks the picture.
const ZOOM_STEP: f64 = 1.5;

/// The most the picture is magnified, as screen pixels for each of the
/// full-size print's along a side.
const MOST_MAGNIFIED: f64 = 4.0;

/// The key codes of Escape, Return and the keypad's Enter.
const ESCAPE: u16 = 53;
const RETURN: u16 = 36;
const ENTER: u16 = 76;

/// How near an edge or corner of the crop, in screen points, a drag takes
/// hold of it.
const REACH: f64 = 10.0;
/// Side of the squares on the crop's corners and edges, in screen points.
const HANDLE: f64 = 7.0;

/// The picture in its zooming view, and the mat around it.
pub(super) struct Zoom {
    scroll: Retained<NSScrollView>,
    picture: Retained<PictureView>,
    /// Drawn over the picture while the crop is adjusted.
    crop_frame: Retained<CropFrame>,
    /// The layer of the window's content view, whose colour is the mat.
    mat: Retained<CALayer>,
    /// The width of the picture shown, in its own pixels, and how many of
    /// the full-size print's pixels each stands for along a side.
    shown_width: Cell<usize>,
    pixel_scale: Cell<f64>,
}

impl Zoom {
    /// Makes `parent`'s background the mat and puts the zooming view at
    /// `frame` in it, growing with `parent`. Its keys and drags go to
    /// `target`'s editor.
    pub(super) fn new(
        mtm: MainThreadMarker,
        parent: &NSView,
        frame: CGRect,
        target: &Target,
    ) -> Result<Zoom> {
        parent.setWantsLayer(true);
        let scroll = NSScrollView::initWithFrame(NSScrollView::alloc(mtm), frame);
        scroll.setAutoresizingMask(
            NSAutoresizingMaskOptions::ViewWidthSizable | NSAutoresizingMaskOptions::ViewHeightSizable,
        );
        scroll.setDrawsBackground(false);
        scroll.setHasHorizontalScroller(true);
        scroll.setHasVerticalScroller(true);
        scroll.setAutohidesScrollers(true);
        scroll.setAllowsMagnification(true);
        let clip = CentringClipView::new(mtm, CGRect::default());
        clip.setDrawsBackground(false);
        scroll.setContentView(&clip);

        let picture = PictureView::new(mtm, target);
        picture.setWantsLayer(true);
        let layer = picture.layer().context("the picture's view has no layer")?;
        // SAFETY: Core Animation constants, always set.
        unsafe {
            layer.setContentsGravity(kCAGravityResizeAspect);
            layer.setMinificationFilter(kCAFilterTrilinear);
        }
        // As for `view::Mount`: asking for HDR lets an XDR screen show paper
        // brighter than its white.
        #[allow(deprecated)]
        layer.setWantsExtendedDynamicRangeContent(true);
        let crop_frame = CropFrame::new(mtm);
        crop_frame.setAutoresizingMask(
            NSAutoresizingMaskOptions::ViewWidthSizable | NSAutoresizingMaskOptions::ViewHeightSizable,
        );
        picture.addSubview(&crop_frame);
        scroll.setDocumentView(Some(&picture));
        parent.addSubview(&scroll);
        Ok(Zoom {
            scroll,
            picture,
            crop_frame,
            mat: parent.layer().context("the window's view has no layer")?,
            shown_width: Cell::new(0),
            pixel_scale: Cell::new(1.0),
        })
    }

    /// Shows `image` on a mat of `mat`, both linear extended Display P3.
    /// Each of its pixels stands for `pixel_scale` of the full-size
    /// print's along a side. A picture of the same shape and size as the
    /// last keeps its zoom; any other is shown whole.
    pub(super) fn show(&self, image: &LinearImage, mat: [f32; 3], pixel_scale: f64) {
        let print = view::linear_p3_image(&image.pixels, image.width, image.height);
        let contents: Option<&AnyObject> = print.as_deref().map(|image| {
            let image: &CFType = image;
            image.as_ref()
        });
        if let Some(layer) = self.picture.layer() {
            // SAFETY: a layer's contents may be a CGImage.
            unsafe { layer.setContents(contents) };
        }
        self.mat.setBackgroundColor(view::linear_p3(mat).as_deref());
        self.shown_width.set(image.width);
        self.pixel_scale.set(pixel_scale);

        let backing = self.backing_scale();
        let size = CGSize {
            width: image.width as f64 * pixel_scale / backing,
            height: image.height as f64 * pixel_scale / backing,
        };
        let old = self.picture.frame().size;
        // The full-size print and the preview of it differ by a pixel or two
        // in rounding, and the same picture should keep its zoom.
        let close = |old: f64, new: f64| (old - new).abs() <= 0.005 * new;
        if close(old.width, size.width) && close(old.height, size.height) {
            return;
        }
        let same_shape = old.height > 0.0 && close(old.width / old.height, size.width / size.height);
        let was_whole = self.shows_whole();
        // The middle of what is shown, as fractions of the picture.
        let visible = self.scroll.contentView().bounds();
        let middle = [
            (visible.origin.x + visible.size.width / 2.0) / old.width,
            (visible.origin.y + visible.size.height / 2.0) / old.height,
        ];
        let magnification = self.scroll.magnification() * old.width / size.width;
        self.picture.setFrameSize(size);
        self.set_limits();
        if was_whole || !same_shape {
            self.fit();
        } else {
            let middle = CGPoint {
                x: middle[0] * size.width,
                y: middle[1] * size.height,
            };
            self.scroll
                .setMagnification_centeredAtPoint(magnification, middle);
        }
    }

    /// Shows the mat alone, `mat` in linear extended Display P3, for
    /// something else to be shown on it.
    pub(super) fn show_mat(&self, mat: [f32; 3]) {
        if let Some(layer) = self.picture.layer() {
            // SAFETY: no contents is allowed.
            unsafe { layer.setContents(None) };
        }
        self.mat.setBackgroundColor(view::linear_p3(mat).as_deref());
    }

    /// Draws the crop's rectangle over the picture, with the rest of the
    /// frame dimmed, or nothing for None. The picture has to be the whole
    /// frame.
    pub(super) fn show_crop(&self, rect: Option<Rect>) {
        self.crop_frame.setFrame(self.picture.bounds());
        self.crop_frame.ivars().set(rect);
        self.crop_frame.setNeedsDisplay(true);
    }

    pub(super) fn zoom_in(&self) {
        self.zoom_by(ZOOM_STEP);
    }

    pub(super) fn zoom_out(&self) {
        self.zoom_by(1.0 / ZOOM_STEP);
    }

    /// Shows the whole picture.
    pub(super) fn fit(&self) {
        self.scroll.setMagnification(self.scroll.minMagnification());
    }

    /// Shows one of the full-size print's pixels on each of the screen's,
    /// around the middle of what is shown.
    pub(super) fn actual_pixels(&self) {
        let visible = self.scroll.contentView().bounds();
        let middle = CGPoint {
            x: visible.origin.x + visible.size.width / 2.0,
            y: visible.origin.y + visible.size.height / 2.0,
        };
        self.scroll.setMagnification_centeredAtPoint(1.0, middle);
    }

    /// Goes between the whole picture and its actual pixels around `point`,
    /// in the picture's coordinates.
    fn toggle_actual_pixels(&self, point: CGPoint) {
        if self.shows_whole() {
            self.scroll.setMagnification_centeredAtPoint(1.0, point);
        } else {
            self.fit();
        }
    }

    /// Whether the picture on screen has more pixels than the picture
    /// shown, so that it is magnified past the detail it holds.
    pub(super) fn magnified_past_shown(&self) -> bool {
        let on_screen = self.picture.frame().size.width * self.scroll.magnification() * self.backing_scale();
        on_screen > self.shown_width.get() as f64 * 1.05
    }

    /// Whether the whole picture is shown, rather than part of it zoomed in.
    pub(super) fn shows_whole(&self) -> bool {
        self.scroll.magnification() <= self.scroll.minMagnification() * 1.001
    }

    /// Fits the picture to the view again after the window changes size, if
    /// it was shown whole, and otherwise keeps its zoom.
    pub(super) fn resized(&self) {
        let was_whole = self.shows_whole();
        self.set_limits();
        if was_whole {
            self.fit();
        }
    }

    pub(super) fn set_frame(&self, frame: CGRect) {
        self.scroll.setFrame(frame);
        self.resized();
    }

    pub(super) fn set_hidden(&self, hidden: bool) {
        self.scroll.setHidden(hidden);
    }

    /// Makes the picture take the keys, so F and Escape reach it.
    pub(super) fn focus(&self) {
        if let Some(window) = self.picture.window() {
            window.makeFirstResponder(Some(&self.picture));
        }
    }

    fn zoom_by(&self, factor: f64) {
        let visible = self.scroll.contentView().bounds();
        let middle = CGPoint {
            x: visible.origin.x + visible.size.width / 2.0,
            y: visible.origin.y + visible.size.height / 2.0,
        };
        let magnification = self.scroll.magnification() * factor;
        self.scroll
            .setMagnification_centeredAtPoint(magnification, middle);
    }

    /// Lets the picture shrink until it all fits, and grow until each of
    /// the full-size print's pixels covers several of the screen's.
    fn set_limits(&self) {
        let view = self.scroll.contentSize();
        let picture = self.picture.frame().size;
        if picture.width <= 0.0 || picture.height <= 0.0 {
            return;
        }
        let whole = (view.width / picture.width).min(view.height / picture.height);
        self.scroll.setMinMagnification(whole);
        self.scroll.setMaxMagnification(MOST_MAGNIFIED.max(whole));
    }

    /// Screen pixels to a point, for the screen the window is on.
    fn backing_scale(&self) -> f64 {
        self.scroll
            .window()
            .map_or(2.0, |window| window.backingScaleFactor())
    }
}

define_class!(
    // SAFETY: NSClipView can be subclassed, and CentringClipView doesn't
    // implement Drop.
    #[unsafe(super(NSClipView, NSView, NSResponder, objc2_foundation::NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "SoupCentringClipView"]
    /// A clip view that keeps a picture smaller than it in its middle,
    /// rather than in its bottom left corner.
    struct CentringClipView;

    impl CentringClipView {
        #[unsafe(method(constrainBoundsRect:))]
        fn constrain_bounds_rect(&self, proposed: CGRect) -> CGRect {
            // SAFETY: NSClipView's own method, with the rectangle it was given.
            let mut bounds: CGRect = unsafe { msg_send![super(self), constrainBoundsRect: proposed] };
            if let Some(picture) = self.documentView() {
                let picture = picture.frame().size;
                if bounds.size.width > picture.width {
                    bounds.origin.x = (picture.width - bounds.size.width) / 2.0;
                }
                if bounds.size.height > picture.height {
                    bounds.origin.y = (picture.height - bounds.size.height) / 2.0;
                }
            }
            bounds
        }
    }
);

impl CentringClipView {
    fn new(mtm: MainThreadMarker, frame: CGRect) -> Retained<CentringClipView> {
        let this = CentringClipView::alloc(mtm).set_ivars(());
        // SAFETY: NSView's designated initialiser, on a freshly allocated
        // object.
        unsafe { msg_send![super(this), initWithFrame: frame] }
    }
}

define_class!(
    // SAFETY: NSView can be subclassed, and PictureView doesn't implement
    // Drop.
    #[unsafe(super(NSView, NSResponder, objc2_foundation::NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "SoupPictureView"]
    // The target holds the editor, which holds this view, so the view
    // holds the target weakly.
    #[ivars = Weak<Target>]
    /// The picture, which takes the keys and drags meant for it.
    struct PictureView;

    impl PictureView {
        #[unsafe(method(acceptsFirstResponder))]
        fn accepts_first_responder(&self) -> bool {
            true
        }

        #[unsafe(method(mouseDown:))]
        fn mouse_down(&self, event: &NSEvent) {
            if let Some(window) = self.window() {
                window.makeFirstResponder(Some(self));
            }
            let (point, reach) = self.on_frame(event);
            let mut held = false;
            self.with_editor(|editor| held = editor.start_crop_drag(point, reach));
            if !held && event.clickCount() == 2 {
                let point = self.convertPoint_fromView(event.locationInWindow(), None);
                self.with_editor(|editor| editor.zoom.toggle_actual_pixels(point));
            }
        }

        #[unsafe(method(mouseDragged:))]
        fn mouse_dragged(&self, event: &NSEvent) {
            let (point, _) = self.on_frame(event);
            let mut cropping = false;
            self.with_editor(|editor| cropping = editor.drag_crop(point));
            if cropping {
                return;
            }
            // Otherwise a drag pans a zoomed picture.
            let Some(scroll) = self.enclosingScrollView() else {
                return;
            };
            let magnification = scroll.magnification();
            if magnification <= scroll.minMagnification() * 1.001 {
                return;
            }
            // Down the screen is positive in a drag's deltas, and up the
            // picture is positive in its coordinates.
            let (right, down) = (event.deltaX(), event.deltaY());
            let clip = scroll.contentView();
            let mut bounds = clip.bounds();
            bounds.origin.x -= right / magnification;
            bounds.origin.y += down / magnification;
            let bounds = clip.constrainBoundsRect(bounds);
            clip.scrollToPoint(bounds.origin);
            scroll.reflectScrolledClipView(&clip);
        }

        #[unsafe(method(mouseUp:))]
        fn mouse_up(&self, _event: &NSEvent) {
            self.with_editor(super::Editor::end_crop_drag);
        }

        #[unsafe(method(keyDown:))]
        fn key_down(&self, event: &NSEvent) {
            let typed = event
                .charactersIgnoringModifiers()
                .map(|characters| characters.to_string())
                .unwrap_or_default();
            let key = event.keyCode();
            if typed.eq_ignore_ascii_case("f") {
                self.with_editor(super::Editor::toggle_full_screen);
            } else if typed.eq_ignore_ascii_case("r") {
                self.with_editor(super::Editor::toggle_cropping);
            } else if key == ESCAPE || key == RETURN || key == ENTER {
                // Escape or Return finishes the crop first, then Escape
                // leaves full screen.
                self.with_editor(|editor| {
                    if editor.cropping {
                        editor.set_cropping(false);
                    } else if key == ESCAPE {
                        editor.leave_full_screen();
                    }
                });
            } else {
                // SAFETY: NSResponder's own method, with the event it was
                // given, which passes it on.
                let _: () = unsafe { msg_send![super(self), keyDown: event] };
            }
        }
    }
);

impl PictureView {
    fn new(mtm: MainThreadMarker, target: &Target) -> Retained<PictureView> {
        let this = PictureView::alloc(mtm).set_ivars(Weak::from(target));
        // SAFETY: NSView's designated initialiser, on a freshly allocated
        // object.
        unsafe { msg_send![super(this), initWithFrame: CGRect::default()] }
    }

    /// Where `event` is on the frame, in fractions of its width and height
    /// from its top left, and how far `REACH` screen points go across and
    /// down in the same fractions.
    fn on_frame(&self, event: &NSEvent) -> ([f64; 2], [f64; 2]) {
        let point = self.convertPoint_fromView(event.locationInWindow(), None);
        let size = self.frame().size;
        let magnification = self
            .enclosingScrollView()
            .map_or(1.0, |scroll| scroll.magnification());
        if size.width <= 0.0 || size.height <= 0.0 {
            return ([0.0; 2], [0.0; 2]);
        }
        // The picture's coordinates run up from its bottom.
        let on_frame = [point.x / size.width, 1.0 - point.y / size.height];
        let reach = [
            REACH / (size.width * magnification),
            REACH / (size.height * magnification),
        ];
        (on_frame, reach)
    }

    fn with_editor(&self, action: impl FnOnce(&mut super::Editor)) {
        if let Some(target) = self.ivars().load() {
            target.with_editor(action);
        }
    }
}

define_class!(
    // SAFETY: NSView can be subclassed, and CropFrame doesn't implement
    // Drop.
    #[unsafe(super(NSView, NSResponder, objc2_foundation::NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "SoupCropFrame"]
    #[ivars = Cell<Option<Rect>>]
    /// The crop's rectangle, drawn over the whole frame: the frame outside
    /// it dimmed, its edges, lines at its thirds, and squares to take hold
    /// of at its corners and edges. Clicks go through it to the picture.
    struct CropFrame;

    impl CropFrame {
        #[unsafe(method(hitTest:))]
        fn hit_test(&self, _point: CGPoint) -> *mut NSView {
            std::ptr::null_mut()
        }

        #[unsafe(method(drawRect:))]
        fn draw_rect(&self, _dirty: CGRect) {
            let Some(crop) = self.ivars().get() else {
                return;
            };
            let size = self.bounds().size;
            // Lines and squares keep their size on screen at any zoom.
            let point = 1.0
                / self
                    .enclosingScrollView()
                    .map_or(1.0, |scroll| scroll.magnification());
            // The view's coordinates run up from its bottom.
            let left = crop.left * size.width;
            let right = (crop.left + crop.width) * size.width;
            let top = (1.0 - crop.top) * size.height;
            let bottom = (1.0 - crop.top - crop.height) * size.height;

            NSColor::colorWithWhite_alpha(0.0, 0.6).setFill();
            for outside in [
                rect(0.0, top, size.width, size.height - top),
                rect(0.0, 0.0, size.width, bottom),
                rect(0.0, bottom, left, top - bottom),
                rect(right, bottom, size.width - right, top - bottom),
            ] {
                NSBezierPath::fillRect(outside);
            }

            let thirds = NSBezierPath::bezierPath();
            for third in [1.0, 2.0] {
                let x = left + (right - left) * third / 3.0;
                let y = bottom + (top - bottom) * third / 3.0;
                thirds.moveToPoint(CGPoint { x, y: bottom });
                thirds.lineToPoint(CGPoint { x, y: top });
                thirds.moveToPoint(CGPoint { x: left, y });
                thirds.lineToPoint(CGPoint { x: right, y });
            }
            thirds.setLineWidth(point);
            NSColor::colorWithWhite_alpha(1.0, 0.35).setStroke();
            thirds.stroke();

            let edges = NSBezierPath::bezierPathWithRect(rect(left, bottom, right - left, top - bottom));
            edges.setLineWidth(point);
            NSColor::colorWithWhite_alpha(1.0, 0.9).setStroke();
            edges.stroke();

            let half = HANDLE * point / 2.0;
            let middle = [(left + right) / 2.0, (bottom + top) / 2.0];
            NSColor::colorWithWhite_alpha(1.0, 0.95).setFill();
            for x in [left, middle[0], right] {
                for y in [bottom, middle[1], top] {
                    if x == middle[0] && y == middle[1] {
                        continue;
                    }
                    NSBezierPath::fillRect(rect(x - half, y - half, 2.0 * half, 2.0 * half));
                }
            }
        }
    }
);

impl CropFrame {
    fn new(mtm: MainThreadMarker) -> Retained<CropFrame> {
        let this = CropFrame::alloc(mtm).set_ivars(Cell::new(None));
        // SAFETY: NSView's designated initialiser, on a freshly allocated
        // object.
        unsafe { msg_send![super(this), initWithFrame: CGRect::default()] }
    }
}

fn rect(x: f64, y: f64, width: f64, height: f64) -> CGRect {
    CGRect {
        origin: CGPoint { x, y },
        size: CGSize { width, height },
    }
}
