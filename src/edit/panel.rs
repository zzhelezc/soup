//! The editor's settings panel, down the right of its window: a histogram of
//! the print at the top, then the settings in sections that fold away,
//! scrolling when the window is short, above a bar with the buttons. It is
//! drawn in the manner of Mac OS 9's Platinum appearance (see `look`).
//!
//! Each slider has its name to its left and its value to its right. The
//! value can be typed, and double-clicking the name puts the slider back to
//! soup's default.

use anyhow::{Context, Result};
use objc2::rc::Retained;
use objc2::runtime::Sel;
use objc2::{MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{
    NSAutoresizingMaskOptions, NSButton, NSClickGestureRecognizer, NSControlSize, NSControlStateValueOff,
    NSControlStateValueOn, NSFont, NSPopUpButton, NSProgressIndicator, NSProgressIndicatorStyle, NSResponder,
    NSScrollView, NSSlider, NSTextAlignment, NSTextField, NSView,
};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_foundation::NSString;

use std::cell::Cell;

use super::look::{self, Bevel, Histogram, Track};
use super::worker::{Picture, Showing};
use super::{Choices, Format, Target};
use crate::Medium;
use crate::crop::Crop;
use crate::decode::White;
use crate::develop::{Printing, Settings};
use crate::image_file::ColourSpace;
use crate::stock::{self, Kind};
use crate::video;

pub(super) const PANEL_WIDTH: f64 = 320.0;
/// Height of the bar of buttons along the bottom of the panel.
const BAR_HEIGHT: f64 = 52.0;
/// Space between the panel's edges and the controls.
const INSET: f64 = 16.0;
const INNER_WIDTH: f64 = PANEL_WIDTH - 2.0 * INSET;
/// Width of the names to the left of sliders and pop-up menus, which are
/// right-aligned against them.
const NAME_WIDTH: f64 = 96.0;
/// Where sliders and pop-up menus start, from the left of the controls.
const CONTROL_LEFT: f64 = NAME_WIDTH + 8.0;
/// Where checkboxes start, from the left of the controls.
const CHECKBOX_LEFT: f64 = 24.0;
/// Width of a slider's value, at its right.
const VALUE_WIDTH: f64 = 44.0;
/// Height of a row of settings.
const ROW_HEIGHT: f64 = 22.0;
/// Height of a section's band, with its name.
const HEADER_HEIGHT: f64 = 26.0;
/// Space above the first row of a section and below its last.
const SECTION_PADDING: f64 = 8.0;
/// Width of the triangle at the left of a section's band.
const ARROW_WIDTH: f64 = 14.0;
/// Space either side of a section's name, clear of its band's stripes.
const NAME_PADDING: f64 = 6.0;
const OPEN_ARROW: &str = "▼";
const FOLDED_ARROW: &str = "▶";
/// Height of the histogram at the top of the panel, and the space around
/// the bars in it.
const HISTOGRAM_HEIGHT: f64 = 112.0;
const HISTOGRAM_INSET: f64 = 10.0;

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

/// The Shape menu's first items, and where its list of `ASPECTS` starts.
const WHOLE_FRAME: usize = 0;
const FREE: usize = 1;
const FIRST_ASPECT: usize = 2;

/// The shapes the Shape menu offers after the whole frame and any shape, as
/// their long side over their short side. The crop's long side lies along the frame's
/// unless it is turned.
const ASPECTS: [(&str, f32); 7] = [
    ("3:2", 1.5),
    ("4:3", 4.0 / 3.0),
    ("5:4", 1.25),
    ("1:1", 1.0),
    ("16:9", 16.0 / 9.0),
    ("1.85:1", 1.85),
    ("2.39:1", 2.39),
];

/// The ends of the Warmth and Tint sliders' bands, as sRGB.
const COOLER: [f64; 3] = [0.30, 0.45, 0.70];
const WARMER: [f64; 3] = [0.75, 0.62, 0.30];
const GREENER: [f64; 3] = [0.35, 0.62, 0.35];
const MAGENTA: [f64; 3] = [0.68, 0.38, 0.65];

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
    /// The crop's shape: the whole frame, any shape, then each of
    /// `ASPECTS`.
    crop: Retained<NSPopUpButton>,
    /// Whether the crop's long side lies across the frame's.
    turn_crop: Retained<NSButton>,
    /// Shows the crop's rectangle on the whole frame, or the cropped print
    /// again.
    adjust_crop: Retained<NSButton>,
    /// The frame's width over its height.
    frame_aspect: f64,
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
    sections: Vec<Section>,
    /// The view the sections are stacked in, which scrolls.
    document: Retained<FlippedView>,
    histogram: Retained<NSView>,
    /// The whole panel, hidden while the picture fills the window.
    panel: Retained<NSView>,
    /// Spins while the worker is developing.
    spinner: Retained<NSProgressIndicator>,
    /// Saves a copy of a photo, or renders a clip, or stops the render.
    save: Retained<NSButton>,
    medium: Medium,
}

impl Controls {
    /// Builds the panel down the right of `content`, set to `choices` and
    /// `showing`, with sliders that reset to `defaults`, for a photo or a
    /// clip whose width over its height is `aspect`.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn build(
        mtm: MainThreadMarker,
        content: &NSView,
        target: &Target,
        choices: &Choices,
        showing: Showing,
        defaults: &Settings,
        medium: Medium,
        aspect: f64,
    ) -> Result<Controls> {
        let bounds = content.bounds();
        let height = bounds.size.height;
        let panel = look::bevel(
            mtm,
            rect(bounds.size.width - PANEL_WIDTH, 0.0, PANEL_WIDTH, height),
            Bevel::Raised,
        )
        .into_super();
        panel.setAutoresizingMask(
            NSAutoresizingMaskOptions::ViewMinXMargin | NSAutoresizingMaskOptions::ViewHeightSizable,
        );
        content.addSubview(&panel);

        let histogram_back = look::bevel(
            mtm,
            rect(0.0, height - HISTOGRAM_HEIGHT, PANEL_WIDTH, HISTOGRAM_HEIGHT),
            Bevel::Raised,
        );
        histogram_back.setAutoresizingMask(NSAutoresizingMaskOptions::ViewMinYMargin);
        panel.addSubview(&histogram_back);
        let histogram_frame = rect(
            HISTOGRAM_INSET,
            HISTOGRAM_INSET,
            PANEL_WIDTH - 2.0 * HISTOGRAM_INSET,
            HISTOGRAM_HEIGHT - 2.0 * HISTOGRAM_INSET,
        );
        // The histogram sits in a well two points bigger than it, whose
        // edges sink it into the panel.
        let well = look::bevel(
            mtm,
            rect(
                HISTOGRAM_INSET - 2.0,
                HISTOGRAM_INSET - 2.0,
                histogram_frame.size.width + 4.0,
                histogram_frame.size.height + 4.0,
            ),
            Bevel::Sunken { white: 1.0 },
        );
        histogram_back.addSubview(&well);
        let histogram = look::grey_view(mtm, histogram_frame, 1.0);
        histogram.setToolTip(Some(&NSString::from_str(
            "How much of the print is at each level of red, green and blue, from black at the left to white at the right",
        )));
        histogram_back.addSubview(&histogram);

        let scroll = NSScrollView::initWithFrame(
            NSScrollView::alloc(mtm),
            rect(
                0.0,
                BAR_HEIGHT,
                PANEL_WIDTH,
                height - BAR_HEIGHT - HISTOGRAM_HEIGHT,
            ),
        );
        scroll.setAutoresizingMask(NSAutoresizingMaskOptions::ViewHeightSizable);
        scroll.setHasVerticalScroller(true);
        scroll.setAutohidesScrollers(true);
        scroll.setDrawsBackground(false);
        let document = FlippedView::new(mtm, rect(0.0, 0.0, PANEL_WIDTH, 0.0));
        let mut layout = Layout {
            mtm,
            document: &document,
            target,
            sections: Vec::new(),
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
            Track::Plain,
        );
        let push = layout.slider(
            "Push or pull",
            Range::new(-2.0, 3.0, 0.1),
            Unit::Stops,
            settings.push_stops,
            defaults.push_stops,
            Track::Plain,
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
            Track::Plain,
        );
        let print_contrast = layout.slider(
            "Print contrast",
            Range::new(0.5, 1.5, 0.05),
            Unit::Times,
            settings.print_contrast,
            defaults.print_contrast,
            Track::Plain,
        );
        let warmth = layout.slider(
            "Warmth",
            Range::new(-8.0, 8.0, 1.0),
            Unit::Points,
            settings.warmth,
            defaults.warmth,
            Track::Shaded {
                left: COOLER,
                right: WARMER,
            },
        );
        let tint = layout.slider(
            "Tint",
            Range::new(-8.0, 8.0, 1.0),
            Unit::Points,
            settings.tint,
            defaults.tint,
            Track::Shaded {
                left: GREENER,
                right: MAGENTA,
            },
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
                    Track::Plain,
                );
                let flicker = layout.slider(
                    "Flicker",
                    Range::new(0.0, 4.0, 0.1),
                    Unit::Times,
                    settings.flicker,
                    defaults.flicker,
                    Track::Plain,
                );
                (Some(weave), Some(flicker))
            }
        };

        layout.section("Crop");
        let mut crops: Vec<String> = vec!["Whole frame".into(), "Free".into()];
        crops.extend(ASPECTS.iter().map(|(name, _)| (*name).to_owned()));
        let crop = layout.popup("Shape", &crops, WHOLE_FRAME);
        let turn_crop = layout.checkbox("Turn the crop", false);
        let adjust_crop = layout.button(
            "Adjust crop",
            sel!(adjustCrop:),
            "Shows the crop on the whole frame, to move and resize (⌘R, or R on the picture)",
        );
        let crop_note = layout.note();
        crop_note.setStringValue(&NSString::from_str(
            "Drag the crop's corners or edges to resize it, and inside it to move it.",
        ));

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
            Track::Plain,
        );

        layout.end_section();
        let sections = layout.sections;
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
            crop,
            turn_crop,
            adjust_crop,
            frame_aspect: aspect,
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
            sections,
            document,
            histogram,
            panel,
            spinner,
            save,
            medium,
        };
        controls.stack_sections();
        controls.show_crop(settings.crop);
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
        // The crop's place and size are set by dragging its rectangle, not
        // here.
        let crop = &mut settings.crop;
        crop.aspect = match selected(&self.crop) {
            WHOLE_FRAME => None,
            // Any shape: the one dragged so far, or to start with the
            // frame's.
            FREE => Some(crop.aspect.unwrap_or(self.frame_aspect as f32)),
            index => {
                let long_over_short = ASPECTS[index - FIRST_ASPECT].1;
                let landscape = self.frame_aspect >= 1.0;
                if landscape != is_on(&self.turn_crop) {
                    Some(long_over_short)
                } else {
                    Some(1.0 / long_over_short)
                }
            }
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
        self.show_crop(settings.crop);
        self.clip_boost.set(settings.clip_boost as f64);
        if let Some(weave) = &self.weave {
            weave.set(settings.weave as f64);
        }
        if let Some(flicker) = &self.flicker {
            flicker.set(settings.flicker as f64);
        }
    }

    /// Sets the crop's controls to `crop`. A crop of none of the shapes
    /// listed shows as Free.
    fn show_crop(&self, crop: Crop) {
        let Some(aspect) = crop.aspect else {
            self.crop.selectItemAtIndex(WHOLE_FRAME as isize);
            set_on(&self.turn_crop, false);
            return;
        };
        let (index, off_by) = nearest(aspect.max(1.0 / aspect));
        if off_by > ASPECT_TOLERANCE {
            self.crop.selectItemAtIndex(FREE as isize);
            return;
        }
        self.crop.selectItemAtIndex((FIRST_ASPECT + index) as isize);
        // A square crop is never turned.
        let along = if self.frame_aspect >= 1.0 {
            aspect >= 1.0
        } else {
            aspect <= 1.0
        };
        set_on(&self.turn_crop, !along);
    }

    /// Whether the crop may take any shape.
    pub(super) fn crop_is_free(&self) -> bool {
        selected(&self.crop) == FREE
    }

    /// Lets the crop take any shape, as when the whole frame's edges are
    /// dragged.
    pub(super) fn choose_free_crop(&self) {
        self.crop.selectItemAtIndex(FREE as isize);
        self.turn_crop.setEnabled(false);
    }

    /// Says whether the crop's rectangle is shown on the whole frame.
    pub(super) fn set_cropping(&self, cropping: bool) {
        let title = if cropping { "Done" } else { "Adjust crop" };
        self.adjust_crop.setTitle(&NSString::from_str(title));
    }

    /// Folds away the section whose band is `header`, or opens it.
    pub(super) fn toggle_section(&self, header: &NSView) {
        let clicked = self
            .sections
            .iter()
            .find(|section| std::ptr::eq(&*section.header, header));
        if let Some(section) = clicked {
            section.open.set(!section.open.get());
            self.stack_sections();
        }
    }

    /// Places each section's band, and its settings under it if it is
    /// open, from the top of the panel down.
    fn stack_sections(&self) {
        let mut y = 0.0;
        for section in &self.sections {
            section.header.setFrame(rect(0.0, y, PANEL_WIDTH, HEADER_HEIGHT));
            y += HEADER_HEIGHT;
            let open = section.open.get();
            section.body.setHidden(!open);
            let arrow = if open { OPEN_ARROW } else { FOLDED_ARROW };
            section.arrow.setStringValue(&NSString::from_str(arrow));
            if open {
                section.body.setFrame(rect(0.0, y, PANEL_WIDTH, section.height));
                y += section.height;
            }
        }
        self.document.setFrameSize(CGSize {
            width: PANEL_WIDTH,
            height: y,
        });
    }

    /// Draws `histogram` at the top of the panel.
    pub(super) fn show_histogram(&self, histogram: &Histogram) {
        let size = self.histogram.frame().size;
        let scale = self
            .histogram
            .window()
            .map_or(2.0, |window| window.backingScaleFactor());
        let image = look::histogram_image(
            histogram,
            (size.width * scale).round() as usize,
            (size.height * scale).round() as usize,
        );
        look::set_contents(&self.histogram, image.as_deref());
    }

    /// Hides the panel, or shows it again.
    pub(super) fn set_hidden(&self, hidden: bool) {
        self.panel.setHidden(hidden);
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
        // Only a listed shape can be turned.
        self.turn_crop.setEnabled(selected(&self.crop) >= FIRST_ASPECT);
        // Two edits side by side are only ever shown cropped.
        self.adjust_crop.setEnabled(!self.comparing());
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
    let bar = look::bevel(mtm, rect(0.0, 0.0, PANEL_WIDTH, BAR_HEIGHT), Bevel::Raised);
    bar.setAutoresizingMask(NSAutoresizingMaskOptions::ViewMaxYMargin);
    panel.addSubview(&bar);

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
    let height = 24.0;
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
    let button = look::button(mtm, title, target, action);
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

impl Unit {
    /// What the unit is called, for a slider's tooltip.
    fn name(self) -> &'static str {
        match self {
            Unit::Stops => "stops",
            Unit::Times => "multiples of normal",
            Unit::Points => "printer points",
        }
    }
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
            Unit::Stops => format!("{value:+.1}"),
            Unit::Times => format!("{value:.2}×"),
            Unit::Points => format!("{value:+.0}"),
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

/// One of the panel's sections: its name on a band, which folds it away or
/// opens it when clicked, and the settings under it.
pub(super) struct Section {
    header: Retained<NSView>,
    /// The triangle at the right of the name, pointing down when the
    /// section is open and left when it is folded.
    arrow: Retained<NSTextField>,
    body: Retained<FlippedView>,
    /// The height of the settings, in points.
    height: f64,
    open: Cell<bool>,
}

/// Lays out the settings from the top down, section by section, in a
/// flipped view.
struct Layout<'a> {
    mtm: MainThreadMarker,
    document: &'a NSView,
    target: &'a Target,
    sections: Vec<Section>,
    /// Where the next row's top goes, from the top of the current
    /// section's settings.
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

    /// Adds `view` at `frame` to the current section.
    fn add(&self, view: &NSView, frame: CGRect) {
        view.setFrame(frame);
        if let Some(section) = self.sections.last() {
            section.body.addSubview(view);
        }
    }

    /// Starts a section called `title`. Its band is striped, with its name
    /// in the middle and a triangle at the left, each on a plain patch of
    /// the face.
    fn section(&mut self, title: &str) {
        self.end_section();
        let header = look::bevel(
            self.mtm,
            rect(0.0, 0.0, PANEL_WIDTH, HEADER_HEIGHT),
            Bevel::Striped,
        )
        .into_super();
        let name = look::label(self.mtm, title, look::TEXT, 12.0);
        name.setFont(Some(&NSFont::boldSystemFontOfSize(12.0)));
        name.setAlignment(NSTextAlignment::Center);
        name.setDrawsBackground(true);
        name.setBackgroundColor(Some(&look::grey(look::FACE, 1.0)));
        name.sizeToFit();
        let name_width = name.frame().size.width + 2.0 * NAME_PADDING;
        name.setFrame(rect(
            ((PANEL_WIDTH - name_width) / 2.0).round(),
            5.0,
            name_width,
            16.0,
        ));
        header.addSubview(&name);
        let arrow = look::label(self.mtm, OPEN_ARROW, look::TEXT, 9.0);
        arrow.setAlignment(NSTextAlignment::Center);
        arrow.setDrawsBackground(true);
        arrow.setBackgroundColor(Some(&look::grey(look::FACE, 1.0)));
        arrow.setFrame(rect(INSET - 4.0, 6.0, ARROW_WIDTH, 14.0));
        header.addSubview(&arrow);
        // SAFETY: the target is an object with the `toggleSection:` method.
        let click = unsafe {
            NSClickGestureRecognizer::initWithTarget_action(
                NSClickGestureRecognizer::alloc(self.mtm),
                Some(self.target),
                Some(sel!(toggleSection:)),
            )
        };
        header.addGestureRecognizer(&click);
        let body = FlippedView::new(self.mtm, rect(0.0, 0.0, PANEL_WIDTH, 0.0));
        self.document.addSubview(&header);
        self.document.addSubview(&body);
        self.sections.push(Section {
            header,
            arrow,
            body,
            height: 0.0,
            open: Cell::new(true),
        });
        self.y = SECTION_PADDING;
    }

    /// Records the height of the current section's settings.
    fn end_section(&mut self) {
        if let Some(section) = self.sections.last_mut() {
            section.height = self.y + SECTION_PADDING;
        }
    }

    /// A row with `title` in the names' column and a pop-up menu of `items`
    /// beside it.
    fn popup(&mut self, title: &str, items: &[String], selected: usize) -> Retained<NSPopUpButton> {
        let name = look::label(self.mtm, title, look::TEXT, look::TYPE_SIZE);
        name.setAlignment(NSTextAlignment::Right);
        self.add(&name, self.frame(0.0, 4.0, NAME_WIDTH, 15.0));
        let frame = self.frame(CONTROL_LEFT, 0.0, INNER_WIDTH - CONTROL_LEFT, 22.0);
        let popup = look::popup(self.mtm, frame);
        for item in items {
            popup.addItemWithTitle(&NSString::from_str(item));
        }
        popup.selectItemAtIndex(selected as isize);
        self.connect_popup(&popup, sel!(changed:));
        self.add(&popup, frame);
        self.y += ROW_HEIGHT + 2.0;
        popup
    }

    /// A row with `title` in the names' column, a slider, and its value at
    /// the right, which can be typed.
    fn slider(
        &mut self,
        title: &str,
        range: Range,
        unit: Unit,
        value: f32,
        default: f32,
        track: Track,
    ) -> Slider {
        self.tags += 1;
        let tag = self.tags;

        let name = look::label(self.mtm, title, look::TEXT, look::TYPE_SIZE);
        name.setAlignment(NSTextAlignment::Right);
        name.setTag(tag);
        let tip = format!("In {}. Double-click to reset.", unit.name());
        name.setToolTip(Some(&NSString::from_str(&tip)));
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
        self.add(&name, self.frame(0.0, 4.0, NAME_WIDTH, 15.0));

        let slider = look::slider(
            self.mtm,
            track,
            (range.min, range.max),
            value as f64,
            self.target,
            sel!(changed:),
        );
        let slider_width = INNER_WIDTH - CONTROL_LEFT - VALUE_WIDTH - 8.0;
        self.add(&slider, self.frame(CONTROL_LEFT, 0.0, slider_width, ROW_HEIGHT));

        let field = NSTextField::initWithFrame(NSTextField::alloc(self.mtm), CGRect::default());
        field.setBezeled(false);
        field.setDrawsBackground(false);
        field.setEditable(true);
        field.setSelectable(true);
        field.setAlignment(NSTextAlignment::Right);
        field.setFont(Some(&look::font(look::TYPE_SIZE)));
        field.setTextColor(Some(&look::grey(look::TEXT, 1.0)));
        field.setTag(tag);
        field.setToolTip(Some(&NSString::from_str("Type a value and press Return")));
        // SAFETY: the target is an object with the `typed:` method.
        unsafe {
            field.setTarget(Some(self.target));
            field.setAction(Some(sel!(typed:)));
        }
        // The value sits in a white box sunk into the panel, as text to be
        // typed did.
        let well = look::bevel(self.mtm, CGRect::default(), Bevel::Sunken { white: 1.0 });
        self.add(
            &well,
            self.frame(INNER_WIDTH - VALUE_WIDTH, 2.0, VALUE_WIDTH, 18.0),
        );
        self.add(
            &field,
            self.frame(INNER_WIDTH - VALUE_WIDTH + 2.0, 4.0, VALUE_WIDTH - 5.0, 14.0),
        );
        self.y += ROW_HEIGHT;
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
        note.setTextColor(Some(&look::grey(look::NOTE, 1.0)));
        note.setFont(Some(&look::font(look::NOTE_SIZE)));
        self.add(&note, self.frame(0.0, 2.0, INNER_WIDTH, 28.0));
        self.y += 32.0;
        note
    }

    /// A push button, in the controls' column, that sends `action`.
    fn button(&mut self, title: &str, action: Sel, tip: &str) -> Retained<NSButton> {
        let button = button(self.mtm, self.target, title, action, tip);
        self.add(
            &button,
            self.frame(CONTROL_LEFT, 0.0, INNER_WIDTH - CONTROL_LEFT, 22.0),
        );
        self.y += ROW_HEIGHT + 4.0;
        button
    }

    fn checkbox(&mut self, title: &str, on: bool) -> Retained<NSButton> {
        let checkbox = look::checkbox(self.mtm, title, self.target, sel!(changed:));
        set_on(&checkbox, on);
        self.add(
            &checkbox,
            self.frame(CHECKBOX_LEFT, 1.0, INNER_WIDTH - CHECKBOX_LEFT, 18.0),
        );
        self.y += ROW_HEIGHT;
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

fn rect(x: f64, y: f64, width: f64, height: f64) -> CGRect {
    CGRect {
        origin: CGPoint { x, y },
        size: CGSize { width, height },
    }
}

/// How far apart two shapes may be and still be taken as one, as long side
/// over short.
const ASPECT_TOLERANCE: f32 = 0.005;

/// The index in `ASPECTS` of the shape nearest `long_over_short`, and how
/// far it is from it.
fn nearest(long_over_short: f32) -> (usize, f32) {
    ASPECTS
        .iter()
        .map(|(_, aspect)| (aspect - long_over_short).abs())
        .enumerate()
        .min_by(|(_, a), (_, b)| a.total_cmp(b))
        .unwrap_or((0, f32::INFINITY))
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
