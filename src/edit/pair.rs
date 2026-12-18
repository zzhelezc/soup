//! Two edits side by side, each with its name under it. Clicking a picture
//! selects its edit, which is ringed in the accent colour, and the panel
//! shows its settings.

use std::cell::Cell;

use anyhow::{Context, Result};
use objc2::rc::Retained;
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{
    NSAutoresizingMaskOptions, NSClickGestureRecognizer, NSColor, NSFont, NSResponder, NSTextAlignment,
    NSTextField, NSView,
};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_foundation::{NSObject, NSString};
use objc2_quartz_core::{kCAFilterTrilinear, kCAGravityResizeAspect};

use super::Target;
use crate::view::{self, LinearImage};

/// Space between the two pictures, in points.
const GAP: f64 = 20.0;
/// Height of the names under the pictures, and the space above them.
const NAME_HEIGHT: f64 = 20.0;
const NAME_SPACE: f64 = 6.0;
/// Width of the ring around the selected picture.
const RING: f64 = 2.0;

pub(super) struct Parts {
    pictures: [Retained<NSView>; 2],
    names: [Retained<NSTextField>; 2],
    /// Width over height of the pictures, which are the same size.
    aspect: Cell<f64>,
}

define_class!(
    // SAFETY: NSView can be subclassed, and Pair doesn't implement Drop.
    #[unsafe(super(NSView, NSResponder, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "SoupPair"]
    #[ivars = Parts]
    /// The view holding the two edits.
    pub(super) struct Pair;

    impl Pair {
        /// Lays the pictures out again when the window changes size.
        #[unsafe(method(resizeSubviewsWithOldSize:))]
        fn resize_subviews(&self, _old: CGSize) {
            self.arrange();
        }
    }
);

impl Pair {
    /// Makes the view at `frame` in `parent`, growing with it. Clicks on
    /// the pictures go to the target's `selectEdit:`, and names typed under
    /// them to its `named:`, tagged with the edit's index.
    pub(super) fn new(
        mtm: MainThreadMarker,
        parent: &NSView,
        frame: CGRect,
        target: &Target,
    ) -> Result<Retained<Pair>> {
        let pictures = [picture(mtm, target)?, picture(mtm, target)?];
        let names = [name(mtm, target, 0), name(mtm, target, 1)];
        let this = Pair::alloc(mtm).set_ivars(Parts {
            pictures,
            names,
            aspect: Cell::new(1.5),
        });
        // SAFETY: NSView's designated initialiser, on a freshly allocated
        // object.
        let pair: Retained<Pair> = unsafe { msg_send![super(this), initWithFrame: frame] };
        pair.setAutoresizingMask(
            NSAutoresizingMaskOptions::ViewWidthSizable | NSAutoresizingMaskOptions::ViewHeightSizable,
        );
        for picture in &pair.ivars().pictures {
            pair.addSubview(picture);
        }
        for name in &pair.ivars().names {
            pair.addSubview(name);
        }
        parent.addSubview(&pair);
        Ok(pair)
    }

    /// Shows one picture for each edit, the left first.
    pub(super) fn show(&self, pictures: &[LinearImage]) {
        for (view, picture) in self.ivars().pictures.iter().zip(pictures) {
            let image = view::linear_p3_image(&picture.pixels, picture.width, picture.height);
            if let Some(layer) = view.layer() {
                let contents = image.as_deref().map(|image| {
                    let image: &objc2_core_foundation::CFType = image;
                    let image: &objc2::runtime::AnyObject = image.as_ref();
                    image
                });
                // SAFETY: a layer's contents may be a CGImage.
                unsafe { layer.setContents(contents) };
            }
        }
        if let Some(first) = pictures.first() {
            let aspect = first.width as f64 / first.height as f64;
            if aspect != self.ivars().aspect.get() {
                self.ivars().aspect.set(aspect);
                self.arrange();
            }
        }
    }

    pub(super) fn set_names(&self, names: [&str; 2]) {
        for (field, name) in self.ivars().names.iter().zip(names) {
            field.setStringValue(&NSString::from_str(name));
        }
    }

    /// Rings the picture of the edit at `index`, and brightens its name.
    pub(super) fn select(&self, index: usize) {
        let accent = NSColor::controlAccentColor().CGColor();
        for (each, (picture, name)) in self.ivars().pictures.iter().zip(&self.ivars().names).enumerate() {
            let selected = each == index;
            if let Some(layer) = picture.layer() {
                layer.setBorderWidth(if selected { RING } else { 0.0 });
                layer.setBorderColor(Some(&accent));
            }
            let grey = if selected { 0.95 } else { 0.55 };
            name.setTextColor(Some(&NSColor::colorWithWhite_alpha(grey, 1.0)));
        }
    }

    /// The index of the edit whose picture is `view`.
    pub(super) fn index_of(&self, view: &NSView) -> Option<usize> {
        let pictures = &self.ivars().pictures;
        pictures.iter().position(|picture| std::ptr::eq(&**picture, view))
    }

    /// Fits each picture in its half of the view, above its name.
    fn arrange(&self) {
        let bounds = self.bounds();
        let aspect = self.ivars().aspect.get();
        let half = ((bounds.size.width - GAP) / 2.0).max(1.0);
        let below = NAME_HEIGHT + NAME_SPACE;
        let tall = (bounds.size.height - below).max(1.0);
        let (width, height) = if half / tall > aspect {
            (tall * aspect, tall)
        } else {
            (half, half / aspect)
        };
        // The pair of pictures and names is centred in the view.
        let bottom = (bounds.size.height - height - below) / 2.0;
        for (index, (picture, name)) in self.ivars().pictures.iter().zip(&self.ivars().names).enumerate() {
            let left = index as f64 * (half + GAP) + (half - width) / 2.0;
            picture.setFrame(CGRect {
                origin: CGPoint {
                    x: left,
                    y: bottom + below,
                },
                size: CGSize { width, height },
            });
            name.setFrame(CGRect {
                origin: CGPoint { x: left, y: bottom },
                size: CGSize {
                    width,
                    height: NAME_HEIGHT,
                },
            });
        }
    }
}

/// A view for one edit's picture, which selects the edit when clicked.
fn picture(mtm: MainThreadMarker, target: &Target) -> Result<Retained<NSView>> {
    let view = NSView::initWithFrame(NSView::alloc(mtm), CGRect::default());
    view.setWantsLayer(true);
    let layer = view.layer().context("a picture's view has no layer")?;
    // SAFETY: Core Animation constants, always set.
    unsafe {
        layer.setContentsGravity(kCAGravityResizeAspect);
        layer.setMinificationFilter(kCAFilterTrilinear);
    }
    // As for the single print: lets paper show brighter than the screen's
    // white on an XDR screen.
    #[allow(deprecated)]
    layer.setWantsExtendedDynamicRangeContent(true);
    // SAFETY: the target is an object with the `selectEdit:` method.
    let click = unsafe {
        NSClickGestureRecognizer::initWithTarget_action(
            NSClickGestureRecognizer::alloc(mtm),
            Some(target),
            Some(sel!(selectEdit:)),
        )
    };
    view.addGestureRecognizer(&click);
    Ok(view)
}

/// The editable name under the picture of the edit at `index`.
fn name(mtm: MainThreadMarker, target: &Target, index: isize) -> Retained<NSTextField> {
    let field = NSTextField::initWithFrame(NSTextField::alloc(mtm), CGRect::default());
    field.setBezeled(false);
    field.setDrawsBackground(false);
    field.setEditable(true);
    field.setSelectable(true);
    field.setAlignment(NSTextAlignment::Center);
    field.setFont(Some(&NSFont::systemFontOfSize(13.0)));
    field.setTag(index);
    field.setToolTip(Some(&NSString::from_str("Click to rename this edit")));
    // SAFETY: the target is an object with the `named:` method.
    unsafe {
        field.setTarget(Some(target));
        field.setAction(Some(sel!(named:)));
    }
    field
}
