//! The editor's settings panel, down the right of its window: the settings
//! in sections, scrolling when the window is short, above a bar with the
//! buttons.
//!
//! Each slider has its name and value above it and spans the panel, so it
//! moves in small steps. The value can be typed, and double-clicking the name
//! puts the slider back to soup's default.

use anyhow::{Context, Result};
use objc2::rc::Retained;
use objc2::runtime::Sel;
use objc2::{MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{
    NSAutoresizingMaskOptions, NSButton, NSClickGestureRecognizer, NSColor, NSControlSize,
    NSControlStateValueOff, NSControlStateValueOn, NSFont, NSPopUpButton, NSProgressIndicator,
    NSProgressIndicatorStyle, NSResponder, NSScrollView, NSSlider, NSTextAlignment, NSTextField, NSView,
};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_foundation::NSString;

use super::worker::{Picture, Showing};
use super::{Choices, Format, Target};
use crate::Medium;
use crate::decode::White;
use crate::develop::{Printing, Settings};
use crate::image_file::ColourSpace;
use crate::stock::{self, Kind};
use crate::video;
use crate::view;

pub(super) const PANEL_WIDTH: f64 = 320.0;
/// Height of the bar of buttons along the bottom of the panel.
const BAR_HEIGHT: f64 = 52.0;
/// Space between the panel's edges and the controls.
const INSET: f64 = 16.0;
const INNER_WIDTH: f64 = PANEL_WIDTH - 2.0 * INSET;
/// Width of the names to the left of pop-up menus.
const LABEL_WIDTH: f64 = 96.0;
/// Width of a slider's value, at the right above it.
const VALUE_WIDTH: f64 = 90.0;

/// How light the panel's parts are, as reflectances.
const PANEL_GREY: f32 = 0.015;
const BAR_GREY: f32 = 0.008;
const LINE_GREY: f32 = 0.04;

/// Film formats by the long side of the frame in millimetres, which is what
/// `--frame` takes: motion picture film, then still film.
const FRAMES: [(&str, f32); 9] = [
    ("Super 8 (5.79 mm)", 5.79),
    ("Super 16 (12.52 mm)", 12.52),
    ("Super 35 (24.89 mm)", video::SUPER_35_MM),
    ("Half frame (24 mm)", 24.0),
    ("35mm (36 mm)", 36.0),
    ("6×4.5 or 6×6 (56 mm)", 56.0),
    ("6×7 (70 mm)", 70.0),
    ("6×9 (84 mm)", 84.0),
    ("4×5 (127 mm)", 127.0),
];

const FORMATS: [(&str, Format); 3] = [
    ("JPEG", Format::Jpg),
    ("TIFF, 16-bit", Format::Tif),
    ("PNG, 16-bit", Format::Png),
];

/// The choices in the Show menu, in order.
const PICTURES: [Picture; 2] = [Picture::Print, Picture::Negative];

/// The ways a negative can be printed, as the Printed menu lists them.
const PRINTINGS: [(&str, Printing); 3] = [
    ("On colour paper", Printing::Paper),
    ("On print film", Printing::Film),
    ("By a lab scanner", Printing::Scanner),
];

pub(super) struct Controls {
    stock: Retained<NSPopUpButton>,
    frame: Retained<NSPopUpButton>,
    exposure: Slider,
    push: Slider,
    white: Retained<NSPopUpButton>,
    printing: Retained<NSPopUpButton>,
    print_exposure: Slider,
    print_contrast: Slider,
    warmth: Slider,
    tint: Slider,
    auto_print: Retained<NSButton>,
    colour: Retained<NSPopUpButton>,
    /// How much a clip's frames weave and flicker; photos have neither.
    weave: Option<Slider>,
    flicker: Option<Slider>,
    picture: Retained<NSPopUpButton>,
    on_paper: Retained<NSButton>,
    border: Retained<NSButton>,
    photo_beside: Retained<NSButton>,
    compare: Retained<NSButton>,
    /// Says what compare mode does, or which edit the settings are for.
    comparing: Retained<NSTextField>,
    format: Retained<NSPopUpButton>,
    negative: Retained<NSButton>,
    clip_boost: Slider,
    /// Spins while the worker is developing.
    spinner: Retained<NSProgressIndicator>,
    /// Saves a copy of a photo, or renders a clip, or stops the render.
    save: Retained<NSButton>,
    medium: Medium,
}

impl Controls {
    /// Builds the panel down the right of `content`, set to `choices` and
    /// `showing`, with sliders that reset to `defaults`, for a photo or a
    /// clip.
    pub(super) fn build(
        mtm: MainThreadMarker,
        content: &NSView,
        target: &Target,
        choices: &Choices,
        showing: Showing,
        defaults: &Settings,
        medium: Medium,
    ) -> Result<Controls> {
        let bounds = content.bounds();
        let panel = plain_view(
            mtm,
            rect(
                bounds.size.width - PANEL_WIDTH,
                0.0,
                PANEL_WIDTH,
                bounds.size.height,
            ),
            PANEL_GREY,
        )?;
        panel.setAutoresizingMask(
            NSAutoresizingMaskOptions::ViewMinXMargin | NSAutoresizingMaskOptions::ViewHeightSizable,
        );
        content.addSubview(&panel);

        let scroll = NSScrollView::initWithFrame(
            NSScrollView::alloc(mtm),
            rect(0.0, BAR_HEIGHT, PANEL_WIDTH, bounds.size.height - BAR_HEIGHT),
        );
        scroll.setAutoresizingMask(NSAutoresizingMaskOptions::ViewHeightSizable);
        scroll.setHasVerticalScroller(true);
        scroll.setAutohidesScrollers(true);
        scroll.setDrawsBackground(false);
        let document = FlippedView::new(mtm, rect(0.0, 0.0, PANEL_WIDTH, 0.0));
        let mut layout = Layout {
            mtm,
            view: &document,
            target,
            y: 0.0,
            tags: 0,
        };
        let settings = &choices.settings;

        layout.section("Compare");
        let compare = layout.checkbox("Compare two edits", false);
        let comparing = layout.note();

        layout.section("Film");
        let stocks: Vec<String> = stock::all()
            .iter()
            .map(|stock| {
                let title = stock.description.split(':').next().unwrap_or(stock.name);
                format!("{title} (EI {})", stock.exposure_index)
            })
            .collect();
        let selected = stock::all()
            .iter()
            .position(|stock| stock.name == settings.stock.name);
        let stock = layout.popup("Stock", &stocks, selected.unwrap_or(0));
        let frames: Vec<String> = FRAMES.iter().map(|(title, _)| title.to_string()).collect();
        let frame = layout.popup("Format", &frames, frame_index(settings.frame_long_mm));

        layout.section("Exposure and development");
        let exposure = layout.slider(
            "Exposure",
            Range::new(-3.0, 3.0, 0.1),
            Unit::Stops,
            settings.exposure_stops,
            defaults.exposure_stops,
        );
        let push = layout.slider(
            "Push or pull",
            Range::new(-2.0, 3.0, 0.1),
            Unit::Stops,
            settings.push_stops,
            defaults.push_stops,
        );
        let white_index = usize::from(choices.white == White::AsShot);
        let white = layout.popup(
            "White balance",
            &["The film's".into(), "As shot".into()],
            white_index,
        );

        layout.section("Print");
        let printings: Vec<String> = PRINTINGS.iter().map(|(name, _)| (*name).into()).collect();
        let printing = layout.popup("Printed", &printings, printing_index(settings.printing));
        let print_exposure = layout.slider(
            "Print exposure",
            Range::new(-3.0, 3.0, 0.1),
            Unit::Stops,
            settings.print_stops,
            defaults.print_stops,
        );
        let print_contrast = layout.slider(
            "Print contrast",
            Range::new(0.5, 1.5, 0.05),
            Unit::Times,
            settings.print_contrast,
            defaults.print_contrast,
        );
        let warmth = layout.slider(
            "Warmth",
            Range::new(-8.0, 8.0, 1.0),
            Unit::Points,
            settings.warmth,
            defaults.warmth,
        );
        let tint = layout.slider(
            "Tint",
            Range::new(-8.0, 8.0, 1.0),
            Unit::Points,
            settings.tint,
            defaults.tint,
        );
        let metering = match medium {
            Medium::Photo => "The lab meters each frame",
            Medium::Video => "The lab meters the frame on screen",
        };
        let auto_print = layout.checkbox(metering, settings.auto_print);
        let colour_index = usize::from(settings.paper_colour == ColourSpace::Srgb);
        let colour = layout.popup(
            "Colour space",
            &["Display P3".into(), "sRGB".into()],
            colour_index,
        );

        let (weave, flicker) = match medium {
            Medium::Photo => (None, None),
            Medium::Video => {
                layout.section("Motion");
                let weave = layout.slider(
                    "Gate weave",
                    Range::new(0.0, 4.0, 0.1),
                    Unit::Times,
                    settings.weave,
                    defaults.weave,
                );
                let flicker = layout.slider(
                    "Flicker",
                    Range::new(0.0, 4.0, 0.1),
                    Unit::Times,
                    settings.flicker,
                    defaults.flicker,
                );
                (Some(weave), Some(flicker))
            }
        };

        layout.section("Preview");
        let picture = layout.popup(
            "Show",
            &["The print".into(), "The negative".into()],
            PICTURES
                .iter()
                .position(|picture| *picture == showing.picture)
                .unwrap_or(0),
        );
        let on_paper = layout.checkbox("Show as on paper", showing.on_paper);
        let border = layout.checkbox("Paper border", showing.border);

        let photo_beside = layout.checkbox("Show the photo beside it", showing.photo_beside);

        layout.section("Saving");
        let formats: Vec<String> = FORMATS.iter().map(|(title, _)| title.to_string()).collect();
        let format_index = FORMATS
            .iter()
            .position(|(_, format)| *format == choices.saving.format);
        let format = layout.popup("File format", &formats, format_index.unwrap_or(0));
        let negative = layout.checkbox("Also save the negative", choices.saving.negative);

        layout.section("Advanced");
        let clip_boost = layout.slider(
            "Clipped lights",
            Range::new(1.0, 16.0, 0.5),
            Unit::Times,
            settings.clip_boost,
            defaults.clip_boost,
        );

        document.setFrameSize(CGSize {
            width: PANEL_WIDTH,
            height: layout.y + INSET,
        });
        scroll.setDocumentView(Some(&document));
        panel.addSubview(&scroll);

        let (spinner, save) = bar(mtm, &panel, target)?;
        let controls = Controls {
            stock,
            frame,
            exposure,
            push,
            white,
            printing,
            print_exposure,
            print_contrast,
            warmth,
            tint,
            auto_print,
            colour,
            weave,
            flicker,
            picture,
            on_paper,
            border,
            photo_beside,
            compare,
            comparing,
            format,
            negative,
            clip_boost,
            spinner,
            save,
            medium,
        };
        controls.set_rendering(false);
        // Fill in the sliders' values.
        for slider in controls.sliders() {
            slider.read();
        }
        Ok(controls)
    }

    fn sliders(&self) -> Vec<&Slider> {
        let mut sliders = vec![
            &self.exposure,
            &self.push,
            &self.print_exposure,
            &self.print_contrast,
            &self.warmth,
            &self.tint,
            &self.clip_boost,
        ];
        sliders.extend(self.weave.as_ref());
        sliders.extend(self.flicker.as_ref());
        sliders
    }

    /// The slider whose name and value field carry `tag`.
    pub(super) fn slider(&self, tag: isize) -> Option<&Slider> {
        self.sliders().into_iter().find(|slider| slider.tag == tag)
    }

    /// Reads every control into the choices and the preview options.
    pub(super) fn read(&self, choices: &mut Choices, showing: &mut Showing) {
        let settings = &mut choices.settings;
        settings.stock = &stock::all()[selected(&self.stock)];
        settings.frame_long_mm = FRAMES[selected(&self.frame)].1;
        settings.exposure_stops = self.exposure.read();
        settings.push_stops = self.push.read();
        choices.white = if selected(&self.white) == 1 {
            White::AsShot
        } else {
            White::Film
        };
        settings.printing = PRINTINGS[selected(&self.printing)].1;
        settings.print_stops = self.print_exposure.read();
        settings.print_contrast = self.print_contrast.read();
        settings.warmth = self.warmth.read();
        settings.tint = self.tint.read();
        settings.auto_print = is_on(&self.auto_print);
        settings.paper_colour = if selected(&self.colour) == 1 {
            ColourSpace::Srgb
        } else {
            ColourSpace::DisplayP3
        };
        settings.clip_boost = self.clip_boost.read();
        if let Some(weave) = &self.weave {
            settings.weave = weave.read();
        }
        if let Some(flicker) = &self.flicker {
            settings.flicker = flicker.read();
        }
        *showing = Showing {
            picture: PICTURES[selected(&self.picture)],
            on_paper: is_on(&self.on_paper),
            border: is_on(&self.border),
            photo_beside: is_on(&self.photo_beside),
        };
        choices.saving.format = FORMATS[selected(&self.format)].1;
        choices.saving.negative = is_on(&self.negative);
    }

    /// Sets the film and develop controls to `choices`, leaving the
    /// preview and saving options as they are.
    pub(super) fn show(&self, choices: &Choices) {
        let settings = &choices.settings;
        let stock = stock::all()
            .iter()
            .position(|stock| stock.name == settings.stock.name);
        self.stock.selectItemAtIndex(stock.unwrap_or(0) as isize);
        self.frame
            .selectItemAtIndex(frame_index(settings.frame_long_mm) as isize);
        self.exposure.set(settings.exposure_stops as f64);
        self.push.set(settings.push_stops as f64);
        self.white
            .selectItemAtIndex(isize::from(choices.white == White::AsShot));
        self.printing
            .selectItemAtIndex(printing_index(settings.printing) as isize);
        self.print_exposure.set(settings.print_stops as f64);
        self.print_contrast.set(settings.print_contrast as f64);
        self.warmth.set(settings.warmth as f64);
        self.tint.set(settings.tint as f64);
        set_on(&self.auto_print, settings.auto_print);
        self.colour
            .selectItemAtIndex(isize::from(settings.paper_colour == ColourSpace::Srgb));
        self.clip_boost.set(settings.clip_boost as f64);
        if let Some(weave) = &self.weave {
            weave.set(settings.weave as f64);
        }
        if let Some(flicker) = &self.flicker {
            flicker.set(settings.flicker as f64);
        }
    }

    /// Whether compare mode is on.
    pub(super) fn comparing(&self) -> bool {
        is_on(&self.compare)
    }

    /// Says which edit the settings are for, by its name, or what compare
    /// mode does when it is off.
    pub(super) fn show_editing(&self, name: Option<&str>) {
        let text = match name {
            Some(name) => {
                format!("The settings below are for “{name}”. Click the other picture to change its own.")
            }
            None => "Shows two edits side by side, each with its own settings.".to_owned(),
        };
        self.comparing.setStringValue(&NSString::from_str(&text));
    }

    /// Greys out the settings that mean nothing for this film and photo.
    pub(super) fn enable(&self, choices: &Choices, showing: Showing, raw: bool) {
        let settings = &choices.settings;
        let colour_negative = settings.stock.kind == Kind::ColourNegative;
        let paper = colour_negative && settings.printing == Printing::Paper;
        let printed = colour_negative && settings.printing != Printing::Scanner;
        let print = showing.picture == Picture::Print;
        // A clip is always saved as Rec.709 ProRes, without its negative.
        let photo = self.medium == Medium::Photo;
        self.printing.setEnabled(colour_negative);
        // A black-and-white negative has no colours to time.
        self.warmth.slider.setEnabled(colour_negative);
        self.tint.slider.setEnabled(colour_negative);
        self.colour.setEnabled(printed && photo);
        self.format.setEnabled(photo);
        self.negative.setEnabled(photo);
        self.on_paper.setEnabled(paper && print);
        self.border.setEnabled(paper && print && showing.on_paper);
        self.white.setEnabled(raw);
        // Two edits fill the window without it.
        self.photo_beside.setEnabled(!self.comparing());
    }

    /// Makes the save button stop a render while one runs. For a photo,
    /// it always saves a copy.
    pub(super) fn set_rendering(&self, rendering: bool) {
        let (title, action, tip) = match (self.medium, rendering) {
            (Medium::Photo, _) => ("Save copy", sel!(save:), "Saves the print beside the photo (⌘S)"),
            (Medium::Video, false) => (
                "Render",
                sel!(save:),
                "Develops every frame and saves the clip beside this one (⌘S)",
            ),
            (Medium::Video, true) => ("Stop", sel!(stopRendering:), "Stops the render; nothing is saved"),
        };
        self.save.setTitle(&NSString::from_str(title));
        self.save.setToolTip(Some(&NSString::from_str(tip)));
        // SAFETY: the target, set when the button was made, has the
        // action's method.
        unsafe { self.save.setAction(Some(action)) };
    }

    pub(super) fn set_busy(&self, busy: bool) {
        // SAFETY: no sender, which these methods ignore anyway.
        unsafe {
            if busy {
                self.spinner.startAnimation(None);
            } else {
                self.spinner.stopAnimation(None);
            }
        }
    }
}

/// Builds the bar of buttons along the bottom of `panel`. Returns its
/// spinner and its save button.
fn bar(
    mtm: MainThreadMarker,
    panel: &NSView,
    target: &Target,
) -> Result<(Retained<NSProgressIndicator>, Retained<NSButton>)> {
    let bar = plain_view(mtm, rect(0.0, 0.0, PANEL_WIDTH, BAR_HEIGHT), BAR_GREY)?;
    bar.setAutoresizingMask(NSAutoresizingMaskOptions::ViewMaxYMargin);
    panel.addSubview(&bar);
    let line = plain_view(mtm, rect(0.0, BAR_HEIGHT - 1.0, PANEL_WIDTH, 1.0), LINE_GREY)?;
    bar.addSubview(&line);

    let spinner_size = 16.0;
    let spinner = NSProgressIndicator::initWithFrame(
        NSProgressIndicator::alloc(mtm),
        rect(
            INSET,
            (BAR_HEIGHT - spinner_size) / 2.0,
            spinner_size,
            spinner_size,
        ),
    );
    spinner.setStyle(NSProgressIndicatorStyle::Spinning);
    spinner.setControlSize(NSControlSize::Small);
    spinner.setDisplayedWhenStopped(false);
    bar.addSubview(&spinner);

    let buttons = [
        (
            "New grain",
            sel!(newGrain:),
            "Develops the film with new crystals",
        ),
        (
            "Export…",
            sel!(export:),
            "Saves the print wherever you choose (⇧⌘E)",
        ),
        ("Save copy", sel!(save:), "Saves the print beside the photo (⌘S)"),
    ];
    let left = INSET + spinner_size + 8.0;
    let gap = 6.0;
    let width = (PANEL_WIDTH - INSET - left - gap * (buttons.len() - 1) as f64) / buttons.len() as f64;
    let height = 28.0;
    let mut save = None;
    for (index, (title, action, tip)) in buttons.into_iter().enumerate() {
        let button = button(mtm, target, title, action, tip);
        button.setFrame(rect(
            left + index as f64 * (width + gap),
            (BAR_HEIGHT - height) / 2.0,
            width,
            height,
        ));
        bar.addSubview(&button);
        if action == sel!(save:) {
            button.setBezelColor(Some(&NSColor::controlAccentColor()));
            save = Some(button);
        }
    }
    let save = save.context("the bar has no save button")?;
    Ok((spinner, save))
}

/// The index in `FRAMES` of the frame `long_mm` long, or of 35mm if it is
/// none of them.
fn frame_index(long_mm: f32) -> usize {
    let at = |wanted: f32| FRAMES.iter().position(|(_, mm)| (*mm - wanted).abs() < 0.005);
    at(long_mm).or_else(|| at(36.0)).unwrap_or(0)
}

/// The index in `PRINTINGS` of `printing`.
fn printing_index(printing: Printing) -> usize {
    PRINTINGS
        .iter()
        .position(|(_, listed)| *listed == printing)
        .expect("PRINTINGS lists every way of printing")
}

/// A push button that sends `action` to `target`, with `tip` as its
/// tooltip.
fn button(mtm: MainThreadMarker, target: &Target, title: &str, action: Sel, tip: &str) -> Retained<NSButton> {
    // SAFETY: the target is an object with the action's method.
    let button = unsafe {
        NSButton::buttonWithTitle_target_action(&NSString::from_str(title), Some(target), Some(action), mtm)
    };
    button.setToolTip(Some(&NSString::from_str(tip)));
    button
}

/// A slider, with the name and value field above it.
pub(super) struct Slider {
    /// The tag on the name and the value field, which says which slider
    /// they belong to when they act.
    tag: isize,
    slider: Retained<NSSlider>,
    value: Retained<NSTextField>,
    /// The slider snaps to multiples of this.
    step: f64,
    unit: Unit,
    default: f32,
}

/// What a slider's value counts.
#[derive(Clone, Copy)]
enum Unit {
    Stops,
    /// A multiple, such as of contrast.
    Times,
    /// Printer points, which time a print's colour.
    Points,
}

/// A slider's range and the steps it snaps to.
struct Range {
    min: f64,
    max: f64,
    step: f64,
}

impl Range {
    fn new(min: f64, max: f64, step: f64) -> Range {
        Range { min, max, step }
    }
}

impl Slider {
    /// The slider's value, snapped to its step. Shows it in the value field.
    fn read(&self) -> f32 {
        let value = (self.slider.doubleValue() / self.step).round() * self.step;
        let text = match self.unit {
            Unit::Stops => format!("{value:+.1} stops"),
            Unit::Times => format!("{value:.2}×"),
            Unit::Points => format!("{value:+.0} points"),
        };
        self.value.setStringValue(&NSString::from_str(&text));
        value as f32
    }

    /// Moves the slider to the number typed in its value field, as far as
    /// its range allows. A field with no number at the start is left for
    /// the next read to put right.
    pub(super) fn take_typed(&self) {
        let typed = self.value.stringValue().to_string();
        let number: String = typed
            .trim()
            .chars()
            .take_while(|character| character.is_ascii_digit() || "+-.".contains(*character))
            .collect();
        if let Ok(value) = number.parse::<f64>() {
            self.set(value);
        }
    }

    pub(super) fn reset(&self) {
        self.set(self.default as f64);
    }

    fn set(&self, value: f64) {
        let value = value.clamp(self.slider.minValue(), self.slider.maxValue());
        self.slider.setDoubleValue(value);
        self.read();
    }
}

define_class!(
    // SAFETY: NSView can be subclassed, and FlippedView doesn't implement
    // Drop.
    #[unsafe(super(NSView, NSResponder, objc2_foundation::NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "SoupFlippedView"]
    /// A view whose y coordinates run down from its top, so the panel is
    /// laid out top first and scrolls from the top.
    struct FlippedView;

    impl FlippedView {
        #[unsafe(method(isFlipped))]
        fn is_flipped(&self) -> bool {
            true
        }
    }
);

impl FlippedView {
    fn new(mtm: MainThreadMarker, frame: CGRect) -> Retained<FlippedView> {
        let this = FlippedView::alloc(mtm).set_ivars(());
        // SAFETY: NSView's designated initialiser, on a freshly allocated
        // object.
        unsafe { msg_send![super(this), initWithFrame: frame] }
    }
}

/// Lays out the settings from the top down, in a flipped view.
struct Layout<'a> {
    mtm: MainThreadMarker,
    view: &'a NSView,
    target: &'a Target,
    /// Where the next row's top goes, from the top.
    y: f64,
    /// The last tag given to a slider.
    tags: isize,
}

impl Layout<'_> {
    /// The frame of a piece of the current row, `x` from the left of the
    /// controls and `down` below the row's top.
    fn frame(&self, x: f64, down: f64, width: f64, height: f64) -> CGRect {
        rect(INSET + x, self.y + down, width, height)
    }

    fn add(&self, view: &NSView, frame: CGRect) {
        view.setFrame(frame);
        self.view.addSubview(view);
    }

    fn label(&self, text: &str, font: Retained<NSFont>, grey: f64) -> Retained<NSTextField> {
        let label = NSTextField::labelWithString(&NSString::from_str(text), self.mtm);
        label.setTextColor(Some(&NSColor::colorWithWhite_alpha(grey, 1.0)));
        label.setFont(Some(&font));
        label
    }

    /// A section's heading, with a line above it unless it is the first.
    fn section(&mut self, title: &str) {
        if self.y > 0.0 {
            self.y += 10.0;
            if let Ok(line) = plain_view(self.mtm, self.frame(0.0, 0.0, INNER_WIDTH, 1.0), LINE_GREY) {
                self.view.addSubview(&line);
            }
        }
        self.y += 14.0;
        let heading = self.label(&title.to_uppercase(), NSFont::boldSystemFontOfSize(10.5), 0.55);
        self.add(&heading, self.frame(0.0, 0.0, INNER_WIDTH, 14.0));
        self.y += 24.0;
    }

    fn popup(&mut self, title: &str, items: &[String], selected: usize) -> Retained<NSPopUpButton> {
        let name = self.label(title, NSFont::systemFontOfSize(12.0), 0.85);
        self.add(&name, self.frame(0.0, 4.0, LABEL_WIDTH, 17.0));
        let frame = self.frame(LABEL_WIDTH - 3.0, 0.0, INNER_WIDTH - LABEL_WIDTH + 6.0, 25.0);
        let popup = NSPopUpButton::initWithFrame_pullsDown(NSPopUpButton::alloc(self.mtm), frame, false);
        for item in items {
            popup.addItemWithTitle(&NSString::from_str(item));
        }
        popup.selectItemAtIndex(selected as isize);
        self.connect_popup(&popup, sel!(changed:));
        self.add(&popup, frame);
        self.y += 32.0;
        popup
    }

    fn slider(&mut self, title: &str, range: Range, unit: Unit, value: f32, default: f32) -> Slider {
        self.tags += 1;
        let tag = self.tags;

        let name = self.label(title, NSFont::systemFontOfSize(12.0), 0.85);
        name.setTag(tag);
        name.setToolTip(Some(&NSString::from_str("Double-click to reset")));
        // SAFETY: the target is an object with the `resetSlider:` method.
        let reset = unsafe {
            NSClickGestureRecognizer::initWithTarget_action(
                NSClickGestureRecognizer::alloc(self.mtm),
                Some(self.target),
                Some(sel!(resetSlider:)),
            )
        };
        reset.setNumberOfClicksRequired(2);
        name.addGestureRecognizer(&reset);
        self.add(&name, self.frame(0.0, 0.0, INNER_WIDTH - VALUE_WIDTH, 17.0));

        let field = NSTextField::initWithFrame(NSTextField::alloc(self.mtm), CGRect::default());
        field.setBezeled(false);
        field.setDrawsBackground(false);
        field.setEditable(true);
        field.setSelectable(true);
        field.setAlignment(NSTextAlignment::Right);
        field.setFont(Some(&NSFont::systemFontOfSize(12.0)));
        field.setTextColor(Some(&NSColor::colorWithWhite_alpha(0.65, 1.0)));
        field.setTag(tag);
        field.setToolTip(Some(&NSString::from_str("Type a value and press Return")));
        // SAFETY: the target is an object with the `typed:` method.
        unsafe {
            field.setTarget(Some(self.target));
            field.setAction(Some(sel!(typed:)));
        }
        self.add(
            &field,
            self.frame(INNER_WIDTH - VALUE_WIDTH, 0.0, VALUE_WIDTH, 17.0),
        );

        // SAFETY: the target is an object with the `changed:` method.
        let slider = unsafe {
            NSSlider::sliderWithValue_minValue_maxValue_target_action(
                value as f64,
                range.min,
                range.max,
                Some(self.target),
                Some(sel!(changed:)),
                self.mtm,
            )
        };
        slider.setContinuous(true);
        self.add(&slider, self.frame(-2.0, 19.0, INNER_WIDTH + 4.0, 22.0));
        self.y += 50.0;
        Slider {
            tag,
            slider,
            value: field,
            step: range.step,
            unit,
            default,
        }
    }

    /// A small grey note, two lines high.
    fn note(&mut self) -> Retained<NSTextField> {
        let note = NSTextField::wrappingLabelWithString(&NSString::from_str(""), self.mtm);
        note.setTextColor(Some(&NSColor::colorWithWhite_alpha(0.55, 1.0)));
        note.setFont(Some(&NSFont::systemFontOfSize(11.0)));
        self.add(&note, self.frame(0.0, 0.0, INNER_WIDTH, 30.0));
        self.y += 34.0;
        note
    }

    fn checkbox(&mut self, title: &str, on: bool) -> Retained<NSButton> {
        // SAFETY: the target is an object with the `changed:` method.
        let checkbox = unsafe {
            NSButton::checkboxWithTitle_target_action(
                &NSString::from_str(title),
                Some(self.target),
                Some(sel!(changed:)),
                self.mtm,
            )
        };
        set_on(&checkbox, on);
        self.add(&checkbox, self.frame(0.0, 0.0, INNER_WIDTH, 20.0));
        self.y += 26.0;
        checkbox
    }

    fn connect_popup(&self, popup: &NSPopUpButton, action: Sel) {
        // SAFETY: the target is an object with the action's method, and the
        // app delegate keeps it until the process ends.
        unsafe {
            popup.setTarget(Some(self.target));
            popup.setAction(Some(action));
        }
    }
}

/// A view filled with a grey, as a reflectance.
fn plain_view(mtm: MainThreadMarker, frame: CGRect, grey: f32) -> Result<Retained<NSView>> {
    let view = NSView::initWithFrame(NSView::alloc(mtm), frame);
    view.setWantsLayer(true);
    view.layer()
        .context("a panel view has no layer")?
        .setBackgroundColor(view::srgb_grey(grey).as_deref());
    Ok(view)
}

fn rect(x: f64, y: f64, width: f64, height: f64) -> CGRect {
    CGRect {
        origin: CGPoint { x, y },
        size: CGSize { width, height },
    }
}

fn selected(popup: &NSPopUpButton) -> usize {
    popup.indexOfSelectedItem().max(0) as usize
}

fn set_on(button: &NSButton, on: bool) {
    button.setState(if on {
        NSControlStateValueOn
    } else {
        NSControlStateValueOff
    });
}

fn is_on(button: &NSButton) -> bool {
    button.state() == NSControlStateValueOn
}
