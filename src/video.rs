//! Developing video: each frame of a clip exposed on its own piece of film,
//! with its own crystals, and printed at one exposure for the whole clip.
//!
//! AVFoundation reads the clip and writes the result as ProRes 422 HQ in
//! Rec.709, with the clip's sound copied across unchanged. Log footage is
//! turned back into the scene's light with its camera's published curve and
//! primaries (see `footage`).

mod footage;
pub mod gate;

use std::borrow::Cow;
use std::ops::ControlFlow;
use std::path::{Path, PathBuf};
use std::ptr::NonNull;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2_av_foundation::{
    AVAssetReader, AVAssetReaderStatus, AVAssetReaderTrackOutput, AVAssetTrack, AVAssetWriter,
    AVAssetWriterInput, AVAssetWriterInputPixelBufferAdaptor, AVAssetWriterStatus, AVFileTypeQuickTimeMovie,
    AVMediaTypeAudio, AVMediaTypeVideo, AVURLAsset, AVVideoCodecKey, AVVideoCodecTypeAppleProRes422HQ,
    AVVideoColorPrimaries_ITU_R_709_2, AVVideoColorPrimariesKey, AVVideoColorPropertiesKey, AVVideoHeightKey,
    AVVideoTransferFunction_ITU_R_709_2, AVVideoTransferFunctionKey, AVVideoWidthKey,
    AVVideoYCbCrMatrix_ITU_R_709_2, AVVideoYCbCrMatrixKey,
};
use objc2_core_foundation::{CFBoolean, CFRetained, CFString, CGAffineTransform, Type};
use objc2_core_media::{
    CMFormatDescription, CMSampleBuffer, CMTime, CMTimeRange, kCMFormatDescriptionColorPrimaries_ITU_R_2020,
    kCMFormatDescriptionColorPrimaries_P3_D65, kCMFormatDescriptionExtension_ColorPrimaries,
    kCMFormatDescriptionExtension_FullRangeVideo, kCMFormatDescriptionExtension_LogTransferFunction,
    kCMFormatDescriptionExtension_TransferFunction, kCMFormatDescriptionExtension_YCbCrMatrix,
    kCMFormatDescriptionTransferFunction_ITU_R_2100_HLG, kCMFormatDescriptionYCbCrMatrix_ITU_R_601_4,
    kCMFormatDescriptionYCbCrMatrix_ITU_R_2020, kCMTimeZero,
};
use objc2_core_video::{
    CVAttachmentMode, CVPixelBuffer, CVPixelBufferGetBaseAddress, CVPixelBufferGetBaseAddressOfPlane,
    CVPixelBufferGetBytesPerRow, CVPixelBufferGetBytesPerRowOfPlane, CVPixelBufferGetHeight,
    CVPixelBufferGetPixelFormatType, CVPixelBufferGetPlaneCount, CVPixelBufferGetWidth,
    CVPixelBufferLockBaseAddress, CVPixelBufferLockFlags, CVPixelBufferPool, CVPixelBufferUnlockBaseAddress,
    kCVImageBufferColorPrimaries_ITU_R_709_2, kCVImageBufferColorPrimariesKey,
    kCVImageBufferLogTransferFunction_AppleLog, kCVImageBufferTransferFunction_ITU_R_709_2,
    kCVImageBufferTransferFunctionKey, kCVImageBufferYCbCrMatrix_ITU_R_709_2, kCVImageBufferYCbCrMatrixKey,
    kCVPixelBufferPixelFormatTypeKey, kCVPixelFormatType_64ARGB,
    kCVPixelFormatType_422YpCbCr10BiPlanarFullRange, kCVPixelFormatType_422YpCbCr10BiPlanarVideoRange,
    kCVReturnSuccess,
};
use objc2_foundation::{NSDictionary, NSError, NSNumber, NSString, NSURL};

use crate::appearance;
use crate::crop;
use crate::decode::{self, Scene};
use crate::develop::{self, Settings};
use crate::gpu::Gpu;
use crate::image_file::ColourSpace;
use crate::optics::Models;
use crate::spectral;
use footage::{Curve, Gamut, Levels};
pub use footage::{Footage, Log};

/// Long side of a Super 35 film frame, in millimetres: the frame most
/// films are shot on, and what video is developed on unless `--frame`
/// says otherwise.
pub const SUPER_35_MM: f32 = 24.89;

/// Longer side of the frame the lab meters for the print exposure, in
/// pixels. Metering takes the median of the frame, which a smaller copy
/// gives as well as the whole one.
const METERING_PIXELS: usize = 1600;

/// Whether `path` names a video file soup reads as a clip rather than a
/// photo.
pub fn is_video(path: &Path) -> bool {
    let extension = path
        .extension()
        .map(|extension| extension.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    matches!(extension.as_str(), "mov" | "mp4" | "m4v" | "mxf")
}

/// A video file opened for reading.
pub struct Clip {
    path: PathBuf,
    asset: Retained<AVURLAsset>,
    track: Retained<AVAssetTrack>,
    /// The size of each frame as it is shown, after any rotation the file
    /// asks for.
    pub width: usize,
    pub height: usize,
    pub frame_rate: f64,
    pub frames: u64,
    /// When the first frame is shown, in the file's time.
    start: CMTime,
    pub footage: Footage,
    levels: Levels,
    /// How the file turns R'G'B' into Y'CbCr.
    matrix: Matrix,
    /// How many quarter turns clockwise each frame is turned to show it
    /// upright, as phones record portrait video sideways and say so.
    turns: u32,
    to_linear_srgb: [[f32; 3]; 3],
}

/// One frame of a clip, as scene light.
pub struct Frame {
    /// Counts from 0 at the clip's first frame.
    pub index: u64,
    /// When it is shown, in the file's time.
    time: CMTime,
    pub scene: Scene,
}

/// The frames of a clip to render, counted from 0 at its first frame:
/// from `first` up to and including `last`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Span {
    pub first: u64,
    pub last: u64,
}

impl Span {
    pub fn frames(&self) -> u64 {
        self.last - self.first + 1
    }

    pub fn contains(&self, index: u64) -> bool {
        (self.first..=self.last).contains(&index)
    }
}

impl Clip {
    /// Opens the video at `path`. `log` says how its pixels encode the
    /// scene; with `Log::Auto` the file's own tags decide.
    pub fn open(path: &Path, log: Log) -> Result<Clip> {
        let path_string = path
            .to_str()
            .with_context(|| format!("{} is not valid UTF-8", path.display()))?;
        if !path.is_file() {
            bail!("{} does not exist or is not a file", path.display());
        }
        let url = NSURL::fileURLWithPath(&NSString::from_str(path_string));
        // SAFETY: a file URL and no options.
        let asset = unsafe { AVURLAsset::URLAssetWithURL_options(&url, None) };
        let track = first_track(&asset, media_type(unsafe { AVMediaTypeVideo })?)
            .with_context(|| format!("{} has no video soup can read", path.display()))?;

        // SAFETY: property reads on a track of an asset we hold.
        let (size, transform, frame_rate, range) = unsafe {
            (
                track.naturalSize(),
                track.preferredTransform(),
                f64::from(track.nominalFrameRate()),
                track.timeRange(),
            )
        };
        if frame_rate <= 0.0 || !frame_rate.is_finite() {
            bail!("{} has no frame rate", path.display());
        }
        let turns = quarter_turns(&transform);
        let (stored_width, stored_height) = (size.width.round() as usize, size.height.round() as usize);
        let (width, height) = if turns % 2 == 1 {
            (stored_height, stored_width)
        } else {
            (stored_width, stored_height)
        };
        // SAFETY: CMTime arithmetic on a valid time.
        let duration = unsafe { range.duration.seconds() };
        let frames = ((duration * frame_rate).round() as u64).max(1);

        let tags = Tags::read(&track, stored_height);
        let footage = match (log.footage(), log) {
            (Some(footage), _) => footage,
            (None, Log::Auto) => tags.log.unwrap_or(tags.plain),
            (None, _) => tags.plain,
        };
        Ok(Clip {
            path: path.to_owned(),
            asset,
            track,
            width,
            height,
            frame_rate,
            frames,
            start: range.start,
            footage,
            levels: tags.levels,
            matrix: tags.matrix,
            turns,
            to_linear_srgb: footage.gamut.to_linear_srgb(),
        })
    }

    /// The clip's length in seconds.
    pub fn duration(&self) -> f64 {
        self.frames as f64 / self.frame_rate
    }

    /// Every frame of the clip.
    pub fn whole(&self) -> Span {
        Span {
            first: 0,
            last: self.frames - 1,
        }
    }

    /// The frames shown from `from` seconds after the start until `to`,
    /// or from the start or until the end without them.
    pub fn span(&self, from: Option<f64>, to: Option<f64>) -> Result<Span> {
        let first = match from {
            Some(from) if from >= self.duration() => bail!(
                "{} is only {:.2} s long, so it can't start at {from} s",
                self.path.display(),
                self.duration()
            ),
            Some(from) => self.index_at_seconds(from),
            None => 0,
        };
        let last = match to {
            // The frame shown at `to` is the first one not rendered.
            Some(to) => ((to * self.frame_rate).round() as u64)
                .min(self.frames)
                .saturating_sub(1),
            None => self.frames - 1,
        };
        if last < first {
            bail!(
                "nothing to render from {} s to {} s",
                from.unwrap_or(0.0),
                to.unwrap_or(0.0)
            );
        }
        Ok(Span { first, last })
    }

    /// The number of the frame shown at `seconds` from the start.
    pub fn index_at_seconds(&self, seconds: f64) -> u64 {
        ((seconds * self.frame_rate).round().max(0.0) as u64).min(self.frames - 1)
    }

    /// The frame shown at `seconds` from the start.
    pub fn frame_at(&self, seconds: f64) -> Result<Frame> {
        let index = self.index_at_seconds(seconds);
        // SAFETY: CMTime arithmetic on valid times.
        let wanted = unsafe { self.start.seconds() } + index as f64 / self.frame_rate;
        let frame_length = 1.0 / self.frame_rate;
        // Depending on the codec, AVFoundation gives either the frames that
        // start in a range, or every frame shown during it, the first cut
        // to start where the range does. A range from half a frame before
        // the one wanted to one and a half after it holds the frame wanted
        // either way, and of all it holds, that frame's time is the closest.
        //
        // Except that AVFoundation starts decoding at the last keyframe
        // before the range, and in HEVC and H.264 a frame shown just before
        // a keyframe may be decoded after it, from the frames before. So
        // when the closest frame is still another, it is read again from
        // two seconds earlier, and then from the start.
        let earlier = [0.5 * frame_length, 2.0, wanted];
        let mut closest: Option<(f64, Retained<CMSampleBuffer>)> = None;
        for before in earlier {
            // SAFETY: CMTime arithmetic on valid times.
            let range = unsafe {
                let start = (wanted - before).max(self.start.seconds());
                CMTimeRange {
                    start: CMTime::with_seconds(start, 600_000),
                    duration: CMTime::with_seconds(wanted - start + 1.5 * frame_length, 600_000),
                }
            };
            let mut frames = self.frames_in(Some(range))?;
            closest = None;
            while let Some(sample) = frames.next_sample() {
                let sample = sample?;
                // SAFETY: a sample from the reader.
                let distance = (unsafe { sample.presentation_time_stamp().seconds() } - wanted).abs();
                if closest.as_ref().is_none_or(|(nearest, _)| distance < *nearest) {
                    closest = Some((distance, sample));
                }
            }
            if closest
                .as_ref()
                .is_some_and(|(distance, _)| *distance < 0.25 * frame_length)
            {
                break;
            }
        }
        let Some((_, sample)) = closest else {
            bail!("{} has no frame at {seconds:.2} s", self.path.display());
        };
        let scene = self
            .scene(&sample)?
            .with_context(|| format!("{} has no picture at {seconds:.2} s", self.path.display()))?;
        Ok(Frame {
            index,
            // SAFETY: a sample from the reader.
            time: unsafe { sample.presentation_time_stamp() },
            scene,
        })
    }

    /// Every frame of the clip, in order.
    pub fn frames(&self) -> Result<Frames<'_>> {
        self.frames_in(None)
    }

    /// The frames of `span`, in order.
    pub fn frames_of(&self, span: Span) -> Result<impl Iterator<Item = Result<Frame>> + '_> {
        let frames = match self.time_range(span) {
            Some(range) => self.frames_in(Some(range))?,
            None => self.frames()?,
        };
        Ok(frames.filter(move |frame| match frame {
            Ok(frame) => span.contains(frame.index),
            Err(_) => true,
        }))
    }

    /// The time `span` takes, in the file's time, with two seconds before
    /// it, or None for the whole clip.
    ///
    /// AVFoundation starts decoding at the last keyframe before a range,
    /// but in HEVC and H.264 a frame shown just before a keyframe may be
    /// decoded after it, and it would be left out of a range that starts
    /// at the keyframe. Frames read from the two seconds before belong to
    /// no span and are dropped.
    fn time_range(&self, span: Span) -> Option<CMTimeRange> {
        if span == self.whole() {
            return None;
        }
        // SAFETY: CMTime arithmetic on valid times.
        unsafe {
            let clip_start = self.start.seconds();
            let start = (clip_start + span.first as f64 / self.frame_rate - 2.0).max(clip_start);
            let end = clip_start + (span.last + 1) as f64 / self.frame_rate;
            Some(CMTimeRange {
                start: CMTime::with_seconds(start, 600_000),
                duration: CMTime::with_seconds(end - start, 600_000),
            })
        }
    }

    /// When the frame `index` is shown, in the file's time.
    fn time_of(&self, index: u64) -> CMTime {
        // SAFETY: CMTime arithmetic on a valid time.
        unsafe { CMTime::with_seconds(self.start.seconds() + index as f64 / self.frame_rate, 600_000) }
    }

    fn frames_in(&self, range: Option<CMTimeRange>) -> Result<Frames<'_>> {
        // SAFETY: an asset we hold, and a track of it.
        let reader = unsafe { AVAssetReader::assetReaderWithAsset_error(&self.asset) }
            .map_err(|error| ns_error(&error))
            .with_context(|| format!("could not read {}", self.path.display()))?;
        if let Some(range) = range {
            // SAFETY: set before reading starts, as AVFoundation requires.
            unsafe { reader.setTimeRange(range) };
        }
        // Decoded to 10-bit Y'CbCr, as the file holds it. Asked for RGB,
        // AVFoundation would also convert the colour of a file tagged with
        // a colour space, which would undo the camera's curve.
        let format = NSNumber::new_u32(pixel_format(self.levels));
        let settings = NSDictionary::<NSString, AnyObject>::from_slices(
            // SAFETY: a Core Video constant, always set.
            &[as_ns_string(unsafe { kCVPixelBufferPixelFormatTypeKey })],
            &[&*format],
        );
        // SAFETY: a video track of the asset the reader reads.
        let output = unsafe {
            AVAssetReaderTrackOutput::assetReaderTrackOutputWithTrack_outputSettings(
                &self.track,
                Some(&settings),
            )
        };
        // SAFETY: plain configuration before reading starts.
        let started = unsafe {
            output.setAlwaysCopiesSampleData(false);
            reader.addOutput(&output);
            reader.startReading()
        };
        if !started {
            bail!(
                "could not read {}: {}",
                self.path.display(),
                reader_error(&reader)
            );
        }
        Ok(Frames {
            clip: self,
            reader,
            output,
        })
    }

    /// Turns one decoded frame into scene light, upright.
    fn scene(&self, sample: &CMSampleBuffer) -> Result<Option<Scene>> {
        // SAFETY: a sample from a video track; frames that carry no picture
        // have no image buffer.
        let Some(buffer) = (unsafe { sample.image_buffer() }) else {
            return Ok(None);
        };
        if CVPixelBufferGetPixelFormatType(&buffer) != pixel_format(self.levels) {
            bail!(
                "AVFoundation decoded {} to the wrong pixel format",
                self.path.display()
            );
        }
        let locked = Locked::read(&buffer)?;
        let (width, height) = (CVPixelBufferGetWidth(&buffer), CVPixelBufferGetHeight(&buffer));
        let luma = locked.plane(0, height)?;
        let chroma = locked.plane(1, height)?;
        let luma_row = CVPixelBufferGetBytesPerRowOfPlane(&buffer, 0);
        let chroma_row = CVPixelBufferGetBytesPerRowOfPlane(&buffer, 1);
        let pairs = width.div_ceil(2);

        let mut stored = vec![0.0f32; width * height * 4];
        let (curve, levels, matrix, to_linear_srgb) =
            (self.footage.curve, self.levels, self.matrix, self.to_linear_srgb);
        let rows_per_thread = height.div_ceil(threads());
        std::thread::scope(|scope| {
            for (chunk, rows) in stored.chunks_mut(rows_per_thread * width * 4).enumerate() {
                let first_row = chunk * rows_per_thread;
                scope.spawn(move || {
                    for (offset, row) in rows.chunks_exact_mut(width * 4).enumerate() {
                        let y = first_row + offset;
                        let lumas = &luma[y * luma_row..];
                        let chromas = &chroma[y * chroma_row..];
                        for (x, pixel) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                            // Each Cb and Cr pair sits with the even pixel of
                            // two, so an odd pixel takes the average of the
                            // pairs either side.
                            let pair = x / 2;
                            let mut cb = code_value(chromas, 2 * pair);
                            let mut cr = code_value(chromas, 2 * pair + 1);
                            if x % 2 == 1 && pair + 1 < pairs {
                                cb = (cb + code_value(chromas, 2 * pair + 2)) / 2.0;
                                cr = (cr + code_value(chromas, 2 * pair + 3)) / 2.0;
                            }
                            let signal = matrix.rgb(levels, code_value(lumas, x), cb, cr);
                            let camera = signal.map(|channel| curve.decode(channel, levels));
                            let light = spectral::multiply(&to_linear_srgb, camera);
                            pixel.copy_from_slice(&[light[0], light[1], light[2], 1.0]);
                        }
                    }
                });
            }
        });
        drop(locked);

        let (pixels, width, height) = turned(stored, width, height, self.turns);
        // Footage that isn't log may have clipped its highlights, which
        // soup looks for as it does in photos, so lights there are taken
        // to have been brighter. Log footage keeps its highlights.
        let clip_level = if self.footage.is_log() {
            None
        } else {
            decode::detect_clipping(&pixels)
        };
        Ok(Some(Scene {
            width,
            height,
            pixels,
            raw: false,
            clip_level,
        }))
    }

    fn index_at(&self, time: CMTime) -> u64 {
        // SAFETY: CMTime arithmetic on valid times.
        let seconds = unsafe { time.seconds() - self.start.seconds() };
        (seconds * self.frame_rate).round().max(0.0) as u64
    }
}

/// The frames of a clip, read one at a time.
pub struct Frames<'a> {
    clip: &'a Clip,
    reader: Retained<AVAssetReader>,
    output: Retained<AVAssetReaderTrackOutput>,
}

impl Frames<'_> {
    /// The next decoded sample, or why it couldn't be read.
    fn next_sample(&mut self) -> Option<Result<Retained<CMSampleBuffer>>> {
        // SAFETY: the reader is reading.
        if let Some(sample) = unsafe { self.output.copyNextSampleBuffer() } {
            return Some(Ok(sample));
        }
        // SAFETY: a property read.
        if unsafe { self.reader.status() } == AVAssetReaderStatus::Failed {
            return Some(Err(anyhow::anyhow!(
                "could not read {}: {}",
                self.clip.path.display(),
                reader_error(&self.reader)
            )));
        }
        None
    }
}

impl Iterator for Frames<'_> {
    type Item = Result<Frame>;

    fn next(&mut self) -> Option<Result<Frame>> {
        loop {
            let sample = match self.next_sample()? {
                Ok(sample) => sample,
                Err(error) => return Some(Err(error)),
            };
            // SAFETY: a sample from the reader.
            let time = unsafe { sample.presentation_time_stamp() };
            match self.clip.scene(&sample) {
                Ok(Some(scene)) => {
                    return Some(Ok(Frame {
                        index: self.clip.index_at(time),
                        time,
                        scene,
                    }));
                }
                // Samples without a picture are skipped.
                Ok(None) => {}
                Err(error) => return Some(Err(error)),
            }
        }
    }
}

impl Drop for Frames<'_> {
    fn drop(&mut self) {
        // SAFETY: stops a reader that may still be reading; harmless once
        // it has finished.
        unsafe { self.reader.cancelReading() };
    }
}

/// What a clip's format description says about its pixels.
struct Tags {
    /// The log format, if the file names one.
    log: Option<Footage>,
    /// The footage if it isn't log: Rec.709 or HLG, in the primaries the
    /// file is tagged with.
    plain: Footage,
    levels: Levels,
    matrix: Matrix,
}

impl Tags {
    /// Reads the tags of a track whose frames are stored `height` pixels
    /// high.
    fn read(track: &AVAssetTrack, height: usize) -> Tags {
        let description = format_description(track);
        let text = |key: &CFString| -> Option<String> {
            let description = description.as_ref()?;
            // SAFETY: a lookup in the description's extensions.
            let value = unsafe { description.extension(key) }?;
            value.downcast::<CFString>().ok().map(|value| value.to_string())
        };
        // SAFETY: Core Media and Core Video constants, always set.
        let (transfer, primaries, matrix, log, full_range) = unsafe {
            (
                text(kCMFormatDescriptionExtension_TransferFunction),
                text(kCMFormatDescriptionExtension_ColorPrimaries),
                text(kCMFormatDescriptionExtension_YCbCrMatrix),
                text(kCMFormatDescriptionExtension_LogTransferFunction),
                description
                    .as_ref()
                    .and_then(|description| {
                        description.extension(kCMFormatDescriptionExtension_FullRangeVideo)
                    })
                    .and_then(|value| value.downcast::<CFBoolean>().ok())
                    .is_some_and(|value| value.as_bool()),
            )
        };
        // SAFETY: as above.
        let (hlg, rec2020, p3, matrix_2020, matrix_601, apple_log) = unsafe {
            (
                kCMFormatDescriptionTransferFunction_ITU_R_2100_HLG.to_string(),
                kCMFormatDescriptionColorPrimaries_ITU_R_2020.to_string(),
                kCMFormatDescriptionColorPrimaries_P3_D65.to_string(),
                kCMFormatDescriptionYCbCrMatrix_ITU_R_2020.to_string(),
                kCMFormatDescriptionYCbCrMatrix_ITU_R_601_4.to_string(),
                kCVImageBufferLogTransferFunction_AppleLog.to_string(),
            )
        };
        let apple_log_2 = apple_log_2_name();
        let gamut = match primaries {
            Some(primaries) if primaries == rec2020 => Gamut::Rec2020,
            Some(primaries) if primaries == p3 => Gamut::DisplayP3,
            _ => Gamut::Rec709,
        };
        let curve = if transfer.as_ref() == Some(&hlg) {
            Curve::Hlg
        } else {
            Curve::Rec709
        };
        let log = match log {
            Some(log) if log == apple_log => Log::AppleLog.footage(),
            Some(log) if Some(&log) == apple_log_2.as_ref() => Log::AppleLog2.footage(),
            _ => None,
        };
        // Apple Log 2 tags only its matrix, which is Rec.2020's. A file
        // with no matrix is taken to use the one its size suggests, as
        // players do: Rec.601 below HD, Rec.709 for HD and larger.
        let matrix = match matrix {
            Some(matrix) if matrix == matrix_2020 => Matrix::REC_2020,
            Some(matrix) if matrix == matrix_601 => Matrix::REC_601,
            Some(_) => Matrix::REC_709,
            None if height < 720 => Matrix::REC_601,
            None => Matrix::REC_709,
        };
        Tags {
            log,
            plain: Footage { curve, gamut },
            levels: if full_range { Levels::Full } else { Levels::Video },
            matrix,
        }
    }
}

/// How a file's R'G'B' became Y'CbCr: the weights of red and blue in
/// luma, from the standard the file names.
#[derive(Clone, Copy, Debug)]
struct Matrix {
    red: f32,
    blue: f32,
}

impl Matrix {
    const REC_709: Matrix = Matrix {
        red: 0.2126,
        blue: 0.0722,
    };
    const REC_2020: Matrix = Matrix {
        red: 0.2627,
        blue: 0.0593,
    };
    const REC_601: Matrix = Matrix {
        red: 0.299,
        blue: 0.114,
    };

    /// R'G'B' from 10-bit Y'CbCr code values, each from 0 at the lowest
    /// legal code value to 1 at the highest (or over every code value, for
    /// full-range files).
    fn rgb(self, levels: Levels, luma: f32, cb: f32, cr: f32) -> [f32; 3] {
        let (luma, cb, cr) = match levels {
            Levels::Video => ((luma - 64.0) / 876.0, (cb - 512.0) / 896.0, (cr - 512.0) / 896.0),
            Levels::Full => (luma / 1023.0, (cb - 512.0) / 1023.0, (cr - 512.0) / 1023.0),
        };
        let red = luma + 2.0 * (1.0 - self.red) * cr;
        let blue = luma + 2.0 * (1.0 - self.blue) * cb;
        let green = (luma - self.red * red - self.blue * blue) / (1.0 - self.red - self.blue);
        [red, green, blue]
    }
}

/// The 10-bit, 4:2:2 Y'CbCr pixel format frames are decoded to: in the
/// levels the file uses, so decoding doesn't change them.
fn pixel_format(levels: Levels) -> u32 {
    match levels {
        Levels::Video => kCVPixelFormatType_422YpCbCr10BiPlanarVideoRange,
        Levels::Full => kCVPixelFormatType_422YpCbCr10BiPlanarFullRange,
    }
}

/// The 10-bit code value at `index` in a row of 16-bit samples, each
/// holding its value in its top 10 bits.
fn code_value(row: &[u8], index: usize) -> f32 {
    let word = u16::from_le_bytes([row[2 * index], row[2 * index + 1]]);
    f32::from(word >> 6)
}

/// Meters the frame `at` seconds into the clip the way the lab meters a
/// still, and returns `settings` changed to print every frame of the clip
/// at that exposure, so the brightness doesn't change from frame to frame.
/// Settings that don't ask the lab to meter come back as they are.
pub fn lock_print(
    gpu: &Gpu,
    models: &mut Models,
    clip: &Clip,
    settings: &Settings,
    at: f64,
) -> Result<Settings> {
    if !settings.auto_print {
        return Ok(settings.clone());
    }
    let frame = clip.frame_at(at)?;
    let mut metering = settings.clone();
    metering.seed = settings.seed.wrapping_add(frame.index as u32);
    metering.negative = false;
    let metered = develop::develop(gpu, models, &frame.scene.downsampled(METERING_PIXELS), &metering)?;
    Ok(Settings {
        print_stops: settings.print_stops + metered.report.print_correction_stops,
        auto_print: false,
        ..settings.clone()
    })
}

/// How far a render has got.
#[derive(Clone, Copy)]
pub struct Progress {
    /// Frames developed and written.
    pub done: u64,
    pub frames: u64,
    pub elapsed: Duration,
}

impl Progress {
    /// The time left, from the pace so far.
    pub fn remaining(&self) -> Duration {
        if self.done == 0 {
            return Duration::ZERO;
        }
        let left = self.frames.saturating_sub(self.done);
        self.elapsed.mul_f64(left as f64 / self.done as f64)
    }
}

/// `duration` as people say it: "40 s", "12 min", "1 h 5 min".
pub fn minutes(duration: Duration) -> String {
    let seconds = duration.as_secs();
    let minutes = (seconds + 30) / 60;
    match seconds {
        0..60 => format!("{seconds} s"),
        60..3600 => format!("{minutes} min"),
        _ => format!("{} h {} min", minutes / 60, minutes % 60),
    }
}

/// Whether a render ran to the end.
#[derive(Debug, PartialEq, Eq)]
pub enum Rendered {
    Finished,
    /// `progress` asked to stop; nothing was saved.
    Stopped,
}

/// The longest side, in pixels, that `clip`'s frames are developed at
/// with `settings`: the clip's own, or fewer where its pixels would be
/// finer than the blur that scattering in the stock's sharpest layer and a
/// scanner give the picture together. Finer pixels hold no more of the
/// film's detail and
/// hardly any more of its grain, so a small frame such as Super 8 develops
/// much faster at this size and is scaled back up for the same picture.
pub fn developed_longest(clip: &Clip, settings: &Settings) -> usize {
    let stock = settings.stock;
    let scatter_um = (0..stock.layer_count())
        .map(|layer| stock.scatter_um(layer))
        .fold(f32::INFINITY, f32::min);
    let spread_um = scatter_um.hypot(stock.scan_spread_um);
    let resolved = settings.frame_long_mm * 1000.0 / spread_um;
    (resolved.ceil() as usize).min(clip.width.max(clip.height))
}

/// Develops the frames of `clip` in `span` with `settings` and saves them
/// at `path` as ProRes 422 HQ, with their sound. Each frame gets its own
/// crystals: the seed counts up from `settings.seed` with the frame
/// number. `settings` should already print at one exposure (see
/// `lock_print`). After each frame, `progress` hears how far the render
/// has got, and can stop it.
pub fn render(
    gpu: &Gpu,
    models: &mut Models,
    clip: &Clip,
    span: Span,
    settings: &Settings,
    path: &Path,
    mut progress: impl FnMut(&Progress) -> ControlFlow<()>,
) -> Result<Rendered> {
    let started = Instant::now();
    let mut settings = settings.clone();
    // Video is Rec.709, whose primaries are sRGB's, and has no negative.
    settings.paper_colour = ColourSpace::Srgb;
    settings.negative = false;

    let source = Source { clip, span };
    // A cropped film is the crop's size in the clip's pixels, which encoders
    // need to be even.
    let kept = settings.crop.area(clip.width, clip.height).even();
    let output = gate::Size {
        width: kept.width,
        height: kept.height,
    };
    let mut writer = Writer::create(path, output.width, output.height, Some(source))?;
    let longest = developed_longest(clip, &settings);
    let mut done = 0;
    for frame in clip.frames_of(span)? {
        let frame = frame?;
        let frame_settings = gate::frame_settings(&settings, frame.index);
        let scene = if longest < clip.width.max(clip.height) {
            Cow::Owned(frame.scene.downsampled(longest))
        } else {
            Cow::Borrowed(&frame.scene)
        };
        let developed = develop::develop(gpu, models, &scene, &frame_settings)?;
        let area = settings.crop.area(developed.width, developed.height);
        let cropped = crop::cut(&developed.image, developed.width, area);
        let developed_size = gate::Size {
            width: area.width,
            height: area.height,
        };
        let offset = gate::weave(&settings, frame.index, output.width, output.height);
        let print = gate::projected(&cropped, developed_size, output, offset);
        writer.append(&print, output.width, output.height, frame.time)?;
        done += 1;
        let report = Progress {
            done,
            frames: span.frames().max(done),
            elapsed: started.elapsed(),
        };
        if progress(&report).is_break() {
            // Dropping the writer deletes what it wrote.
            return Ok(Rendered::Stopped);
        }
    }
    writer.finish()?;
    Ok(Rendered::Finished)
}

/// A ProRes file being written: the developed frames, and the source
/// clip's sound copied across as it is.
/// The clip a film is developed from, and the frames of it in the film.
struct Source<'a> {
    clip: &'a Clip,
    span: Span,
}

struct Writer {
    writer: Retained<AVAssetWriter>,
    video: Retained<AVAssetWriterInput>,
    adaptor: Retained<AVAssetWriterInputPixelBufferAdaptor>,
    sound: Option<Sound>,
    /// Where the file is written until it is finished, beside `path`, so
    /// a render that stops part way never leaves half a film where the
    /// film should be.
    partial: PathBuf,
    path: PathBuf,
    /// When the film ends, in the source's time, if it ends before the
    /// source does.
    end: Option<CMTime>,
    /// Turns the print's sRGB-encoded values, as 16-bit numbers, into
    /// Rec.709 ones.
    to_rec709: Vec<u16>,
}

/// The source clip's sound, read without decoding and written as it was.
struct Sound {
    _reader: Retained<AVAssetReader>,
    output: Retained<AVAssetReaderTrackOutput>,
    input: Retained<AVAssetWriterInput>,
    /// A sample read but not yet written, because it is later than the
    /// video so far.
    waiting: Option<Retained<CMSampleBuffer>>,
    finished: bool,
}

impl Writer {
    /// Starts writing a film of `width` by `height` frames at `path`. Its
    /// times and sound come from `source`; without one, it starts at 0 and
    /// is silent.
    fn create(path: &Path, width: usize, height: usize, source: Option<Source>) -> Result<Writer> {
        let name = path
            .file_name()
            .with_context(|| format!("{} has no file name", path.display()))?;
        let partial = path.with_file_name(format!(
            ".{}.soup-{}.mov",
            name.to_string_lossy(),
            std::process::id()
        ));
        // AVAssetWriter won't write over a file.
        let _ = std::fs::remove_file(&partial);
        let url = NSURL::fileURLWithPath(&NSString::from_str(
            partial
                .to_str()
                .with_context(|| format!("{} is not valid UTF-8", path.display()))?,
        ));
        // SAFETY: a file URL and a file type AVFoundation defines.
        let writer = unsafe {
            AVAssetWriter::assetWriterWithURL_fileType_error(
                &url,
                AVFileTypeQuickTimeMovie.context("AVFoundation has no QuickTime file type")?,
            )
        }
        .map_err(|error| ns_error(&error))
        .with_context(|| format!("could not create {}", path.display()))?;

        let video = video_input(width, height)?;
        let format = NSNumber::new_u32(kCVPixelFormatType_64ARGB);
        let width = NSNumber::new_usize(width);
        let height = NSNumber::new_usize(height);
        // SAFETY: Core Video constants, always set.
        let keys = unsafe {
            [
                as_ns_string(kCVPixelBufferPixelFormatTypeKey),
                as_ns_string(objc2_core_video::kCVPixelBufferWidthKey),
                as_ns_string(objc2_core_video::kCVPixelBufferHeightKey),
            ]
        };
        let attributes =
            NSDictionary::<NSString, AnyObject>::from_slices(&keys, &[&*format, &*width, &*height]);
        // SAFETY: an input not yet added, and pixel buffer attributes.
        let adaptor = unsafe {
            AVAssetWriterInputPixelBufferAdaptor::assetWriterInputPixelBufferAdaptorWithAssetWriterInput_sourcePixelBufferAttributes(
                &video,
                Some(&attributes),
            )
        };
        // SAFETY: inputs are added before writing starts.
        unsafe {
            if !writer.canAddInput(&video) {
                bail!("AVFoundation can't write ProRes into {}", path.display());
            }
            writer.addInput(&video);
        }
        let sound = match &source {
            Some(source) => Sound::open(source, &writer)?,
            None => None,
        };
        // The film starts with the span's first frame, and anything read
        // from before it, such as the sound, is cut.
        let start = match &source {
            Some(source) => source.clip.time_of(source.span.first),
            // SAFETY: a constant, always set.
            None => unsafe { kCMTimeZero },
        };
        let end = source.as_ref().and_then(|source| {
            let ends_early = source.span.last < source.clip.whole().last;
            ends_early.then(|| source.clip.time_of(source.span.last + 1))
        });
        // SAFETY: every input is added.
        unsafe {
            if !writer.startWriting() {
                bail!("could not write {}: {}", path.display(), writer_error(&writer));
            }
            writer.startSessionAtSourceTime(start);
        }

        let to_rec709 = (0..=u16::MAX)
            .map(|encoded| {
                let linear = appearance::srgb_decode(f64::from(encoded) / 65535.0);
                // Rec.709 video is graded on a screen with BT.1886's 2.4
                // gamma, so the light the print gives off is encoded for
                // that.
                (linear.powf(1.0 / 2.4) * 65535.0).round() as u16
            })
            .collect();
        Ok(Writer {
            writer,
            video,
            adaptor,
            sound,
            partial,
            path: path.to_owned(),
            end,
            to_rec709,
        })
    }

    /// Adds a print, RGBA encoded with the sRGB curve in sRGB, shown at
    /// `time`.
    fn append(&mut self, print: &[f32], width: usize, height: usize, time: CMTime) -> Result<()> {
        // The writer interleaves sound and picture, so it may want sound
        // before it takes another frame.
        // SAFETY: property reads and appends on inputs that are writing.
        while !unsafe { self.video.isReadyForMoreMediaData() } {
            let wrote_sound = match &mut self.sound {
                Some(sound) => sound.write_until(None)?,
                None => false,
            };
            if !wrote_sound {
                std::thread::sleep(Duration::from_millis(2));
            }
            check(&self.writer, &self.path)?;
        }

        // SAFETY: the adaptor has a pool once writing has started.
        let pool = unsafe { self.adaptor.pixelBufferPool() }.context("AVFoundation gave no pixel buffers")?;
        let buffer = pixel_buffer(&pool)?;
        set_rec709_attachments(&buffer);
        {
            if CVPixelBufferGetWidth(&buffer) != width || CVPixelBufferGetHeight(&buffer) != height {
                bail!("the developed frame is {width}x{height}, but the film is not");
            }
            let mut locked = Locked::write(&buffer)?;
            let row_bytes = CVPixelBufferGetBytesPerRow(&buffer);
            let bytes = locked.bytes_mut(height)?;
            for (y, row) in bytes.chunks_exact_mut(row_bytes).enumerate() {
                let source = &print[y * width * 4..(y + 1) * width * 4];
                for (pixel, rgba) in row[..width * 8]
                    .as_chunks_mut::<8>()
                    .0
                    .iter_mut()
                    .zip(source.as_chunks::<4>().0)
                {
                    let channel = |value: f32| {
                        let encoded = (value.clamp(0.0, 1.0) * 65535.0).round() as usize;
                        self.to_rec709[encoded].to_be_bytes()
                    };
                    // 64ARGB: alpha, red, green, blue, each 16 bits big-endian.
                    pixel[0..2].copy_from_slice(&u16::MAX.to_be_bytes());
                    pixel[2..4].copy_from_slice(&channel(rgba[0]));
                    pixel[4..6].copy_from_slice(&channel(rgba[1]));
                    pixel[6..8].copy_from_slice(&channel(rgba[2]));
                }
            }
        }
        // SAFETY: a buffer from the adaptor's pool, at a time after the last.
        if !unsafe { self.adaptor.appendPixelBuffer_withPresentationTime(&buffer, time) } {
            bail!(
                "could not write {}: {}",
                self.path.display(),
                writer_error(&self.writer)
            );
        }
        if let Some(sound) = &mut self.sound {
            // A second of sound ahead of the picture keeps the writer from
            // waiting for either.
            // SAFETY: CMTime arithmetic on a valid time.
            let until = unsafe { time.seconds() } + 1.0;
            while sound.write_until(Some(until))? {}
        }
        Ok(())
    }

    /// Writes the rest of the sound and finishes the file.
    fn finish(mut self) -> Result<()> {
        // SAFETY: no more frames come.
        unsafe { self.video.markAsFinished() };
        if let Some(sound) = &mut self.sound {
            while !sound.finished {
                if !sound.write_until(None)? {
                    std::thread::sleep(Duration::from_millis(2));
                    check(&self.writer, &self.path)?;
                }
            }
        }
        if let Some(end) = self.end {
            // SAFETY: every sample is written.
            unsafe { self.writer.endSessionAtSourceTime(end) };
        }
        let (sender, finished) = std::sync::mpsc::channel();
        let done = RcBlock::new(move || {
            let _ = sender.send(());
        });
        // SAFETY: the block only sends on a channel, which any thread may
        // do.
        unsafe { self.writer.finishWritingWithCompletionHandler(&done) };
        finished.recv().context("AVFoundation never finished writing")?;
        // SAFETY: a property read.
        if unsafe { self.writer.status() } != AVAssetWriterStatus::Completed {
            bail!(
                "could not write {}: {}",
                self.path.display(),
                writer_error(&self.writer)
            );
        }
        std::fs::rename(&self.partial, &self.path)
            .with_context(|| format!("could not write {}", self.path.display()))
    }
}

/// Fails if `writer`, writing `path`, has failed.
fn check(writer: &AVAssetWriter, path: &Path) -> Result<()> {
    // SAFETY: a property read.
    if unsafe { writer.status() } == AVAssetWriterStatus::Failed {
        bail!("could not write {}: {}", path.display(), writer_error(writer));
    }
    Ok(())
}

impl Drop for Writer {
    fn drop(&mut self) {
        // A writer dropped part way, stopped or by an error, leaves nothing
        // behind.
        // SAFETY: a property read.
        if unsafe { self.writer.status() } == AVAssetWriterStatus::Writing {
            // SAFETY: stops a writer that is writing.
            unsafe { self.writer.cancelWriting() };
        }
        // Once finished, the partial file has been renamed and isn't there.
        let _ = std::fs::remove_file(&self.partial);
    }
}

impl Sound {
    /// Starts reading the sound of `source` during its span, from the
    /// clip's first sound track if it has one, and adds an input for it to
    /// `writer`.
    fn open(source: &Source, writer: &AVAssetWriter) -> Result<Option<Sound>> {
        let clip = source.clip;
        let Some(track) = first_track(&clip.asset, media_type(unsafe { AVMediaTypeAudio })?) else {
            return Ok(None);
        };
        // SAFETY: an asset we hold.
        let reader = unsafe { AVAssetReader::assetReaderWithAsset_error(&clip.asset) }
            .map_err(|error| ns_error(&error))
            .with_context(|| format!("could not read the sound of {}", clip.path.display()))?;
        // SAFETY: no output settings, so the samples come as stored.
        let output =
            unsafe { AVAssetReaderTrackOutput::assetReaderTrackOutputWithTrack_outputSettings(&track, None) };
        let hint = format_description(&track);
        // SAFETY: no output settings means the samples pass through, which
        // needs the format they are in.
        let input = unsafe {
            AVAssetWriterInput::assetWriterInputWithMediaType_outputSettings_sourceFormatHint(
                media_type(AVMediaTypeAudio)?,
                None,
                hint.as_deref(),
            )
        };
        // SAFETY: configuration before reading and writing start.
        unsafe {
            input.setExpectsMediaDataInRealTime(false);
            if let Some(range) = clip.time_range(source.span) {
                reader.setTimeRange(range);
            }
            reader.addOutput(&output);
            if !writer.canAddInput(&input) {
                eprintln!(
                    "note: the sound of {} can't be copied into a QuickTime movie, so the film has none",
                    clip.path.display()
                );
                return Ok(None);
            }
            writer.addInput(&input);
            if !reader.startReading() {
                bail!(
                    "could not read the sound of {}: {}",
                    clip.path.display(),
                    reader_error(&reader)
                );
            }
        }
        Ok(Some(Sound {
            _reader: reader,
            output,
            input,
            waiting: None,
            finished: false,
        }))
    }

    /// Writes the next sample of sound if the writer will take it and it
    /// starts before `until` seconds (or at all, with None). Returns whether
    /// it wrote one.
    fn write_until(&mut self, until: Option<f64>) -> Result<bool> {
        if self.finished {
            return Ok(false);
        }
        if self.waiting.is_none() {
            // SAFETY: the reader is reading.
            self.waiting = unsafe { self.output.copyNextSampleBuffer() };
            if self.waiting.is_none() {
                // SAFETY: no more sound comes.
                unsafe { self.input.markAsFinished() };
                self.finished = true;
                return Ok(false);
            }
        }
        let Some(sample) = &self.waiting else {
            return Ok(false);
        };
        // SAFETY: a sample from the reader.
        let starts = unsafe { sample.presentation_time_stamp().seconds() };
        if until.is_some_and(|until| starts > until) {
            return Ok(false);
        }
        // SAFETY: a property read.
        if !unsafe { self.input.isReadyForMoreMediaData() } {
            return Ok(false);
        }
        // SAFETY: a sample of the format the input was given.
        if !unsafe { self.input.appendSampleBuffer(sample) } {
            bail!("could not copy the sound");
        }
        self.waiting = None;
        Ok(true)
    }
}

fn video_input(width: usize, height: usize) -> Result<Retained<AVAssetWriterInput>> {
    // SAFETY: AVFoundation constants, always set.
    let (
        codec_key,
        prores,
        width_key,
        height_key,
        colour_key,
        primaries_key,
        primaries,
        transfer_key,
        transfer,
        matrix_key,
        matrix,
    ) = unsafe {
        (
            AVVideoCodecKey,
            AVVideoCodecTypeAppleProRes422HQ,
            AVVideoWidthKey,
            AVVideoHeightKey,
            AVVideoColorPropertiesKey,
            AVVideoColorPrimariesKey,
            AVVideoColorPrimaries_ITU_R_709_2,
            AVVideoTransferFunctionKey,
            AVVideoTransferFunction_ITU_R_709_2,
            AVVideoYCbCrMatrixKey,
            AVVideoYCbCrMatrix_ITU_R_709_2,
        )
    };
    let missing = || anyhow::anyhow!("AVFoundation is missing a video setting");
    let colour = NSDictionary::<NSString, AnyObject>::from_slices(
        &[
            primaries_key.ok_or_else(missing)?,
            transfer_key.ok_or_else(missing)?,
            matrix_key.ok_or_else(missing)?,
        ],
        &[
            &**primaries.ok_or_else(missing)?,
            &**transfer.ok_or_else(missing)?,
            &**matrix.ok_or_else(missing)?,
        ],
    );
    let width = NSNumber::new_usize(width);
    let height = NSNumber::new_usize(height);
    let settings = NSDictionary::<NSString, AnyObject>::from_slices(
        &[
            codec_key.ok_or_else(missing)?,
            width_key.ok_or_else(missing)?,
            height_key.ok_or_else(missing)?,
            colour_key.ok_or_else(missing)?,
        ],
        &[&**prores.ok_or_else(missing)?, &*width, &*height, &*colour],
    );
    // SAFETY: video settings AVFoundation documents for ProRes.
    let input = unsafe {
        AVAssetWriterInput::assetWriterInputWithMediaType_outputSettings(
            media_type(AVMediaTypeVideo)?,
            Some(&settings),
        )
    };
    // SAFETY: configuration before writing starts.
    unsafe { input.setExpectsMediaDataInRealTime(false) };
    Ok(input)
}

/// Tags a pixel buffer as Rec.709, so the encoder converts it to Y'CbCr
/// with Rec.709's matrix.
fn set_rec709_attachments(buffer: &CVPixelBuffer) {
    // SAFETY: Core Video constants, always set, as keys and values of
    // attachments Core Video defines.
    unsafe {
        for (key, value) in [
            (
                kCVImageBufferColorPrimariesKey,
                kCVImageBufferColorPrimaries_ITU_R_709_2,
            ),
            (
                kCVImageBufferTransferFunctionKey,
                kCVImageBufferTransferFunction_ITU_R_709_2,
            ),
            (
                kCVImageBufferYCbCrMatrixKey,
                kCVImageBufferYCbCrMatrix_ITU_R_709_2,
            ),
        ] {
            buffer.set_attachment(key, value, CVAttachmentMode::ShouldPropagate);
        }
    }
}

fn pixel_buffer(pool: &CVPixelBufferPool) -> Result<CFRetained<CVPixelBuffer>> {
    let mut buffer: *mut CVPixelBuffer = std::ptr::null_mut();
    // SAFETY: a live pool, and somewhere to put the buffer it makes.
    let status = unsafe { CVPixelBufferPool::create_pixel_buffer(None, pool, NonNull::from(&mut buffer)) };
    let buffer = NonNull::new(buffer).filter(|_| status == kCVReturnSuccess);
    let buffer =
        buffer.with_context(|| format!("Core Video could not make a pixel buffer (error {status})"))?;
    // SAFETY: the pool returned a buffer we now own.
    Ok(unsafe { CFRetained::from_raw(buffer) })
}

/// A pixel buffer's memory, locked while this lives.
struct Locked<'a> {
    buffer: &'a CVPixelBuffer,
    flags: CVPixelBufferLockFlags,
}

impl<'a> Locked<'a> {
    fn read(buffer: &'a CVPixelBuffer) -> Result<Locked<'a>> {
        Locked::new(buffer, CVPixelBufferLockFlags::ReadOnly)
    }

    fn write(buffer: &'a CVPixelBuffer) -> Result<Locked<'a>> {
        Locked::new(buffer, CVPixelBufferLockFlags::empty())
    }

    fn new(buffer: &'a CVPixelBuffer, flags: CVPixelBufferLockFlags) -> Result<Locked<'a>> {
        // SAFETY: a live buffer, unlocked when the guard drops.
        let status = unsafe { CVPixelBufferLockBaseAddress(buffer, flags) };
        if status != kCVReturnSuccess {
            bail!("Core Video could not lock a pixel buffer (error {status})");
        }
        Ok(Locked { buffer, flags })
    }

    /// The bytes of a buffer of one plane, `height` rows of them.
    fn bytes_mut(&mut self, height: usize) -> Result<&mut [u8]> {
        let base = CVPixelBufferGetBaseAddress(self.buffer);
        if base.is_null() {
            bail!("a pixel buffer has no memory");
        }
        let length = CVPixelBufferGetBytesPerRow(self.buffer) * height;
        // SAFETY: the buffer is locked for writing, and its base address
        // starts `height` rows of that many bytes.
        Ok(unsafe { std::slice::from_raw_parts_mut(base.cast::<u8>(), length) })
    }

    /// The bytes of plane `index`, `height` rows of them.
    fn plane(&self, index: usize, height: usize) -> Result<&[u8]> {
        if index >= CVPixelBufferGetPlaneCount(self.buffer) {
            bail!("a pixel buffer has no plane {index}");
        }
        let base = CVPixelBufferGetBaseAddressOfPlane(self.buffer, index);
        if base.is_null() {
            bail!("a pixel buffer has no memory");
        }
        let length = CVPixelBufferGetBytesPerRowOfPlane(self.buffer, index) * height;
        // SAFETY: the buffer is locked, and the plane's base address starts
        // `height` rows of that many bytes. (In 4:2:2, the chroma plane has
        // as many rows as the luma plane.)
        Ok(unsafe { std::slice::from_raw_parts(base.cast::<u8>(), length) })
    }
}

impl Drop for Locked<'_> {
    fn drop(&mut self) {
        // SAFETY: locked with these flags in Locked::new.
        unsafe { CVPixelBufferUnlockBaseAddress(self.buffer, self.flags) };
    }
}

fn first_track(asset: &AVURLAsset, media_type: &NSString) -> Option<Retained<AVAssetTrack>> {
    // The synchronous lookup is deprecated in favour of an asynchronous
    // one, but soup reads local files on a thread of its own, where waiting
    // is what it wants.
    // SAFETY: a media type AVFoundation defines.
    #[allow(deprecated)]
    let tracks = unsafe { asset.tracksWithMediaType(media_type) };
    tracks.firstObject()
}

/// The name Core Video tags Apple Log 2 footage with. Only macOS 26 and
/// later define it, and soup runs on earlier versions too, so it is looked
/// up when soup runs rather than linked. Earlier versions can't decode
/// Apple Log 2's tag anyway.
fn apple_log_2_name() -> Option<String> {
    unsafe extern "C" {
        fn dlsym(handle: *mut std::ffi::c_void, symbol: *const std::ffi::c_char) -> *mut std::ffi::c_void;
    }
    // dlfcn.h's RTLD_DEFAULT: search every image loaded.
    let everywhere = -2isize as *mut std::ffi::c_void;
    // SAFETY: a lookup by a nul-terminated name.
    let symbol = unsafe {
        dlsym(
            everywhere,
            c"kCVImageBufferLogTransferFunction_AppleLog2".as_ptr(),
        )
    };
    let symbol = NonNull::new(symbol.cast::<*const CFString>())?;
    // SAFETY: the symbol is Core Video's constant, a CFStringRef that lives
    // as long as the process.
    let name = unsafe { symbol.read().as_ref() }?;
    Some(name.to_string())
}

/// The format of a track's samples, or of the first of them if it has
/// several.
fn format_description(track: &AVAssetTrack) -> Option<CFRetained<CMFormatDescription>> {
    // SAFETY: a property read.
    let descriptions = unsafe { track.formatDescriptions() };
    let first = descriptions.firstObject()?;
    // SAFETY: AVAssetTrack documents formatDescriptions as an array of
    // CMFormatDescriptionRef, which are CF objects.
    let description = unsafe { &*(Retained::as_ptr(&first) as *const CMFormatDescription) };
    Some(description.retain())
}

fn media_type(media_type: Option<&'static NSString>) -> Result<&'static NSString> {
    media_type.context("AVFoundation is missing a media type")
}

/// The number of quarter turns clockwise a track's transform makes, as
/// AVFoundation's coordinates run down from the top left.
fn quarter_turns(transform: &CGAffineTransform) -> u32 {
    let angle = transform.b.atan2(transform.a);
    let quarters = (angle / std::f64::consts::FRAC_PI_2).round() as i32;
    quarters.rem_euclid(4) as u32
}

/// RGBA `pixels`, `width` by `height`, turned `turns` quarter turns
/// clockwise. Returns the pixels and their new width and height.
fn turned(pixels: Vec<f32>, width: usize, height: usize, turns: u32) -> (Vec<f32>, usize, usize) {
    if turns == 0 {
        return (pixels, width, height);
    }
    let (new_width, new_height) = if turns % 2 == 1 {
        (height, width)
    } else {
        (width, height)
    };
    let mut turned = vec![0.0f32; pixels.len()];
    for y in 0..height {
        for x in 0..width {
            let (to_x, to_y) = match turns {
                1 => (height - 1 - y, x),
                2 => (width - 1 - x, height - 1 - y),
                _ => (y, width - 1 - x),
            };
            let from = (y * width + x) * 4;
            let to = (to_y * new_width + to_x) * 4;
            turned[to..to + 4].copy_from_slice(&pixels[from..from + 4]);
        }
    }
    (turned, new_width, new_height)
}

pub(crate) fn threads() -> usize {
    std::thread::available_parallelism().map_or(4, |threads| threads.get())
}

/// A Core Video constant as the Foundation string it is bridged to.
fn as_ns_string(key: &CFString) -> &NSString {
    // SAFETY: CFString and NSString are toll-free bridged, so one is the
    // other.
    unsafe { &*(key as *const CFString as *const NSString) }
}

fn ns_error(error: &NSError) -> anyhow::Error {
    anyhow::anyhow!("{}", error.localizedDescription())
}

fn reader_error(reader: &AVAssetReader) -> String {
    // SAFETY: a property read.
    match unsafe { reader.error() } {
        Some(error) => error.localizedDescription().to_string(),
        None => "AVFoundation gave no reason".to_owned(),
    }
}

fn writer_error(writer: &AVAssetWriter) -> String {
    // SAFETY: a property read.
    match unsafe { writer.error() } {
        Some(error) => error.localizedDescription().to_string(),
        None => "AVFoundation gave no reason".to_owned(),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A 3×2 frame whose pixels are numbered 0 to 5 in their red channel.
    fn numbered() -> Vec<f32> {
        (0..6).flat_map(|number| [number as f32, 0.0, 0.0, 1.0]).collect()
    }

    fn reds(pixels: &[f32]) -> Vec<f32> {
        pixels.as_chunks::<4>().0.iter().map(|pixel| pixel[0]).collect()
    }

    #[test]
    fn a_quarter_turn_puts_the_left_column_on_top() {
        // 0 1 2      3 0
        // 3 4 5  ->  4 1
        //            5 2
        let (pixels, width, height) = turned(numbered(), 3, 2, 1);
        assert_eq!((width, height), (2, 3));
        assert_eq!(reds(&pixels), [3.0, 0.0, 4.0, 1.0, 5.0, 2.0]);
    }

    #[test]
    fn a_half_turn_reverses_the_frame() {
        let (pixels, width, height) = turned(numbered(), 3, 2, 2);
        assert_eq!((width, height), (3, 2));
        assert_eq!(reds(&pixels), [5.0, 4.0, 3.0, 2.0, 1.0, 0.0]);
    }

    /// Writes a silent ProRes clip of `frames` flat grey frames, each a
    /// little lighter than the last, into a folder of its own, and returns
    /// the folder and the clip.
    pub(crate) fn test_clip(name: &str, frames: u64) -> (PathBuf, PathBuf) {
        let folder = std::env::temp_dir().join(format!("soup-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join("clip.mov");
        let (width, height) = (64, 48);
        let mut writer = Writer::create(&path, width, height, None).unwrap();
        for frame in 0..frames {
            let grey = test_grey(frame);
            let print = [grey, grey, grey, 1.0].repeat(width * height);
            // SAFETY: CMTime arithmetic.
            let time = unsafe { CMTime::with_epoch(frame as i64, 24, 0) };
            writer.append(&print, width, height, time).unwrap();
        }
        writer.finish().unwrap();
        (folder, path)
    }

    /// The print value of frame `frame` of `test_clip`, encoded with the
    /// sRGB curve.
    fn test_grey(frame: u64) -> f32 {
        0.4 + 0.1 * frame as f32
    }

    #[test]
    fn a_written_clip_reads_back_frame_by_frame() {
        let (folder, path) = test_clip("video-test", 3);
        let clip = Clip::open(&path, Log::Auto).unwrap();
        assert_eq!((clip.width, clip.height, clip.frames), (64, 48, 3));
        assert_eq!(clip.footage.describe(), "Rec.709, Rec.709 primaries");

        let frame = clip.frame_at(1.0 / 24.0).unwrap();
        assert_eq!(frame.index, 1);
        // The print's light, encoded for a 2.4-gamma screen, then read as
        // camera footage with BT.709's curve.
        let light = appearance::srgb_decode(f64::from(test_grey(1))) as f32;
        let signal = light.powf(1.0 / 2.4);
        let expected = Curve::Rec709.decode(signal, Levels::Video);
        let middle = (24 * 64 + 32) * 4;
        let read = frame.scene.pixels[middle + 1];
        assert!(
            (read - expected).abs() < 0.01 * expected,
            "read {read}, expected {expected}"
        );

        let indices: Vec<u64> = clip.frames().unwrap().map(|frame| frame.unwrap().index).collect();
        assert_eq!(indices, [0, 1, 2]);
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn a_stopped_render_leaves_nothing() {
        let (folder, path) = test_clip("video-stop-test", 3);
        let clip = Clip::open(&path, Log::Auto).unwrap();
        let gpu = Gpu::open().unwrap();
        let mut models = Models::new(crate::optics::Target::Cpu);
        let settings = test_settings();
        let film = folder.join("film.mov");
        let rendered = render(&gpu, &mut models, &clip, clip.whole(), &settings, &film, |_| {
            ControlFlow::Break(())
        })
        .unwrap();
        assert_eq!(rendered, Rendered::Stopped);
        let left: Vec<_> = std::fs::read_dir(&folder)
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert_eq!(left, ["clip.mov"]);
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn a_render_prints_every_frame_at_the_metered_exposure() {
        let (folder, path) = test_clip("video-render-test", 3);
        let clip = Clip::open(&path, Log::Auto).unwrap();
        let gpu = Gpu::open().unwrap();
        let mut models = Models::new(crate::optics::Target::Cpu);
        let settings = test_settings();
        let printing = lock_print(&gpu, &mut models, &clip, &settings, 0.0).unwrap();
        assert!(!printing.auto_print);

        let film = folder.join("film.mov");
        let mut reports = Vec::new();
        let rendered = render(
            &gpu,
            &mut models,
            &clip,
            clip.whole(),
            &printing,
            &film,
            |progress| {
                reports.push(progress.done);
                ControlFlow::Continue(())
            },
        )
        .unwrap();
        assert_eq!(rendered, Rendered::Finished);
        assert_eq!(reports, [1, 2, 3]);

        // The frames get lighter, and with one print exposure for them
        // all, so do their prints.
        let developed = Clip::open(&film, Log::Auto).unwrap();
        let greens: Vec<f32> = developed
            .frames()
            .unwrap()
            .map(|frame| {
                let scene = frame.unwrap().scene;
                scene.pixels[(24 * 64 + 32) * 4 + 1]
            })
            .collect();
        assert_eq!(greens.len(), 3);
        assert!(greens[0] < greens[1] && greens[1] < greens[2], "{greens:?}");
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn a_span_holds_the_frames_shown_between_its_times() {
        let (folder, path) = test_clip("video-span-test", 5);
        let clip = Clip::open(&path, Log::Auto).unwrap();
        let frame = 1.0 / 24.0;
        assert_eq!(clip.span(None, None).unwrap(), clip.whole());
        assert_eq!(
            clip.span(Some(frame), Some(3.0 * frame)).unwrap(),
            Span { first: 1, last: 2 }
        );
        // A span that runs past the end stops at the last frame.
        assert_eq!(
            clip.span(Some(3.0 * frame), Some(10.0)).unwrap(),
            Span { first: 3, last: 4 }
        );
        assert!(clip.span(Some(10.0), None).is_err());
        assert!(clip.span(Some(3.0 * frame), Some(2.0 * frame)).is_err());
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn a_render_of_a_span_holds_those_frames_as_the_whole_render_does() {
        let (folder, path) = test_clip("video-span-render-test", 5);
        let clip = Clip::open(&path, Log::Auto).unwrap();
        let gpu = Gpu::open().unwrap();
        let mut models = Models::new(crate::optics::Target::Cpu);
        let printing = lock_print(&gpu, &mut models, &clip, &test_settings(), 0.0).unwrap();
        let mut greens = |span: Span, name: &str| -> Vec<f32> {
            let film = folder.join(name);
            render(&gpu, &mut models, &clip, span, &printing, &film, |_| {
                ControlFlow::Continue(())
            })
            .unwrap();
            let developed = Clip::open(&film, Log::Auto).unwrap();
            developed
                .frames()
                .unwrap()
                .map(|frame| frame.unwrap().scene.pixels[(24 * 64 + 32) * 4 + 1])
                .collect()
        };
        let whole = greens(clip.whole(), "whole.mov");
        let part = greens(Span { first: 1, last: 3 }, "part.mov");
        assert_eq!(whole.len(), 5);
        assert_eq!(part, whole[1..4]);
        std::fs::remove_dir_all(&folder).unwrap();
    }

    pub(crate) fn test_settings() -> Settings {
        Settings {
            stock: crate::stock::by_name("portra400").unwrap(),
            exposure_stops: 0.0,
            push_stops: 0.0,
            seed: 1,
            frame_long_mm: SUPER_35_MM,
            clip_boost: 4.0,
            print_stops: 0.0,
            print_contrast: 1.0,
            warmth: 0.0,
            tint: 0.0,
            auto_print: true,
            printing: develop::Printing::Scanner,
            paper_colour: ColourSpace::Srgb,
            negative: false,
            weave: 0.0,
            flicker: 0.0,
            crop: crop::WHOLE,
        }
    }

    #[test]
    fn a_phone_held_upright_turns_a_quarter() {
        // The transform phones record for portrait video.
        let portrait = CGAffineTransform {
            a: 0.0,
            b: 1.0,
            c: -1.0,
            d: 0.0,
            tx: 1080.0,
            ty: 0.0,
        };
        assert_eq!(quarter_turns(&portrait), 1);
    }
}
