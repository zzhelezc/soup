//! Develops the editor's previews and prints on a thread of its own, so the
//! window keeps responding while a slider moves.
//!
//! The thread owns everything developing needs: the GPU, the Neural Engine's
//! models and the decoded photo, or for a clip, the frame on screen. The window sends it jobs and collects what
//! it finished. Previews that pile up while it works are skipped, all but the
//! newest; saves are never skipped.
//!
//! A preview can also be asked for at full size, for looking closely: the
//! photo is developed at its own size, as Save develops it, so the grain is
//! the print's own rather than averaged into the preview's coarser pixels.

use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};

use super::look::{self, Histogram};
use crate::appearance::{self, Lut, PrintRoom, Screen, Surround};
use crate::crop::{self, Crop};
use crate::decode::{self, Scene, White};
use crate::develop::{self, Developed, Printing, Report, Settings};
use crate::gpu::Gpu;
use crate::image_file::{self, ColourSpace};
use crate::optics::{self, Models};
use crate::spectral;
use crate::video::{self, Clip, Log, gate};
use crate::view::{self, LinearImage, MAT_REFLECTANCE};

/// Longer side of the preview, in pixels.
const PREVIEW_PIXELS: usize = 1600;

/// The gap between the photo and the print when they are side by side, as a
/// fraction of the photo's shorter side.
const COMPARE_GAP: f32 = 0.04;

/// Converts linear sRGB to linear Display P3. Both have D65 white.
const LINEAR_SRGB_TO_LINEAR_P3: [[f32; 3]; 3] = [
    [0.822_462, 0.177_538, 0.0],
    [0.033_194, 0.966_806, 0.0],
    [0.017_083, 0.072_397, 0.910_520],
];

/// A thread that develops one photo or clip.
pub(super) struct Worker {
    /// None only while the worker is dropped, which closes it so the thread
    /// ends.
    jobs: Option<Sender<Job>>,
    finished: Receiver<Finished>,
    thread: Option<JoinHandle<()>>,
}

/// What the worker found when it first read the photo.
pub(super) struct Opened {
    /// Width over height.
    pub(super) aspect: f64,
    pub(super) raw: bool,
    /// What the clip is, if the photo is a clip.
    pub(super) clip: Option<ClipInfo>,
}

/// What the window needs to know about a clip.
pub(super) struct ClipInfo {
    pub(super) frames: u64,
    pub(super) frame_rate: f64,
    /// Its log format, or its curve if it isn't log, as the status line
    /// names it.
    pub(super) footage: String,
}

/// A preview to develop.
pub(super) struct Preview {
    /// Counts up with each preview asked for, so the window can tell when
    /// the newest has arrived.
    pub(super) number: u64,
    /// One edit, or two to show side by side, the left first.
    pub(super) edits: Vec<Edit>,
    /// The index in `edits` of the edit the status line describes.
    pub(super) selected: usize,
    /// For a clip, the time of the frame to show, in seconds from the
    /// start.
    pub(super) at: f64,
    pub(super) look: Look,
    pub(super) scale: Scale,
}

/// How big a preview is developed.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Scale {
    /// From the photo scaled down to `PREVIEW_PIXELS` on its longer side.
    Preview,
    /// From the photo at its own size, or a clip's frame at the size a
    /// render develops it.
    Full,
}

/// One way of developing the photo.
#[derive(Clone)]
pub(super) struct Edit {
    /// Changes whenever the settings or white balance change, so the worker
    /// can tell when it has developed this edit already.
    pub(super) version: u64,
    /// The develop settings. Previews are always Display P3. Each frame of
    /// a clip adds its number to the seed, as a render does.
    pub(super) settings: Settings,
    pub(super) white: White,
}

/// How a preview is shown.
pub(super) struct Look {
    pub(super) showing: Showing,
    /// The screen the window is on, if it is on one.
    pub(super) screen: Option<ScreenLight>,
    pub(super) lux: Option<f32>,
    pub(super) surround: Surround,
}

/// The preview options in the window.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) struct Showing {
    pub(super) picture: Picture,
    /// A paper print as it looks on paper, matched to the screen, rather
    /// than as its file will hold it.
    pub(super) on_paper: bool,
    /// A border of unprinted paper around a print shown as on paper.
    pub(super) border: bool,
    /// The photo as decoded, before the film, on the left of a single
    /// edit.
    pub(super) photo_beside: bool,
}

/// Which of the film's pictures the preview shows.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Picture {
    Print,
    /// The developed negative on a light table, as `--negative` saves it.
    Negative,
}

/// What the window knows about its screen.
pub(super) struct ScreenLight {
    /// In cd/m².
    pub(super) white_luminance: f32,
    pub(super) headroom: f32,
    /// The screen as the status line names it.
    pub(super) description: String,
}

/// A print to develop at full size and save.
pub(super) struct Save {
    /// The develop settings, the negative included if it is to be saved.
    pub(super) settings: Settings,
    pub(super) white: White,
    pub(super) path: PathBuf,
}

enum Job {
    Preview(Preview),
    Save(Save),
}

pub(super) enum Finished {
    Preview {
        number: u64,
        scale: Scale,
        shown: Result<Shown>,
    },
    Save {
        /// The paths saved, the print's first, or why not.
        saved: Result<Vec<PathBuf>>,
        took: Duration,
    },
}

/// A developed preview, ready to show.
pub(super) struct Shown {
    /// One picture for each edit, in the same order.
    pub(super) pictures: Vec<LinearImage>,
    /// The mat around it, in linear Display P3.
    pub(super) mat: [f32; 3],
    /// What the status line says about it.
    pub(super) status: String,
    pub(super) raw: bool,
    /// How many pixels of the full-size picture each of the pictures'
    /// pixels stands for along a side: 1 at full size.
    pub(super) pixel_scale: f64,
    /// The levels of the selected edit's print, cropped, as its file holds
    /// them.
    pub(super) histogram: Box<Histogram>,
}

impl Worker {
    /// Starts a thread for the photo or clip at `input`, and waits for it
    /// to read it, so a file soup can't read is an error here. `log` says
    /// how a clip encodes the scene.
    pub(super) fn start(
        input: PathBuf,
        log: Log,
        white: White,
        film_kelvin: f32,
        optics: optics::Target,
    ) -> Result<(Worker, Opened)> {
        let (jobs, jobs_received) = mpsc::channel();
        let (finished_sender, finished) = mpsc::channel();
        let (opened_sender, opened) = mpsc::channel();
        let thread = std::thread::Builder::new()
            .name("soup developer".to_owned())
            .spawn(move || {
                let mut developer = match Developer::open(input, log, white, film_kelvin, optics) {
                    Ok((developer, opened)) => {
                        let _ = opened_sender.send(Ok(opened));
                        developer
                    }
                    Err(error) => {
                        let _ = opened_sender.send(Err(error));
                        return;
                    }
                };
                developer.run(&jobs_received, &finished_sender);
            })
            .context("could not start a thread to develop on")?;
        let opened = opened.recv().context("the developing thread stopped")??;
        let worker = Worker {
            jobs: Some(jobs),
            finished,
            thread: Some(thread),
        };
        Ok((worker, opened))
    }

    pub(super) fn preview(&self, preview: Preview) {
        self.send(Job::Preview(preview));
    }

    pub(super) fn save(&self, save: Save) {
        self.send(Job::Save(save));
    }

    fn send(&self, job: Job) {
        // The thread only stops once the worker is dropped, unless it
        // panicked, and then there is nobody to send to.
        if let Some(jobs) = &self.jobs {
            let _ = jobs.send(job);
        }
    }

    /// The next thing the thread finished, if there is one.
    pub(super) fn finished(&self) -> Option<Finished> {
        self.finished.try_recv().ok()
    }
}

impl Drop for Worker {
    /// Ends the thread once it has finished its current job, so a save
    /// isn't cut short and the photo isn't deleted while it is being read.
    fn drop(&mut self) {
        drop(self.jobs.take());
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// Everything the thread develops with.
struct Developer {
    gpu: Gpu,
    models: Models,
    previews: Previews,
    /// The last screen matching table built, with what it was built for.
    lut: Option<(LutFor, Lut)>,
    /// The edits of the last preview, developed, at either scale.
    developed: Vec<(DevelopedFor, Scale, Rc<Frame>)>,
}

/// A developed frame, without the fields it was developed from, which are
/// larger than the print and which previews don't need.
struct Frame {
    width: usize,
    height: usize,
    /// The print, RGBA encoded with the sRGB curve, row by row.
    image: Vec<f32>,
    colour: ColourSpace,
    printed: Printing,
    negative: Option<Vec<f32>>,
    report: Report,
}

impl Frame {
    fn new(developed: Developed) -> Frame {
        let Developed {
            width,
            height,
            image,
            colour,
            printed,
            negative,
            report,
            pitch_um: _,
            fields: _,
        } = developed;
        Frame {
            width,
            height,
            image,
            colour,
            printed,
            negative,
            report,
        }
    }
}

#[derive(PartialEq, Clone, Copy)]
struct DevelopedFor {
    version: u64,
    /// Whether the negative was developed too.
    negative: bool,
    /// The number of the clip's frame, or 0 for a photo.
    frame: u64,
}

#[derive(PartialEq)]
struct LutFor {
    illuminance: f32,
    white_luminance: f32,
    headroom: f32,
    surround: Surround,
}

impl Developer {
    fn open(
        input: PathBuf,
        log: Log,
        white: White,
        film_kelvin: f32,
        optics: optics::Target,
    ) -> Result<(Developer, Opened)> {
        let mut previews = Previews::new(input, log)?;
        let (scene, _) = previews.scene(white, film_kelvin, 0.0)?;
        let opened = Opened {
            aspect: scene.width as f64 / scene.height as f64,
            raw: previews.raw,
            clip: previews.clip.as_ref().map(|clip| ClipInfo {
                frames: clip.frames,
                frame_rate: clip.frame_rate,
                footage: clip.footage.describe(),
            }),
        };
        let developer = Developer {
            gpu: Gpu::open()?,
            models: Models::new(optics),
            previews,
            lut: None,
            developed: Vec::new(),
        };
        Ok((developer, opened))
    }

    /// Does jobs until the window closes.
    fn run(&mut self, jobs: &Receiver<Job>, finished: &Sender<Finished>) {
        while let Ok(first) = jobs.recv() {
            // Saves are all done, in order; of the previews waiting, only the
            // newest of each scale.
            let mut newest = None;
            let mut newest_full = None;
            for job in std::iter::once(first).chain(jobs.try_iter()) {
                match job {
                    Job::Save(save) => {
                        if finished.send(self.save(save)).is_err() {
                            return;
                        }
                    }
                    Job::Preview(preview) => match preview.scale {
                        Scale::Preview => newest = Some(preview),
                        Scale::Full => newest_full = Some(preview),
                    },
                }
            }
            // A full-size preview asked for before the newest preview shows
            // settings that have changed since, and takes seconds.
            if let (Some(full), Some(preview)) = (&newest_full, &newest)
                && full.number < preview.number
            {
                newest_full = None;
            }
            for preview in [newest, newest_full].into_iter().flatten() {
                let shown = self.preview(&preview);
                let done = Finished::Preview {
                    number: preview.number,
                    scale: preview.scale,
                    shown,
                };
                if finished.send(done).is_err() {
                    return;
                }
            }
        }
    }

    fn preview(&mut self, preview: &Preview) -> Result<Shown> {
        let started = Instant::now();
        let showing = preview.look.showing;
        let negative = showing.picture == Picture::Negative;
        let frame_number = self.previews.frame_at(preview.at);
        let wanted: Vec<_> = preview
            .edits
            .iter()
            .map(|edit| DevelopedFor {
                version: edit.version,
                negative,
                frame: frame_number,
            })
            .collect();
        // Edits no longer shown are forgotten, at either scale.
        self.developed
            .retain(|(made_for, _, _)| wanted.contains(made_for));

        let mut pictures = Vec::new();
        let mut described = None;
        for (index, (edit, made_for)) in preview.edits.iter().zip(wanted).enumerate() {
            let frame = self.developed(edit, made_for, preview.scale, preview.at)?;
            let (picture, mat, how) = self.render(&frame, &preview.look, edit.settings.crop)?;
            pictures.push(picture);
            if index == preview.selected {
                described = Some((frame, mat, how));
            }
        }
        let (frame, mat, mut how) = described.context("the edit to describe is not among those shown")?;

        let selected = &preview.edits[preview.selected];
        let area = selected.settings.crop.area(frame.width, frame.height);
        let histogram = Box::new(look::histogram(&crop::cut(&frame.image, frame.width, area)));
        let pixel_scale = match preview.scale {
            Scale::Full => 1.0,
            Scale::Preview => {
                let full = self.previews.full_longest(&selected.settings);
                full as f64 / frame.width.max(frame.height) as f64
            }
        };
        if showing.photo_beside && preview.edits.len() == 1 {
            let (scene, _) = self.scene(selected, preview.scale, preview.at)?;
            pictures = vec![side_by_side(&original(&scene), &pictures[0], mat)];
            how = format!("the photo on the left · {how}");
        }
        if preview.scale == Scale::Full {
            how = format!("{how} · at full size");
        }

        let report = &frame.report;
        let mut status = format!(
            "{} · metered {:+.1} stops from grey, print {:+.1} · {how} · {:.2} s",
            preview.edits[preview.selected].settings.stock.name,
            report.metered_stops,
            report.print_correction_stops,
            started.elapsed().as_secs_f32(),
        );
        match &self.previews.clip {
            Some(clip) => status.push_str(&format!(" · frame {} of {}", frame_number + 1, clip.frames)),
            None if !self.previews.raw => {
                status.push_str(" · not a RAW file, so it keeps its own white balance")
            }
            None => {}
        }
        Ok(Shown {
            pictures,
            mat,
            status,
            raw: self.previews.raw,
            pixel_scale,
            histogram,
        })
    }

    /// `edit` developed at `scale`, in Display P3, with its negative if
    /// `made_for` asks; for a clip, the frame at `at` seconds. It is
    /// developed again only when it changes. It is not cropped.
    fn developed(&mut self, edit: &Edit, made_for: DevelopedFor, scale: Scale, at: f64) -> Result<Rc<Frame>> {
        let kept = self
            .developed
            .iter()
            .find(|(made, kept_scale, _)| *made == made_for && *kept_scale == scale);
        if let Some((_, _, frame)) = kept {
            return Ok(frame.clone());
        }
        let mut settings = edit.settings.clone();
        settings.paper_colour = ColourSpace::DisplayP3;
        settings.negative = made_for.negative;
        let (scene, frame) = self.scene(edit, scale, at)?;
        // A photo is frame 0 of a clip that doesn't weave or flicker.
        let frame_settings = gate::frame_settings(&settings, frame);
        let mut developed = develop::develop(&self.gpu, &mut self.models, &scene, &frame_settings)?;
        let offset = gate::weave(&settings, frame, developed.width, developed.height);
        if offset != (gate::Offset { x: 0.0, y: 0.0 }) {
            let size = gate::Size {
                width: developed.width,
                height: developed.height,
            };
            developed.image = gate::projected(&developed.image, size, size, offset);
        }
        let frame = Rc::new(Frame::new(developed));
        self.developed.push((made_for, scale, frame.clone()));
        Ok(frame)
    }

    /// The photo, or the clip's frame at `at` seconds, at `scale`, decoded
    /// with `edit`'s white balance, with the frame's number (0 for a
    /// photo).
    fn scene(&mut self, edit: &Edit, scale: Scale, at: f64) -> Result<(Rc<Scene>, u64)> {
        let kelvin = edit.settings.stock.balance_kelvin;
        match scale {
            Scale::Preview => self.previews.scene(edit.white, kelvin, at),
            Scale::Full => self.previews.full_scene(edit.white, kelvin, at, &edit.settings),
        }
    }

    /// The picture `look` asks for from a developed frame, cut to `crop`,
    /// with the mat to put around it and how the status line describes it.
    fn render(&mut self, frame: &Frame, look: &Look, crop: Crop) -> Result<(LinearImage, [f32; 3], String)> {
        let area = crop.area(frame.width, frame.height);
        if look.showing.picture == Picture::Negative {
            let negative = frame
                .negative
                .as_ref()
                .context("the negative was not developed")?;
            let negative = crop::cut(negative, frame.width, area);
            let image = encoded_srgb(&negative, area.width, area.height);
            return Ok((
                image,
                [MAT_REFLECTANCE; 3],
                "the negative on a light table".to_owned(),
            ));
        }
        let print = crop::cut(&frame.image, frame.width, area);
        let rendered = match (&look.screen, frame.printed, look.showing.on_paper) {
            (Some(screen), Printing::Paper, true) => {
                let illuminance = look.lux.unwrap_or(appearance::PRINT_ILLUMINANCE);
                let lut = self.lut(LutFor {
                    illuminance,
                    white_luminance: screen.white_luminance,
                    headroom: screen.headroom,
                    surround: look.surround,
                });
                let print = view::on_paper(&print, area.width, area.height, lut, look.showing.border);
                let mat = lut.apply([view::srgb_encode(MAT_REFLECTANCE); 3]);
                let how = format!("as on paper under {illuminance:.0} lux, {}", screen.description);
                (print, mat, how)
            }
            _ => (
                as_file(&print, area.width, area.height, frame.colour),
                [MAT_REFLECTANCE; 3],
                "as the file will hold it".to_owned(),
            ),
        };
        Ok(rendered)
    }

    /// The table for matching prints to the screen, built again only when
    /// the light or the screen changes.
    fn lut(&mut self, wanted: LutFor) -> &Lut {
        let built = self.lut.take().filter(|(built_for, _)| *built_for == wanted);
        let (_, lut) = self.lut.insert(built.unwrap_or_else(|| {
            let room = PrintRoom {
                illuminance: wanted.illuminance,
            };
            let screen = Screen {
                white_luminance: wanted.white_luminance,
                headroom: wanted.headroom,
                surround: wanted.surround,
            };
            let lut = Lut::print_to_screen(&room, &screen);
            (wanted, lut)
        }));
        lut
    }

    fn save(&mut self, save: Save) -> Finished {
        let started = Instant::now();
        let stock = save.settings.stock;
        let saved = decode::load(&self.previews.input, save.white, stock.balance_kelvin)
            .and_then(|scene| develop::develop(&self.gpu, &mut self.models, &scene, &save.settings))
            .and_then(|frame| image_file::save_print(&save.path, &frame, stock, save.settings.crop));
        Finished::Save {
            saved,
            took: started.elapsed(),
        }
    }
}

/// A developed print, RGBA encoded with the sRGB curve in `colour`, as its
/// file will hold it, in linear Display P3.
fn as_file(print: &[f32], width: usize, height: usize, colour: ColourSpace) -> LinearImage {
    let mut pixels = Vec::with_capacity(print.len());
    for [red, green, blue, _] in print.as_chunks::<4>().0 {
        let linear = [red, green, blue].map(|&encoded| appearance::srgb_decode(encoded as f64) as f32);
        let p3 = match colour {
            ColourSpace::DisplayP3 => linear,
            ColourSpace::Srgb => spectral::multiply(&LINEAR_SRGB_TO_LINEAR_P3, linear),
        };
        pixels.extend_from_slice(&[p3[0], p3[1], p3[2], 1.0]);
    }
    LinearImage {
        pixels,
        width,
        height,
    }
}

/// An image encoded with the sRGB curve in sRGB, such as a negative, in
/// linear Display P3.
fn encoded_srgb(encoded: &[f32], width: usize, height: usize) -> LinearImage {
    let mut pixels = Vec::with_capacity(encoded.len());
    for [red, green, blue, _] in encoded.as_chunks::<4>().0 {
        let linear = [red, green, blue].map(|&encoded| appearance::srgb_decode(encoded as f64) as f32);
        let p3 = spectral::multiply(&LINEAR_SRGB_TO_LINEAR_P3, linear);
        pixels.extend_from_slice(&[p3[0], p3[1], p3[2], 1.0]);
    }
    LinearImage {
        pixels,
        width,
        height,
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
/// been decoded with, or the clip's frame on screen.
struct Previews {
    /// The file the photo is read from.
    input: PathBuf,
    /// The clip, if the file is one.
    clip: Option<Clip>,
    /// Keyed by the colour temperature of the film's white balance in
    /// kelvin, or None for the white balance the photo was shot with, and
    /// by the number of the clip's frame.
    scenes: HashMap<(Option<u32>, u64), Rc<Scene>>,
    /// Whether the photo is a RAW file, as the first decode found.
    raw: bool,
    /// The longer side of the photo as decoded at its own size, in pixels.
    /// A clip's frames are as long as the clip is wide or high.
    longest: usize,
}

impl Previews {
    fn new(input: PathBuf, log: Log) -> Result<Previews> {
        let clip = if video::is_video(&input) {
            Some(Clip::open(&input, log)?)
        } else {
            None
        };
        Ok(Previews {
            raw: clip.is_none(),
            longest: clip.as_ref().map_or(0, |clip| clip.width.max(clip.height)),
            input,
            clip,
            scenes: HashMap::new(),
        })
    }

    /// The number of the clip's frame at `at` seconds, or 0 for a photo.
    fn frame_at(&self, at: f64) -> u64 {
        self.clip.as_ref().map_or(0, |clip| clip.index_at_seconds(at))
    }

    /// The photo at preview size, or the clip's frame at `at` seconds,
    /// with the frame's number (0 for a photo).
    fn scene(&mut self, white: White, film_kelvin: f32, at: f64) -> Result<(Rc<Scene>, u64)> {
        let frame = self.frame_at(at);
        // Only a RAW file's white balance can still change, so any other
        // file is decoded once.
        let white_key = match (self.raw, white) {
            (true, White::Film) => Some(film_kelvin.round() as u32),
            _ => None,
        };
        if let Some(scene) = self.scenes.get(&(white_key, frame)) {
            return Ok((scene.clone(), frame));
        }
        let full = match &self.clip {
            Some(clip) => {
                // Only the frame on screen is kept: a clip has too many to
                // keep them all.
                self.scenes.clear();
                clip.frame_at(at)?.scene
            }
            None => decode::load(&self.input, white, film_kelvin)?,
        };
        self.raw = full.raw;
        self.longest = full.width.max(full.height);
        // A file that turns out not to be RAW keeps its own white balance,
        // whichever was asked for.
        let white_key = if full.raw { white_key } else { None };
        let scene = Rc::new(full.downsampled(PREVIEW_PIXELS));
        self.scenes.insert((white_key, frame), scene.clone());
        Ok((scene, frame))
    }

    /// The photo at its own size, or the clip's frame at `at` seconds at
    /// the size a render develops it with `settings`, with the frame's
    /// number (0 for a photo). Neither is kept: they are large, and
    /// developing them takes longer than decoding them again.
    fn full_scene(
        &mut self,
        white: White,
        film_kelvin: f32,
        at: f64,
        settings: &Settings,
    ) -> Result<(Rc<Scene>, u64)> {
        let frame = self.frame_at(at);
        let scene = match &self.clip {
            Some(clip) => {
                let scene = clip.frame_at(at)?.scene;
                let longest = video::developed_longest(clip, settings);
                if longest < scene.width.max(scene.height) {
                    scene.downsampled(longest)
                } else {
                    scene
                }
            }
            None => decode::load(&self.input, white, film_kelvin)?,
        };
        Ok((Rc::new(scene), frame))
    }

    /// The longer side, in pixels, of the photo or clip's frame as a
    /// full-size preview develops it with `settings`.
    fn full_longest(&self, settings: &Settings) -> usize {
        match &self.clip {
            Some(clip) => video::developed_longest(clip, settings),
            None => self.longest,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stock;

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

    /// Writes a small test photo into a folder of its own, and returns the
    /// folder and the photo.
    fn test_photo(name: &str, width: usize, height: usize) -> (PathBuf, PathBuf) {
        let folder = std::env::temp_dir().join(format!("soup-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let photo = folder.join("photo.tif");
        let pixels: Vec<f32> = (0..width * height)
            .flat_map(|index| {
                let x = (index % width) as f32 / width as f32;
                [x, 0.5, 1.0 - x, 1.0]
            })
            .collect();
        image_file::write(&photo, width, height, &pixels, ColourSpace::Srgb, None).unwrap();
        (folder, photo)
    }

    fn test_settings() -> Settings {
        Settings {
            stock: stock::by_name("portra400").unwrap(),
            exposure_stops: 0.0,
            push_stops: 0.0,
            seed: 1,
            frame_long_mm: 36.0,
            clip_boost: 4.0,
            print_stops: 0.0,
            print_contrast: 1.0,
            warmth: 0.0,
            tint: 0.0,
            auto_print: true,
            printing: Printing::Paper,
            paper_colour: ColourSpace::DisplayP3,
            negative: false,
            weave: 0.0,
            flicker: 0.0,
            crop: crop::WHOLE,
        }
    }

    fn test_look(picture: Picture, photo_beside: bool) -> Look {
        Look {
            showing: Showing {
                picture,
                on_paper: false,
                border: true,
                photo_beside,
            },
            screen: None,
            lux: None,
            surround: Surround::Dim,
        }
    }

    #[test]
    fn the_worker_develops_the_newest_preview_and_every_save() {
        let (width, height) = (96, 64);
        let (folder, photo) = test_photo("worker-test", width, height);
        let settings = test_settings();
        let (worker, opened) = Worker::start(
            photo.clone(),
            Log::Auto,
            White::Film,
            settings.stock.balance_kelvin,
            optics::Target::Cpu,
        )
        .unwrap();
        assert!(!opened.raw);
        assert!((opened.aspect - 1.5).abs() < 1e-9);

        for number in 1..=3 {
            worker.preview(Preview {
                number,
                edits: vec![Edit {
                    version: 1,
                    settings: settings.clone(),
                    white: White::Film,
                }],
                selected: 0,
                at: 0.0,
                look: test_look(Picture::Print, true),
                scale: Scale::Preview,
            });
        }
        let print = folder.join("print.jpg");
        worker.save(Save {
            settings: settings.clone(),
            white: White::Film,
            path: print.clone(),
        });

        let mut previews = Vec::new();
        let mut saves = Vec::new();
        while previews.last() != Some(&3) || saves.is_empty() {
            match worker.finished.recv_timeout(Duration::from_secs(60)).unwrap() {
                Finished::Preview { number, shown, .. } => {
                    let shown = shown.unwrap();
                    // The photo and the print, side by side.
                    assert_eq!(shown.pictures.len(), 1);
                    assert!(shown.pictures[0].width > 2 * width);
                    previews.push(number);
                }
                Finished::Save { saved, .. } => saves.push(saved.unwrap()),
            }
        }
        assert_eq!(saves, [vec![print.clone()]]);
        assert!(print.is_file());
        assert_eq!(previews.last(), Some(&3), "the newest preview always comes");

        drop(worker);
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn the_worker_previews_the_frame_asked_for() {
        let (folder, clip) = video::tests::test_clip("worker-clip-test", 3);
        let settings = test_settings();
        let (worker, opened) = Worker::start(
            clip,
            Log::Auto,
            White::Film,
            settings.stock.balance_kelvin,
            optics::Target::Cpu,
        )
        .unwrap();
        let info = opened.clip.expect("a clip opens as one");
        assert_eq!(info.frames, 3);
        assert!(!opened.raw);

        worker.preview(Preview {
            number: 1,
            edits: vec![Edit {
                version: 1,
                settings,
                white: White::Film,
            }],
            selected: 0,
            at: 2.0 / info.frame_rate,
            look: test_look(Picture::Print, false),
            scale: Scale::Preview,
        });
        let Finished::Preview { shown, .. } = worker.finished.recv_timeout(Duration::from_secs(60)).unwrap()
        else {
            panic!("a save finished, but none was asked for");
        };
        let shown = shown.unwrap();
        assert!(shown.status.contains("frame 3 of 3"), "{}", shown.status);

        drop(worker);
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn two_edits_are_developed_side_by_side() {
        let (width, height) = (96, 64);
        let (folder, photo) = test_photo("compare-test", width, height);
        let settings = test_settings();
        let (worker, _) = Worker::start(
            photo,
            Log::Auto,
            White::Film,
            settings.stock.balance_kelvin,
            optics::Target::Cpu,
        )
        .unwrap();
        let mut brighter = settings.clone();
        brighter.exposure_stops = 2.0;
        let edits = vec![
            Edit {
                version: 1,
                settings,
                white: White::Film,
            },
            Edit {
                version: 2,
                settings: brighter,
                white: White::Film,
            },
        ];
        worker.preview(Preview {
            number: 1,
            edits,
            selected: 1,
            at: 0.0,
            look: test_look(Picture::Negative, true),
            scale: Scale::Preview,
        });

        let Finished::Preview { shown, .. } = worker.finished.recv_timeout(Duration::from_secs(60)).unwrap()
        else {
            panic!("a save finished, but none was asked for");
        };
        let shown = shown.unwrap();
        assert!(shown.status.contains("negative"), "{}", shown.status);
        // One picture for each edit, without the photo, which goes only
        // beside a single edit.
        let [left, right] = &shown.pictures[..] else {
            panic!("{} pictures for two edits", shown.pictures.len());
        };
        assert_eq!((left.width, right.width), (width, width));
        // Two stops more light make the right negative denser, so less light
        // comes through it.
        let middle_green = |picture: &LinearImage| picture.pixels[((height / 2) * width + width / 2) * 4 + 1];
        assert!(
            middle_green(right) < middle_green(left),
            "the right {}, the left {}",
            middle_green(right),
            middle_green(left)
        );

        drop(worker);
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn previews_at_either_scale_are_cut_to_the_crop() {
        let (width, height) = (2400, 1600);
        let (folder, photo) = test_photo("worker-crop-test", width, height);
        let mut settings = test_settings();
        settings.crop = Crop::centred(1.0);
        let (worker, _) = Worker::start(
            photo,
            Log::Auto,
            White::Film,
            settings.stock.balance_kelvin,
            optics::Target::Cpu,
        )
        .unwrap();
        for (number, scale) in [(1, Scale::Preview), (2, Scale::Full)] {
            worker.preview(Preview {
                number,
                edits: vec![Edit {
                    version: 1,
                    settings: settings.clone(),
                    white: White::Film,
                }],
                selected: 0,
                at: 0.0,
                look: test_look(Picture::Print, false),
                scale,
            });
        }

        let mut shown = Vec::new();
        while shown.len() < 2 {
            let Finished::Preview {
                scale,
                shown: picture,
                ..
            } = worker.finished.recv_timeout(Duration::from_secs(120)).unwrap()
            else {
                panic!("a save finished, but none was asked for");
            };
            shown.push((scale, picture.unwrap()));
        }
        let [(Scale::Preview, preview), (Scale::Full, full)] = &shown[..] else {
            panic!(
                "the previews came as {:?}",
                shown.iter().map(|(scale, _)| scale).collect::<Vec<_>>()
            );
        };
        // The preview is the photo scaled down to 1600 pixels across, and
        // the square crop takes its whole height.
        let picture = &preview.pictures[0];
        assert_eq!((picture.width, picture.height), (1067, 1067));
        assert!(
            (preview.pixel_scale - 1.5).abs() < 1e-9,
            "{}",
            preview.pixel_scale
        );
        let picture = &full.pictures[0];
        assert_eq!((picture.width, picture.height), (height, height));
        assert_eq!(full.pixel_scale, 1.0);
        assert!(full.status.contains("at full size"), "{}", full.status);

        drop(worker);
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
