//! What takes a while: it runs on another thread, it says how it goes and it can wait or stop.

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use fardo_archive::{Answer, Conflict, Control, Error};
use gpui_kit::*;

use crate::state::format;
use crate::state::pace::Pace;

/// How often the progress shows.
const TICK: Duration = Duration::from_millis(150);

/// What a job does.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Work {
    Extract(PathBuf),
    /// Extracts for the clipboard, or to open a file.
    Prepare,
    Compress,
    Save,
    Test,
    Convert,
}

/// A task that is running.
pub(super) struct Job {
    pub work: Work,
    pub control: Control,
    pace: Pace,
    /// The entries that are done.
    pub finished: HashSet<usize>,
    /// The file somebody is being asked about.
    pub asking: Option<String>,
}

impl Job {
    pub(super) fn new(work: Work, control: Control) -> Self {
        Self {
            work,
            control,
            pace: Pace::default(),
            finished: HashSet::new(),
            asking: None,
        }
    }

    /// Notes how it goes, a few times per second.
    pub(super) fn sample(&mut self) {
        self.finished.extend(self.control.take_finished());
        if self.control.is_paused() || self.asking.is_some() {
            self.pace.restart();
        } else {
            self.pace.note(Instant::now(), self.control.progress().done);
        }
    }

    /// How much of it is done, from 0 to 1.
    pub(super) fn share(&self) -> f32 {
        let progress = self.control.progress();
        match progress.total {
            0 => 0.0,
            total => (progress.done as f64 / total as f64) as f32,
        }
    }

    /// `178.4 MB of 434.5 MB · 310 MB/s · 1 s left`.
    pub(super) fn detail(&self) -> String {
        let progress = self.control.progress();
        if progress.total == 0 {
            return String::new();
        }
        let done = progress.done.min(progress.total);
        let mut parts = vec![
            rust_i18n::t!(
                "progress.done_of",
                done = format::bytes(done),
                total = format::bytes(progress.total)
            )
            .into_owned(),
        ];
        if self.control.is_paused() {
            parts.push(rust_i18n::t!("progress.paused").into_owned());
        } else if self.asking.is_none() {
            parts.extend(self.pace.speed().map(format::rate));
            parts.extend(self.pace.left(progress.total).map(format::time_left));
        }
        parts.join(" · ")
    }

    pub(super) fn toggle_paused(&mut self) {
        self.control.set_paused(!self.control.is_paused());
    }
}

/// A conflict and where its answer goes. Losing the sender cancels the task.
pub(super) type Question = (Conflict, mpsc::Sender<Answer>);

/// Asks from the thread of a task, and waits.
pub(super) struct Asker(async_channel::Sender<Question>);

impl Asker {
    pub(super) fn ask(&self, conflict: Conflict) -> Answer {
        let (reply, answer) = mpsc::channel();
        match self.0.send_blocking((conflict, reply)) {
            Ok(()) => answer.recv().unwrap_or(Answer::Cancel),
            Err(_) => Answer::Cancel,
        }
    }
}

/// Runs `work` on another thread. `on_question` shows the questions it has and `on_end` gets what
/// it returns. The task that is given back repaints the view while the work lasts.
pub(super) fn run<V: 'static, T: Send + 'static>(
    control: &Control,
    work: impl FnOnce(&Control, &Asker) -> Result<T, Error> + Send + 'static,
    on_question: impl Fn(&mut V, Question, &mut Window, &mut Context<V>) + 'static,
    on_end: impl FnOnce(&mut V, Result<T, Error>, &mut Window, &mut Context<V>) + 'static,
    window: &mut Window,
    cx: &mut Context<V>,
) {
    let (send, questions) = async_channel::unbounded();
    let control = control.clone();
    let ended = cx.background_spawn(async move { work(&control, &Asker(send)) });
    cx.spawn_in(window, async move |this, cx| {
        // The questions end when the work does: it drops the sender.
        while let Ok(question) = questions.recv().await {
            let asked = this.update_in(cx, |view, window, cx| {
                on_question(view, question, window, cx);
            });
            if asked.is_err() {
                return;
            }
        }
        let result = ended.await;
        let _ = this.update_in(cx, |view, window, cx| on_end(view, result, window, cx));
    })
    .detach();
}

/// Calls `sample` a few times per second until it says that there is nothing left.
pub(super) fn tick<V: 'static>(sample: fn(&mut V) -> bool, cx: &mut Context<V>) {
    cx.spawn(async move |this, cx| {
        loop {
            cx.background_executor().timer(TICK).await;
            let running = this.update(cx, |view, cx| {
                let running = sample(view);
                if running {
                    cx.notify();
                }
                running
            });
            if !running.unwrap_or(false) {
                break;
            }
        }
    })
    .detach();
}
