mod appearance;
mod calibrate;
mod calibrated;
mod crop;
mod datasheets;
mod decode;
mod develop;
mod edit;
mod film;
mod fit;
mod gpu;
mod image_file;
mod microscope;
mod optics;
mod plot;
mod print;
mod protobuf;
mod reference;
mod spectral;
mod stock;
mod validate;
mod video;
mod view;

use std::io::IsTerminal;
use std::path::{Path, PathBuf};
use std::time::Instant;

use anyhow::{Result, bail};
use clap::{Args, Parser, Subcommand};

use crate::develop::{Developed, Report, Settings};

/// Develop photographs on simulated film, one silver halide crystal at a
/// time.
#[derive(Parser)]
#[command(version)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Develop photographs and video clips and save the prints.
    Develop {
        /// RAW files (DNG, ProRAW, ARW, NEF, CR3 and the rest), any image
        /// macOS can open, or video clips (.mov, .mp4, .m4v, .mxf). Several
        /// files develop as a roll: one process, the networks loaded once,
        /// and each frame with its own crystals.
        #[arg(required = true)]
        inputs: Vec<PathBuf>,
        /// Where to save the print: a .jpg, .png or .tif file (16-bit for the
        /// last two), or a .mov for a clip, or, for several inputs, a
        /// directory. Defaults to each input's name with the stock appended,
        /// beside the input.
        #[arg(short, long)]
        output: Option<PathBuf>,
        /// Also save the negative, as it looks on a light table, as a 16-bit
        /// TIFF beside each print (`<print>-negative.tif`). It can be
        /// inverted in other software like a camera scan of real film.
        #[arg(long)]
        negative: bool,
        /// Open the prints in `soup view` once they are developed, with
        /// the viewing options below. Clips aren't opened.
        #[arg(long)]
        view: bool,
        /// For a clip: the frame the lab meters, in seconds from the start,
        /// to set the print exposure for the whole clip. Defaults to the
        /// middle of the clip.
        #[arg(long, value_name = "SECONDS")]
        meter_at: Option<f64>,
        /// For a clip: render from this time instead of the start, in
        /// seconds or minutes and seconds (`90`, `1:30`, `1:30.5`). The lab
        /// meters the middle of what is rendered, unless `--meter-at` says
        /// otherwise.
        #[arg(long, value_name = "TIME", value_parser = parse_time)]
        from: Option<f64>,
        /// For a clip: render until this time instead of the end, given as
        /// for `--from`. The frame shown at this time is not rendered.
        #[arg(long, value_name = "TIME", value_parser = parse_time)]
        to: Option<f64>,
        #[command(flatten)]
        log: LogArgs,
        #[command(flatten)]
        film: FilmArgs,
        #[command(flatten)]
        viewing: view::Options,
    },
    /// Show prints as they would look on paper, matched to this screen.
    /// Images soup didn't print on paper are shown as their colour profile
    /// says.
    View {
        /// Images to show; ← and → step through them in the window.
        #[arg(required = true)]
        files: Vec<PathBuf>,
        #[command(flatten)]
        options: view::Options,
    },
    /// Open a window to develop one photo or clip with every setting at
    /// hand. The print changes as the settings do, and Save keeps a
    /// full-size copy beside the photo, printing its path; for a clip,
    /// Render develops every frame. The options set where the window
    /// starts.
    Edit {
        /// The photo: a RAW file or any image macOS can read, or a video
        /// clip.
        input: PathBuf,
        /// Save copies beside this file, named after it, instead of beside
        /// the photo.
        #[arg(long, value_name = "FILE")]
        save_beside: Option<PathBuf>,
        #[command(flatten)]
        saving: edit::Saving,
        #[command(flatten)]
        log: LogArgs,
        #[command(flatten)]
        film: FilmArgs,
        #[command(flatten)]
        viewing: view::Options,
    },
    /// Magnify a small piece of the developed negative to show its grain.
    Microscope {
        input: PathBuf,
        /// Where to save the view (.png, .jpg or .tif).
        #[arg(short, long)]
        output: Option<PathBuf>,
        /// Centre of the view, as fractions of the frame's width and height.
        #[arg(long, default_value = "0.5,0.5", value_parser = parse_point)]
        at: (f32, f32),
        /// Side of the view, in frame pixels.
        #[arg(long, default_value_t = 48)]
        size: usize,
        /// Output pixels per frame pixel.
        #[arg(long, default_value_t = 16)]
        magnify: usize,
        #[command(flatten)]
        film: FilmArgs,
    },
    /// List the film stocks.
    Stocks,
    /// Fit every stock's emulsions to its datasheet and print the result as
    /// Rust source for src/calibrated.rs. The comparison with each
    /// datasheet goes to stderr.
    Calibrate {
        /// Only these stocks; the others keep their current calibration.
        #[arg(long = "stock")]
        stocks: Vec<String>,
    },
    /// Print a stock's characteristic curve: density against exposure.
    Curve {
        #[arg(long, default_value = "portra400")]
        stock: String,
        /// Stops of push (positive) or pull (negative) development.
        #[arg(long, default_value_t = 0.0, allow_negative_numbers = true)]
        push: f32,
        /// Draw the curves as a chart in the terminal instead of a table.
        #[arg(long)]
        plot: bool,
    },
    /// Score the model against the curves in manufacturers' data sheets:
    /// characteristic curves, granularity and sharpness, for the stocks
    /// whose sheets have been traced.
    Validate {
        /// Only these stocks.
        #[arg(long = "stock")]
        stocks: Vec<String>,
        /// Also print every point: what the sheet says and what the model
        /// gives.
        #[arg(long)]
        detail: bool,
    },
    /// Fit the emulsions a stock shares with others of its kind to the
    /// characteristic curves traced from their sheets, and print them as
    /// Rust source for src/datasheets.rs. Run `soup calibrate` after
    /// pasting them in.
    Fit {
        /// A stock that uses the emulsions to fit.
        #[arg(long)]
        stock: String,
    },
}

#[derive(Args)]
struct FilmArgs {
    /// Film stock; `soup stocks` lists them.
    #[arg(long, default_value = "portra400")]
    stock: String,
    /// Stops of exposure added at the camera.
    #[arg(long, default_value_t = 0.0, allow_negative_numbers = true)]
    exposure: f32,
    /// Stops of push (positive) or pull (negative) in development.
    #[arg(long, default_value_t = 0.0, allow_negative_numbers = true)]
    push: f32,
    /// Seed for the crystals. The same seed gives the same grain.
    #[arg(long)]
    seed: Option<u32>,
    /// White balance of a RAW decode. Ignored for other images, which
    /// already have one baked in.
    #[arg(long, value_enum, default_value_t = decode::White::Film)]
    white: decode::White,
    /// Long side of the film frame in millimetres: 36 for 35mm stills, 56
    /// or more for medium format, 24.89 for Super 35 motion picture film,
    /// 12.52 for Super 16 and 5.79 for Super 8. Bigger frames show finer
    /// grain. Defaults to 36 for photos and Super 35 for clips.
    #[arg(long)]
    frame: Option<f32>,
    /// How many times brighter than the clip level clipped lights are taken
    /// to be. Only affects halation.
    #[arg(long, default_value_t = 4.0)]
    clip_boost: f32,
    /// How a colour negative becomes a picture: printed onto colour paper
    /// or cinema print film, or inverted by a lab scanner. Defaults to
    /// paper for photos and film for clips.
    #[arg(long = "print", value_enum)]
    printing: Option<develop::Printing>,
    /// Colour space of a print on paper or film. Scans and the negative are
    /// always sRGB.
    #[arg(long, value_enum, default_value_t = image_file::ColourSpace::DisplayP3)]
    colour: image_file::ColourSpace,
    /// Stops of exposure added when printing.
    #[arg(long, default_value_t = 0.0, allow_negative_numbers = true)]
    print_exposure: f32,
    /// Contrast of the print, 1 for normal.
    #[arg(long, default_value_t = 1.0)]
    print_contrast: f32,
    /// Printer points to time the print warmer, or cooler if negative:
    /// each takes a point off the printer's red light and adds one to its
    /// blue, as a lab's colour timer does. A point is 0.025 log exposure;
    /// a few make a clear difference.
    #[arg(long, default_value_t = 0.0, allow_negative_numbers = true)]
    warmth: f32,
    /// Printer points to time the print more magenta, or greener if
    /// negative, through the printer's green light.
    #[arg(long, default_value_t = 0.0, allow_negative_numbers = true)]
    tint: f32,
    /// Print at the exposure given, without the printer or scanner metering
    /// the negative and correcting the print the way a lab does.
    #[arg(long)]
    no_auto_print: bool,
    /// For a clip: how much the frames weave, as the film moves in the
    /// camera, printer and projector gates. 1 is a well-kept camera and
    /// projector, about 12 µm on the film; 0 holds the frames still.
    /// Defaults to 1. Photos ignore it.
    #[arg(long)]
    weave: Option<f32>,
    /// For a clip: how much each frame's exposure flickers. 1 is a
    /// well-kept camera, about 0.03 stops; 0 turns it off. Defaults to 1.
    /// Photos ignore it.
    #[arg(long)]
    flicker: Option<f32>,
    /// Crops the print to an aspect ratio, as width:height (3:2, 4:5, 1:1,
    /// 2.39:1) or one number, keeping the largest part of the frame of that
    /// shape, from its middle. The whole frame is still developed. `soup
    /// microscope` ignores it.
    #[arg(long, value_parser = crop::parse_aspect)]
    crop: Option<f32>,
    /// Where the halation and inhibition networks run.
    #[arg(long, value_enum, default_value_t = optics::Target::NeuralEngine)]
    optics: optics::Target,
}

/// How a clip's pixels encode the scene.
#[derive(Args, Clone, Copy)]
struct LogArgs {
    /// The log format a clip was shot in. Apple Log says so in the file;
    /// other cameras' log footage has to be named here.
    #[arg(long, value_enum, default_value_t = video::Log::Auto)]
    log: video::Log,
}

/// Whether the film is a still camera's or a movie camera's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Medium {
    Photo,
    Video,
}

impl FilmArgs {
    /// The crop `--crop` asks for, in the middle of the frame.
    fn crop(&self) -> crop::Crop {
        self.crop.map_or(crop::WHOLE, crop::Crop::centred)
    }

    fn settings(
        &self,
        stock: &'static stock::Stock,
        seed: u32,
        negative: Negative,
        medium: Medium,
    ) -> Settings {
        let (frame, printing) = match medium {
            Medium::Photo => (36.0, develop::Printing::Paper),
            Medium::Video => (video::SUPER_35_MM, develop::Printing::Film),
        };
        // A photo is one frame, held still and exposed once, so it neither
        // weaves nor flickers, whatever was asked.
        let (weave, flicker) = match medium {
            Medium::Photo => (0.0, 0.0),
            Medium::Video => (self.weave.unwrap_or(1.0), self.flicker.unwrap_or(1.0)),
        };
        Settings {
            stock,
            exposure_stops: self.exposure,
            push_stops: self.push,
            seed,
            frame_long_mm: self.frame.unwrap_or(frame),
            clip_boost: self.clip_boost,
            print_stops: self.print_exposure,
            print_contrast: self.print_contrast,
            warmth: self.warmth,
            tint: self.tint,
            auto_print: !self.no_auto_print,
            printing: self.printing.unwrap_or(printing),
            paper_colour: self.colour,
            negative: negative == Negative::Save,
            weave,
            flicker,
            crop: self.crop(),
        }
    }
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    match cli.command {
        Command::Develop {
            inputs,
            output,
            negative,
            view,
            meter_at,
            from,
            to,
            log,
            film,
            viewing,
        } => {
            let negative = if negative { Negative::Save } else { Negative::Skip };
            let clips = Clips {
                log: log.log,
                meter_at,
                from,
                to,
            };
            let prints = develop_roll(&inputs, output.as_deref(), negative, &film, clips)?;
            if view {
                view::run(prints, viewing)?;
            }
        }
        Command::View { files, options } => view::run(files, options)?,
        Command::Edit {
            input,
            save_beside,
            saving,
            log,
            film,
            viewing,
        } => {
            let medium = if video::is_video(&input) {
                Medium::Video
            } else {
                Medium::Photo
            };
            let choices = edit::Choices::new(&film, saving, viewing, log.log, medium)?;
            let save_beside = save_beside.unwrap_or_else(|| input.clone());
            edit::run(input, choices, save_beside)?;
        }
        Command::Microscope {
            input,
            output,
            at,
            size,
            magnify,
            film,
        } => {
            let stock = find_stock(&film.stock)?;
            let gpu = gpu::Gpu::open()?;
            let mut models = optics::Models::new(film.optics);
            let seed = film.seed.unwrap_or_else(random_seed);
            if video::is_video(&input) {
                bail!("the microscope looks at photos; {} is a clip", input.display());
            }
            let frame = develop_file(&gpu, &mut models, &input, stock, &film, seed, Negative::Skip)?;
            let started = Instant::now();
            let view = microscope::View {
                centre: at,
                size,
                magnify,
            };
            let picture = microscope::render(stock, &frame, &view);
            eprintln!("  microscope  {:>7.2} s", started.elapsed().as_secs_f32());
            let output = output.unwrap_or_else(|| {
                input.with_file_name(default_name(&input, &format!("{}-grain", stock.name), "png"))
            });
            image_file::write(
                &output,
                picture.width,
                picture.height,
                &picture.pixels,
                image_file::ColourSpace::Srgb,
                None,
            )?;
            println!("{}", output.display());
        }
        Command::Stocks => {
            for stock in stock::all() {
                println!(
                    "{:<15} EI {:<5} {}",
                    stock.name, stock.exposure_index, stock.description
                );
            }
        }
        Command::Calibrate { stocks } => calibrate_stocks(&stocks)?,
        Command::Curve { stock, push, plot } => {
            let stock = find_stock(&stock)?;
            print_curve(stock, push, plot);
        }
        Command::Validate { stocks, detail } => validate_stocks(&stocks, detail)?,
        Command::Fit { stock } => fit_structure(&stock)?,
    }
    Ok(())
}

/// Whether to render and save the negative as well as the print.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Negative {
    Save,
    Skip,
}

/// How clips among the inputs are developed.
#[derive(Clone, Copy)]
struct Clips {
    log: video::Log,
    /// Seconds from the start of the frame the lab meters, or None for the
    /// middle of what is rendered.
    meter_at: Option<f64>,
    /// Seconds from the start to render from and until, or None for the
    /// start and the end.
    from: Option<f64>,
    to: Option<f64>,
}

/// Develops every input in turn, saving each print as it finishes. A frame
/// that fails is reported and skipped, so one bad file doesn't lose the
/// rest of the roll. Returns the paths of the prints of photos, for `soup
/// view`.
fn develop_roll(
    inputs: &[PathBuf],
    output: Option<&Path>,
    negative: Negative,
    film: &FilmArgs,
    clips: Clips,
) -> Result<Vec<PathBuf>> {
    let several = inputs.len() > 1;
    if let Some(output) = output
        && several
        && !output.is_dir()
    {
        bail!(
            "with several inputs, --output must be an existing directory, and {} is not",
            output.display()
        );
    }
    let stock = find_stock(&film.stock)?;
    let gpu = gpu::Gpu::open()?;
    let mut models = optics::Models::new(film.optics);
    let first_seed = film.seed.unwrap_or_else(random_seed);

    let mut prints = Vec::new();
    let mut failed = 0;
    for (index, input) in inputs.iter().enumerate() {
        // Consecutive seeds give unrelated crystals, because every stream
        // starts by hashing the seed.
        let seed = first_seed.wrapping_add(index as u32);
        let is_clip = video::is_video(input);
        let extension = if is_clip { "mov" } else { "jpg" };
        let path = match output {
            Some(directory) if several => directory.join(default_name(input, stock.name, extension)),
            Some(file) => file.to_owned(),
            None => input.with_file_name(default_name(input, stock.name, extension)),
        };
        if is_clip {
            if negative == Negative::Save {
                eprintln!(
                    "note: {} is a clip, and soup doesn't save a clip's negative",
                    input.display()
                );
            }
            match develop_clip(&gpu, &mut models, input, &path, stock, film, seed, clips) {
                Ok(()) => println!("{}", path.display()),
                Err(error) => {
                    eprintln!("error: {} was not developed: {error:#}", input.display());
                    failed += 1;
                }
            }
            continue;
        }
        let result = develop_file(&gpu, &mut models, input, stock, film, seed, negative).and_then(|frame| {
            let started = Instant::now();
            let saved = image_file::save_print(&path, &frame, stock, film.crop())?;
            eprintln!("  save        {:>7.2} s", started.elapsed().as_secs_f32());
            Ok(saved)
        });
        match result {
            Ok(saved) => {
                for path in &saved {
                    println!("{}", path.display());
                }
                // The print comes first, before any negative.
                prints.push(saved[0].clone());
            }
            Err(error) => {
                eprintln!("error: {} was not developed: {error:#}", input.display());
                failed += 1;
            }
        }
    }
    if failed > 0 {
        bail!("{failed} of {} frames were not developed", inputs.len());
    }
    Ok(prints)
}

fn develop_file(
    gpu: &gpu::Gpu,
    models: &mut optics::Models,
    input: &Path,
    stock: &'static stock::Stock,
    film: &FilmArgs,
    seed: u32,
    negative: Negative,
) -> Result<Developed> {
    let started = Instant::now();
    let scene = decode::load(input, film.white, stock.balance_kelvin)?;
    let decoded = started.elapsed();
    if !scene.raw && film.white == decode::White::Film {
        eprintln!(
            "note: {} is not a RAW file, so it keeps its own white balance instead of the film's",
            input.display()
        );
    }

    let settings = film.settings(stock, seed, negative, Medium::Photo);
    let frame = develop::develop(gpu, models, &scene, &settings)?;

    eprintln!(
        "{} on {} ({}x{}, {}, seed {seed})",
        input.display(),
        stock.name,
        scene.width,
        scene.height,
        if scene.raw { "RAW" } else { "processed image" },
    );
    print_report(&frame.report, decoded);
    Ok(frame)
}

/// Develops every frame of the clip at `input` and saves it at `path`,
/// printed at the exposure the lab meters for one frame of it.
#[allow(clippy::too_many_arguments)]
fn develop_clip(
    gpu: &gpu::Gpu,
    models: &mut optics::Models,
    input: &Path,
    path: &Path,
    stock: &'static stock::Stock,
    film: &FilmArgs,
    seed: u32,
    clips: Clips,
) -> Result<()> {
    let is_mov = path
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("mov"));
    if !is_mov {
        bail!(
            "a clip is saved as a QuickTime movie, so {} has to end in .mov",
            path.display()
        );
    }
    let clip = video::Clip::open(input, clips.log)?;
    let span = clip.span(clips.from, clips.to)?;
    let settings = film.settings(stock, seed, Negative::Skip, Medium::Video);
    eprintln!(
        "{} on {} ({}x{}, {} frames at {:.3} fps, {}, seed {seed})",
        input.display(),
        stock.name,
        clip.width,
        clip.height,
        clip.frames,
        clip.frame_rate,
        clip.footage.describe(),
    );
    if span != clip.whole() {
        eprintln!(
            "  render      frames {} to {} of {}, {:.2} s to {:.2} s",
            span.first + 1,
            span.last + 1,
            clip.frames,
            span.first as f64 / clip.frame_rate,
            (span.last + 1) as f64 / clip.frame_rate,
        );
    }
    let longest = video::developed_longest(&clip, &settings);
    if longest < clip.width.max(clip.height) {
        eprintln!(
            "  develop     at {longest} pixels on the long side, as fine as the film and scanner \
             resolve, then scaled to {}x{}",
            clip.width, clip.height
        );
    }
    let middle = (span.first + span.last) as f64 / 2.0 / clip.frame_rate;
    let at = clips.meter_at.unwrap_or(middle);
    let printing = video::lock_print(gpu, models, &clip, &settings, at)?;
    if settings.auto_print {
        eprintln!(
            "  print       metered at {at:.2} s; every frame printed {:+.1} stops",
            printing.print_stops - settings.print_stops
        );
    }
    let rendered = video::render(gpu, models, &clip, span, &printing, path, |progress| {
        eprint!(
            "\r  develop     frame {} of {}, {} left   ",
            progress.done,
            progress.frames,
            video::minutes(progress.remaining())
        );
        std::ops::ControlFlow::Continue(())
    })?;
    eprintln!();
    debug_assert_eq!(
        rendered,
        video::Rendered::Finished,
        "nothing stops a render from the command line"
    );
    Ok(())
}

fn print_report(report: &Report, decoded: std::time::Duration) {
    let placement = |placement: &Option<optics::Placement>| match placement {
        Some(p) => format!(
            "{} layers: {} Neural Engine, {} GPU, {} CPU",
            p.neural_engine + p.gpu + p.cpu,
            p.neural_engine,
            p.gpu,
            p.cpu
        ),
        None => "placement unknown".to_owned(),
    };
    eprintln!("  decode      {:>7.2} s", decoded.as_secs_f32());
    eprintln!("  curves      {:>7.2} s", report.curves.as_secs_f32());
    eprintln!("  expose      {:>7.2} s", report.exposure.as_secs_f32());
    eprintln!(
        "  halation    {:>7.2} s  ({})",
        report.halation.as_secs_f32(),
        placement(&report.halation_placement)
    );
    eprintln!(
        "  inhibition  {:>7.2} s  ({})",
        report.inhibition.as_secs_f32(),
        placement(&report.inhibition_placement)
    );
    eprintln!(
        "  develop     {:>7.2} s  ({:.2} billion crystals)",
        report.development.as_secs_f32(),
        report.crystals / 1e9
    );
    eprintln!(
        "  print       {:>7.2} s  (frame metered {:+.1} stops from grey; print corrected {:+.1} stops)",
        report.print.as_secs_f32(),
        report.metered_stops,
        report.print_correction_stops
    );
}

fn random_seed() -> u32 {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.subsec_nanos())
        .unwrap_or(0);
    film::hash(nanos ^ std::process::id())
}

/// Parses a time as seconds (`90`) or minutes and seconds (`1:30`,
/// `1:30.5`).
fn parse_time(text: &str) -> Result<f64, String> {
    let (minutes, seconds) = match text.split_once(':') {
        Some((minutes, seconds)) => {
            let minutes: u32 = minutes
                .parse()
                .map_err(|_| format!("{minutes} is not a number of minutes"))?;
            (minutes, seconds)
        }
        None => (0, text),
    };
    let seconds: f64 = seconds
        .parse()
        .map_err(|_| format!("{seconds} is not a number of seconds"))?;
    if !seconds.is_finite() || seconds < 0.0 {
        return Err(format!("{text} is not a time"));
    }
    Ok(f64::from(minutes) * 60.0 + seconds)
}

fn parse_point(text: &str) -> Result<(f32, f32), String> {
    let Some((x, y)) = text.split_once(',') else {
        return Err(format!("expected two fractions like 0.5,0.5, got {text:?}"));
    };
    let x: f32 = x
        .trim()
        .parse()
        .map_err(|error| format!("bad x {x:?}: {error}"))?;
    let y: f32 = y
        .trim()
        .parse()
        .map_err(|error| format!("bad y {y:?}: {error}"))?;
    Ok((x, y))
}

/// Where the negative of the print at `print` goes: beside it, as
/// `<print>-negative.tif`.
/// The input's file name with `suffix` appended, such as
/// `R0011448-sodium500t.jpg`.
fn default_name(input: &Path, suffix: &str, extension: &str) -> String {
    let stem = input
        .file_stem()
        .map(|stem| stem.to_string_lossy())
        .unwrap_or_default();
    format!("{stem}-{suffix}.{extension}")
}

fn find_stock(name: &str) -> Result<&'static stock::Stock> {
    let Some(stock) = stock::by_name(name) else {
        let names: Vec<_> = stock::all().iter().map(|stock| stock.name).collect();
        bail!(
            "there is no stock called {name:?}; the stocks are {}",
            names.join(", ")
        );
    };
    Ok(stock)
}

/// Calibrates the named stocks (or all of them) and prints the whole
/// calibration table as Rust source.
fn calibrate_stocks(names: &[String]) -> Result<()> {
    for name in names {
        find_stock(name)?;
    }
    let existing = calibrated::all();
    let mut calibrations = Vec::new();
    for sheet in datasheets::ALL {
        let current = existing
            .iter()
            .find(|calibration| calibration.stock == sheet.name)
            .cloned()
            .unwrap_or_else(|| stock::Calibration::unfitted(sheet));
        let wanted = names.is_empty()
            || names
                .iter()
                .any(|name| stock::normalise_name(name) == stock::normalise_name(sheet.name));
        if !wanted {
            calibrations.push(current);
            continue;
        }
        let started = Instant::now();
        let (calibration, measured) = calibrate::calibrate(sheet, &current);
        eprintln!(
            "{:<15} ISO {:>6.0} (datasheet {:>5.0})   {:.1} s",
            sheet.name,
            measured.iso,
            sheet.iso,
            started.elapsed().as_secs_f32()
        );
        let built = stock::Stock::build(sheet, &calibration);
        for ((target, measured), layer) in sheet.layers.iter().zip(&measured.layers).zip(&built.layers) {
            let crystals: f32 = layer
                .emulsions
                .iter()
                .map(|emulsion| emulsion.crystals_per_um2)
                .sum();
            eprintln!(
                "    {:<32} gamma {:.2} ({:.2})   RMS {:>5.1} ({:>4.1})   {:>5.1} crystals/µm², largest {:.2} µm",
                target.name,
                measured.gamma,
                target.gamma,
                measured.rms_granularity,
                target.rms_granularity,
                crystals,
                layer.emulsions[0].median_diameter_um
            );
        }
        calibrations.push(calibration);
    }
    print!("{}", calibrate::source(&calibrations));
    Ok(())
}

/// Prints `stock`'s characteristic curves, pushed `push` stops, as a
/// table or, with `plot`, a chart; then each layer's gamma and fog.
fn print_curve(stock: &stock::Stock, push: f32, plot: bool) {
    let curves = film::Curves::measure(stock, film::development_time(stock.kind, push));
    let layers = stock.layer_count();
    let stops = |step: usize| film::CURVE_LOWEST_STOP + step as f32 * film::CURVE_STEP_STOPS;

    println!(
        "{} developed {push:+} stops; density above an unexposed frame",
        stock.name
    );
    if plot {
        let lines: Vec<plot::Line> = stock
            .layers
            .iter()
            .zip(&curves.flat)
            .map(|(layer, curve)| {
                let colour = match layer.name.split('-').next() {
                    Some("red") => plot::Colour::Red,
                    Some("green") => plot::Colour::Green,
                    Some("blue") => plot::Colour::Blue,
                    _ => plot::Colour::Plain,
                };
                let fog = curve[0];
                let points = (0..film::CURVE_STEPS).map(|step| (stops(step), curve[step] - fog));
                plot::Line {
                    name: layer.name.split(' ').next().unwrap_or(layer.name),
                    colour,
                    points: points.collect(),
                }
            })
            .collect();
        let highest = lines
            .iter()
            .flat_map(|line| line.points.iter().map(|&(_, density)| density))
            .fold(0.0f32, f32::max);
        let y_tick = if highest > 1.0 { 0.5 } else { 0.25 };
        let chart = plot::Chart {
            lines,
            x_range: (stops(0), stops(film::CURVE_STEPS - 1)),
            x_tick: 2.0,
            x_label: "stops from middle grey",
            y_top: (highest / y_tick).ceil() * y_tick,
            y_tick,
            width: 64,
            height: 16,
            coloured: std::io::stdout().is_terminal() && std::env::var_os("NO_COLOR").is_none(),
        };
        print!("{}", chart.draw());
    } else {
        print!("{:>7}", "stops");
        for layer in &stock.layers {
            print!("  {:>8}", layer.name.split(' ').next().unwrap_or(layer.name));
        }
        println!();
        for step in (0..film::CURVE_STEPS).step_by(4) {
            print!("{:>+7.1}", stops(step));
            for curve in &curves.flat {
                let fog = curve[0];
                print!("  {:>8.3}", curve[step] - fog);
            }
            println!();
        }
    }

    // Gamma is the slope of the curve per decade of exposure. Colour
    // negatives sit around 0.6 at middle grey.
    print!("{:>7}", "gamma");
    for layer in 0..layers {
        let below = curves.flat_density(layer, film::GREY / 2.0);
        let above = curves.flat_density(layer, film::GREY * 2.0);
        print!("  {:>8.3}", (above - below) / (2.0 * 2f32.log10()));
    }
    println!();
    print!("{:>7}", "fog");
    for curve in &curves.flat {
        print!("  {:>8.3}", curve[0]);
    }
    println!();
}

/// Scores the named stocks (or every stock with reference curves) against
/// their data sheets and prints the scoreboard.
fn validate_stocks(names: &[String], detail: bool) -> Result<()> {
    let mut references = Vec::new();
    for name in names {
        let stock = find_stock(name)?;
        let Some(reference) = reference::for_stock(stock.name) else {
            let traced: Vec<_> = reference::ALL.iter().map(|reference| reference.stock).collect();
            bail!(
                "{} has no reference curves; the stocks that have them are {}",
                stock.name,
                traced.join(", ")
            );
        };
        references.push(reference);
    }
    if names.is_empty() {
        references.extend(reference::ALL);
    }

    for (index, reference) in references.into_iter().enumerate() {
        if index > 0 {
            println!();
        }
        let stock = find_stock(reference.stock)?;
        let report = validate::validate(stock, reference);
        print_validation(stock, reference, &report, detail);
    }
    Ok(())
}

/// Fits the emulsions `name` uses to every stock that shares them and has
/// traced curves, and prints them as Rust source.
fn fit_structure(name: &str) -> Result<()> {
    let wanted = find_stock(name)?;
    let Some(sheet) = datasheets::ALL.iter().find(|sheet| sheet.name == wanted.name) else {
        bail!("{} has no datasheet", wanted.name);
    };
    let calibrations = calibrated::all();
    let traced: Vec<fit::Traced> = datasheets::ALL
        .iter()
        .filter(|other| other.structure == sheet.structure)
        .filter_map(|other| {
            let reference = reference::for_stock(other.name)?;
            let start = calibrations
                .iter()
                .find(|calibration| calibration.stock == other.name)
                .cloned()
                .unwrap_or_else(|| stock::Calibration::unfitted(other));
            Some(fit::Traced {
                sheet: other,
                reference,
                start,
            })
        })
        .collect();
    if traced.is_empty() {
        bail!(
            "no stock that shares {}'s emulsions has reference curves; the stocks that have them are {}",
            sheet.name,
            reference::ALL.iter().map(|reference| reference.stock).collect::<Vec<_>>().join(", ")
        );
    }
    let names: Vec<&str> = traced.iter().map(|traced| traced.sheet.name).collect();
    eprintln!("fitting to {}", names.join(", "));

    let fitted = fit::fit(&traced, sheet.structure, |error| eprintln!("  RMS density error {error:.4}"));
    for ((name, before), after) in names.iter().zip(&fitted.error_before).zip(&fitted.error_after) {
        eprintln!("{name:<15} RMS density error {before:.3} before, {after:.3} after");
    }
    print!("{}", fit::source(&fitted.structure));
    Ok(())
}

/// Width of the first column of the scoreboard's tables.
const SCORE_LABEL_WIDTH: usize = 34;

fn print_validation(
    stock: &stock::Stock,
    reference: &reference::Reference,
    report: &validate::Report,
    detail: bool,
) {
    let width = SCORE_LABEL_WIDTH;
    let layer_name = |layer: usize| {
        let name = stock.layers[layer].name;
        name.split(' ').next().unwrap_or(name)
    };

    println!("{}, against {}", stock.name, reference.sheet);
    println!("  0 stops is a metered middle grey: 8.125 lux-seconds over the exposure index");

    println!();
    let mut heading = format!(
        "  {:<width$}{:>9}  {:<22}{:<26}",
        "characteristic curve", "RMS error", "worst error", "at the best exposure"
    );
    if stock.kind == stock::Kind::BlackAndWhite {
        heading.push_str("G-bar: sheet  model");
    }
    println!("{}", heading.trim_end());
    for development in &report.developments {
        for (layer, curve) in development.layers.iter().enumerate() {
            let label = match development.minutes {
                Some(minutes) => format!("{minutes} minutes (model time {:.2})", development.model_time),
                None => layer_name(layer).to_string(),
            };
            let errors = curve.points.iter().map(|score| score.density.error());
            let worst = curve
                .points
                .iter()
                .max_by(|a, b| a.density.error().abs().total_cmp(&b.density.error().abs()))
                .expect("a curve has points");
            let worst = format!("{:+.2} at {:+.2} stops", worst.density.error(), worst.stops);
            let best = format!(
                "{:.3} given {:+.2} stops",
                curve.best_fit.rms_error, curve.best_fit.shift_stops
            );
            let mut row = format!(
                "    {label:<width$}{:>7.3}  {worst:<22}{best:<26}",
                validate::rms(errors),
                width = width - 2
            );
            if let Some(gradient) = development.average_gradient {
                row.push_str(&format!("{:>12.2}{:>7.2}", gradient.sheet, gradient.model));
            }
            println!("{}", row.trim_end());
        }
    }
    if detail {
        for development in &report.developments {
            for (layer, curve) in development.layers.iter().enumerate() {
                println!();
                match development.minutes {
                    Some(minutes) => println!("    {minutes} minutes, density above unexposed film"),
                    None => println!("    {}, density above unexposed film", layer_name(layer)),
                }
                println!("    {:>7}{:>9}{:>9}{:>9}", "stops", "sheet", "model", "error");
                for score in &curve.points {
                    println!(
                        "    {:>+7.2}{:>9.2}{:>9.2}{:>+9.2}",
                        score.stops,
                        score.density.sheet,
                        score.density.model,
                        score.density.error()
                    );
                }
            }
        }
    }

    if !report.granularity.is_empty() {
        println!();
        println!("  {:<width$}{:>10}  worst error", "granularity", "mean error");
    }
    for (layer, scores) in report.granularity.iter().enumerate() {
        // Where the model gets as dense as the sheet's film.
        let reached: Vec<(f32, validate::Compared)> = scores
            .iter()
            .filter_map(|score| {
                let model = score.model?;
                let rms = validate::Compared {
                    sheet: score.sheet,
                    model,
                };
                Some((score.net_density, rms))
            })
            .collect();
        let mean = reached
            .iter()
            .map(|(_, rms)| rms.relative_error().abs())
            .sum::<f32>()
            / reached.len() as f32;
        let (worst_density, worst) = reached
            .iter()
            .max_by(|(_, a), (_, b)| a.relative_error().abs().total_cmp(&b.relative_error().abs()))
            .expect("the model reaches some of the sheet's densities");
        print!(
            "    {:<width$}{:>7.0}%  {:+.0}% at density {:.2}",
            layer_name(layer),
            100.0 * mean,
            100.0 * worst.relative_error(),
            worst_density,
            width = width - 2
        );
        let beyond = scores.len() - reached.len();
        if beyond > 0 {
            print!("; {beyond} of {} densities are beyond the model", scores.len());
        }
        println!();
    }
    if detail {
        for (layer, scores) in report.granularity.iter().enumerate() {
            println!();
            println!("    {}, RMS granularity x 1000", layer_name(layer));
            println!("    {:>7}{:>9}{:>9}{:>9}", "density", "sheet", "model", "error");
            for score in scores {
                print!("    {:>7.2}{:>9.1}", score.net_density, score.sheet);
                match score.model {
                    Some(model) => println!("{model:>9.1}{:>+8.0}%", 100.0 * (model / score.sheet - 1.0)),
                    None => println!("{:>9}", "-"),
                }
            }
        }
    }

    println!();
    println!("  {:<width$}{:>10}  worst error", "sharpness (MTF)", "mean error");
    for (layer, scores) in report.sharpness.iter().enumerate() {
        let mean = scores
            .iter()
            .map(|score| score.percent.error().abs())
            .sum::<f32>()
            / scores.len() as f32;
        let worst = scores
            .iter()
            .max_by(|a, b| a.percent.error().abs().total_cmp(&b.percent.error().abs()))
            .expect("a sharpness curve has points");
        println!(
            "    {:<width$}{:>8.1}  {:+.0} at {} cycles/mm",
            layer_name(layer),
            mean,
            worst.percent.error(),
            worst.cycles_per_mm,
            width = width - 2
        );
    }
    if detail {
        for (layer, scores) in report.sharpness.iter().enumerate() {
            println!();
            println!("    {}, response in percent", layer_name(layer));
            println!("    {:>9}{:>9}{:>9}{:>9}", "cycles/mm", "sheet", "model", "error");
            for score in scores {
                println!(
                    "    {:>9}{:>9.0}{:>9.0}{:>+9.0}",
                    score.cycles_per_mm,
                    score.percent.sheet,
                    score.percent.model,
                    score.percent.error()
                );
            }
        }
    }
}
