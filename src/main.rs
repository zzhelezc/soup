mod calibrate;
mod calibrated;
mod datasheets;
mod decode;
mod develop;
mod film;
mod gpu;
mod microscope;
mod optics;
mod print;
mod protobuf;
mod spectral;
mod stock;

use std::path::{Path, PathBuf};
use std::time::Instant;

use anyhow::{Context, Result, bail};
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
    /// Develop photographs and save the prints.
    Develop {
        /// RAW files (DNG, ProRAW, ARW, NEF, CR3 and the rest), or any image
        /// macOS can open. Several files develop as a roll: one process, the
        /// networks loaded once, and each frame with its own crystals.
        #[arg(required = true)]
        inputs: Vec<PathBuf>,
        /// Where to save the print: a .jpg, .png or .tif file (16-bit for the
        /// last two), or, for several inputs, a directory. Defaults to each
        /// input's name with the stock appended, beside the input.
        #[arg(short, long)]
        output: Option<PathBuf>,
        /// Also save the negative, as it looks on a light table, as a 16-bit
        /// TIFF beside each print (`<print>-negative.tif`). It can be
        /// inverted in other software like a camera scan of real film.
        #[arg(long)]
        negative: bool,
        #[command(flatten)]
        film: FilmArgs,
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
    /// Long side of the film frame in millimetres: 36 for 35mm, 56 or more
    /// for medium format. Bigger frames show finer grain.
    #[arg(long, default_value_t = 36.0)]
    frame: f32,
    /// How many times brighter than the clip level clipped lights are taken
    /// to be. Only affects halation.
    #[arg(long, default_value_t = 4.0)]
    clip_boost: f32,
    /// How a colour negative becomes a picture: printed onto colour paper,
    /// or inverted by a lab scanner.
    #[arg(long = "print", value_enum, default_value_t = develop::Printing::Paper)]
    printing: develop::Printing,
    /// Stops of exposure added when printing.
    #[arg(long, default_value_t = 0.0, allow_negative_numbers = true)]
    print_exposure: f32,
    /// Contrast of the print, 1 for normal.
    #[arg(long, default_value_t = 1.0)]
    print_contrast: f32,
    /// Print at the exposure given, without the printer or scanner metering
    /// the negative and correcting the print the way a lab does.
    #[arg(long)]
    no_auto_print: bool,
    /// Where the halation and inhibition networks run.
    #[arg(long, value_enum, default_value_t = optics::Target::NeuralEngine)]
    optics: optics::Target,
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    match cli.command {
        Command::Develop {
            inputs,
            output,
            negative,
            film,
        } => {
            let negative = if negative { Negative::Save } else { Negative::Skip };
            develop_roll(&inputs, output.as_deref(), negative, &film)?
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
            write_image(&output, picture.width, picture.height, &picture.pixels)?;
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
        Command::Curve { stock, push } => {
            let stock = find_stock(&stock)?;
            print_curve(stock, push);
        }
    }
    Ok(())
}

/// Develops every input in turn, saving each print as it finishes. A frame
/// that fails is reported and skipped, so one bad file doesn't lose the
/// rest of the roll.
/// Whether to render and save the negative as well as the print.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Negative {
    Save,
    Skip,
}

fn develop_roll(
    inputs: &[PathBuf],
    output: Option<&Path>,
    negative: Negative,
    film: &FilmArgs,
) -> Result<()> {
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

    let mut failed = 0;
    for (index, input) in inputs.iter().enumerate() {
        // Consecutive seeds give unrelated crystals, because every stream
        // starts by hashing the seed.
        let seed = first_seed.wrapping_add(index as u32);
        let path = match output {
            Some(directory) if several => directory.join(default_name(input, stock.name, "jpg")),
            Some(file) => file.to_owned(),
            None => input.with_file_name(default_name(input, stock.name, "jpg")),
        };
        let result = develop_file(&gpu, &mut models, input, stock, film, seed, negative).and_then(|frame| {
            let started = Instant::now();
            write_image(&path, frame.width, frame.height, &frame.image)?;
            let mut saved = vec![path.clone()];
            if let Some(pixels) = &frame.negative {
                let negative_path = negative_path(&path);
                write_image(&negative_path, frame.width, frame.height, pixels)?;
                saved.push(negative_path);
            }
            eprintln!("  save        {:>7.2} s", started.elapsed().as_secs_f32());
            Ok(saved)
        });
        match result {
            Ok(saved) => {
                for path in saved {
                    println!("{}", path.display());
                }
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
    Ok(())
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

    let settings = Settings {
        stock,
        exposure_stops: film.exposure,
        push_stops: film.push,
        seed,
        frame_long_mm: film.frame,
        clip_boost: film.clip_boost,
        print_stops: film.print_exposure,
        print_contrast: film.print_contrast,
        auto_print: !film.no_auto_print,
        printing: film.printing,
        negative: negative == Negative::Save,
    };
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
fn negative_path(print: &Path) -> PathBuf {
    let stem = print
        .file_stem()
        .map(|stem| stem.to_string_lossy())
        .unwrap_or_default();
    print.with_file_name(format!("{stem}-negative.tif"))
}

/// The input's file name with `suffix` appended, such as
/// `R0011448-sodium500t.jpg`.
fn default_name(input: &Path, suffix: &str, extension: &str) -> String {
    let stem = input
        .file_stem()
        .map(|stem| stem.to_string_lossy())
        .unwrap_or_default();
    format!("{stem}-{suffix}.{extension}")
}

/// Saves sRGB-encoded RGBA floats as 8-bit JPEG or 16-bit PNG or TIFF.
fn write_image(path: &Path, width: usize, height: usize, pixels: &[f32]) -> Result<()> {
    let extension = path
        .extension()
        .map(|extension| extension.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    let (width, height) = (width as u32, height as u32);
    let quantise = |value: f32, maximum: f32| (value.clamp(0.0, 1.0) * maximum).round();

    match extension.as_str() {
        "jpg" | "jpeg" => {
            let bytes: Vec<u8> = pixels
                .as_chunks::<4>()
                .0
                .iter()
                .flat_map(|&[red, green, blue, _alpha]| [red, green, blue])
                .map(|value| quantise(value, 255.0) as u8)
                .collect();
            let file = std::fs::File::create(path)
                .with_context(|| format!("could not create {}", path.display()))?;
            let mut encoder =
                image::codecs::jpeg::JpegEncoder::new_with_quality(std::io::BufWriter::new(file), 94);
            encoder
                .encode(&bytes, width, height, image::ExtendedColorType::Rgb8)
                .with_context(|| format!("could not write {}", path.display()))?;
        }
        "png" | "tif" | "tiff" => {
            let values: Vec<u16> = pixels
                .as_chunks::<4>()
                .0
                .iter()
                .flat_map(|&[red, green, blue, _alpha]| [red, green, blue])
                .map(|value| quantise(value, 65535.0) as u16)
                .collect();
            let buffer = image::ImageBuffer::<image::Rgb<u16>, _>::from_raw(width, height, values)
                .context("the image buffer does not match its size")?;
            buffer
                .save(path)
                .with_context(|| format!("could not write {}", path.display()))?;
        }
        _ => bail!("can't save {}: use .jpg, .png or .tif", path.display()),
    }
    Ok(())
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

fn print_curve(stock: &stock::Stock, push: f32) {
    let curves = film::Curves::measure(stock, film::development_time(push));
    let layers = stock.layer_count();

    println!(
        "{} developed {push:+} stops; density above an unexposed frame",
        stock.name
    );
    print!("{:>7}", "stops");
    for layer in &stock.layers {
        print!("  {:>8}", layer.name.split(' ').next().unwrap_or(layer.name));
    }
    println!();

    for step in (0..film::CURVE_STEPS).step_by(4) {
        let stops = film::CURVE_LOWEST_STOP + step as f32 * film::CURVE_STEP_STOPS;
        print!("{stops:>+7.1}");
        for curve in &curves.flat {
            let fog = curve[0];
            print!("  {:>8.3}", curve[step] - fog);
        }
        println!();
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
