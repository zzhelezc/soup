//! soup's editor: a window for developing one photo with every setting at
//! hand. The print updates as the settings change, and Save develops it at
//! full size.
//!
//! It runs two ways:
//!
//! - `soup edit <photo>` on the command line. Save keeps copies beside the
//!   photo.
//! - soup.app, opened from Finder or as an external editor, such as
//!   Lightroom Classic's Edit In. Each photo opens in its own window, and Save
//!   replaces the file it was given, as an external editor's Save must, so
//!   Lightroom sees the print.
//!
//! The preview is developed from the photo scaled down to `PREVIEW_PIXELS`
//! on its longer side, which takes about a fifth of a second. The film is the
//! same size, so each preview pixel covers more of it and averages more
//! crystals: the grain looks as it will in the full print scaled to the same
//! size. The seed stays put until New grain, so changing a setting doesn't
//! also change the grain.

use std::cell::{OnceCell, RefCell};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Instant;

use anyhow::{Context, Result};
use clap::{Parser, ValueEnum};
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject, Sel};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{
    NSAlert, NSAppearance, NSAppearanceCustomization, NSAppearanceNameDarkAqua, NSApplication,
    NSApplicationActivationPolicy, NSApplicationDelegate, NSAutoresizingMaskOptions, NSButton, NSColor,
    NSControlStateValueOff, NSControlStateValueOn, NSFont, NSMenu, NSMenuItem, NSModalResponseOK,
    NSOpenPanel, NSPopUpButton, NSSavePanel, NSScreen, NSSlider, NSTextField, NSView, NSWindow,
    NSWindowDelegate,
};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_foundation::{NSArray, NSNotification, NSObject, NSObjectProtocol, NSString, NSURL};

use crate::appearance::{self, Lut, PrintRoom, Screen};
use crate::decode::{self, Scene, White};
use crate::develop::{self, Developed, Printing, Settings};
use crate::gpu::Gpu;
use crate::image_file::{self, ColourSpace};
use crate::optics::{self, Models};
use crate::spectral;
use crate::stock::{self, Kind};
use crate::view::{self, LinearImage, MARGIN, MAT_REFLECTANCE, Mount, STATUS_HEIGHT, ScreenInfo};

/// Longer side of the preview, in pixels.
const PREVIEW_PIXELS: usize = 1600;

/// Size of the settings panel, in points. The window is kept at least as
/// tall as the panel.
const PANEL_WIDTH: f64 = 340.0;
const PANEL_HEIGHT: f64 = 680.0;

/// How light the settings panel's background is, as a reflectance.
const PANEL_GREY: f32 = 0.015;

/// The gap between the original and the print when they are side by side,
/// as a fraction of the original's shorter side.
const COMPARE_GAP: f32 = 0.04;

/// Converts linear sRGB to linear Display P3. Both have D65 white.
const LINEAR_SRGB_TO_LINEAR_P3: [[f32; 3]; 3] = [
    [0.822_462, 0.177_538, 0.0],
    [0.033_194, 0.966_806, 0.0],
    [0.017_083, 0.072_397, 0.910_520],
];

/// Film formats by the long side of the frame in millimetres, which is what
/// `--frame` takes.
const FRAMES: [(&str, f32); 6] = [
    ("Half frame (24 mm)", 24.0),
    ("35mm (36 mm)", 36.0),
    ("6×4.5 or 6×6 (56 mm)", 56.0),
    ("6×7 (70 mm)", 70.0),
    ("6×9 (84 mm)", 84.0),
    ("4×5 (127 mm)", 127.0),
];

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

const FORMATS: [(&str, Format); 3] = [
    ("JPEG", Format::Jpg),
    ("TIFF, 16-bit", Format::Tif),
    ("PNG, 16-bit", Format::Png),
];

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
    optics: optics::Target,
    saving: Saving,
    viewing: view::Options,
}

/// `soup edit`'s options without the photo, as soup.app remembers them.
#[derive(clap::Parser)]
struct Remembered {
    #[command(flatten)]
    film: crate::FilmArgs,
    #[command(flatten)]
    saving: Saving,
    #[command(flatten)]
    viewing: view::Options,
}

impl Choices {
    pub(crate) fn new(film: &crate::FilmArgs, saving: Saving, viewing: view::Options) -> Result<Choices> {
        let stock = crate::find_stock(&film.stock)?;
        let seed = film.seed.unwrap_or_else(crate::random_seed);
        Ok(Choices {
            settings: film.settings(stock, seed, crate::Negative::Skip),
            white: film.white,
            optics: film.optics,
            saving,
            viewing,
        })
    }

    /// The choices last saved or exported with, or the defaults if there
    /// are none (or they no longer parse). The seed is always new.
    fn remembered() -> Result<Choices> {
        let saved = settings_file()
            .and_then(|path| std::fs::read_to_string(path).ok())
            .unwrap_or_default();
        Choices::parse(saved.lines()).or_else(|_| Choices::parse([]))
    }

    fn parse<'a>(arguments: impl IntoIterator<Item = &'a str>) -> Result<Choices> {
        let remembered = Remembered::try_parse_from(std::iter::once("soup").chain(arguments))?;
        Choices::new(&remembered.film, remembered.saving, remembered.viewing)
    }

    /// The choices as `soup edit` options, one argument each, leaving out
    /// the seed.
    fn arguments(&self) -> Vec<String> {
        let settings = &self.settings;
        let mut arguments = vec![
            format!("--stock={}", settings.stock.name),
            format!("--frame={}", settings.frame_long_mm),
            format!("--exposure={}", settings.exposure_stops),
            format!("--white={}", value_name(self.white)),
            format!("--push={}", settings.push_stops),
            format!("--print={}", value_name(settings.printing)),
            format!("--print-exposure={}", settings.print_stops),
            format!("--print-contrast={}", settings.print_contrast),
            format!("--colour={}", value_name(settings.paper_colour)),
            format!("--clip-boost={}", settings.clip_boost),
            format!("--optics={}", value_name(self.optics)),
            format!("--format={}", value_name(self.saving.format)),
            format!("--room={}", value_name(self.viewing.room)),
        ];
        if !settings.auto_print {
            arguments.push("--no-auto-print".to_owned());
        }
        if self.saving.negative {
            arguments.push("--negative".to_owned());
        }
        if let Some(lux) = self.viewing.lux {
            arguments.push(format!("--lux={lux}"));
        }
        if let Some(white) = self.viewing.display_white {
            arguments.push(format!("--display-white={white}"));
        }
        arguments
    }

    /// Keeps the choices for the next photo soup.app opens.
    fn remember(&self) -> Result<()> {
        let path = settings_file().context("there is no home folder to keep the settings in")?;
        if let Some(folder) = path.parent() {
            std::fs::create_dir_all(folder)?;
        }
        std::fs::write(&path, self.arguments().join("\n") + "\n")
            .with_context(|| format!("could not write {}", path.display()))
    }
}

/// Where soup.app keeps the settings last saved or exported with.
fn settings_file() -> Option<PathBuf> {
    let home = std::env::var_os("HOME")?;
    Some(PathBuf::from(home).join("Library/Application Support/soup/editor-settings"))
}

/// The name `value` has on the command line.
fn value_name(value: impl ValueEnum) -> String {
    let value = value
        .to_possible_value()
        .expect("soup's option values are never skipped");
    value.get_name().to_owned()
}

/// What Save does with a developed print.
enum SaveTo {
    /// Saves a copy beside this photo, named after it and the stock, as
    /// `soup edit` on the command line does.
    Beside(PathBuf),
    /// Replaces this file with the print, as an external editor does.
    Replace(PathBuf),
}

impl SaveTo {
    /// What Save does for a photo soup.app was asked to open: replace it,
    /// unless it is a RAW file, which soup can't write.
    fn for_opened(photo: &Path) -> SaveTo {
        let extension = photo
            .extension()
            .map(|extension| extension.to_string_lossy().to_lowercase())
            .unwrap_or_default();
        match extension.as_str() {
            "jpg" | "jpeg" | "png" | "tif" | "tiff" => SaveTo::Replace(photo.to_owned()),
            _ => SaveTo::Beside(photo.to_owned()),
        }
    }

    fn photo(&self) -> &Path {
        match self {
            SaveTo::Beside(photo) | SaveTo::Replace(photo) => photo,
        }
    }
}

/// Opens the editor on `photo`, saving copies beside `save_beside`.
/// Doesn't return: closing the last window ends the process.
pub(crate) fn run(photo: PathBuf, choices: Choices, save_beside: PathBuf) -> Result<()> {
    let mtm = MainThreadMarker::new().context("the editor has to run on the main thread")?;
    let delegate = start_app(mtm);
    // Opened before the app runs, so a file soup can't read is an error on
    // the command line rather than an alert.
    delegate.open(photo, choices, SaveTo::Beside(save_beside))?;
    let app = NSApplication::sharedApplication(mtm);
    app.activate();
    app.run();
    Ok(())
}

/// Runs as soup.app: photos arrive from Finder or another app, or from the
/// Open panel. Doesn't return.
pub(crate) fn run_app() -> Result<()> {
    let mtm = MainThreadMarker::new().context("the editor has to run on the main thread")?;
    let _delegate = start_app(mtm);
    NSApplication::sharedApplication(mtm).run();
    Ok(())
}

/// Sets up the application, its menus and its delegate. The application
/// only holds its delegate weakly, so the caller keeps it.
fn start_app(mtm: MainThreadMarker) -> Retained<AppDelegate> {
    let app = NSApplication::sharedApplication(mtm);
    app.setActivationPolicy(NSApplicationActivationPolicy::Regular);
    app.setMainMenu(Some(&main_menu(mtm)));
    let delegate = AppDelegate::new(mtm);
    app.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
    delegate
}

/// The menu bar. Its items go to whichever window is in front, through the
/// window's delegate, or to the application's delegate.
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
            item(mtm, "Open…", sel!(openDocument:), "o"),
            NSMenuItem::separatorItem(mtm),
            item(mtm, "Close", sel!(performClose:), "w"),
            item(mtm, "Save", sel!(save:), "s"),
            // A capital letter means with Shift.
            item(mtm, "Export…", sel!(export:), "E"),
        ],
    );
    bar
}

/// The GPU and the Neural Engine's models, shared by every window.
struct Engine {
    gpu: Gpu,
    models: RefCell<Models>,
}

struct Windows {
    /// Every window's target. AppKit holds window delegates and controls'
    /// targets weakly, so they are kept here. A closed window's target stays
    /// behind, empty.
    targets: RefCell<Vec<Retained<Target>>>,
    engine: OnceCell<Rc<Engine>>,
}

define_class!(
    // SAFETY: NSObject has no subclassing requirements, and AppDelegate
    // doesn't implement Drop.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "SoupAppDelegate"]
    #[ivars = Windows]
    /// Opens photos and ends the app when the last window closes.
    struct AppDelegate;

    unsafe impl NSObjectProtocol for AppDelegate {}

    unsafe impl NSApplicationDelegate for AppDelegate {
        #[unsafe(method(applicationDidFinishLaunching:))]
        fn did_finish_launching(&self, _notification: &NSNotification) {
            // Photos that came with the launch open before this, so the app
            // was opened by itself, from Finder or the Dock.
            if self.ivars().targets.borrow().is_empty() {
                self.choose_and_open();
            }
        }

        #[unsafe(method(application:openURLs:))]
        fn open_urls(&self, _application: &NSApplication, urls: &NSArray<NSURL>) {
            self.open_all(urls);
        }

        #[unsafe(method(applicationShouldTerminateAfterLastWindowClosed:))]
        fn should_terminate_after_last_window_closed(&self, _application: &NSApplication) -> bool {
            true
        }

        #[unsafe(method(applicationWillTerminate:))]
        fn will_terminate(&self, _notification: &NSNotification) {
            // The editors aren't dropped when the app ends, so their working
            // copies are removed here.
            let _ = std::fs::remove_dir_all(working_folder());
        }
    }

    impl AppDelegate {
        #[unsafe(method(openDocument:))]
        fn open_document(&self, _sender: Option<&AnyObject>) {
            self.choose_and_open();
        }
    }
);

impl AppDelegate {
    fn new(mtm: MainThreadMarker) -> Retained<AppDelegate> {
        let this = AppDelegate::alloc(mtm).set_ivars(Windows {
            targets: RefCell::new(Vec::new()),
            engine: OnceCell::new(),
        });
        // SAFETY: NSObject's init, on a freshly allocated object.
        unsafe { msg_send![super(this), init] }
    }

    /// Asks which photos to open, and opens them.
    fn choose_and_open(&self) {
        let panel = NSOpenPanel::openPanel(self.mtm());
        panel.setAllowsMultipleSelection(true);
        panel.setCanChooseDirectories(false);
        if panel.runModal() == NSModalResponseOK {
            self.open_all(&panel.URLs());
        }
    }

    /// Opens each photo with the remembered choices, saying in an alert if
    /// one can't be opened.
    fn open_all(&self, urls: &NSArray<NSURL>) {
        for url in urls {
            let Some(path) = url.path() else {
                continue;
            };
            let photo = PathBuf::from(path.to_string());
            let save_to = SaveTo::for_opened(&photo);
            let opened = Choices::remembered().and_then(|choices| self.open(photo.clone(), choices, save_to));
            if let Err(error) = opened {
                let alert = NSAlert::new(self.mtm());
                let name = photo.file_name().unwrap_or_default().to_string_lossy();
                alert.setMessageText(&NSString::from_str(&format!("soup could not open {name}")));
                alert.setInformativeText(&NSString::from_str(&format!("{error:#}")));
                alert.runModal();
            }
        }
    }

    /// Opens `photo` in a new window, starting from `choices`.
    fn open(&self, photo: PathBuf, choices: Choices, save_to: SaveTo) -> Result<()> {
        let mtm = self.mtm();
        // Export's panel starts in the photo's folder, which a relative path
        // like `frame.DNG` doesn't name.
        let photo = std::path::absolute(&photo)
            .with_context(|| format!("{} is not a usable path", photo.display()))?;
        let save_to = match save_to {
            SaveTo::Beside(beside) => SaveTo::Beside(std::path::absolute(&beside)?),
            SaveTo::Replace(replaced) => SaveTo::Replace(std::path::absolute(&replaced)?),
        };
        let engine = self.engine(choices.optics)?;
        // A photo that Save replaces is read from a copy, so the preview and
        // later saves still start from the photo, not from the last print.
        let working_copy = match save_to {
            SaveTo::Replace(_) => Some(WorkingCopy::of(&photo, self.ivars().targets.borrow().len())?),
            SaveTo::Beside(_) => None,
        };
        let input = working_copy
            .as_ref()
            .map_or_else(|| photo.clone(), |copy| copy.path.clone());
        let mut previews = Previews::new(input);
        let first = previews.scene(choices.white, choices.settings.stock.balance_kelvin)?;
        let aspect = first.width as f64 / first.height as f64;

        let screen = NSScreen::mainScreen(mtm).context("there is no screen to show the print on")?;
        let window = view::open_window(mtm, &screen, aspect, PANEL_WIDTH);
        // SAFETY: an AppKit constant, always set.
        window.setAppearance(NSAppearance::appearanceNamed(unsafe { NSAppearanceNameDarkAqua }).as_deref());
        let smallest = CGSize {
            width: PANEL_WIDTH + 400.0,
            height: PANEL_HEIGHT,
        };
        window.setContentMinSize(smallest);
        let content = window.contentView().context("the window has no content view")?;
        if content.bounds().size.height < smallest.height {
            window.setContentSize(CGSize {
                width: content.bounds().size.width,
                height: smallest.height,
            });
            window.center();
        }
        let title = photo.file_name().unwrap_or_default().to_string_lossy();
        window.setTitle(&NSString::from_str(&format!("{title} · soup")));
        let bounds = content.bounds();
        let mount = Mount::new(
            mtm,
            &content,
            CGRect {
                origin: CGPoint {
                    x: MARGIN,
                    y: STATUS_HEIGHT,
                },
                size: CGSize {
                    width: bounds.size.width - 2.0 * MARGIN - PANEL_WIDTH,
                    height: bounds.size.height - MARGIN - STATUS_HEIGHT,
                },
            },
        )?;
        let status = view::status_line(mtm, &content, bounds.size.width - 2.0 * MARGIN - PANEL_WIDTH);

        let target = Target::new(mtm);
        let controls = Controls::build(mtm, &content, &target, &choices, &save_to)?;
        window.setDelegate(Some(ProtocolObject::from_ref(&*target)));
        let editor = Editor {
            save_to,
            choices,
            on_paper: true,
            border: true,
            compare: false,
            previews,
            _working_copy: working_copy,
            engine,
            window: window.clone(),
            mount,
            status,
            controls,
        };
        *target.ivars().borrow_mut() = Some(editor);
        target.with_editor(Editor::refresh);
        self.ivars().targets.borrow_mut().push(target);
        window.makeKeyAndOrderFront(None);
        Ok(())
    }

    fn engine(&self, optics: optics::Target) -> Result<Rc<Engine>> {
        if let Some(engine) = self.ivars().engine.get() {
            return Ok(engine.clone());
        }
        let engine = Rc::new(Engine {
            gpu: Gpu::open()?,
            models: RefCell::new(Models::new(optics)),
        });
        // Can't be set already: this is the only place that sets it, and it
        // checked above.
        let _ = self.ivars().engine.set(engine.clone());
        Ok(engine)
    }
}

/// The folder for this process's working copies.
fn working_folder() -> PathBuf {
    std::env::temp_dir().join(format!("soup-edit-{}", std::process::id()))
}

/// A private copy of a photo, deleted when it is dropped.
struct WorkingCopy {
    path: PathBuf,
}

impl WorkingCopy {
    /// Copies `photo` into the working folder. `number` keeps copies of
    /// photos with the same name apart.
    fn of(photo: &Path, number: usize) -> Result<WorkingCopy> {
        let folder = working_folder();
        std::fs::create_dir_all(&folder)?;
        let name = photo.file_name().context("the photo has no file name")?;
        let path = folder.join(format!("{number}-{}", name.to_string_lossy()));
        std::fs::copy(photo, &path).with_context(|| format!("could not copy {}", photo.display()))?;
        Ok(WorkingCopy { path })
    }
}

impl Drop for WorkingCopy {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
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
    /// One window's delegate: receives its controls' actions and its menu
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
            drop(editor);
        }
    }

    impl Target {
        #[unsafe(method(changed:))]
        fn changed(&self, _sender: Option<&AnyObject>) {
            self.with_editor(Editor::changed);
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
    }
);

impl Target {
    fn new(mtm: MainThreadMarker) -> Retained<Target> {
        let this = Target::alloc(mtm).set_ivars(RefCell::new(None));
        // SAFETY: NSObject's init, on a freshly allocated object.
        unsafe { msg_send![super(this), init] }
    }

    fn with_editor(&self, action: fn(&mut Editor)) {
        // A control can't act while the editor is busy, because the editor
        // runs on the main thread too, so the borrow only fails if an action
        // arrives before the editor is put in.
        if let Ok(mut editor) = self.ivars().try_borrow_mut()
            && let Some(editor) = editor.as_mut()
        {
            action(editor);
        }
    }
}

struct Editor {
    save_to: SaveTo,
    /// The choices as the controls have them. The preview develops with
    /// them in Display P3, with no negative.
    choices: Choices,
    /// Whether the preview shows a paper print as it looks on paper, or as
    /// the file will hold it.
    on_paper: bool,
    /// Whether a print shown as on paper has a border of unprinted paper.
    border: bool,
    /// Whether the preview shows the photo beside the print.
    compare: bool,
    previews: Previews,
    /// Set when Save replaces the photo; `previews` reads this instead. Kept
    /// only so it is deleted with the editor.
    _working_copy: Option<WorkingCopy>,
    engine: Rc<Engine>,
    window: Retained<NSWindow>,
    mount: Mount,
    status: Retained<NSTextField>,
    controls: Controls,
}

impl Editor {
    fn changed(&mut self) {
        self.read_controls();
        self.refresh();
    }

    fn new_grain(&mut self) {
        self.choices.settings.seed = crate::random_seed();
        self.refresh();
    }

    /// Develops and shows the preview.
    fn refresh(&mut self) {
        let started = Instant::now();
        let mut settings = self.choices.settings.clone();
        settings.paper_colour = ColourSpace::DisplayP3;
        settings.negative = false;
        let scene = match self
            .previews
            .scene(self.choices.white, settings.stock.balance_kelvin)
        {
            Ok(scene) => scene,
            Err(error) => {
                self.set_status(&format!("The photo could not be read: {error:#}"));
                return;
            }
        };
        let developed = develop::develop(
            &self.engine.gpu,
            &mut self.engine.models.borrow_mut(),
            &scene,
            &settings,
        );
        let frame = match developed {
            Ok(frame) => frame,
            Err(error) => {
                self.set_status(&format!("The preview could not be developed: {error:#}"));
                return;
            }
        };
        let shown = self.show(&frame, &scene);
        let report = &frame.report;
        let mut status = format!(
            "{} · metered {:+.1} stops from grey, print {:+.1} · {shown} · {:.2} s",
            settings.stock.name,
            report.metered_stops,
            report.print_correction_stops,
            started.elapsed().as_secs_f32(),
        );
        if !self.previews.raw {
            status.push_str(" · not a RAW file, so it keeps its own white balance");
        }
        self.set_status(&status);
    }

    /// Shows a developed preview, beside the photo if asked, and says how.
    fn show(&self, frame: &Developed, scene: &Scene) -> String {
        let screen_info = self
            .window
            .screen()
            .map(|screen| ScreenInfo::read(&screen, self.choices.viewing.display_white));
        let viewing = &self.choices.viewing;
        let (print, mat, how) = match (frame.printed, self.on_paper, screen_info) {
            (Printing::Paper, true, Some(info)) => {
                let room = PrintRoom {
                    illuminance: viewing.lux.unwrap_or(appearance::PRINT_ILLUMINANCE),
                };
                let screen = Screen {
                    white_luminance: info.white,
                    headroom: info.headroom,
                    surround: viewing.room,
                };
                let lut = Lut::print_to_screen(&room, &screen);
                let print = view::on_paper(&frame.image, frame.width, frame.height, &lut, self.border);
                let mat = lut.apply([view::srgb_encode(MAT_REFLECTANCE); 3]);
                let how = format!(
                    "as on paper under {:.0} lux, {}",
                    room.illuminance,
                    info.describe()
                );
                (print, mat, how)
            }
            _ => (
                as_file(frame),
                [MAT_REFLECTANCE; 3],
                "as the file will hold it".to_owned(),
            ),
        };
        if self.compare {
            self.mount
                .show_linear(&side_by_side(&original(scene), &print, mat), mat);
            format!("the photo on the left, the print {how}")
        } else {
            self.mount.show_linear(&print, mat);
            how
        }
    }

    /// Saves the print where Save goes: over the photo, or beside it.
    fn save(&mut self) {
        let path = match &self.save_to {
            SaveTo::Beside(photo) => free_path(photo, self.choices.settings.stock.name, self.extension()),
            SaveTo::Replace(photo) => photo.clone(),
        };
        self.save_as(&path);
    }

    /// Asks where to save the print, and saves it there.
    fn export(&mut self) {
        let panel = NSSavePanel::savePanel(self.window.mtm());
        let photo = self.save_to.photo();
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
        let mut types = vec![self.extension(), "jpg", "jpeg", "tif", "tiff", "png"];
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
        self.save_as(Path::new(&path.to_string()));
    }

    /// Develops the photo at full size and saves the print at `path`, with
    /// the negative beside it if asked. Prints the paths saved on stdout and
    /// remembers the choices for the next photo.
    fn save_as(&mut self, path: &Path) {
        self.set_status("Developing at full size…");
        self.window.displayIfNeeded();
        let started = Instant::now();
        let stock = self.choices.settings.stock;
        match self
            .develop_full()
            .and_then(|frame| image_file::save_print(path, &frame, stock))
        {
            Ok(saved) => {
                for path in &saved {
                    println!("{}", path.display());
                }
                let names: Vec<_> = saved
                    .iter()
                    .map(|path| path.file_name().unwrap_or_default().to_string_lossy())
                    .collect();
                self.set_status(&format!(
                    "Saved {} in {:.1} s",
                    names.join(" and "),
                    started.elapsed().as_secs_f32()
                ));
                if let Err(error) = self.choices.remember() {
                    eprintln!("warning: the settings were not kept for next time: {error:#}");
                }
            }
            Err(error) => {
                eprintln!("error: the print was not saved: {error:#}");
                self.set_status(&format!("The print was not saved: {error:#}"));
            }
        }
    }

    fn develop_full(&self) -> Result<Developed> {
        let stock = self.choices.settings.stock;
        let scene = decode::load(&self.previews.input, self.choices.white, stock.balance_kelvin)?;
        let mut settings = self.choices.settings.clone();
        settings.negative = self.choices.saving.negative;
        develop::develop(
            &self.engine.gpu,
            &mut self.engine.models.borrow_mut(),
            &scene,
            &settings,
        )
    }

    fn extension(&self) -> &'static str {
        self.choices.saving.format.extension()
    }

    /// Reads every control into the choices.
    fn read_controls(&mut self) {
        let controls = &self.controls;
        let settings = &mut self.choices.settings;
        let stock = &stock::all()[controls.stock.indexOfSelectedItem().max(0) as usize];
        settings.stock = stock;
        settings.frame_long_mm = FRAMES[controls.frame.indexOfSelectedItem().max(0) as usize].1;
        settings.exposure_stops = controls.exposure.read();
        self.choices.white = if controls.white.indexOfSelectedItem() == 1 {
            White::AsShot
        } else {
            White::Film
        };
        settings.push_stops = controls.push.read();
        settings.printing = if controls.printing.indexOfSelectedItem() == 1 {
            Printing::Scanner
        } else {
            Printing::Paper
        };
        settings.print_stops = controls.print_exposure.read();
        settings.print_contrast = controls.print_contrast.read();
        settings.auto_print = controls.auto_print.state() == NSControlStateValueOn;
        settings.paper_colour = if controls.colour.indexOfSelectedItem() == 1 {
            ColourSpace::Srgb
        } else {
            ColourSpace::DisplayP3
        };
        settings.clip_boost = controls.clip_boost.read();
        self.on_paper = controls.on_paper.state() == NSControlStateValueOn;
        self.border = controls.border.state() == NSControlStateValueOn;
        self.compare = controls.compare.state() == NSControlStateValueOn;
        self.choices.saving.format = FORMATS[controls.format.indexOfSelectedItem().max(0) as usize].1;
        self.choices.saving.negative = controls.negative.state() == NSControlStateValueOn;

        // Some settings only mean something for some films and files.
        let colour_negative = stock.kind == Kind::ColourNegative;
        let paper = colour_negative && settings.printing == Printing::Paper;
        controls.printing.setEnabled(colour_negative);
        controls.colour.setEnabled(paper);
        controls.on_paper.setEnabled(paper);
        controls.border.setEnabled(paper && self.on_paper);
        controls.white.setEnabled(self.previews.raw);
    }

    fn set_status(&self, text: &str) {
        self.status.setStringValue(&NSString::from_str(text));
    }
}

/// A developed print as its file will hold it, in linear Display P3.
fn as_file(frame: &Developed) -> LinearImage {
    let mut pixels = Vec::with_capacity(frame.image.len());
    for [red, green, blue, _] in frame.image.as_chunks::<4>().0 {
        let linear = [red, green, blue].map(|&encoded| appearance::srgb_decode(encoded as f64) as f32);
        let p3 = match frame.colour {
            ColourSpace::DisplayP3 => linear,
            ColourSpace::Srgb => spectral::multiply(&LINEAR_SRGB_TO_LINEAR_P3, linear),
        };
        pixels.extend_from_slice(&[p3[0], p3[1], p3[2], 1.0]);
    }
    LinearImage {
        pixels,
        width: frame.width,
        height: frame.height,
    }
}

/// The photo as decoded, before the film, in linear Display P3.
fn original(scene: &Scene) -> LinearImage {
    let mut pixels = Vec::with_capacity(scene.pixels.len());
    for &[red, green, blue, _] in scene.pixels.as_chunks::<4>().0 {
        let p3 = spectral::multiply(&LINEAR_SRGB_TO_LINEAR_P3, [red, green, blue]);
        pixels.extend_from_slice(&[p3[0], p3[1], p3[2], 1.0]);
    }
    LinearImage {
        pixels,
        width: scene.width,
        height: scene.height,
    }
}

/// `left` and `right` side by side on the mat, a gap apart, each centred
/// vertically.
fn side_by_side(left: &LinearImage, right: &LinearImage, mat: [f32; 3]) -> LinearImage {
    let gap = (COMPARE_GAP * left.width.min(left.height) as f32).round() as usize;
    let width = left.width + gap + right.width;
    let height = left.height.max(right.height);
    let mut pixels = [mat[0], mat[1], mat[2], 1.0].repeat(width * height);
    for (image, left_edge) in [(left, 0), (right, left.width + gap)] {
        let top = (height - image.height) / 2;
        let row_length = image.width * 4;
        for (y, row) in image.pixels.chunks_exact(row_length).enumerate() {
            let start = ((top + y) * width + left_edge) * 4;
            pixels[start..start + row_length].copy_from_slice(row);
        }
    }
    LinearImage {
        pixels,
        width,
        height,
    }
}

/// The photo decoded at preview size, kept for each white balance it has
/// been decoded with.
struct Previews {
    /// The file the photo is read from.
    input: PathBuf,
    /// Keyed by the colour temperature of the film's white balance in
    /// kelvin, or None for the white balance the photo was shot with.
    scenes: HashMap<Option<u32>, Rc<Scene>>,
    /// Whether the photo is a RAW file, as the first decode found.
    raw: bool,
}

impl Previews {
    fn new(input: PathBuf) -> Previews {
        Previews {
            input,
            scenes: HashMap::new(),
            raw: true,
        }
    }

    fn scene(&mut self, white: White, film_kelvin: f32) -> Result<Rc<Scene>> {
        // Only a RAW file's white balance can still change, so any other
        // file is decoded once.
        let key = match (self.raw, white) {
            (true, White::Film) => Some(film_kelvin.round() as u32),
            _ => None,
        };
        if let Some(scene) = self.scenes.get(&key) {
            return Ok(scene.clone());
        }
        let full = decode::load(&self.input, white, film_kelvin)?;
        self.raw = full.raw;
        // A file that turns out not to be RAW keeps its own white balance,
        // whichever was asked for.
        let key = if full.raw { key } else { None };
        let scene = Rc::new(full.downsampled(PREVIEW_PIXELS));
        self.scenes.insert(key, scene.clone());
        Ok(scene)
    }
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

/// A slider and the label that shows its value.
struct Slider {
    slider: Retained<NSSlider>,
    value: Retained<NSTextField>,
    /// The slider snaps to multiples of this.
    step: f64,
    unit: &'static str,
}

impl Slider {
    /// The slider's value, snapped to its step; updates the label to match.
    fn read(&self) -> f32 {
        let value = (self.slider.doubleValue() / self.step).round() * self.step;
        let text = if self.unit == "stops" {
            format!("{value:+.1} stops")
        } else {
            format!("{value:.2}{}", self.unit)
        };
        self.value.setStringValue(&NSString::from_str(&text));
        value as f32
    }
}

struct Controls {
    stock: Retained<NSPopUpButton>,
    frame: Retained<NSPopUpButton>,
    exposure: Slider,
    white: Retained<NSPopUpButton>,
    push: Slider,
    printing: Retained<NSPopUpButton>,
    print_exposure: Slider,
    print_contrast: Slider,
    auto_print: Retained<NSButton>,
    colour: Retained<NSPopUpButton>,
    clip_boost: Slider,
    on_paper: Retained<NSButton>,
    border: Retained<NSButton>,
    compare: Retained<NSButton>,
    format: Retained<NSPopUpButton>,
    negative: Retained<NSButton>,
}

impl Controls {
    /// Builds the settings panel down the right of `content`, set to
    /// `choices`.
    fn build(
        mtm: MainThreadMarker,
        content: &NSView,
        target: &Target,
        choices: &Choices,
        save_to: &SaveTo,
    ) -> Result<Controls> {
        let bounds = content.bounds();
        let background = NSView::initWithFrame(
            NSView::alloc(mtm),
            CGRect {
                origin: CGPoint {
                    x: bounds.size.width - PANEL_WIDTH,
                    y: 0.0,
                },
                size: CGSize {
                    width: PANEL_WIDTH,
                    height: bounds.size.height,
                },
            },
        );
        background.setAutoresizingMask(
            NSAutoresizingMaskOptions::ViewMinXMargin | NSAutoresizingMaskOptions::ViewHeightSizable,
        );
        background.setWantsLayer(true);
        background
            .layer()
            .context("the settings panel has no layer")?
            .setBackgroundColor(view::srgb_grey(PANEL_GREY).as_deref());
        content.addSubview(&background);
        let mut panel = Panel {
            mtm,
            parent: &background,
            target,
            top: bounds.size.height - 18.0,
        };
        let settings = &choices.settings;

        panel.heading("Film");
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
        let stock = panel.popup("Stock", &stocks, selected.unwrap_or(0));
        let frames: Vec<String> = FRAMES.iter().map(|(title, _)| title.to_string()).collect();
        let frame_index = FRAMES
            .iter()
            .position(|(_, mm)| *mm == settings.frame_long_mm)
            .unwrap_or(1);
        let frame = panel.popup("Format", &frames, frame_index);

        panel.heading("Camera and development");
        let exposure = panel.slider("Exposure", -3.0, 3.0, 0.1, "stops", settings.exposure_stops);
        let white_index = usize::from(choices.white == White::AsShot);
        let white = panel.popup(
            "White balance",
            &["The film's".into(), "As shot".into()],
            white_index,
        );
        let push = panel.slider("Push or pull", -2.0, 3.0, 0.1, "stops", settings.push_stops);

        panel.heading("Print");
        let printing_index = usize::from(settings.printing == Printing::Scanner);
        let printing = panel.popup(
            "Print",
            &["On colour paper".into(), "With a lab scanner".into()],
            printing_index,
        );
        let print_exposure = panel.slider("Print exposure", -3.0, 3.0, 0.1, "stops", settings.print_stops);
        let print_contrast = panel.slider("Print contrast", 0.5, 1.5, 0.05, "×", settings.print_contrast);
        let auto_print = panel.checkbox("The lab meters each frame", settings.auto_print);
        let colour_index = usize::from(settings.paper_colour == ColourSpace::Srgb);
        let colour = panel.popup(
            "Colour space",
            &["Display P3".into(), "sRGB".into()],
            colour_index,
        );
        let clip_boost = panel.slider("Clipped lights", 1.0, 16.0, 0.5, "×", settings.clip_boost);

        panel.heading("Preview");
        let on_paper = panel.checkbox("Show as on paper", true);
        let border = panel.checkbox("Paper border", true);
        let compare = panel.checkbox("The photo beside it", false);

        panel.heading("Saving");
        let formats: Vec<String> = FORMATS.iter().map(|(title, _)| title.to_string()).collect();
        let format_index = FORMATS
            .iter()
            .position(|(_, format)| *format == choices.saving.format)
            .unwrap_or(0);
        let format = panel.popup("File format", &formats, format_index);
        let negative = panel.checkbox("Also save the negative", choices.saving.negative);
        panel.buttons(save_to);

        let controls = Controls {
            stock,
            frame,
            exposure,
            white,
            push,
            printing,
            print_exposure,
            print_contrast,
            auto_print,
            colour,
            clip_boost,
            on_paper,
            border,
            compare,
            format,
            negative,
        };
        // Fill in the sliders' labels.
        for slider in [
            &controls.exposure,
            &controls.push,
            &controls.print_exposure,
            &controls.print_contrast,
            &controls.clip_boost,
        ] {
            slider.read();
        }
        assert!(
            panel.top >= bounds.size.height - PANEL_HEIGHT,
            "the settings panel is taller than PANEL_HEIGHT"
        );
        Ok(controls)
    }
}

/// Lays out the settings panel from the top down.
struct Panel<'a> {
    mtm: MainThreadMarker,
    /// The panel's background view, which holds the controls.
    parent: &'a NSView,
    target: &'a Target,
    /// Where the next row's top goes, counting up from the bottom as AppKit
    /// does.
    top: f64,
}

const ROW_HEIGHT: f64 = 26.0;
const INSET: f64 = 14.0;
const LABEL_WIDTH: f64 = 100.0;
const CONTROL_WIDTH: f64 = 150.0;
const VALUE_WIDTH: f64 = 60.0;
/// Where the controls start, from the panel's left edge.
const CONTROL_LEFT: f64 = INSET + LABEL_WIDTH;

impl Panel<'_> {
    /// The frame of a piece of the current row, `x` points from the panel's
    /// left edge and `height` tall, with its top at the row's top.
    fn place(&self, x: f64, width: f64, height: f64) -> CGRect {
        CGRect {
            origin: CGPoint {
                x,
                y: self.top - height,
            },
            size: CGSize { width, height },
        }
    }

    fn add(&self, view: &NSView, frame: CGRect) {
        view.setFrame(frame);
        // The controls stay at the top of the panel as the window is
        // resized.
        view.setAutoresizingMask(NSAutoresizingMaskOptions::ViewMinYMargin);
        self.parent.addSubview(view);
    }

    /// A label for the current row, lowered to line up with the text in the
    /// row's control.
    fn label(&self, text: &str, x: f64, width: f64) -> Retained<NSTextField> {
        let label = NSTextField::labelWithString(&NSString::from_str(text), self.mtm);
        label.setTextColor(Some(&NSColor::colorWithWhite_alpha(0.8, 1.0)));
        label.setFont(Some(&NSFont::systemFontOfSize(12.0)));
        let mut frame = self.place(x, width, 18.0);
        frame.origin.y -= 4.0;
        self.add(&label, frame);
        label
    }

    fn heading(&mut self, text: &str) {
        self.top -= 10.0;
        let heading = NSTextField::labelWithString(&NSString::from_str(text), self.mtm);
        heading.setTextColor(Some(&NSColor::colorWithWhite_alpha(0.95, 1.0)));
        heading.setFont(Some(&NSFont::boldSystemFontOfSize(13.0)));
        self.add(&heading, self.place(INSET, PANEL_WIDTH - 2.0 * INSET, 18.0));
        self.top -= 24.0;
    }

    fn popup(&mut self, text: &str, items: &[String], selected: usize) -> Retained<NSPopUpButton> {
        self.label(text, INSET, LABEL_WIDTH);
        let frame = self.place(CONTROL_LEFT - 3.0, CONTROL_WIDTH + VALUE_WIDTH, ROW_HEIGHT);
        let popup = NSPopUpButton::initWithFrame_pullsDown(NSPopUpButton::alloc(self.mtm), frame, false);
        for item in items {
            popup.addItemWithTitle(&NSString::from_str(item));
        }
        popup.selectItemAtIndex(selected as isize);
        self.connect(&popup, sel!(changed:));
        self.add(&popup, frame);
        self.top -= ROW_HEIGHT + 2.0;
        popup
    }

    fn slider(
        &mut self,
        text: &str,
        min: f64,
        max: f64,
        step: f64,
        unit: &'static str,
        value: f32,
    ) -> Slider {
        self.label(text, INSET, LABEL_WIDTH);
        // SAFETY: the target is an object with the `changed:` method.
        let slider = unsafe {
            NSSlider::sliderWithValue_minValue_maxValue_target_action(
                value as f64,
                min,
                max,
                Some(self.target),
                Some(sel!(changed:)),
                self.mtm,
            )
        };
        slider.setContinuous(true);
        self.add(&slider, self.place(CONTROL_LEFT, CONTROL_WIDTH, ROW_HEIGHT - 4.0));
        let value = self.label("", CONTROL_LEFT + CONTROL_WIDTH + 6.0, VALUE_WIDTH);
        self.top -= ROW_HEIGHT;
        Slider {
            slider,
            value,
            step,
            unit,
        }
    }

    fn checkbox(&mut self, text: &str, on: bool) -> Retained<NSButton> {
        // SAFETY: the target is an object with the `changed:` method.
        let checkbox = unsafe {
            NSButton::checkboxWithTitle_target_action(
                &NSString::from_str(text),
                Some(self.target),
                Some(sel!(changed:)),
                self.mtm,
            )
        };
        checkbox.setState(if on {
            NSControlStateValueOn
        } else {
            NSControlStateValueOff
        });
        self.add(
            &checkbox,
            self.place(CONTROL_LEFT, PANEL_WIDTH - CONTROL_LEFT - INSET, ROW_HEIGHT - 4.0),
        );
        self.top -= ROW_HEIGHT;
        checkbox
    }

    /// New grain, Save and Export, side by side.
    fn buttons(&mut self, save_to: &SaveTo) {
        let (save, explanation) = match save_to {
            SaveTo::Beside(_) => ("Save a copy", "Saves the print beside the photo".to_owned()),
            SaveTo::Replace(photo) => {
                let name = photo.file_name().unwrap_or_default().to_string_lossy();
                ("Save", format!("Replaces {name} with the print"))
            }
        };
        self.top -= 10.0;
        let buttons = [
            ("New grain", sel!(newGrain:), "Develops new crystals"),
            (save, sel!(save:), explanation.as_str()),
            ("Export…", sel!(export:), "Saves the print wherever you choose"),
        ];
        let width = (PANEL_WIDTH - 2.0 * INSET - 2.0 * 6.0) / buttons.len() as f64;
        for (index, (title, action, tip)) in buttons.into_iter().enumerate() {
            // SAFETY: the target is an object with these methods.
            let button = unsafe {
                NSButton::buttonWithTitle_target_action(
                    &NSString::from_str(title),
                    Some(self.target),
                    Some(action),
                    self.mtm,
                )
            };
            button.setToolTip(Some(&NSString::from_str(tip)));
            self.add(
                &button,
                self.place(INSET + index as f64 * (width + 6.0), width, ROW_HEIGHT + 4.0),
            );
        }
        self.top -= ROW_HEIGHT + 4.0;
    }

    fn connect(&self, popup: &NSPopUpButton, action: Sel) {
        // SAFETY: the target is an object with the action's method, and the
        // app delegate keeps it until the process ends.
        unsafe {
            popup.setTarget(Some(self.target));
            popup.setAction(Some(action));
        }
    }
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

    #[test]
    fn remembered_choices_come_back_the_same() {
        let choices = Choices::parse([
            "--stock=trix400",
            "--frame=56",
            "--exposure=-0.5",
            "--white=as-shot",
            "--push=1",
            "--print=scanner",
            "--print-exposure=-0.25",
            "--print-contrast=1.2",
            "--colour=srgb",
            "--format=tif",
            "--negative",
            "--no-auto-print",
            "--room=dark",
            "--lux=300",
        ])
        .unwrap();
        let arguments = choices.arguments();
        let again = Choices::parse(arguments.iter().map(String::as_str)).unwrap();
        assert_eq!(again.arguments(), arguments);
        assert!(arguments.contains(&"--exposure=-0.5".to_owned()));
        assert!(arguments.contains(&"--white=as-shot".to_owned()));
    }

    #[test]
    fn photos_soup_can_write_are_replaced_and_raw_files_are_not() {
        assert!(matches!(
            SaveTo::for_opened(Path::new("/a/frame-Edit.tif")),
            SaveTo::Replace(_)
        ));
        assert!(matches!(
            SaveTo::for_opened(Path::new("/a/frame.JPG")),
            SaveTo::Replace(_)
        ));
        assert!(matches!(
            SaveTo::for_opened(Path::new("/a/frame.DNG")),
            SaveTo::Beside(_)
        ));
    }

    #[test]
    fn srgb_colours_keep_their_appearance_in_p3() {
        let srgb_red_xyz = [0.412_456_4, 0.212_672_9, 0.019_333_9];
        let p3 = spectral::multiply(&LINEAR_SRGB_TO_LINEAR_P3, [1.0, 0.0, 0.0]);
        let xyz = spectral::multiply(&spectral::LINEAR_DISPLAY_P3_TO_XYZ, p3);
        for channel in 0..3 {
            assert!((xyz[channel] - srgb_red_xyz[channel]).abs() < 0.001, "{xyz:?}");
        }
        let white = spectral::multiply(&LINEAR_SRGB_TO_LINEAR_P3, [1.0; 3]);
        assert!(
            white.iter().all(|channel| (channel - 1.0).abs() < 0.0001),
            "{white:?}"
        );
    }

    #[test]
    fn side_by_side_centres_the_shorter_image() {
        let mat = [0.2; 3];
        let left = LinearImage {
            pixels: [1.0, 1.0, 1.0, 1.0].repeat(25 * 25),
            width: 25,
            height: 25,
        };
        let right = LinearImage {
            pixels: [0.5, 0.5, 0.5, 1.0].repeat(25 * 27),
            width: 25,
            height: 27,
        };
        let both = side_by_side(&left, &right, mat);
        // The gap is 4% of 25: one pixel.
        assert_eq!((both.width, both.height), (51, 27));
        let at = |x: usize, y: usize| both.pixels[(y * both.width + x) * 4];
        assert_eq!(at(0, 0), 0.2, "above the shorter image is mat");
        assert_eq!(at(0, 1), 1.0);
        assert_eq!(at(25, 13), 0.2, "the gap is mat");
        assert_eq!(at(26, 0), 0.5);
    }
}
