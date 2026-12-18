//! The timeline under a clip's picture: a slider over its frames, buttons
//! that choose which of them to render, and the time and number of the
//! frame on screen.

use objc2::rc::Retained;
use objc2::{MainThreadMarker, sel};
use objc2_app_kit::{
    NSAutoresizingMaskOptions, NSButton, NSFont, NSSlider, NSTextAlignment, NSTextField, NSView,
};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_foundation::NSString;

use super::Target;
use super::look::{self, Track};
use crate::video::Span;

/// Height of the timeline, in points.
pub(super) const TIMELINE_HEIGHT: f64 = 34.0;

/// Width of the time and frame number, at the right.
const TIME_WIDTH: f64 = 210.0;

/// Width of each button beside the slider.
const BUTTON_WIDTH: f64 = 84.0;

pub(super) struct Timeline {
    slider: Retained<NSSlider>,
    time: Retained<NSTextField>,
    /// Start here, End here and Whole clip.
    buttons: Vec<Retained<NSButton>>,
    frames: u64,
    frame_rate: f64,
    /// The frames a render renders.
    span: Span,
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
        let buttons = [
            ("Start here", sel!(renderFrom:), "Renders from this frame"),
            (
                "End here",
                sel!(renderTo:),
                "Renders up to and including this frame",
            ),
            ("Whole clip", sel!(renderWhole:), "Renders every frame"),
        ];
        let buttons_width = BUTTON_WIDTH * buttons.len() as f64;
        let slider_width = frame.size.width - buttons_width - TIME_WIDTH - 2.0 * gap;
        let slider = look::slider(
            mtm,
            Track::Plain,
            (0.0, frames.saturating_sub(1) as f64),
            0.0,
            target,
            sel!(changed:),
        );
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

        let mut made_buttons = Vec::with_capacity(buttons.len());
        for (index, (title, action, tip)) in buttons.into_iter().enumerate() {
            // SAFETY: the target is an object with the action's method.
            let button = unsafe {
                NSButton::buttonWithTitle_target_action(
                    &NSString::from_str(title),
                    Some(target),
                    Some(action),
                    mtm,
                )
            };
            look::flat_button(&button, false);
            button.setToolTip(Some(&NSString::from_str(tip)));
            button.setFrame(CGRect {
                origin: CGPoint {
                    x: frame.origin.x + slider_width + gap + BUTTON_WIDTH * index as f64,
                    y: frame.origin.y + (frame.size.height - 24.0) / 2.0,
                },
                size: CGSize {
                    width: BUTTON_WIDTH,
                    height: 24.0,
                },
            });
            button.setAutoresizingMask(
                NSAutoresizingMaskOptions::ViewMinXMargin | NSAutoresizingMaskOptions::ViewMaxYMargin,
            );
            parent.addSubview(&button);
            made_buttons.push(button);
        }

        let time = NSTextField::labelWithString(&NSString::from_str(""), mtm);
        time.setFont(Some(&NSFont::monospacedDigitSystemFontOfSize_weight(11.0, 0.0)));
        time.setTextColor(Some(&look::grey(look::LABEL, 1.0)));
        time.setAlignment(NSTextAlignment::Right);
        // Two lines: the frame on screen, and what a render renders.
        time.setFrame(CGRect {
            origin: CGPoint {
                x: frame.origin.x + slider_width + buttons_width + 2.0 * gap,
                y: frame.origin.y + (frame.size.height - 30.0) / 2.0,
            },
            size: CGSize {
                width: TIME_WIDTH,
                height: 30.0,
            },
        });
        time.setAutoresizingMask(
            NSAutoresizingMaskOptions::ViewMinXMargin | NSAutoresizingMaskOptions::ViewMaxYMargin,
        );
        parent.addSubview(&time);

        let timeline = Timeline {
            slider,
            time,
            buttons: made_buttons,
            frames,
            frame_rate,
            span: Span {
                first: 0,
                last: frames.saturating_sub(1),
            },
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

    /// The frames a render renders.
    pub(super) fn span(&self) -> Span {
        self.span
    }

    /// Renders from the chosen frame, and to the end if that was before
    /// it.
    pub(super) fn start_here(&mut self) {
        self.span.first = self.frame();
        if self.span.last < self.span.first {
            self.span.last = self.frames.saturating_sub(1);
        }
        self.show_time();
    }

    /// Renders up to and including the chosen frame, and from the start
    /// if that was after it.
    pub(super) fn end_here(&mut self) {
        self.span.last = self.frame();
        if self.span.first > self.span.last {
            self.span.first = 0;
        }
        self.show_time();
    }

    /// Renders every frame.
    pub(super) fn render_whole(&mut self) {
        self.span = Span {
            first: 0,
            last: self.frames.saturating_sub(1),
        };
        self.show_time();
    }

    /// Hides the timeline, or shows it again.
    pub(super) fn set_hidden(&self, hidden: bool) {
        self.slider.setHidden(hidden);
        self.time.setHidden(hidden);
        for button in &self.buttons {
            button.setHidden(hidden);
        }
    }

    /// Shows the chosen frame's time and number beside the slider, and
    /// under them the frames a render renders.
    pub(super) fn show_time(&self) {
        let frame = self.frame();
        let rendering = if self.span.frames() == self.frames {
            "Renders the whole clip".to_owned()
        } else {
            format!(
                "Renders {} to {} · {:.1} s",
                self.time_code(self.span.first),
                self.time_code(self.span.last),
                self.span.frames() as f64 / self.frame_rate
            )
        };
        let text = format!(
            "{} · frame {} of {}\n{rendering}",
            self.time_code(frame),
            frame + 1,
            self.frames
        );
        self.time.setStringValue(&NSString::from_str(&text));
    }

    /// The time code of frame `index`: minutes, seconds and frames.
    fn time_code(&self, index: u64) -> String {
        // Time codes count whole frames, so 29.97 frames a second counts
        // to 30.
        let per_second = (self.frame_rate.round() as u64).max(1);
        let seconds = index / per_second;
        format!("{}:{:02}:{:02}", seconds / 60, seconds % 60, index % per_second)
    }
}
