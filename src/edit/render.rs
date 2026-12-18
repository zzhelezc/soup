//! Renders a clip on a thread of its own, with its own GPU and Neural
//! Engine models, so the window keeps previewing while every frame is
//! developed.

use std::ops::ControlFlow;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::thread::JoinHandle;

use anyhow::{Context, Result};

use crate::develop::Settings;
use crate::gpu::Gpu;
use crate::optics::{self, Models};
use crate::video::{self, Clip, Log, Progress, Rendered, Span};

/// A render in progress.
pub(super) struct Rendering {
    /// Where the film is saved once it is finished.
    pub(super) path: PathBuf,
    stop: Arc<AtomicBool>,
    updates: Receiver<Update>,
    thread: Option<JoinHandle<()>>,
}

/// What the rendering thread reports.
pub(super) enum Update {
    /// The lab metered the frame, and prints every frame this many stops
    /// brighter.
    Metered {
        print_correction_stops: f32,
    },
    Progress(Progress),
    /// The render ended: finished and saved, stopped, or failed.
    Ended(Result<Rendered>),
}

/// What to render.
pub(super) struct Job {
    pub(super) clip: PathBuf,
    pub(super) log: Log,
    pub(super) optics: optics::Target,
    pub(super) settings: Settings,
    /// The frame the lab meters, in seconds from the start.
    pub(super) meter_at: f64,
    /// The frames to render.
    pub(super) span: Span,
    pub(super) path: PathBuf,
}

impl Rendering {
    pub(super) fn start(job: Job) -> Result<Rendering> {
        let stop = Arc::new(AtomicBool::new(false));
        let (sender, updates) = mpsc::channel();
        let path = job.path.clone();
        let stopping = stop.clone();
        let thread = std::thread::Builder::new()
            .name("soup render".to_owned())
            .spawn(move || {
                let ended = render(&job, &stopping, &|update| {
                    let _ = sender.send(update);
                });
                let _ = sender.send(Update::Ended(ended));
            })
            .context("could not start a thread to render on")?;
        Ok(Rendering {
            path,
            stop,
            updates,
            thread: Some(thread),
        })
    }

    /// Asks the render to stop after the frame it is developing.
    pub(super) fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }

    /// The next thing the thread reported, if there is one.
    pub(super) fn update(&self) -> Option<Update> {
        self.updates.try_recv().ok()
    }
}

impl Drop for Rendering {
    /// Stops the render, which deletes what it wrote, and waits for the
    /// thread to end.
    fn drop(&mut self) {
        self.stop();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn render(job: &Job, stop: &AtomicBool, report: &dyn Fn(Update)) -> Result<Rendered> {
    let gpu = Gpu::open()?;
    let mut models = Models::new(job.optics);
    let clip = Clip::open(&job.clip, job.log)?;
    let printing = video::lock_print(&gpu, &mut models, &clip, &job.settings, job.meter_at)?;
    if job.settings.auto_print {
        report(Update::Metered {
            print_correction_stops: printing.print_stops - job.settings.print_stops,
        });
    }
    video::render(
        &gpu,
        &mut models,
        &clip,
        job.span,
        &printing,
        &job.path,
        |progress| {
            report(Update::Progress(*progress));
            if stop.load(Ordering::Relaxed) {
                ControlFlow::Break(())
            } else {
                ControlFlow::Continue(())
            }
        },
    )
}
