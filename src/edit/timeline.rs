//! The timeline under a clip's picture: a slider over its frames, and the
//! time and number of the frame on screen.

use objc2::rc::Retained;
use objc2::{MainThreadMarker, sel};
use objc2_app_kit::{
    NSAutoresizingMaskOptions, NSColor, NSFont, NSSlider, NSTextAlignment, NSTextField, NSView,
};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_foundation::NSString;

use super::Target;

/// Height of the timeline, in points.
pub(super) const TIMELINE_HEIGHT: f64 = 34.0;

/// Width of the time and frame number, at the right.
const TIME_WIDTH: f64 = 210.0;

pub(super) struct Timeline {
    slider: Retained<NSSlider>,
    time: Retained<NSTextField>,
    frames: u64,
    frame_rate: f64,
}

impl Timeline {
    /// Adds a timeline over `frames` frames to `parent`, filling `frame`.
    /// Moving it sends `changed:` to `target`.
    pub(super) fn new(
        mtm: MainThreadMarker,
        parent: &NSView,
        frame: CGRect,
        target: &Target,
        frames: u64,
        frame_rate: f64,
    ) -> Timeline {
        let gap = 12.0;
        let slider_width = frame.size.width - TIME_WIDTH - gap;
        // SAFETY: the target is an object with the `changed:` method.
        let slider = unsafe {
            NSSlider::sliderWithValue_minValue_maxValue_target_action(
                0.0,
                0.0,
                frames.saturating_sub(1) as f64,
                Some(target),
                Some(sel!(changed:)),
                mtm,
            )
        };
        slider.setContinuous(true);
        slider.setFrame(CGRect {
            origin: CGPoint {
                x: frame.origin.x,
                y: frame.origin.y + (frame.size.height - 22.0) / 2.0,
            },
            size: CGSize {
                width: slider_width,
                height: 22.0,
            },
        });
        slider.setAutoresizingMask(
            NSAutoresizingMaskOptions::ViewWidthSizable | NSAutoresizingMaskOptions::ViewMaxYMargin,
        );
        slider.setToolTip(Some(&NSString::from_str(
            "Choose the frame to set the look on. Render meters this frame for the whole clip.",
        )));
        parent.addSubview(&slider);

        let time = NSTextField::labelWithString(&NSString::from_str(""), mtm);
        time.setFont(Some(&NSFont::monospacedDigitSystemFontOfSize_weight(11.0, 0.0)));
        time.setTextColor(Some(&NSColor::colorWithWhite_alpha(0.72, 1.0)));
        time.setAlignment(NSTextAlignment::Right);
        time.setFrame(CGRect {
            origin: CGPoint {
                x: frame.origin.x + slider_width + gap,
                y: frame.origin.y + (frame.size.height - 16.0) / 2.0,
            },
            size: CGSize {
                width: TIME_WIDTH,
                height: 16.0,
            },
        });
        time.setAutoresizingMask(
            NSAutoresizingMaskOptions::ViewMinXMargin | NSAutoresizingMaskOptions::ViewMaxYMargin,
        );
        parent.addSubview(&time);

        let timeline = Timeline {
            slider,
            time,
            frames,
            frame_rate,
        };
        timeline.show_time();
        timeline
    }

    /// The number of the frame chosen, from 0.
    fn frame(&self) -> u64 {
        (self.slider.doubleValue().round().max(0.0) as u64).min(self.frames.saturating_sub(1))
    }

    /// When the frame chosen is shown, in seconds from the start.
    pub(super) fn at(&self) -> f64 {
        self.frame() as f64 / self.frame_rate
    }

    /// Shows the chosen frame's time and number beside the slider.
    pub(super) fn show_time(&self) {
        let frame = self.frame();
        // Time codes count whole frames, so 29.97 frames a second counts
        // to 30.
        let per_second = (self.frame_rate.round() as u64).max(1);
        let seconds = frame / per_second;
        let text = format!(
            "{}:{:02}:{:02} · frame {} of {}",
            seconds / 60,
            seconds % 60,
            frame % per_second,
            frame + 1,
            self.frames
        );
        self.time.setStringValue(&NSString::from_str(&text));
    }
}
