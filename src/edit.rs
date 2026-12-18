//! `soup edit`: a window for developing one photo with every setting at
//! hand. The print updates as the settings change; Save develops it at full
//! size and keeps a copy beside the photo, and Export saves it anywhere.
//!
//! A clip opens with a timeline under the picture, to set the look on any
//! frame. Render develops every frame on a thread of its own (see
//! `render`), printed at the exposure the lab meters for the frame on
//! screen.
//!
//! The preview is developed from the photo scaled down to 1600 pixels on its
//! longer side, on a thread of its own (see `worker`), so the window keeps
//! responding. The film is the same size, so each preview pixel covers more
//! of it and averages more crystals: the grain looks as it will in the full
//! print scaled to the same size. The seed stays put until New grain, so
//! changing a setting doesn't also change the grain.
//!
//! Zoomed in past the preview's pixels, or full screen (⌘F, or F with the
//! picture clicked), the window asks for the photo developed at its own
//! size, as Save develops it, and shows that once it is ready.

mod look;
mod pair;
mod panel;
mod render;
mod timeline;
mod worker;
mod zoom;

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::ptr::NonNull;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use block2::RcBlock;
use clap::Parser;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject, Sel};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{
    NSAppearance, NSAppearanceCustomization, NSAppearanceNameAqua, NSApplication,
    NSApplicationActivationPolicy, NSClickGestureRecognizer, NSMenu, NSMenuItem, NSModalResponseOK,
    NSSavePanel, NSScreen, NSTextField, NSView, NSWindow, NSWindowDelegate, NSWindowStyleMask,
};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_foundation::{
    NSArray, NSNotification, NSObject, NSObjectProtocol, NSRunLoop, NSRunLoopCommonModes, NSString, NSTimer,
    NSURL,
};

use crate::Medium;
use crate::crop::{self, Crop, Grab, Side};
use crate::decode::White;
use crate::develop::Settings;
use crate::optics;
use crate::video::{self, Log, Rendered, Span};
use crate::view::{self, MARGIN, STATUS_HEIGHT, ScreenInfo};
use pair::Pair;
use panel::{Controls, PANEL_WIDTH};
use render::{Rendering, Update};
use timeline::{TIMELINE_HEIGHT, Timeline};
use worker::{Edit, Finished, Look, Picture, Preview, Save, Scale, ScreenLight, Showing, Worker};
use zoom::Zoom;

/// The smallest the window's content may be, in points.
const SMALLEST_WINDOW: CGSize = CGSize {
    width: PANEL_WIDTH + 400.0,
    height: 460.0,
};

/// How often the window collects what the worker has finished, in seconds.
const POLL_INTERVAL: f64 = 1.0 / 60.0;

/// How long the preview has to stay as it is before the window asks for it
/// at full size, which takes seconds, so that moving a slider while zoomed
/// in doesn't keep the worker busy with prints nobody looks at.
const FULL_SIZE_WAIT: Duration = Duration::from_millis(400);

/// The file format of copies saved beside the photo and of exports.
#[derive(Clone, Copy, Debug, PartialEq, Eq, clap::ValueEnum)]
pub enum Format {
    /// JPEG, 8 bits a channel.
    Jpg,
    /// TIFF, 16 bits a channel.
    Tif,
    /// PNG, 16 bits a channel.
    Png,
}

impl Format {
    fn extension(self) -> &'static str {
        match self {
            Format::Jpg => "jpg",
            Format::Tif => "tif",
            Format::Png => "png",
        }
    }
}

/// How the editor saves.
#[derive(clap::Args, Clone)]
pub struct Saving {
    /// File format of copies saved beside the photo, and of exports.
    #[arg(long, value_enum, default_value_t = Format::Jpg)]
    pub format: Format,
    /// Also save the negative with each print, as a 16-bit TIFF.
    #[arg(long)]
    pub negative: bool,
}

/// Everything the editor's settings decide: how the photo is decoded and
/// developed, how prints are saved, and how they are viewed.
pub(crate) struct Choices {
    settings: Settings,
    white: White,
    /// How a clip encodes the scene.
    log: Log,
    optics: optics::Target,
    saving: Saving,
    viewing: view::Options,
}

/// `soup edit`'s options without the photo, parsed alone for their
/// defaults.
#[derive(clap::Parser)]
struct EditOptions {
    #[command(flatten)]
    film: crate::FilmArgs,
    #[command(flatten)]
    saving: Saving,
    #[command(flatten)]
    viewing: view::Options,
}

impl Choices {
    /// The choices `soup edit` starts with when given no options, for a
    /// photo or a clip.
    fn defaults(medium: Medium) -> Result<Choices> {
        let options = EditOptions::try_parse_from(["soup"])?;
        Choices::new(&options.film, options.saving, options.viewing, Log::Auto, medium)
    }

    pub(crate) fn new(
        film: &crate::FilmArgs,
        saving: Saving,
        viewing: view::Options,
        log: Log,
        medium: Medium,
    ) -> Result<Choices> {
        let stock = crate::find_stock(&film.stock)?;
        let seed = film.seed.unwrap_or_else(crate::random_seed);
        Ok(Choices {
            settings: film.settings(stock, seed, crate::Negative::Skip, medium),
            white: film.white,
            log,
            optics: film.optics,
            saving,
            viewing,
        })
    }
}

/// Opens the editor on `photo`, saving copies beside `save_beside`.
/// Doesn't return: closing the window ends the process.
pub(crate) fn run(photo: PathBuf, choices: Choices, save_beside: PathBuf) -> Result<()> {
    let mtm = MainThreadMarker::new().context("the editor has to run on the main thread")?;
    let app = NSApplication::sharedApplication(mtm);
    app.setActivationPolicy(NSApplicationActivationPolicy::Regular);
    app.setMainMenu(Some(&main_menu(mtm)));
    // AppKit holds the window's delegate and the controls' target weakly, so
    // it is kept here while the app runs.
    let _target = open(mtm, photo, choices, save_beside)?;
    app.activate();
    app.run();
    Ok(())
}

/// The menu bar. Its items go to the window, and through it to its
/// delegate.
fn main_menu(mtm: MainThreadMarker) -> Retained<NSMenu> {
    fn item(mtm: MainThreadMarker, title: &str, action: Sel, key: &str) -> Retained<NSMenuItem> {
        // SAFETY: the action is one the responder chain handles, and the
        // key is a single character.
        unsafe {
            NSMenuItem::initWithTitle_action_keyEquivalent(
                NSMenuItem::alloc(mtm),
                &NSString::from_str(title),
                Some(action),
                &NSString::from_str(key),
            )
        }
    }
    fn submenu(mtm: MainThreadMarker, bar: &NSMenu, title: &str, items: &[Retained<NSMenuItem>]) {
        let menu = NSMenu::initWithTitle(NSMenu::alloc(mtm), &NSString::from_str(title));
        for item in items {
            menu.addItem(item);
        }
        let holder = NSMenuItem::new(mtm);
        holder.setSubmenu(Some(&menu));
        bar.addItem(&holder);
    }

    let bar = NSMenu::new(mtm);
    // macOS titles the first menu with the app's name.
    submenu(
        mtm,
        &bar,
        "soup",
        &[item(mtm, "Quit soup", sel!(terminate:), "q")],
    );
    submenu(
        mtm,
        &bar,
        "File",
        &[
            item(mtm, "Close", sel!(performClose:), "w"),
            item(mtm, "Save", sel!(save:), "s"),
            // A capital letter means with Shift.
            item(mtm, "Export…", sel!(export:), "E"),
        ],
    );
    // The value fields need these for typing, as any text field does.
    submenu(
        mtm,
        &bar,
        "Edit",
        &[
            item(mtm, "Undo", sel!(undo:), "z"),
            item(mtm, "Redo", sel!(redo:), "Z"),
            NSMenuItem::separatorItem(mtm),
            item(mtm, "Cut", sel!(cut:), "x"),
            item(mtm, "Copy", sel!(copy:), "c"),
            item(mtm, "Paste", sel!(paste:), "v"),
            item(mtm, "Select All", sel!(selectAll:), "a"),
        ],
    );
    submenu(
        mtm,
        &bar,
        "View",
        &[
            item(mtm, "Zoom In", sel!(zoomIn:), "="),
            item(mtm, "Zoom Out", sel!(zoomOut:), "-"),
            item(mtm, "Whole Picture", sel!(zoomToFit:), "0"),
            item(mtm, "Actual Pixels", sel!(actualPixels:), "1"),
            NSMenuItem::separatorItem(mtm),
            item(mtm, "Adjust Crop", sel!(adjustCrop:), "r"),
            item(mtm, "Picture Full Screen", sel!(pictureFullScreen:), "f"),
        ],
    );
    bar
}

/// Opens `photo` in a window, starting from `choices`. Returns the
/// window's target.
fn open(
    mtm: MainThreadMarker,
    photo: PathBuf,
    choices: Choices,
    save_beside: PathBuf,
) -> Result<Retained<Target>> {
    // Export's panel starts in the photo's folder, which a relative path
    // like `frame.DNG` doesn't name.
    let save_beside = std::path::absolute(&save_beside)
        .with_context(|| format!("{} is not a usable path", save_beside.display()))?;
    let (worker, opened) = Worker::start(
        photo.clone(),
        choices.log,
        choices.white,
        choices.settings.stock.balance_kelvin,
        choices.optics,
    )?;

    let screen = NSScreen::mainScreen(mtm).context("there is no screen to show the print on")?;
    let window = view::open_window(mtm, &screen, opened.aspect, PANEL_WIDTH);
    // SAFETY: an AppKit constant, always set.
    window.setAppearance(NSAppearance::appearanceNamed(unsafe { NSAppearanceNameAqua }).as_deref());
    window.setContentMinSize(SMALLEST_WINDOW);
    let title = photo.file_name().unwrap_or_default().to_string_lossy();
    window.setTitle(&NSString::from_str(&format!("{title} · soup")));
    let content = window.contentView().context("the window has no content view")?;
    let bounds = content.bounds();
    let width = bounds.size.width - 2.0 * MARGIN - PANEL_WIDTH;
    let pictures = pictures_frame(bounds, opened.clip.is_some());
    let target = Target::new(mtm);
    let zoom = Zoom::new(mtm, &content, pictures, &target)?;
    // The status line, and a clip's timeline, sit on a raised strip under
    // the picture.
    let strip = look::bottom_band(mtm, &content, pictures.origin.y).into_super();
    let status = view::status_line(mtm, &content, width);
    status.setTextColor(Some(&look::grey(look::TEXT, 1.0)));
    status.setFont(Some(&look::font(look::TYPE_SIZE)));

    let timeline = opened.clip.as_ref().map(|clip| {
        let strip = CGRect {
            origin: CGPoint {
                x: MARGIN,
                y: STATUS_HEIGHT,
            },
            size: CGSize {
                width,
                height: TIMELINE_HEIGHT,
            },
        };
        Timeline::new(mtm, &content, strip, &target, clip.frames, clip.frame_rate)
    });
    let showing = Showing {
        picture: Picture::Print,
        on_paper: true,
        border: true,
        photo_beside: false,
    };
    let medium = match opened.clip {
        Some(_) => Medium::Video,
        None => Medium::Photo,
    };
    let defaults = Choices::defaults(medium)?.settings;
    let controls = Controls::build(
        mtm,
        &content,
        &target,
        &choices,
        showing,
        &defaults,
        medium,
        opened.aspect,
    )?;
    controls.show_editing(None);
    // Shown in compare mode, over the zoom view.
    let pair = Pair::new(mtm, &content, pictures, &target)?;
    pair.setHidden(true);
    window.setDelegate(Some(ProtocolObject::from_ref(&*target)));

    let poll = {
        let target = target.clone();
        RcBlock::new(move |_timer: NonNull<NSTimer>| target.with_editor(Editor::collect))
    };
    // SAFETY: the block takes the timer and returns nothing, as NSTimer
    // expects.
    let timer = unsafe { NSTimer::timerWithTimeInterval_repeats_block(POLL_INTERVAL, true, &poll) };
    // In the common modes the timer also fires while a slider is being
    // dragged, so the preview keeps up with it.
    // SAFETY: a Foundation constant, always set.
    unsafe { NSRunLoop::mainRunLoop().addTimer_forMode(&timer, NSRunLoopCommonModes) };

    let first = Edit {
        version: 1,
        settings: choices.settings.clone(),
        white: choices.white,
    };
    let editor = Editor {
        photo,
        save_beside,
        choices,
        showing,
        edits: vec![NamedEdit {
            name: "A".to_owned(),
            edit: first,
        }],
        selected: 0,
        versions: 1,
        raw: opened.raw,
        aspect: opened.aspect,
        timeline,
        footage: opened.clip.map(|clip| clip.footage),
        rendering: None,
        asked: 0,
        shown: 0,
        asked_for: String::new(),
        full_asked: 0,
        full_shown: 0,
        last_shown: Instant::now(),
        presenting: false,
        cropping: false,
        crop_drag: None,
        entered_full_screen: false,
        saving: 0,
        worker,
        timer,
        window: window.clone(),
        content,
        strip,
        zoom,
        pair,
        status,
        controls,
    };
    *target.ivars().borrow_mut() = Some(editor);
    target.with_editor(Editor::changed);
    window.makeKeyAndOrderFront(None);
    Ok(target)
}

/// Where the picture goes in a window's content of `bounds`: left of the
/// panel, and for a clip, above its timeline. The status line is under
/// both.
fn pictures_frame(bounds: CGRect, clip: bool) -> CGRect {
    let below = if clip {
        STATUS_HEIGHT + TIMELINE_HEIGHT
    } else {
        STATUS_HEIGHT
    };
    CGRect {
        origin: CGPoint { x: MARGIN, y: below },
        size: CGSize {
            width: bounds.size.width - 2.0 * MARGIN - PANEL_WIDTH,
            height: bounds.size.height - MARGIN - below,
        },
    }
}

define_class!(
    // SAFETY: NSObject has no subclassing requirements, and Target doesn't
    // implement Drop.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "SoupEditTarget"]
    // The editor holds the controls, and the controls need the target when
    // they're made, so the editor is put in afterwards. It is taken out when
    // the window closes.
    #[ivars = RefCell<Option<Editor>>]
    /// The window's delegate: receives its controls' actions and its menu
    /// commands, and passes them to the editor.
    struct Target;

    unsafe impl NSObjectProtocol for Target {}

    unsafe impl NSWindowDelegate for Target {
        #[unsafe(method(windowWillClose:))]
        fn window_will_close(&self, _notification: &NSNotification) {
            let Some(editor) = self.ivars().borrow_mut().take() else {
                return;
            };
            editor.window.setDelegate(None);
            // AppKit is still closing the window, so keep it until the event
            // has been handled.
            let _ = Retained::autorelease_ptr(editor.window.clone());
            // Dropping the editor waits for a save in progress to finish.
            drop(editor);
            NSApplication::sharedApplication(self.mtm()).terminate(None);
        }

        #[unsafe(method(windowDidResize:))]
        fn window_did_resize(&self, _notification: &NSNotification) {
            self.with_editor(|editor| editor.zoom.resized());
        }

        /// The window leaving full screen, however it was asked to.
        #[unsafe(method(windowDidExitFullScreen:))]
        fn window_did_exit_full_screen(&self, _notification: &NSNotification) {
            self.with_editor(|editor| {
                editor.entered_full_screen = false;
                editor.leave_full_screen();
            });
        }
    }

    impl Target {
        #[unsafe(method(changed:))]
        fn changed(&self, _sender: Option<&AnyObject>) {
            self.with_editor(Editor::changed);
        }

        /// A slider's value field, after a value is typed.
        #[unsafe(method(typed:))]
        fn typed(&self, field: &NSTextField) {
            let tag = field.tag();
            self.with_editor(|editor| {
                if let Some(slider) = editor.controls.slider(tag) {
                    slider.take_typed();
                }
                editor.changed();
            });
        }

        /// A double-click on a slider's name.
        #[unsafe(method(resetSlider:))]
        fn reset_slider(&self, recognizer: &NSClickGestureRecognizer) {
            let Some(name) = recognizer.view() else {
                return;
            };
            let tag = name.tag();
            self.with_editor(|editor| {
                if let Some(slider) = editor.controls.slider(tag) {
                    slider.reset();
                }
                editor.changed();
            });
        }

        /// A click on one of the two edits' pictures.
        #[unsafe(method(selectEdit:))]
        fn select_edit(&self, recognizer: &NSClickGestureRecognizer) {
            let Some(picture) = recognizer.view() else {
                return;
            };
            self.with_editor(|editor| {
                if let Some(index) = editor.pair.index_of(&picture) {
                    editor.select(index);
                }
            });
        }

        /// A name typed under one of the two edits.
        #[unsafe(method(named:))]
        fn named(&self, field: &NSTextField) {
            let index = field.tag() as usize;
            let name = field.stringValue().to_string();
            self.with_editor(|editor| editor.rename(index, &name));
        }

        #[unsafe(method(newGrain:))]
        fn new_grain(&self, _sender: Option<&AnyObject>) {
            self.with_editor(Editor::new_grain);
        }

        /// A click on a section's band in the panel.
        #[unsafe(method(toggleSection:))]
        fn toggle_section(&self, recognizer: &NSClickGestureRecognizer) {
            let Some(header) = recognizer.view() else {
                return;
            };
            self.with_editor(|editor| editor.controls.toggle_section(&header));
        }

        #[unsafe(method(zoomIn:))]
        fn zoom_in(&self, _sender: Option<&AnyObject>) {
            self.with_editor(|editor| editor.zoom.zoom_in());
        }

        #[unsafe(method(zoomOut:))]
        fn zoom_out(&self, _sender: Option<&AnyObject>) {
            self.with_editor(|editor| editor.zoom.zoom_out());
        }

        #[unsafe(method(zoomToFit:))]
        fn zoom_to_fit(&self, _sender: Option<&AnyObject>) {
            self.with_editor(|editor| editor.zoom.fit());
        }

        #[unsafe(method(actualPixels:))]
        fn actual_pixels(&self, _sender: Option<&AnyObject>) {
            self.with_editor(|editor| editor.zoom.actual_pixels());
        }

        #[unsafe(method(adjustCrop:))]
        fn adjust_crop(&self, _sender: Option<&AnyObject>) {
            self.with_editor(Editor::toggle_cropping);
        }

        #[unsafe(method(pictureFullScreen:))]
        fn picture_full_screen(&self, _sender: Option<&AnyObject>) {
            self.with_editor(Editor::toggle_full_screen);
        }

        #[unsafe(method(save:))]
        fn save(&self, _sender: Option<&AnyObject>) {
            self.with_editor(Editor::save);
        }

        #[unsafe(method(export:))]
        fn export(&self, _sender: Option<&AnyObject>) {
            self.with_editor(Editor::export);
        }

        #[unsafe(method(stopRendering:))]
        fn stop_rendering(&self, _sender: Option<&AnyObject>) {
            self.with_editor(Editor::stop_rendering);
        }

        #[unsafe(method(renderFrom:))]
        fn render_from(&self, _sender: Option<&AnyObject>) {
            self.with_editor(|editor| {
                if let Some(timeline) = &mut editor.timeline {
                    timeline.start_here();
                }
            });
        }

        #[unsafe(method(renderTo:))]
        fn render_to(&self, _sender: Option<&AnyObject>) {
            self.with_editor(|editor| {
                if let Some(timeline) = &mut editor.timeline {
                    timeline.end_here();
                }
            });
        }

        #[unsafe(method(renderWhole:))]
        fn render_whole(&self, _sender: Option<&AnyObject>) {
            self.with_editor(|editor| {
                if let Some(timeline) = &mut editor.timeline {
                    timeline.render_whole();
                }
            });
        }
    }
);

impl Target {
    fn new(mtm: MainThreadMarker) -> Retained<Target> {
        let this = Target::alloc(mtm).set_ivars(RefCell::new(None));
        // SAFETY: NSObject's init, on a freshly allocated object.
        unsafe { msg_send![super(this), init] }
    }

    fn with_editor(&self, action: impl FnOnce(&mut Editor)) {
        // The editor is busy only while a modal panel, such as Export's, is
        // open; the timer skips collecting then. Otherwise the borrow only
        // fails before the editor is put in.
        if let Ok(mut editor) = self.ivars().try_borrow_mut()
            && let Some(editor) = editor.as_mut()
        {
            action(editor);
        }
    }
}

struct Editor {
    /// The photo or clip being developed.
    photo: PathBuf,
    /// Copies are saved beside this file, named after it.
    save_beside: PathBuf,
    /// The choices as the controls have them, which are the selected
    /// edit's.
    choices: Choices,
    showing: Showing,
    /// One edit, or two side by side in compare mode, the left first.
    edits: Vec<NamedEdit>,
    /// The index in `edits` of the edit the controls show.
    selected: usize,
    /// The last version number given to an edit.
    versions: u64,
    /// Whether the photo is a RAW file, which decides if its white balance
    /// can change.
    raw: bool,
    /// The photo's width over its height.
    aspect: f64,
    /// For a clip, the timeline under the picture.
    timeline: Option<Timeline>,
    /// For a clip, how it encodes the scene, as the status line names it.
    footage: Option<String>,
    /// The render in progress, if there is one.
    rendering: Option<Rendering>,
    /// The number of the newest preview asked for, and of the newest shown.
    asked: u64,
    shown: u64,
    /// What the newest preview was asked for with, so a slider that moves
    /// within one of its steps doesn't ask again.
    asked_for: String,
    /// The number of the newest preview asked for at full size as well, or
    /// 0. A full-size preview has the number of the preview it enlarges.
    full_asked: u64,
    /// The number of the newest full-size preview the worker finished.
    full_shown: u64,
    /// When the newest preview was shown.
    last_shown: Instant,
    /// Whether the picture fills the window alone, without the panel.
    presenting: bool,
    /// Whether the whole frame is shown with the crop's rectangle on it, to
    /// move and resize.
    cropping: bool,
    /// The drag holding the crop's rectangle, if one does.
    crop_drag: Option<CropDrag>,
    /// Whether the window went full screen to show the picture, and so
    /// leaves full screen when the picture stops filling it.
    entered_full_screen: bool,
    /// How many saves the worker hasn't finished.
    saving: usize,
    worker: Worker,
    /// Collects what the worker finished. It holds the window's target, so
    /// it is stopped when the editor is dropped.
    timer: Retained<NSTimer>,
    window: Retained<NSWindow>,
    content: Retained<NSView>,
    /// The raised strip under the picture.
    strip: Retained<NSView>,
    zoom: Zoom,
    /// The two edits in compare mode, over the zoom view.
    pair: Retained<Pair>,
    status: Retained<NSTextField>,
    controls: Controls,
}

/// A drag that took hold of the crop's rectangle.
#[derive(Clone, Copy)]
struct CropDrag {
    grab: Grab,
    /// Where the drag started, in fractions of the frame.
    from: [f64; 2],
    /// The crop's rectangle when it started.
    rect: crop::Rect,
}

struct NamedEdit {
    /// What the edit is called under its picture in compare mode.
    name: String,
    edit: Edit,
}

impl Drop for Editor {
    fn drop(&mut self) {
        self.timer.invalidate();
    }
}

impl Editor {
    /// Reads the controls into the selected edit, starts or ends compare
    /// mode, and asks for a preview if anything that shows has changed.
    fn changed(&mut self) {
        let shape = self.choices.settings.crop.aspect;
        self.controls.read(&mut self.choices, &mut self.showing);
        // Choosing a shape shows its rectangle on the frame, to place.
        let new_shape = self.choices.settings.crop.aspect;
        if new_shape != shape && new_shape.is_some() && !self.cropping && !self.controls.comparing() {
            self.cropping = true;
            self.controls.set_cropping(true);
        }
        if let Some(timeline) = &self.timeline {
            timeline.show_time();
        }
        self.store();
        match (self.controls.comparing(), self.edits.len()) {
            (true, 1) => self.start_comparing(),
            (false, 2) => self.stop_comparing(),
            _ => {}
        }
        self.controls.enable(&self.choices, self.showing, self.raw);
        self.ask_for_preview();
    }

    /// Puts the choices into the selected edit, with a new version if they
    /// changed it.
    fn store(&mut self) {
        let edit = &mut self.edits[self.selected].edit;
        // The print is cut to the crop after it is developed, so moving the
        // crop needs no new version.
        edit.settings.crop = self.choices.settings.crop;
        if develop_key(&edit.settings, edit.white) == develop_key(&self.choices.settings, self.choices.white)
        {
            return;
        }
        self.versions += 1;
        *edit = Edit {
            version: self.versions,
            settings: self.choices.settings.clone(),
            white: self.choices.white,
        };
    }

    /// Adds a second edit, the same as the first to start with, and selects
    /// it, so the first stays as it was to compare with.
    fn start_comparing(&mut self) {
        self.set_cropping(false);
        let second = NamedEdit {
            name: "B".to_owned(),
            edit: self.edits[0].edit.clone(),
        };
        self.edits.push(second);
        self.pair.set_names([&self.edits[0].name, &self.edits[1].name]);
        self.select(1);
    }

    /// Keeps only the selected edit.
    fn stop_comparing(&mut self) {
        let kept = self.edits.swap_remove(self.selected);
        self.edits = vec![kept];
        self.selected = 0;
        self.controls.show_editing(None);
        self.pair.setHidden(true);
    }

    /// Makes the edit at `index` the one the controls show and change.
    fn select(&mut self, index: usize) {
        let Some(selected) = self.edits.get(index) else {
            return;
        };
        self.selected = index;
        self.choices.settings = selected.edit.settings.clone();
        self.choices.white = selected.edit.white;
        self.controls.show(&self.choices);
        self.controls.show_editing(Some(&selected.name));
        self.pair.select(index);
        self.controls.enable(&self.choices, self.showing, self.raw);
        self.ask_for_preview();
    }

    /// Names the edit at `index`. An empty name leaves it as it was.
    fn rename(&mut self, index: usize, name: &str) {
        let name = name.trim();
        if let Some(edit) = self.edits.get_mut(index)
            && !name.is_empty()
        {
            edit.name = name.to_owned();
        }
        if let [first, second] = &self.edits[..] {
            self.pair.set_names([&first.name, &second.name]);
            self.controls.show_editing(Some(&self.edits[self.selected].name));
        }
    }

    fn new_grain(&mut self) {
        self.choices.settings.seed = crate::random_seed();
        self.store();
        self.ask_for_preview();
    }

    /// Shows the whole frame with the crop's rectangle on it, to move and
    /// resize, or the cropped print again. Two edits side by side are only
    /// ever shown cropped.
    fn set_cropping(&mut self, cropping: bool) {
        let cropping = cropping && self.edits.len() == 1;
        self.cropping = cropping;
        self.crop_drag = None;
        self.controls.set_cropping(cropping);
        self.zoom.show_crop(None);
        if cropping {
            self.zoom.focus();
        }
        self.ask_for_preview();
    }

    fn toggle_cropping(&mut self) {
        self.set_cropping(!self.cropping);
    }

    /// Takes hold of the crop's rectangle where a drag starts at `point`,
    /// in fractions of the frame, if the crop is being adjusted and the
    /// point is on or in the rectangle, within `reach` of its edges.
    /// Returns whether it took hold.
    fn start_crop_drag(&mut self, point: [f64; 2], reach: [f64; 2]) -> bool {
        if !self.cropping {
            return false;
        }
        let rect = self.choices.settings.crop.rect(self.aspect);
        let Some(grab) = rect.grab_at(point, reach) else {
            return false;
        };
        // The whole frame can't move, only shrink.
        if self.choices.settings.crop.aspect.is_none()
            && grab
                == (Grab {
                    x: Side::Middle,
                    y: Side::Middle,
                })
        {
            return false;
        }
        self.crop_drag = Some(CropDrag {
            grab,
            from: point,
            rect,
        });
        true
    }

    /// Moves or resizes the crop's rectangle as a drag taken hold of it
    /// reaches `point`, in fractions of the frame. Returns whether a drag
    /// holds the rectangle.
    fn drag_crop(&mut self, point: [f64; 2]) -> bool {
        let Some(drag) = self.crop_drag else {
            return false;
        };
        let crop = &mut self.choices.settings.crop;
        // Dragging the whole frame's edges makes a crop of any shape.
        if crop.aspect.is_none() {
            self.controls.choose_free_crop();
        }
        let shape = if self.controls.crop_is_free() {
            None
        } else {
            crop.aspect
        };
        let by = [point[0] - drag.from[0], point[1] - drag.from[1]];
        let rect = drag
            .rect
            .dragged(drag.grab, by, shape.map(f64::from), self.aspect);
        *crop = Crop::from_rect(rect, self.aspect, shape);
        self.zoom.show_crop(Some(rect));
        self.store();
        true
    }

    fn end_crop_drag(&mut self) {
        self.crop_drag = None;
    }

    /// Shows the picture alone, filling the screen, or the panel beside it
    /// again.
    fn toggle_full_screen(&mut self) {
        if self.presenting {
            self.leave_full_screen();
            return;
        }
        self.presenting = true;
        if !self.window.styleMask().contains(NSWindowStyleMask::FullScreen) {
            self.entered_full_screen = true;
            self.window.toggleFullScreen(None);
        }
        self.lay_out();
        self.zoom.focus();
    }

    /// Shows the panel beside the picture again, if the picture fills the
    /// screen.
    fn leave_full_screen(&mut self) {
        if !self.presenting {
            return;
        }
        self.presenting = false;
        if self.entered_full_screen {
            self.entered_full_screen = false;
            self.window.toggleFullScreen(None);
        }
        self.lay_out();
    }

    /// Places the picture, the panel, the timeline and the status line for
    /// whether the picture fills the window.
    fn lay_out(&self) {
        let bounds = self.content.bounds();
        let pictures = if self.presenting {
            bounds
        } else {
            pictures_frame(bounds, self.timeline.is_some())
        };
        self.zoom.set_frame(pictures);
        self.pair.setFrame(pictures);
        self.controls.set_hidden(self.presenting);
        self.status.setHidden(self.presenting);
        self.strip.setHidden(self.presenting);
        if let Some(timeline) = &self.timeline {
            timeline.set_hidden(self.presenting);
        }
    }

    /// The time of the clip's frame on screen, in seconds, or 0 for a
    /// photo.
    fn at(&self) -> f64 {
        self.timeline.as_ref().map_or(0.0, Timeline::at)
    }

    fn ask_for_preview(&mut self) {
        let versions: Vec<u64> = self.edits.iter().map(|named| named.edit.version).collect();
        let crops: Vec<_> = self.edits.iter().map(|named| named.edit.settings.crop).collect();
        // While the crop is adjusted the preview is the whole frame, so
        // moving the crop asks for nothing.
        let crops = if self.cropping { Vec::new() } else { crops };
        let wanted = format!(
            "{versions:?} {crops:?} {} {:?} {} {}",
            self.selected,
            self.showing_now(),
            self.window.screen().is_some(),
            self.at(),
        );
        if wanted == self.asked_for {
            return;
        }
        self.asked_for = wanted;
        self.asked += 1;
        self.worker.preview(self.preview(Scale::Preview));
        self.controls.set_busy(true);
    }

    /// Asks for the newest preview again at full size, if the picture fills
    /// the screen or is zoomed in past the preview's pixels, once the
    /// preview has been on screen for a moment. The whole picture in the
    /// window is left at preview size even where the screen has more pixels
    /// than the preview, so that each change of setting doesn't also start
    /// a develop that takes seconds. Two edits side by side are only ever
    /// previewed.
    fn ask_for_full_size(&mut self) {
        let zoomed = !self.zoom.shows_whole() && self.zoom.magnified_past_shown();
        let wanted = self.edits.len() == 1 && (self.presenting || zoomed);
        if !wanted
            || self.full_asked == self.asked
            || self.shown < self.asked
            || self.last_shown.elapsed() < FULL_SIZE_WAIT
        {
            return;
        }
        self.full_asked = self.asked;
        self.worker.preview(self.preview(Scale::Full));
        if self.saving == 0 && self.rendering.is_none() {
            self.set_status("Developing the picture at full size…");
        }
    }

    /// How the preview is shown: as the panel says, except that while the
    /// crop is adjusted the frame is shown alone, without a border or the
    /// photo beside it, for its rectangle to be drawn on.
    fn showing_now(&self) -> Showing {
        if self.cropping {
            Showing {
                border: false,
                photo_beside: false,
                ..self.showing
            }
        } else {
            self.showing
        }
    }

    /// The newest preview asked for, of the edits as they are now, at
    /// `scale`.
    fn preview(&self, scale: Scale) -> Preview {
        let screen = self.window.screen().map(|screen| {
            let info = ScreenInfo::read(&screen, self.choices.viewing.display_white);
            ScreenLight {
                white_luminance: info.white,
                headroom: info.headroom,
                description: info.describe(),
            }
        });
        let mut edits: Vec<Edit> = self.edits.iter().map(|named| named.edit.clone()).collect();
        if self.cropping {
            for edit in &mut edits {
                edit.settings.crop = crop::WHOLE;
            }
        }
        Preview {
            number: self.asked,
            edits,
            selected: self.selected,
            at: self.at(),
            look: Look {
                showing: self.showing_now(),
                screen,
                lux: self.choices.viewing.lux,
                surround: self.choices.viewing.room,
            },
            scale,
        }
    }

    /// Shows whatever the worker has finished.
    fn collect(&mut self) {
        while let Some(finished) = self.worker.finished() {
            match finished {
                Finished::Preview { number, scale, shown } => {
                    match scale {
                        Scale::Preview => {
                            self.shown = number;
                            self.last_shown = Instant::now();
                        }
                        Scale::Full => {
                            self.full_shown = number;
                            // An older full-size preview would cover a
                            // newer preview with settings since changed.
                            if number != self.asked {
                                continue;
                            }
                        }
                    }
                    match shown {
                        Ok(shown) => {
                            self.show(&shown);
                            if shown.raw != self.raw {
                                self.raw = shown.raw;
                                self.controls.enable(&self.choices, self.showing, self.raw);
                            }
                        }
                        Err(error) => {
                            self.set_status(&format!("The preview could not be developed: {error:#}"))
                        }
                    }
                }
                Finished::Save { saved, took } => {
                    self.saving -= 1;
                    self.saved(saved, took.as_secs_f32());
                }
            }
        }
        self.collect_render();
        self.ask_for_full_size();
        #[cfg(debug_assertions)]
        self.snapshot_if_asked();
        let developing = self.shown < self.asked || self.full_shown < self.full_asked;
        self.controls
            .set_busy(developing || self.saving > 0 || self.rendering.is_some());
    }

    /// Says how far the render has got, and what became of it once it
    /// ends.
    fn collect_render(&mut self) {
        let Some(rendering) = &self.rendering else {
            return;
        };
        let name = rendering
            .path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        let mut ended = None;
        while let Some(update) = rendering.update() {
            match update {
                Update::Metered { print_correction_stops } => self.set_status(&format!(
                    "Rendering {name}: the lab metered this frame and prints every frame {print_correction_stops:+.1} stops"
                )),
                Update::Progress(progress) => self.set_status(&format!(
                    "Rendering {name}: frame {} of {}, {} left",
                    progress.done,
                    progress.frames,
                    video::minutes(progress.remaining()),
                )),
                Update::Ended(result) => ended = Some(result),
            }
        }
        let Some(result) = ended else {
            return;
        };
        match result {
            Ok(Rendered::Finished) => {
                println!("{}", rendering.path.display());
                self.set_status(&format!("Rendered {name}"));
            }
            Ok(Rendered::Stopped) => self.set_status(&format!("Stopped rendering {name}; nothing was saved")),
            Err(error) => {
                eprintln!("error: {name} was not rendered: {error:#}");
                self.set_status(&format!("{name} was not rendered: {error:#}"));
            }
        }
        self.rendering = None;
        self.controls.set_rendering(false);
    }

    fn stop_rendering(&mut self) {
        if let Some(rendering) = &self.rendering {
            rendering.stop();
            self.set_status("Stopping after this frame…");
        }
    }

    /// Shows a finished preview: one picture in the zoom view, or two edits
    /// side by side.
    fn show(&self, shown: &worker::Shown) {
        self.controls.show_histogram(&shown.histogram);
        let status = match &shown.pictures[..] {
            [picture] => {
                self.zoom.show(picture, shown.mat, shown.pixel_scale);
                self.zoom.set_hidden(false);
                self.pair.setHidden(true);
                if self.cropping {
                    self.zoom
                        .show_crop(Some(self.choices.settings.crop.rect(self.aspect)));
                    format!(
                        "Drag the crop's corners or edges to resize it, or inside it to move it; Return when done · {}",
                        shown.status
                    )
                } else {
                    shown.status.clone()
                }
            }
            pictures => {
                self.zoom.show_crop(None);
                self.zoom.show_mat(shown.mat);
                self.zoom.set_hidden(true);
                self.pair.show(pictures);
                self.pair.setHidden(false);
                format!("“{}” · {}", self.edits[self.selected].name, shown.status)
            }
        };
        let status = match &self.footage {
            Some(footage) => format!("{status} · {footage}"),
            None => status,
        };
        // While saving or rendering, the status line says how that is
        // going instead.
        if self.saving == 0 && self.rendering.is_none() {
            self.set_status(&status);
        }
    }

    /// Says what a save did, and prints the paths saved on stdout.
    fn saved(&mut self, saved: Result<Vec<PathBuf>>, seconds: f32) {
        match saved {
            Ok(saved) => {
                for path in &saved {
                    println!("{}", path.display());
                }
                let names: Vec<_> = saved
                    .iter()
                    .map(|path| path.file_name().unwrap_or_default().to_string_lossy())
                    .collect();
                self.set_status(&format!("Saved {} in {seconds:.1} s", names.join(" and ")));
            }
            Err(error) => {
                eprintln!("error: the print was not saved: {error:#}");
                self.set_status(&format!("The print was not saved: {error:#}"));
            }
        }
    }

    /// Saves the print beside the photo.
    fn save(&mut self) {
        let path = free_path(
            &self.save_beside,
            self.choices.settings.stock.name,
            self.extension(),
        );
        self.save_as(path);
    }

    /// Asks where to save the print, and saves it there.
    fn export(&mut self) {
        let panel = NSSavePanel::savePanel(self.window.mtm());
        let photo = &self.save_beside;
        let stem = photo.file_stem().unwrap_or_default().to_string_lossy();
        let name = format!("{stem}-{}.{}", self.choices.settings.stock.name, self.extension());
        panel.setNameFieldStringValue(&NSString::from_str(&name));
        // An empty path would make no URL.
        if let Some(folder) = photo
            .parent()
            .and_then(Path::to_str)
            .filter(|folder| !folder.is_empty())
        {
            panel.setDirectoryURL(Some(&NSURL::fileURLWithPath(&NSString::from_str(folder))));
        }
        // The chosen format first, so it is the extension added to a name
        // typed without one.
        let mut types = match self.timeline {
            Some(_) => vec!["mov"],
            None => vec![self.extension(), "jpg", "jpeg", "tif", "tiff", "png"],
        };
        types.dedup();
        let types: Vec<_> = types.into_iter().map(NSString::from_str).collect();
        #[allow(deprecated)]
        panel.setAllowedFileTypes(Some(&NSArray::from_retained_slice(&types)));
        if panel.runModal() != NSModalResponseOK {
            return;
        }
        let Some(path) = panel.URL().and_then(|url| url.path()) else {
            return;
        };
        self.save_as(PathBuf::from(path.to_string()));
    }

    /// Asks the worker to develop the photo at full size and save the print
    /// at `path`, with the negative beside it if asked. A clip is rendered
    /// instead.
    fn save_as(&mut self, path: PathBuf) {
        let name = path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        if let Some(timeline) = &self.timeline {
            let span = timeline.span();
            self.render(path, &name, span);
            return;
        }
        let mut settings = self.choices.settings.clone();
        settings.negative = self.choices.saving.negative;
        self.worker.save(Save {
            settings,
            white: self.choices.white,
            path,
        });
        self.saving += 1;
        self.controls.set_busy(true);
        self.set_status(&format!("Developing {name} at full size…"));
    }

    /// Starts rendering the frames of the clip in `span` to `path`, called
    /// `name`, with the selected edit.
    fn render(&mut self, path: PathBuf, name: &str, span: Span) {
        if self.rendering.is_some() {
            self.set_status("A render is already running; stop it to start another");
            return;
        }
        let job = render::Job {
            clip: self.photo.clone(),
            log: self.choices.log,
            optics: self.choices.optics,
            settings: self.choices.settings.clone(),
            meter_at: self.at(),
            span,
            path,
        };
        match Rendering::start(job) {
            Ok(rendering) => {
                self.rendering = Some(rendering);
                self.controls.set_rendering(true);
                self.controls.set_busy(true);
                self.set_status(&format!("Rendering {name}: metering this frame…"));
            }
            Err(error) => self.set_status(&format!("{name} was not rendered: {error:#}")),
        }
    }

    /// The extension of saved copies: the file format chosen, or for a
    /// clip, QuickTime.
    fn extension(&self) -> &'static str {
        match self.timeline {
            Some(_) => "mov",
            None => self.choices.saving.format.extension(),
        }
    }

    fn set_status(&self, text: &str) {
        self.status.setStringValue(&NSString::from_str(text));
    }

    /// In a debug build, with `SOUP_EDIT_SNAPSHOT` set to a path: once the
    /// preview has been shown for a second, saves the window's content
    /// there as a PNG and ends the process. With `SOUP_EDIT_SNAPSHOT_CROP`
    /// set too, it shows the crop being adjusted first. This is for looking
    /// at the window's design where the screen can't be recorded.
    #[cfg(debug_assertions)]
    fn snapshot_if_asked(&mut self) {
        let Some(path) = std::env::var_os("SOUP_EDIT_SNAPSHOT") else {
            return;
        };
        if std::env::var_os("SOUP_EDIT_SNAPSHOT_CROP").is_some() && !self.cropping && self.shown > 0 {
            self.set_cropping(true);
            return;
        }
        if self.shown == 0 || self.shown < self.asked || self.last_shown.elapsed() < Duration::from_secs(1) {
            return;
        }
        let path = PathBuf::from(path);
        match self.snapshot(&path) {
            Ok(()) => println!("{}", path.display()),
            Err(error) => eprintln!("error: the window was not saved: {error:#}"),
        }
        std::process::exit(0);
    }

    #[cfg(debug_assertions)]
    fn snapshot(&self, path: &Path) -> Result<()> {
        use objc2_core_graphics::{CGBitmapContextCreate, CGContext, CGImageAlphaInfo, kCGColorSpaceSRGB};

        let layer = self.content.layer().context("the window's view has no layer")?;
        let size = self.content.bounds().size;
        let scale = self.window.backingScaleFactor();
        let (width, height) = (
            (size.width * scale).round() as usize,
            (size.height * scale).round() as usize,
        );
        let mut bytes = vec![0u8; width * height * 4];
        // SAFETY: a system colour space constant, always set.
        let space = objc2_core_graphics::CGColorSpace::with_name(Some(unsafe { kCGColorSpaceSRGB }))
            .context("there is no sRGB colour space")?;
        // SAFETY: `bytes` holds height rows of width × 4 bytes and outlives
        // the context, which is dropped before it is read.
        let context = unsafe {
            CGBitmapContextCreate(
                bytes.as_mut_ptr().cast(),
                width,
                height,
                8,
                width * 4,
                Some(&space),
                CGImageAlphaInfo::PremultipliedLast.0,
            )
        }
        .context("could not make a bitmap to draw the window in")?;
        CGContext::scale_ctm(Some(&context), scale, scale);
        layer.renderInContext(&context);
        drop(context);
        let pixels: Vec<f32> = bytes.iter().map(|&byte| f32::from(byte) / 255.0).collect();
        crate::image_file::write(
            path,
            width,
            height,
            &pixels,
            crate::image_file::ColourSpace::Srgb,
            None,
        )
    }
}

/// Everything about an edit that changes how it develops, as text to
/// compare.
fn develop_key(settings: &Settings, white: White) -> String {
    let Settings {
        stock,
        exposure_stops,
        push_stops,
        seed,
        frame_long_mm,
        clip_boost,
        print_stops,
        print_contrast,
        warmth,
        tint,
        auto_print,
        printing,
        paper_colour: _,
        negative: _,
        weave,
        flicker,
        crop: _,
    } = settings;
    // The colour space and the negative are left out: previews are always
    // Display P3, and the worker decides whether to develop the negative.
    // So is the crop, because the print is cut after it is developed.
    format!(
        "{} {exposure_stops} {push_stops} {seed} {frame_long_mm} {clip_boost} {print_stops} {print_contrast} {warmth} {tint} \
         {auto_print} {printing:?} {white:?} {weave} {flicker}",
        stock.name
    )
}

/// A path beside `beside` named `<its name>-<stock>.<extension>`, with a
/// number added if that is taken.
fn free_path(beside: &Path, stock: &str, extension: &str) -> PathBuf {
    let stem = beside
        .file_stem()
        .map(|stem| stem.to_string_lossy())
        .unwrap_or_default();
    let mut path = beside.with_file_name(format!("{stem}-{stock}.{extension}"));
    let mut number = 2;
    while path.exists() {
        path = beside.with_file_name(format!("{stem}-{stock}-{number}.{extension}"));
        number += 1;
    }
    path
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_copy_never_replaces_another() {
        let folder = std::env::temp_dir().join(format!("soup-edit-test-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let photo = folder.join("frame.DNG");

        let first = free_path(&photo, "gold200", "jpg");
        assert_eq!(first, folder.join("frame-gold200.jpg"));
        std::fs::write(&first, b"taken").unwrap();
        let second = free_path(&photo, "gold200", "jpg");
        assert_eq!(second, folder.join("frame-gold200-2.jpg"));

        std::fs::remove_dir_all(&folder).unwrap();
    }
}
