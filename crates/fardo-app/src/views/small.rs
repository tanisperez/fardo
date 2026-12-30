//! The window of the file managers: one row for each archive, with its progress, its questions and
//! how it ended.

use std::path::{Path, PathBuf};
use std::time::Duration;

use fardo_archive::{Answer, Control, Error, OnConflict};
use gpui_kit::assets::IconName;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::*;
use gpui_kit::prelude::*;
use gpui_kit::*;
use rust_i18n::t;
use telaio_app::window::WindowCorners as _;
use telaio_ui::components::{
    DangerButton, GhostButton, IconButton, PrimaryButton, ProgressBar, SecondaryButton,
    labelled_checkbox,
};

use crate::state::launch::{name_of, short};
use crate::state::locale::plural;
use crate::state::quick::{self, Answers, End, Order};
use crate::state::settings::Settings;
use crate::state::{errors, format};
use crate::theme::PaletteExt;
use crate::theme::metrics::{
    LOGO_SIZE, SMALL_ASK_HEIGHT, SMALL_ERROR_HEIGHT, SMALL_FOOTER_HEIGHT, SMALL_ICON,
    SMALL_MOST_ROWS, SMALL_ROW_HEIGHT, SMALL_TITLE_HEIGHT, SMALL_WINDOW_WIDTH,
};

use super::format_icon::format_icon;
use super::jobs::{self, Job, Question, Work};
use super::logo::logo;
use super::password::{password_field, password_input};
use super::root::AppView;

const CLEAN_UP: Duration = Duration::from_millis(50);

struct Task {
    order: Order,
    answers: Answers,
    state: State,
}

enum State {
    Waiting,
    Running(Box<Job>),
    /// It needs a password to go on.
    Password {
        input: Entity<InputState>,
        error: Option<String>,
        _typed: Subscription,
    },
    /// It would take many times its size.
    Grows(u64, u64),
    Done {
        text: String,
        /// Something stayed out.
        partly: bool,
        open: PathBuf,
    },
    Failed(String),
    Cancelled,
}

/// A name that is taken.
struct Taken {
    question: Question,
    all: bool,
}

/// The small window.
pub struct SmallView {
    pub settings: Settings,
    home: Option<PathBuf>,
    focus: FocusHandle,
    tasks: Vec<Task>,
    taken: Option<Taken>,
    scroll: ScrollHandle,
}

impl SmallView {
    pub fn new(
        settings: Settings,
        orders: Vec<Order>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        let tasks: Vec<Task> = orders
            .into_iter()
            .map(|order| Task {
                order,
                answers: Answers::default(),
                state: State::Waiting,
            })
            .collect();
        let mut view = Self {
            home: dirs::home_dir(),
            focus,
            tasks,
            settings,
            taken: None,
            scroll: ScrollHandle::new(),
        };
        view.next(window, cx);
        // The room of the shadow is only known once there is a frame.
        cx.on_next_frame(window, |view, window, _| view.fit(window));
        view
    }

    /// The height of the window that opens for some tasks.
    pub fn first_height(tasks: usize) -> f32 {
        SMALL_TITLE_HEIGHT + tasks.clamp(1, SMALL_MOST_ROWS) as f32 * SMALL_ROW_HEIGHT
    }

    /// Starts the next one, when none runs and none asks.
    fn next(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let busy = self.tasks.iter().any(|task| {
            matches!(
                task.state,
                State::Running(_) | State::Password { .. } | State::Grows(..)
            )
        });
        let waiting = self
            .tasks
            .iter()
            .position(|task| matches!(task.state, State::Waiting));
        if let Some(index) = waiting.filter(|_| !busy) {
            self.start(index, window, cx);
        }
        self.fit(window);
        cx.notify();
    }

    fn start(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(task) = self.tasks.get_mut(index) else {
            return;
        };
        let control = Control::new();
        let work = match &task.order {
            Order::Extract { .. } => Work::Extract(PathBuf::new()),
            Order::Compress { .. } => Work::Compress,
        };
        task.state = State::Running(Box::new(Job::new(work, control.clone())));
        let (order, answers) = (task.order.clone(), task.answers.clone());
        let settings = self.settings.clone();
        jobs::run(
            &control,
            move |control, asker| {
                quick::run(&order, &answers, &settings, control, &|conflict| {
                    asker.ask(conflict)
                })
            },
            |view: &mut Self, question, window, cx| {
                if let Some(job) = view.running() {
                    job.asking = Some(name_of(&question.0.path));
                }
                view.taken = Some(Taken {
                    question,
                    all: false,
                });
                view.fit(window);
                window.activate_window();
                cx.notify();
            },
            move |view, end, window, cx| {
                view.ended(index, end, window, cx);
                view.next(window, cx);
            },
            window,
            cx,
        );
        jobs::tick(
            |view: &mut Self| match view.running() {
                Some(job) => {
                    job.sample();
                    true
                }
                None => false,
            },
            cx,
        );
    }

    fn running(&mut self) -> Option<&mut Job> {
        self.tasks
            .iter_mut()
            .find_map(|task| match &mut task.state {
                State::Running(job) => Some(&mut **job),
                _ => None,
            })
    }

    fn ended(
        &mut self,
        index: usize,
        end: Result<End, Error>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.taken = None;
        let state = match end {
            Ok(End::Grows { times, size }) => State::Grows(times, size),
            Ok(End::Extracted {
                files,
                missing,
                folder,
            }) => {
                let place = short(&folder, self.home.as_deref());
                let count = telaio_app::number::format_integer(files as u64);
                let text = match (files, missing) {
                    (1, 0) => t!("done.extracted.one", folder = place).into_owned(),
                    (_, 0) => {
                        t!("done.extracted.other", count = count, folder = place).into_owned()
                    }
                    _ => plural("small.missing", missing),
                };
                State::Done {
                    text,
                    partly: missing > 0,
                    open: folder,
                }
            }
            Ok(End::Compressed {
                path,
                size,
                original_size,
                missing,
            }) => State::Done {
                text: match missing {
                    0 => format!(
                        "{}, {}",
                        name_of(&path),
                        t!(
                            "small.size",
                            size = format::bytes(size),
                            original = format::bytes(original_size)
                        )
                    ),
                    _ => plural("done.left_out", missing),
                },
                partly: missing > 0,
                open: path,
            },
            Err(Error::Cancelled) => State::Cancelled,
            Err(error @ (Error::PasswordNeeded | Error::WrongPassword)) => {
                let wrong = matches!(error, Error::WrongPassword);
                self.ask_password(wrong.then(|| errors::message(&error)), window, cx)
            }
            Err(error) => {
                log::warn!("a task failed: {}", super::extracting::kind(&error));
                State::Failed(errors::message(&error))
            }
        };
        // The only one was cancelled: there is nothing to see.
        if matches!(state, State::Cancelled) && self.tasks.len() == 1 {
            window.remove_window();
        }
        if let Some(task) = self.tasks.get_mut(index) {
            task.state = state;
        }
    }

    fn ask_password(
        &mut self,
        error: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> State {
        let input = password_input(t!("password.placeholder"), window, cx);
        let typed = cx.subscribe_in(&input, window, |view, _, event, window, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                view.go_on(window, cx);
            }
        });
        input.update(cx, |input, cx| input.focus(window, cx));
        window.activate_window();
        State::Password {
            input,
            error,
            _typed: typed,
        }
    }

    /// The task that waits for an answer.
    fn asking(&self) -> Option<usize> {
        self.tasks
            .iter()
            .position(|task| matches!(task.state, State::Password { .. } | State::Grows(..)))
    }

    /// Goes on with the task that asked.
    fn go_on(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(index) = self.asking() else {
            return;
        };
        let task = &mut self.tasks[index];
        match &task.state {
            State::Password { input, .. } => {
                let password = input.read(cx).value();
                if password.is_empty() {
                    return;
                }
                task.answers.password = Some(password.to_string());
            }
            _ => task.answers.grows = true,
        }
        self.focus.focus(window, cx);
        self.start(index, window, cx);
        self.fit(window);
        cx.notify();
    }

    fn cancel(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let alone = self.tasks.len() == 1;
        let Some(task) = self.tasks.get_mut(index) else {
            return;
        };
        match &task.state {
            State::Running(job) => {
                job.control.cancel();
                // Without its question the task ends too.
                self.taken = None;
            }
            _ if alone => window.remove_window(),
            _ => {
                task.state = State::Cancelled;
                self.next(window, cx);
            }
        }
        cx.notify();
    }

    fn answer(&mut self, action: OnConflict, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(taken) = self.taken.take() {
            let _ = taken.question.1.send(Answer::Do {
                action,
                all: taken.all,
            });
        }
        if let Some(job) = self.running() {
            job.asking = None;
        }
        self.fit(window);
        cx.notify();
    }

    fn retry(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(task) = self.tasks.get_mut(index) {
            task.state = State::Waiting;
            self.next(window, cx);
        }
    }

    /// Whether the window can close now: a task that runs cleans what it left half done first.
    pub fn should_close(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        self.taken = None;
        for task in &mut self.tasks {
            if matches!(task.state, State::Waiting) {
                task.state = State::Cancelled;
            }
        }
        let Some(job) = self.running() else {
            return true;
        };
        job.control.cancel();
        cx.spawn_in(window, async move |this, cx| {
            while this
                .update(cx, |view, _| view.running().is_some())
                .unwrap_or(false)
            {
                cx.background_executor().timer(CLEAN_UP).await;
            }
            let _ = cx.update(|window, _| window.remove_window());
        })
        .detach();
        false
    }

    fn row_height(&self, task: &Task) -> f32 {
        match &task.state {
            State::Password { error: Some(_), .. } => SMALL_ASK_HEIGHT + SMALL_ERROR_HEIGHT,
            State::Password { .. } => SMALL_ASK_HEIGHT,
            State::Running(_) if self.taken.is_some() => SMALL_ASK_HEIGHT,
            _ => SMALL_ROW_HEIGHT,
        }
    }

    /// Makes the window as tall as what it shows.
    fn fit(&mut self, window: &mut Window) {
        let rows: f32 = self
            .tasks
            .iter()
            .take(SMALL_MOST_ROWS)
            .map(|task| self.row_height(task))
            .sum();
        let footer = match self.has_footer() {
            true => SMALL_FOOTER_HEIGHT,
            false => 0.0,
        };
        // The size of a window counts its shadow.
        let Some(shadow) = window.client_inset().or(cfg!(windows).then_some(px(0.0))) else {
            return;
        };
        let around = shadow * 2.0;
        let wanted = size(
            px(SMALL_WINDOW_WIDTH) + around,
            px(SMALL_TITLE_HEIGHT + rows + footer) + around,
        );
        if window.bounds().size != wanted {
            window.resize(wanted);
        }
    }

    fn is_over(&self) -> bool {
        self.tasks.iter().all(|task| {
            matches!(
                task.state,
                State::Done { .. } | State::Failed(_) | State::Cancelled
            )
        })
    }

    fn has_footer(&self) -> bool {
        self.taken.is_some() || self.asking().is_some() || self.is_over()
    }

    fn title(&self) -> String {
        match self.tasks.as_slice() {
            [task] => match &task.order {
                Order::Extract { into: None, .. } => t!("small.extract_here"),
                Order::Extract { .. } => t!("action.extract"),
                Order::Compress { .. } => t!("action.compress"),
            }
            .into_owned(),
            tasks => t!(
                "small.tasks",
                count = telaio_app::number::format_integer(tasks.len() as u64)
            )
            .into_owned(),
        }
    }

    fn render_task(&self, index: usize, task: &Task, cx: &mut Context<Self>) -> AnyElement {
        let palette = cx.palette();
        let many = self.tasks.len() > 1;
        let name = task.order.name();
        let title = match (&task.state, &self.taken) {
            (State::Running(_), Some(taken)) => {
                t!("conflict.title", name = name_of(&taken.question.0.path)).into_owned()
            }
            (State::Password { .. }, _) => t!("password.text", name = name).into_owned(),
            (State::Running(_) | State::Waiting, None) if many => match &task.order {
                Order::Extract { .. } => t!("small.extracting", name = name),
                Order::Compress { .. } => t!("small.compressing", name = name),
            }
            .into_owned(),
            _ => name,
        };
        let detail = |text: String, color: Hsla| {
            div()
                .text_size(px(12.0))
                .line_height(px(16.0))
                .line_clamp(2)
                .text_color(color)
                .child(text)
                .into_any_element()
        };
        let muted = palette.fg_muted;
        let body = match (&task.state, &self.taken) {
            (State::Running(_), Some(taken)) => self.render_taken(taken, cx),
            (State::Running(job), None) => v_flex()
                .gap(px(5.0))
                .child(h_flex().w_full().child(ProgressBar::new(job.share())))
                .child(detail(job.detail(), muted))
                .into_any_element(),
            (State::Password { input, error, .. }, _) => {
                password_field(input, error.clone(), cx).into_any_element()
            }
            (State::Waiting, _) => detail(t!("small.waiting").into_owned(), muted),
            (State::Cancelled, _) => detail(t!("small.cancelled").into_owned(), muted),
            (State::Grows(times, size), _) => detail(
                t!(
                    "small.grows",
                    size = format::bytes(*size),
                    times = telaio_app::number::format_integer(*times)
                )
                .into_owned(),
                palette.warning,
            ),
            (State::Done { text, .. }, _) => detail(text.clone(), muted),
            (State::Failed(reason), _) => detail(reason.clone(), palette.danger),
        };
        h_flex()
            .flex_none()
            .h(px(self.row_height(task)))
            .px(px(16.0))
            .gap(px(14.0))
            .items_center()
            .when(index > 0, |row| {
                row.border_t_1().border_color(palette.border)
            })
            .child(format_icon(task.order.format(), SMALL_ICON))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap(px(5.0))
                    .child(
                        div()
                            .truncate()
                            .line_height(px(18.0))
                            .font_weight(FontWeight::MEDIUM)
                            .child(title),
                    )
                    .child(body),
            )
            .children(self.render_end(index, task, many, cx))
            .into_any_element()
    }

    /// The buttons or the mark at the end of a row.
    fn render_end(
        &self,
        index: usize,
        task: &Task,
        many: bool,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let palette = cx.palette();
        let cancel = |cx: &mut Context<Self>| {
            IconButton::new(("cancel", index), IconName::X)
                .large()
                .tooltip(t!("action.cancel"))
                .on_click(cx.listener(move |view, _, window, cx| view.cancel(index, window, cx)))
                .into_any_element()
        };
        match &task.state {
            State::Running(job) if self.taken.is_none() => {
                let (icon, label) = match job.control.is_paused() {
                    true => (IconName::Play, t!("progress.resume")),
                    false => (IconName::Pause, t!("progress.pause")),
                };
                vec![
                    h_flex()
                        .flex_none()
                        .child(
                            IconButton::new(("pause", index), icon)
                                .large()
                                .tooltip(label)
                                .on_click(cx.listener(|view, _, _, cx| {
                                    if let Some(job) = view.running() {
                                        job.toggle_paused();
                                        cx.notify();
                                    }
                                })),
                        )
                        .child(cancel(cx))
                        .into_any_element(),
                ]
            }
            State::Waiting => vec![cancel(cx)],
            State::Done { open, .. } if many => {
                let open = open.clone();
                vec![
                    IconButton::new(("open", index), IconName::FolderOpen)
                        .large()
                        .tooltip(t!("action.open_folder"))
                        .on_click(cx.listener(move |_, _, _, cx| show(&open, cx)))
                        .into_any_element(),
                ]
            }
            State::Done { partly, .. } => {
                let (icon, color) = match partly {
                    false => (IconName::Check, palette.success),
                    true => (IconName::TriangleAlert, palette.warning),
                };
                vec![
                    Icon::new(icon)
                        .flex_none()
                        .with_size(px(17.0))
                        .text_color(color)
                        .into_any_element(),
                ]
            }
            State::Failed(_) if many => vec![
                IconButton::new(("retry", index), IconName::RefreshCw)
                    .large()
                    .tooltip(t!("open.retry"))
                    .on_click(cx.listener(move |view, _, window, cx| view.retry(index, window, cx)))
                    .into_any_element(),
            ],
            _ => Vec::new(),
        }
    }

    fn render_taken(&self, taken: &Taken, cx: &mut Context<Self>) -> AnyElement {
        let palette = cx.palette();
        let conflict = &taken.question.0;
        let folder = conflict.path.parent().unwrap_or(Path::new(""));
        let about = format!(
            "{} · {} · {}",
            format::bytes(conflict.size),
            format::date(conflict.modified),
            short(folder, self.home.as_deref())
        );
        let weak = cx.weak_entity();
        v_flex()
            .gap(px(8.0))
            .child(
                div()
                    .truncate()
                    .text_size(px(12.0))
                    .text_color(palette.fg_muted)
                    .child(about),
            )
            .when(conflict.others > 0, |column| {
                column.child(
                    labelled_checkbox(
                        "small-all",
                        taken.all,
                        plural("conflict.all", conflict.others),
                        &palette,
                    )
                    .on_change(move |checked, _, cx| {
                        let checked = *checked;
                        let _ = weak.update(cx, |view, cx| {
                            if let Some(taken) = &mut view.taken {
                                taken.all = checked;
                            }
                            cx.notify();
                        });
                    }),
                )
            })
            .into_any_element()
    }

    fn render_footer(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.has_footer() {
            return None;
        }
        let palette = cx.palette();
        let footer = h_flex()
            .flex_none()
            .h(px(SMALL_FOOTER_HEIGHT))
            .px(px(10.0))
            .gap(px(8.0))
            .items_center()
            .justify_end()
            .bg(palette.surface)
            .border_t_1()
            .border_color(palette.border);
        let close = |cx: &mut Context<Self>| {
            GhostButton::new("small-close", t!("action.close"))
                .on_click(cx.listener(|_, _, window, _| window.remove_window()))
        };
        let footer = if self.taken.is_some() {
            footer
                .child(
                    GhostButton::new("small-skip", t!("conflict.skip"))
                        .on_click(answering(OnConflict::Skip, cx)),
                )
                .child(div().flex_1())
                .child(
                    DangerButton::new("small-replace", t!("conflict.replace"))
                        .on_click(answering(OnConflict::Replace, cx)),
                )
                .child(
                    PrimaryButton::new("small-keep", t!("conflict.keep_both"))
                        .on_click(answering(OnConflict::KeepBoth, cx)),
                )
        } else if let Some(index) = self.asking() {
            let grows = matches!(self.tasks[index].state, State::Grows(..));
            let label = match grows {
                true => t!("growth.extract"),
                false => t!("action.continue"),
            };
            footer
                .child(
                    SecondaryButton::new("small-cancel", t!("action.cancel")).on_click(
                        cx.listener(move |view, _, window, cx| view.cancel(index, window, cx)),
                    ),
                )
                .child(
                    PrimaryButton::new("small-continue", label)
                        .on_click(cx.listener(|view, _, window, cx| view.go_on(window, cx))),
                )
        } else {
            match self.tasks.as_slice() {
                [task] => match (&task.state, &task.order) {
                    (State::Done { open, .. }, _) => {
                        let open = open.clone();
                        footer.child(close(cx)).child(
                            PrimaryButton::new("small-open", t!("action.open_folder")).on_click(
                                cx.listener(move |_, _, window, cx| {
                                    show(&open, cx);
                                    window.remove_window();
                                }),
                            ),
                        )
                    }
                    (State::Failed(_), Order::Extract { archive, .. }) => {
                        let archive = archive.clone();
                        footer
                            .child(
                                GhostButton::new("small-fardo", t!("small.open_in_fardo"))
                                    .on_click(cx.listener(move |_, _, window, cx| {
                                        AppView::open_window(std::slice::from_ref(&archive), cx);
                                        window.remove_window();
                                    })),
                            )
                            .child(
                                PrimaryButton::new("small-retry", t!("open.retry"))
                                    .icon(IconName::RefreshCw)
                                    .on_click(
                                        cx.listener(|view, _, window, cx| {
                                            view.retry(0, window, cx)
                                        }),
                                    ),
                            )
                    }
                    _ => footer.child(close(cx)),
                },
                _ => footer.child(close(cx)),
            }
        };
        Some(footer.into_any_element())
    }
}

/// What a button of a conflict does.
fn answering(
    action: OnConflict,
    cx: &mut Context<SmallView>,
) -> impl Fn(&ClickEvent, &mut Window, &mut App) + use<> {
    let weak = cx.weak_entity();
    move |_, window, cx| {
        let _ = weak.update(cx, |view, cx| view.answer(action, window, cx));
    }
}

/// Opens a folder, or the one of an archive with it selected.
fn show(path: &Path, cx: &App) {
    match path.is_dir() {
        true => cx.open_with_system(path),
        false => cx.reveal_path(path),
    }
}

impl Render for SmallView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = cx.palette();
        let rows: Vec<AnyElement> = self
            .tasks
            .iter()
            .enumerate()
            .map(|(index, task)| self.render_task(index, task, cx))
            .collect();
        v_flex()
            .id("small")
            .key_context("Small")
            .track_focus(&self.focus)
            .size_full()
            .bg(palette.bg)
            .window_corners(window, cx)
            .text_color(palette.fg)
            .on_key_down(cx.listener(|view, event: &KeyDownEvent, window, cx| {
                if event.keystroke.key == "escape" && view.should_close(window, cx) {
                    window.remove_window();
                }
            }))
            .child(
                telaio_app::window::title_bar(window, cx)
                    // Without this, the button of Linux closes the window and nothing asks before.
                    .on_close_window(cx.listener(|view, _, window, cx| {
                        if view.should_close(window, cx) {
                            window.remove_window();
                        }
                    }))
                    .h(px(SMALL_TITLE_HEIGHT))
                    .child(
                        h_flex()
                            .size_full()
                            .gap(px(8.0))
                            .items_center()
                            .child(logo(LOGO_SIZE))
                            .child(self.title()),
                    ),
            )
            .child(
                v_flex()
                    .id("small-tasks")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .children(rows),
            )
            .children(self.render_footer(cx))
    }
}
