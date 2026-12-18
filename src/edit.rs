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

mod pair;
mod panel;
mod render;
mod timeline;
mod worker;

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::ptr::NonNull;

use anyhow::{Context, Result};
use block2::RcBlock;
use clap::Parser;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject, Sel};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{
    NSAppearance, NSAppearanceCustomization, NSAppearanceNameDarkAqua, NSApplication,
    NSApplicationActivationPolicy, NSClickGestureRecognizer, NSMenu, NSMenuItem, NSModalResponseOK,
    NSSavePanel, NSScreen, NSTextField, NSWindow, NSWindowDelegate,
};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_foundation::{
    NSArray, NSNotification, NSObject, NSObjectProtocol, NSRunLoop, NSRunLoopCommonModes, NSString, NSTimer,
    NSURL,
};

use crate::Medium;
use crate::decode::White;
use crate::develop::Settings;
use crate::optics;
use crate::video::{self, Log, Rendered, Span};
use crate::view::{self, MARGIN, Mount, STATUS_HEIGHT, ScreenInfo};
use pair::Pair;
use panel::{Controls, PANEL_WIDTH};
use render::{Rendering, Update};
use timeline::{TIMELINE_HEIGHT, Timeline};
use worker::{Edit, Finished, Look, Picture, Preview, Save, ScreenLight, Showing, Worker};

/// The smallest the window's content may be, in points.
const SMALLEST_WINDOW: CGSize = CGSize {
    width: PANEL_WIDTH + 400.0,
    height: 460.0,
};

/// How often the window collects what the worker has finished, in seconds.
const POLL_INTERVAL: f64 = 1.0 / 60.0;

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
struct Options {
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
        let options = Options::try_parse_from(["soup"])?;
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
    window.setAppearance(NSAppearance::appearanceNamed(unsafe { NSAppearanceNameDarkAqua }).as_deref());
    window.setContentMinSize(SMALLEST_WINDOW);
    let title = photo.file_name().unwrap_or_default().to_string_lossy();
    window.setTitle(&NSString::from_str(&format!("{title} · soup")));
    let content = window.contentView().context("the window has no content view")?;
    let bounds = content.bounds();
    let width = bounds.size.width - 2.0 * MARGIN - PANEL_WIDTH;
    // A clip's timeline goes between the picture and the status line.
    let below = match opened.clip {
        Some(_) => STATUS_HEIGHT + TIMELINE_HEIGHT,
        None => STATUS_HEIGHT,
    };
    let pictures = CGRect {
        origin: CGPoint { x: MARGIN, y: below },
        size: CGSize {
            width,
            height: bounds.size.height - MARGIN - below,
        },
    };
    let mount = Mount::new(mtm, &content, pictures)?;
    let status = view::status_line(mtm, &content, width);

    let target = Target::new(mtm);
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
    let controls = Controls::build(mtm, &content, &target, &choices, showing, &defaults, medium)?;
    controls.show_editing(None);
    // Shown in compare mode, over the mount.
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
        timeline,
        footage: opened.clip.map(|clip| clip.footage),
        rendering: None,
        asked: 0,
        shown: 0,
        asked_for: String::new(),
        saving: 0,
        worker,
        timer,
        window: window.clone(),
        mount,
        pair,
        status,
        controls,
    };
    *target.ivars().borrow_mut() = Some(editor);
    target.with_editor(Editor::changed);
    window.makeKeyAndOrderFront(None);
    Ok(target)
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
    /// How many saves the worker hasn't finished.
    saving: usize,
    worker: Worker,
    /// Collects what the worker finished. It holds the window's target, so
    /// it is stopped when the editor is dropped.
    timer: Retained<NSTimer>,
    window: Retained<NSWindow>,
    mount: Mount,
    /// The two edits in compare mode, over the mount.
    pair: Retained<Pair>,
    status: Retained<NSTextField>,
    controls: Controls,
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
        self.controls.read(&mut self.choices, &mut self.showing);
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

    /// The time of the clip's frame on screen, in seconds, or 0 for a
    /// photo.
    fn at(&self) -> f64 {
        self.timeline.as_ref().map_or(0.0, Timeline::at)
    }

    fn ask_for_preview(&mut self) {
        let versions: Vec<u64> = self.edits.iter().map(|named| named.edit.version).collect();
        let wanted = format!(
            "{versions:?} {} {:?} {} {}",
            self.selected,
            self.showing,
            self.window.screen().is_some(),
            self.at(),
        );
        if wanted == self.asked_for {
            return;
        }
        self.asked_for = wanted;
        self.asked += 1;
        let screen = self.window.screen().map(|screen| {
            let info = ScreenInfo::read(&screen, self.choices.viewing.display_white);
            ScreenLight {
                white_luminance: info.white,
                headroom: info.headroom,
                description: info.describe(),
            }
        });
        self.worker.preview(Preview {
            number: self.asked,
            edits: self.edits.iter().map(|named| named.edit.clone()).collect(),
            selected: self.selected,
            at: self.at(),
            look: Look {
                showing: self.showing,
                screen,
                lux: self.choices.viewing.lux,
                surround: self.choices.viewing.room,
            },
        });
        self.controls.set_busy(true);
    }

    /// Shows whatever the worker has finished.
    fn collect(&mut self) {
        while let Some(finished) = self.worker.finished() {
            match finished {
                Finished::Preview { number, shown } => {
                    self.shown = number;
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
        self.controls
            .set_busy(self.shown < self.asked || self.saving > 0 || self.rendering.is_some());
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

    /// Shows a finished preview: one picture on the mount, or two edits
    /// side by side.
    fn show(&self, shown: &worker::Shown) {
        let status = match &shown.pictures[..] {
            [picture] => {
                self.mount.show_linear(picture, shown.mat);
                self.pair.setHidden(true);
                shown.status.clone()
            }
            pictures => {
                self.mount.show_mat(shown.mat);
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
    } = settings;
    // The colour space and the negative are left out: previews are always
    // Display P3, and the worker decides whether to develop the negative.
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
