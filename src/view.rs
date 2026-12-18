//! `soup view`: a window that shows prints as they would look on paper.
//!
//! A paper print's file says, in soup's metadata, what light it is meant to
//! be seen in. The viewer finds out what it can about the screen, works out
//! with `appearance` how the print looks in its room, and shows the colours
//! that look the same on this screen: paper white at the luminance of real
//! paper, a grey mat around it like a wall in the same room, and the
//! contrast and colour the screen's surroundings call for. Any other image
//! is shown as its own colour profile says.
//!
//! What the viewer learns about the screen:
//! - its name and colour profile, from AppKit. macOS colour-manages the
//!   window through the profile, so the viewer hands it linear Display P3.
//! - on Apple's XDR screens, the luminance of its white. macOS gives a
//!   window that asks for HDR (EDR) the headroom between the screen's white
//!   and its 1600 cd/m² peak, so white is 1600 / headroom.
//!
//! What it can't learn: the brightness of other screens, True Tone, Night
//! Shift, and how the room around the screen is lit. `--display-white` and
//! `--room` say those.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::ptr::NonNull;
use std::rc::Rc;

use anyhow::{Context, Result, bail};
use block2::RcBlock;
use objc2::{MainThreadMarker, MainThreadOnly};
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2_app_kit::{
    NSApplication, NSLineBreakMode, NSApplicationActivationPolicy, NSAutoresizingMaskOptions, NSBackingStoreType, NSColor, NSEvent,
    NSEventMask, NSFont, NSScreen, NSTextField, NSView, NSWindow, NSWindowStyleMask, NSWindowWillCloseNotification,
};
use objc2_core_foundation::{
    CFBoolean, CFData, CFDictionary, CFNumber, CFRetained, CFString, CFType, CFURL, CGFloat, CGPoint, CGRect, CGSize,
};
use objc2_core_graphics::{
    CGBitmapContextCreate, CGBitmapInfo, CGColor, CGColorRenderingIntent, CGColorSpace, CGContext, CGDataProvider,
    CGImage, CGImageAlphaInfo, CGImageByteOrderInfo, CGImageComponentInfo, kCGColorSpaceDisplayP3,
    kCGColorSpaceExtendedLinearDisplayP3, kCGColorSpaceSRGB,
};
use objc2_foundation::{NSNotificationCenter, NSString, NSTimer};
use objc2_image_io::{
    CGImageSource, kCGImageSourceCreateThumbnailFromImageAlways, kCGImageSourceCreateThumbnailWithTransform,
    kCGImageSourceThumbnailMaxPixelSize,
};
use objc2_quartz_core::{CALayer, kCAFilterTrilinear, kCAGravityResizeAspect};

use crate::appearance::{self, Lut, PrintRoom, Screen, Surround};
use crate::develop::Printing;
use crate::image_file::{self, Notes};

#[derive(clap::Args, Clone)]
pub struct Options {
    /// Light on the print, in lux of D50. Defaults to what the print's file
    /// asks for: 500 lux for soup's prints, ISO 3664's light for judging
    /// prints. ↑ and ↓ change it in the window.
    #[arg(long)]
    pub lux: Option<f32>,
    /// Luminance of the screen's white, in cd/m². soup reads it from XDR
    /// screens; on others it assumes 160 unless told.
    #[arg(long)]
    pub display_white: Option<f32>,
    /// How the room around the screen compares with the screen.
    #[arg(long, value_enum, default_value_t = Surround::Dim)]
    pub room: Surround,
}

/// Peak luminance of Apple's XDR screens (the MacBook Pro's Liquid Retina
/// XDR and the Pro Display XDR) in their default mode, in cd/m².
const XDR_PEAK: f32 = 1600.0;

/// What the viewer assumes a screen's white is when it can't tell: the
/// luminance ISO 12646 recommends for comparing screens with prints, and
/// the white of Apple's Photography reference mode.
const ASSUMED_WHITE: f32 = 160.0;

/// Width of the unprinted paper around the picture, as a fraction of the
/// picture's shorter side.
const PAPER_BORDER: f32 = 0.04;

/// Space around the print in the window, in points, and below it for the
/// status line.
pub(crate) const MARGIN: f64 = 28.0;
pub(crate) const STATUS_HEIGHT: f64 = 30.0;

/// Shows `paths` in a window, one at a time, until the window closes.
/// Doesn't return: closing the window ends the process.
pub fn run(paths: Vec<PathBuf>, options: Options) -> Result<()> {
    let mtm = MainThreadMarker::new().context("the viewer has to run on the main thread")?;
    if paths.is_empty() {
        bail!("there is nothing to view");
    }
    let app = NSApplication::sharedApplication(mtm);
    app.setActivationPolicy(NSApplicationActivationPolicy::Regular);
    let screen = NSScreen::mainScreen(mtm).context("there is no screen to show the print on")?;
    let first = Picture::load(&paths[0], largest_pixels(&screen))?;

    let window = open_window(mtm, &screen, first.width as f64 / first.height as f64, 0.0);
    let content = window.contentView().context("the window has no content view")?;
    let frame = content.bounds();
    let mount = Mount::new(
        mtm,
        &content,
        CGRect {
            origin: CGPoint {
                x: MARGIN,
                y: STATUS_HEIGHT,
            },
            size: CGSize {
                width: frame.size.width - 2.0 * MARGIN,
                height: frame.size.height - MARGIN - STATUS_HEIGHT,
            },
        },
    )?;

    let status = status_line(mtm, &content, frame.size.width - 2.0 * MARGIN);

    let viewer = Rc::new(RefCell::new(Viewer {
        paths,
        index: 0,
        picture: first,
        lux: options.lux,
        display_white: options.display_white,
        surround: options.room,
        matched: true,
        border: true,
        shown_on: None,
        window: window.clone(),
        mount,
        status,
    }));
    viewer.borrow_mut().show();

    let keys = {
        let viewer = viewer.clone();
        RcBlock::new(move |event: NonNull<NSEvent>| -> *mut NSEvent {
            // SAFETY: AppKit passes a live event.
            let key = unsafe { event.as_ref() }.keyCode();
            let mut viewer = viewer.borrow_mut();
            match key {
                KEY_ESCAPE | KEY_Q => NSApplication::sharedApplication(mtm).terminate(None),
                KEY_M => viewer.toggle_match(),
                KEY_B => viewer.toggle_border(),
                KEY_LEFT => viewer.step(-1),
                KEY_RIGHT => viewer.step(1),
                KEY_UP => viewer.change_light(std::f32::consts::SQRT_2),
                KEY_DOWN => viewer.change_light(std::f32::consts::FRAC_1_SQRT_2),
                // Not ours: let AppKit have it.
                _ => return event.as_ptr(),
            }
            std::ptr::null_mut()
        })
    };
    // SAFETY: the block returns the event or null, as the monitor expects.
    let _keys = unsafe { NSEvent::addLocalMonitorForEventsMatchingMask_handler(NSEventMask::KeyDown, &keys) };

    // The screen can change under the window: dragged to another screen,
    // brightness changed, or the HDR headroom granted after the window
    // appears. Check once a second and show the print again if it has.
    let check = {
        let viewer = viewer.clone();
        RcBlock::new(move |_timer: NonNull<NSTimer>| {
            if let Ok(mut viewer) = viewer.try_borrow_mut() {
                viewer.show_if_screen_changed();
            }
        })
    };
    // SAFETY: the block takes the timer and returns nothing, as NSTimer
    // expects.
    let _timer = unsafe { NSTimer::scheduledTimerWithTimeInterval_repeats_block(1.0, true, &check) };

    let quit = RcBlock::new(move |_notification| NSApplication::sharedApplication(mtm).terminate(None));
    // SAFETY: the name is AppKit's constant, the object is the window, and
    // the block takes the notification and returns nothing.
    let _closing = unsafe {
        NSNotificationCenter::defaultCenter().addObserverForName_object_queue_usingBlock(
            Some(NSWindowWillCloseNotification),
            Some(&window),
            None,
            &quit,
        )
    };

    window.makeKeyAndOrderFront(None);
    app.activate();
    app.run();
    Ok(())
}

const KEY_Q: u16 = 12;
const KEY_M: u16 = 46;
const KEY_B: u16 = 11;
const KEY_ESCAPE: u16 = 53;
const KEY_LEFT: u16 = 123;
const KEY_RIGHT: u16 = 124;
const KEY_DOWN: u16 = 125;
const KEY_UP: u16 = 126;

struct Viewer {
    paths: Vec<PathBuf>,
    index: usize,
    picture: Picture,
    /// Light on the print, if given or changed with the arrow keys.
    lux: Option<f32>,
    display_white: Option<f32>,
    surround: Surround,
    /// Whether to show prints as on paper, or as their files say.
    matched: bool,
    /// Whether a print shown as on paper has a border of unprinted paper.
    border: bool,
    /// The screen the picture was last shown for.
    shown_on: Option<ScreenInfo>,
    window: Retained<NSWindow>,
    mount: Mount,
    status: Retained<NSTextField>,
}

impl Viewer {
    fn show(&mut self) {
        let Some(screen) = self.window.screen() else {
            return;
        };
        let info = ScreenInfo::read(&screen, self.display_white);
        let name = self.picture.path.file_name().unwrap_or_default().to_string_lossy();
        self.window.setTitle(&NSString::from_str(&name));

        let paper_print = self
            .picture
            .notes
            .as_ref()
            .is_some_and(|notes| notes.printed == Printing::Paper);
        let status = if paper_print && self.matched {
            let room = PrintRoom {
                illuminance: self.illuminance(),
            };
            let screen = Screen {
                white_luminance: info.white,
                headroom: info.headroom,
                surround: self.surround,
            };
            let lut = Lut::print_to_screen(&room, &screen);
            if let Some(pixels) = self.picture.display_p3() {
                let print = on_paper(&pixels, self.picture.width, self.picture.height, &lut, self.border);
                self.mount.show_linear(&print, lut.apply([srgb_encode(MAT_REFLECTANCE); 3]));
            }
            let paper = lut.apply([1.0; 3])[1] * info.white;
            format!(
                "{} · as on paper under {:.0} lux of D50: paper shows at {paper:.0} cd/m² · {} · {} room    \
                 M as the file says   B border   ↑↓ light   ←→ next",
                self.picture.describe(),
                room.illuminance,
                info.describe(),
                room_name(self.surround),
            )
        } else {
            self.mount.show_as_is(&self.picture.image);
            let how = if paper_print {
                "as the file says    M as on paper"
            } else {
                "as its colour profile says; only soup's paper prints can be shown as on paper"
            };
            format!("{} · {} · {how}   ←→ next", self.picture.describe(), info.describe())
        };
        self.status.setStringValue(&NSString::from_str(&status));
        if self.shown_on.as_ref().is_none_or(|shown| shown.differs_from(&info)) {
            eprintln!("screen: {}, headroom {:.2}", info.describe(), info.headroom);
        }
        self.shown_on = Some(info);
    }

    fn show_if_screen_changed(&mut self) {
        let Some(screen) = self.window.screen() else {
            return;
        };
        let info = ScreenInfo::read(&screen, self.display_white);
        if self.shown_on.as_ref().is_none_or(|shown| shown.differs_from(&info)) {
            self.show();
        }
    }

    fn toggle_match(&mut self) {
        self.matched = !self.matched;
        self.show();
    }

    fn toggle_border(&mut self) {
        self.border = !self.border;
        self.show();
    }

    fn step(&mut self, by: isize) {
        let count = self.paths.len() as isize;
        let index = (self.index as isize + by).rem_euclid(count) as usize;
        let Some(screen) = self.window.screen() else {
            return;
        };
        match Picture::load(&self.paths[index], largest_pixels(&screen)) {
            Ok(picture) => {
                self.index = index;
                self.picture = picture;
                self.show();
            }
            Err(error) => {
                let message = format!("{} could not be shown: {error:#}", self.paths[index].display());
                eprintln!("error: {message}");
                self.status.setStringValue(&NSString::from_str(&message));
            }
        }
    }

    fn change_light(&mut self, factor: f32) {
        self.lux = Some((self.illuminance() * factor).clamp(10.0, 20_000.0));
        self.show();
    }

    fn illuminance(&self) -> f32 {
        let from_file = self.picture.notes.as_ref().and_then(|notes| notes.illuminance);
        self.lux.or(from_file).unwrap_or(appearance::PRINT_ILLUMINANCE)
    }
}

fn room_name(surround: Surround) -> &'static str {
    match surround {
        Surround::Average => "lit",
        Surround::Dim => "dim",
        Surround::Dark => "dark",
    }
}

/// One image, read at about the screen's resolution.
struct Picture {
    path: PathBuf,
    /// The image in its file's own colour space.
    image: CFRetained<CGImage>,
    width: usize,
    height: usize,
    notes: Option<Notes>,
}

impl Picture {
    /// Reads `path`, scaled down so its longer side is at most
    /// `max_pixels`, and turned upright.
    fn load(path: &Path, max_pixels: usize) -> Result<Picture> {
        let url = CFURL::from_file_path(path).with_context(|| format!("{} is not a usable path", path.display()))?;
        // SAFETY: a file URL and no options.
        let source = unsafe { CGImageSource::with_url(&url, None) }
            .with_context(|| format!("could not open {}", path.display()))?;
        let size = CFNumber::new_i64(max_pixels as i64);
        let yes = CFBoolean::new(true);
        // SAFETY: ImageIO constants, always set.
        let keys = unsafe {
            [
                kCGImageSourceThumbnailMaxPixelSize,
                kCGImageSourceCreateThumbnailFromImageAlways,
                kCGImageSourceCreateThumbnailWithTransform,
            ]
        };
        let values: [&CFType; 3] = [&size, yes, yes];
        let options = CFDictionary::<CFString, CFType>::from_slices(&keys, &values);
        // SAFETY: the options hold CFString keys with the value types
        // ImageIO documents for them.
        let image = unsafe { source.thumbnail_at_index(0, Some(options.as_ref())) }
            .with_context(|| format!("{} is not an image macOS can read", path.display()))?;
        Ok(Picture {
            path: path.to_owned(),
            width: CGImage::width(Some(&image)),
            height: CGImage::height(Some(&image)),
            image,
            notes: image_file::read_notes(&source),
        })
    }

    fn describe(&self) -> String {
        match &self.notes {
            Some(notes) => {
                let printed = match notes.printed {
                    Printing::Paper => "printed on paper",
                    Printing::Film => "printed on film",
                    Printing::Scanner => "scanned",
                };
                format!("{} {printed}", notes.stock)
            }
            None => "not from soup".to_owned(),
        }
    }

    /// The image's pixels in Display P3, as RGBA from 0 to 1 encoded with
    /// the sRGB curve. A paper print is already Display P3, so this only
    /// unpacks it.
    fn display_p3(&self) -> Option<Vec<f32>> {
        let (width, height) = (self.width, self.height);
        let mut pixels = vec![0u16; width * height * 4];
        // SAFETY: a system colour space constant, always set.
        let space = CGColorSpace::with_name(Some(unsafe { kCGColorSpaceDisplayP3 }))?;
        let info = CGImageAlphaInfo::NoneSkipLast.0 | CGImageByteOrderInfo::Order16Little.0;
        // SAFETY: `pixels` holds height rows of width × 4 16-bit values and
        // outlives the context, which is dropped at the end of this
        // function.
        let context = unsafe {
            CGBitmapContextCreate(
                pixels.as_mut_ptr().cast(),
                width,
                height,
                16,
                width * 8,
                Some(&space),
                info,
            )
        }?;
        let whole = CGRect {
            origin: CGPoint { x: 0.0, y: 0.0 },
            size: CGSize {
                width: width as CGFloat,
                height: height as CGFloat,
            },
        };
        CGContext::draw_image(Some(&context), whole, Some(&self.image));
        drop(context);
        Some(pixels.iter().map(|&value| value as f32 / 65535.0).collect())
    }
}

/// Adds a line of text along the bottom of `content`, `width` points wide,
/// for saying what is shown.
pub(crate) fn status_line(mtm: MainThreadMarker, content: &NSView, width: f64) -> Retained<NSTextField> {
    let status = NSTextField::labelWithString(&NSString::from_str(""), mtm);
    status.setFrame(CGRect {
        origin: CGPoint { x: MARGIN, y: 6.0 },
        size: CGSize {
            width,
            height: STATUS_HEIGHT - 10.0,
        },
    });
    status.setAutoresizingMask(NSAutoresizingMaskOptions::ViewWidthSizable | NSAutoresizingMaskOptions::ViewMaxYMargin);
    status.setTextColor(Some(&NSColor::colorWithWhite_alpha(0.72, 1.0)));
    status.setFont(Some(&NSFont::systemFontOfSize(11.0)));
    status.setLineBreakMode(NSLineBreakMode::ByTruncatingTail);
    content.addSubview(&status);
    status
}

/// The grey mat in a window and the print on it.
pub(crate) struct Mount {
    mat: Retained<CALayer>,
    print: Retained<CALayer>,
}

impl Mount {
    /// Makes `parent`'s background the mat and puts a view for the print
    /// at `frame` in it, growing with `parent`.
    pub(crate) fn new(mtm: MainThreadMarker, parent: &NSView, frame: CGRect) -> Result<Mount> {
        parent.setWantsLayer(true);
        let view = NSView::initWithFrame(NSView::alloc(mtm), frame);
        view.setAutoresizingMask(NSAutoresizingMaskOptions::ViewWidthSizable | NSAutoresizingMaskOptions::ViewHeightSizable);
        view.setWantsLayer(true);
        parent.addSubview(&view);
        let print = view.layer().context("the print's view has no layer")?;
        // SAFETY: Core Animation constants, always set.
        unsafe {
            print.setContentsGravity(kCAGravityResizeAspect);
            print.setMinificationFilter(kCAFilterTrilinear);
        }
        // Asking for HDR lets an XDR screen show paper brighter than its
        // white, and makes macOS report the headroom that reveals the white's
        // luminance. Its replacement, `preferredDynamicRange`, needs macOS 26.
        #[allow(deprecated)]
        print.setWantsExtendedDynamicRangeContent(true);
        Ok(Mount {
            mat: parent.layer().context("the window's view has no layer")?,
            print,
        })
    }

    /// Shows `image` on a mat of `mat`, both linear extended Display P3.
    pub(crate) fn show_linear(&self, image: &LinearImage, mat: [f32; 3]) {
        self.set(
            linear_p3_image(&image.pixels, image.width, image.height).as_deref(),
            linear_p3(mat).as_deref(),
        );
    }

    /// Shows the mat alone, `mat` in linear extended Display P3, for
    /// something else to be shown on it.
    pub(crate) fn show_mat(&self, mat: [f32; 3]) {
        self.set(None, linear_p3(mat).as_deref());
    }

    /// Shows an image as its colour profile says, on a neutral mat.
    pub(crate) fn show_as_is(&self, image: &CGImage) {
        self.set(Some(image), srgb_grey(MAT_REFLECTANCE).as_deref());
    }

    fn set(&self, print: Option<&CGImage>, mat: Option<&CGColor>) {
        let print: Option<&AnyObject> = print.map(|image| {
            let image: &CFType = image;
            image.as_ref()
        });
        // SAFETY: a layer's contents may be a CGImage.
        unsafe { self.print.setContents(print) };
        self.mat.setBackgroundColor(mat);
    }
}

/// A CGImage of linear extended Display P3 RGBA floats.
pub(crate) fn linear_p3_image(pixels: &[f32], width: usize, height: usize) -> Option<CFRetained<CGImage>> {
    // SAFETY: a system colour space constant, always set.
    let space = CGColorSpace::with_name(Some(unsafe { kCGColorSpaceExtendedLinearDisplayP3 }))?;
    // SAFETY: f32 has no padding and any byte pattern is a valid u8, so the
    // floats can be read as their bytes.
    let bytes = unsafe { std::slice::from_raw_parts(pixels.as_ptr().cast::<u8>(), pixels.len() * 4) };
    let data = CFData::from_bytes(bytes);
    let provider = CGDataProvider::with_cf_data(Some(&data))?;
    let info = CGBitmapInfo(
        CGImageAlphaInfo::NoneSkipLast.0 | CGImageComponentInfo::Float.0 | CGImageByteOrderInfo::Order32Little.0,
    );
    // SAFETY: the provider holds width × height pixels of four 32-bit
    // floats, rows packed with no padding.
    unsafe {
        CGImage::new(
            width,
            height,
            32,
            128,
            width * 16,
            Some(&space),
            info,
            Some(&provider),
            std::ptr::null(),
            false,
            CGColorRenderingIntent::RenderingIntentDefault,
        )
    }
}

/// An image of RGBA pixels in linear extended Display P3, rows packed from
/// the top.
pub(crate) struct LinearImage {
    pub(crate) pixels: Vec<f32>,
    pub(crate) width: usize,
    pub(crate) height: usize,
}

/// Reflectance of the mat around the print: the mid-grey background the
/// appearance model assumes.
pub(crate) const MAT_REFLECTANCE: f32 = 0.2;

/// How a print, RGBA Display P3 encoded with the sRGB curve, looks on paper:
/// every pixel looked up in `lut`, with a border of unprinted paper around
/// it if `border` is set.
pub(crate) fn on_paper(source: &[f32], width: usize, height: usize, lut: &Lut, border: bool) -> LinearImage {
    let border = if border {
        (PAPER_BORDER * width.min(height) as f32).round() as usize
    } else {
        0
    };
    let (out_width, out_height) = (width + 2 * border, height + 2 * border);
    let paper = lut.apply([1.0; 3]);

    let mut pixels = vec![0.0f32; out_width * out_height * 4];
    let threads = std::thread::available_parallelism().map_or(4, |count| count.get());
    let rows_each = out_height.div_ceil(threads);
    std::thread::scope(|scope| {
        for (chunk, rows) in pixels.chunks_mut(rows_each * out_width * 4).enumerate() {
            scope.spawn(move || {
                for (row_in_chunk, row) in rows.chunks_mut(out_width * 4).enumerate() {
                    let y = chunk * rows_each + row_in_chunk;
                    for (x, pixel) in row.chunks_mut(4).enumerate() {
                        let inside = (border..border + height).contains(&y) && (border..border + width).contains(&x);
                        let shown = if inside {
                            let index = ((y - border) * width + (x - border)) * 4;
                            lut.apply([source[index], source[index + 1], source[index + 2]])
                        } else {
                            paper
                        };
                        pixel.copy_from_slice(&[shown[0], shown[1], shown[2], 1.0]);
                    }
                }
            });
        }
    });
    LinearImage {
        pixels,
        width: out_width,
        height: out_height,
    }
}

/// What the viewer knows about a screen.
pub(crate) struct ScreenInfo {
    name: String,
    profile: String,
    /// Luminance of the screen's white, in cd/m².
    pub(crate) white: f32,
    white_from: WhiteFrom,
    /// The most the screen can show now, as a multiple of its white.
    pub(crate) headroom: f32,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum WhiteFrom {
    /// `--display-white`.
    Given,
    /// An XDR screen's HDR headroom.
    Headroom,
    /// `ASSUMED_WHITE`.
    Assumed,
}

impl ScreenInfo {
    pub(crate) fn read(screen: &NSScreen, given: Option<f32>) -> ScreenInfo {
        let name = screen.localizedName().to_string();
        let profile = screen
            .colorSpace()
            .and_then(|space| space.localizedName())
            .map_or_else(|| "no profile".to_owned(), |name| name.to_string());
        let headroom = screen.maximumExtendedDynamicRangeColorComponentValue() as f32;
        // Reference modes fix white at a preset luminance that the headroom
        // doesn't reveal.
        let reference_mode = screen.maximumReferenceExtendedDynamicRangeColorComponentValue() > 0.0;
        let (white, white_from) = match given {
            Some(white) => (white, WhiteFrom::Given),
            None if name.contains("XDR") && !reference_mode && headroom > 1.0 => {
                (XDR_PEAK / headroom, WhiteFrom::Headroom)
            }
            None => (ASSUMED_WHITE, WhiteFrom::Assumed),
        };
        ScreenInfo {
            name,
            profile,
            white,
            white_from,
            headroom: headroom.max(1.0),
        }
    }

    fn differs_from(&self, other: &ScreenInfo) -> bool {
        self.name != other.name
            || self.profile != other.profile
            || self.white_from != other.white_from
            || (self.white / other.white - 1.0).abs() > 0.03
            || (self.headroom / other.headroom - 1.0).abs() > 0.03
    }

    pub(crate) fn describe(&self) -> String {
        let white = match self.white_from {
            WhiteFrom::Given => format!("white {:.0} cd/m²", self.white),
            WhiteFrom::Headroom => format!("white ≈ {:.0} cd/m²", self.white),
            WhiteFrom::Assumed => format!("white assumed {:.0} cd/m² (--display-white)", self.white),
        };
        format!("{} ({}), {white}", self.name, self.profile)
    }
}

/// The longest side, in pixels, the picture needs to fill `screen`.
fn largest_pixels(screen: &NSScreen) -> usize {
    let size = screen.frame().size;
    (size.width.max(size.height) * screen.backingScaleFactor()).round() as usize
}

/// Opens a window for a picture of `aspect` (width over height): the largest
/// that fits in 85% of the screen, with the mat and status line around the
/// picture and `beside` points to its right.
pub(crate) fn open_window(mtm: MainThreadMarker, screen: &NSScreen, aspect: f64, beside: f64) -> Retained<NSWindow> {
    let visible = screen.visibleFrame();
    let room_width = visible.size.width * 0.85 - 2.0 * MARGIN - beside;
    let room_height = visible.size.height * 0.85 - MARGIN - STATUS_HEIGHT;
    let (width, height) = if room_width / room_height > aspect {
        (room_height * aspect, room_height)
    } else {
        (room_width, room_width / aspect)
    };
    let frame = CGRect {
        origin: CGPoint { x: 0.0, y: 0.0 },
        size: CGSize {
            width: width + 2.0 * MARGIN + beside,
            height: height + MARGIN + STATUS_HEIGHT,
        },
    };
    let style = NSWindowStyleMask::Titled
        | NSWindowStyleMask::Closable
        | NSWindowStyleMask::Miniaturizable
        | NSWindowStyleMask::Resizable;
    // SAFETY: a fresh allocation, initialised once.
    let window = unsafe {
        NSWindow::initWithContentRect_styleMask_backing_defer(
            NSWindow::alloc(mtm),
            frame,
            style,
            NSBackingStoreType::Buffered,
            false,
        )
    };
    // SAFETY: we keep the window alive ourselves, so AppKit mustn't release
    // it when it closes.
    unsafe { window.setReleasedWhenClosed(false) };
    window.center();
    window
}

pub(crate) fn srgb_encode(linear: f32) -> f32 {
    if linear <= 0.003_130_8 {
        12.92 * linear
    } else {
        1.055 * linear.powf(1.0 / 2.4) - 0.055
    }
}

fn linear_p3([red, green, blue]: [f32; 3]) -> Option<CFRetained<CGColor>> {
    // SAFETY: a system colour space constant, always set.
    let space = CGColorSpace::with_name(Some(unsafe { kCGColorSpaceExtendedLinearDisplayP3 }))?;
    let components = [red as CGFloat, green as CGFloat, blue as CGFloat, 1.0];
    // SAFETY: four components: the space's three and alpha.
    unsafe { CGColor::new(Some(&space), components.as_ptr()) }
}

pub(crate) fn srgb_grey(reflectance: f32) -> Option<CFRetained<CGColor>> {
    // SAFETY: a system colour space constant, always set.
    let space = CGColorSpace::with_name(Some(unsafe { kCGColorSpaceSRGB }))?;
    let grey = srgb_encode(reflectance) as CGFloat;
    let components = [grey, grey, grey, 1.0];
    // SAFETY: four components: the space's three and alpha.
    unsafe { CGColor::new(Some(&space), components.as_ptr()) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn table() -> Lut {
        Lut::print_to_screen(
            &PrintRoom {
                illuminance: appearance::PRINT_ILLUMINANCE,
            },
            &Screen {
                white_luminance: 300.0,
                headroom: 1.0,
                surround: Surround::Dim,
            },
        )
    }

    #[test]
    fn the_print_is_looked_up_inside_a_paper_border() {
        let lut = table();
        let (width, height) = (50, 25);
        let grey = 0.45;
        let source = [grey, grey, grey, 1.0].repeat(width * height);
        let print = on_paper(&source, width, height, &lut, true);
        // The border is 4% of the shorter side: one pixel.
        let (out_width, out_height) = (print.width, print.height);
        assert_eq!((out_width, out_height), (52, 27));

        let at = |x: usize, y: usize| {
            let index = (y * out_width + x) * 4;
            [print.pixels[index], print.pixels[index + 1], print.pixels[index + 2]]
        };
        assert_eq!(at(0, 0), lut.apply([1.0; 3]), "the corner should be paper");
        assert_eq!(at(out_width - 1, out_height - 1), lut.apply([1.0; 3]));
        let expected = lut.apply([grey; 3]);
        for (x, y) in [(1, 1), (25, 13), (50, 25)] {
            assert_eq!(at(x, y), expected, "pixel ({x}, {y}) should be the print");
        }
    }

    #[test]
    fn without_a_border_the_print_fills_the_image() {
        let lut = table();
        let grey = 0.45;
        let source = [grey, grey, grey, 1.0].repeat(50 * 25);
        let print = on_paper(&source, 50, 25, &lut, false);
        assert_eq!((print.width, print.height), (50, 25));
        assert_eq!(&print.pixels[..3], &lut.apply([grey; 3]));
    }
}
