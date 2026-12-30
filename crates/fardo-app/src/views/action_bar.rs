//! The bar at the bottom: where to extract, how a task goes, how it ended and what waits to be
//! saved.

use std::collections::HashSet;
use std::path::PathBuf;

use fardo_archive::OnConflict;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::popover::Popover;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::*;
use gpui_kit::prelude::*;
use gpui_kit::*;
use rust_i18n::t;
use telaio_ui::components::{
    GhostButton, IconButton, LabeledRow, OpenOnClickExt as _, PrimaryButton, ProgressBar,
    SecondaryButton, switch_halo,
};

use crate::actions::*;
use crate::state::format;
use crate::state::locale::plural;
use crate::theme::PaletteExt;
use crate::theme::metrics::{
    ACTION_BAR_HEIGHT, CHOICE_WIDTH, CONTROL_HEIGHT, FOLDER_FIELD_NARROW, FOLDER_FIELD_WIDTH,
    OPTIONS_WIDTH, RADIUS_SM, TITLE_BUTTON_ICON_SIZE, WIDE_WINDOW,
};

use super::extracting::Destination;
use super::fields::choice_field;
use super::jobs::{Job, Work};
use super::keys::hint;
use super::root::AppView;

/// How an extraction ended.
pub(super) struct Report {
    pub files: usize,
    pub skipped: usize,
    pub failed: usize,
    pub folder: PathBuf,
    /// Whether all of the archive is out.
    pub whole: bool,
    /// What is on the disk.
    pub entries: HashSet<usize>,
}

/// A new archive.
pub(super) struct Made {
    pub paths: Vec<PathBuf>,
    pub folder: PathBuf,
    pub size: u64,
    pub original_size: u64,
    /// What could not be read, and is not in it.
    pub skipped: usize,
}

/// What the last task did.
pub(super) enum Outcome {
    Extracted(Report),
    Created(Made),
}

impl Outcome {
    /// Whether an entry is on the disk.
    pub(super) fn has(&self, entry: usize) -> bool {
        matches!(self, Outcome::Extracted(report) if report.entries.contains(&entry))
    }

    /// Whether everything is on the disk.
    pub(super) fn is_whole(&self) -> bool {
        matches!(self, Outcome::Extracted(report) if report.whole)
    }
}

/// What the interface says of each answer to a conflict.
pub(super) fn conflict_label(choice: OnConflict) -> String {
    match choice {
        OnConflict::Ask => t!("on_conflict.ask"),
        OnConflict::Skip => t!("on_conflict.skip"),
        OnConflict::Replace => t!("on_conflict.replace"),
        OnConflict::KeepBoth => t!("on_conflict.keep_both"),
    }
    .into_owned()
}

/// The bar, empty.
pub(super) fn action_bar(cx: &App) -> Div {
    let palette = cx.palette();
    h_flex()
        .flex_none()
        .w_full()
        .h(px(ACTION_BAR_HEIGHT))
        .pl(px(16.0))
        .pr(px(12.0))
        .gap(px(8.0))
        .items_center()
        .bg(palette.surface)
        .border_t_1()
        .border_color(palette.border)
}

/// The small words of the bar.
pub(super) fn bar_label(text: impl Into<SharedString>, cx: &App) -> Div {
    div()
        .flex_none()
        .text_size(px(12.5))
        .text_color(cx.palette().fg_muted)
        .child(text.into())
}

/// How a task goes: what it does, how much is done, and waiting or stopping.
pub(super) fn job_row<V: 'static>(
    title: String,
    job: &Job,
    toggle: fn(&mut V, &mut Context<V>),
    cancel: fn(&mut V, &mut Context<V>),
    cx: &mut Context<V>,
) -> Div {
    let palette = cx.palette();
    let paused = job.control.is_paused();
    let (icon, label) = match paused {
        true => (IconName::Play, t!("progress.resume")),
        false => (IconName::Pause, t!("progress.pause")),
    };
    h_flex()
        .w_full()
        .min_w_0()
        .gap(px(6.0))
        .items_center()
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .gap(px(6.0))
                .child(
                    h_flex()
                        .gap(px(12.0))
                        .text_size(px(12.0))
                        .line_height(px(16.0))
                        .child(div().flex_1().min_w_0().truncate().child(title))
                        .child(
                            div()
                                .flex_none()
                                .text_color(palette.fg_muted)
                                .child(job.detail()),
                        ),
                )
                // The bar grows along its parent, which has to be a row.
                .child(h_flex().w_full().child(ProgressBar::new(job.share()))),
        )
        .child(
            IconButton::new("job-pause", icon)
                .large()
                .tooltip(label)
                .disabled(job.asking.is_some())
                .on_click(cx.listener(move |view, _, _, cx| toggle(view, cx))),
        )
        .child(
            IconButton::new("job-cancel", IconName::X)
                .large()
                .tooltip(t!("action.cancel"))
                .on_click(cx.listener(move |view, _, _, cx| cancel(view, cx))),
        )
}

impl AppView {
    pub(super) fn render_action_bar(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let pending = self.session().map_or(0, |session| session.pending());
        if self.job.is_some() {
            self.render_job(cx)
        } else if let Some(outcome) = &self.outcome {
            self.render_outcome(outcome, cx)
        } else if pending > 0 {
            self.render_pending(pending, window, cx)
        } else {
            self.render_extract_bar(window, cx)
        }
    }

    pub(super) fn toggle_paused(&mut self, cx: &mut Context<Self>) {
        if let Some(job) = &mut self.job {
            job.toggle_paused();
            cx.notify();
        }
    }

    /// The running task.
    pub(super) fn render_job(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(job) = &self.job else {
            return action_bar(cx).into_any_element();
        };
        let name = self.session().map(|session| session.archive.name());
        let name = name.unwrap_or_default();
        let title = match (&job.asking, &job.work) {
            (Some(file), _) => t!("progress.asking", name = file.as_str()),
            (None, Work::Extract(folder)) => {
                t!("progress.extracting", folder = self.short(folder))
            }
            (None, Work::Prepare) => t!("progress.preparing"),
            (None, Work::Compress) => t!("progress.compressing"),
            (None, Work::Save) => t!("progress.saving", name = name),
            (None, Work::Test) => t!("progress.testing"),
            (None, Work::Convert) => t!("progress.converting"),
        }
        .into_owned();
        action_bar(cx)
            .child(job_row(
                title,
                job,
                Self::toggle_paused,
                Self::cancel_job,
                cx,
            ))
            .into_any_element()
    }

    fn render_extract_bar(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let palette = cx.palette();
        let narrow = f32::from(window.viewport_size().width) < WIDE_WINDOW;
        let Some(session) = self.session() else {
            return action_bar(cx).into_any_element();
        };
        let folder = self.destination_folder().unwrap_or_default();
        let base = self.destination.base.clone();
        let beside = session
            .archive
            .path()
            .parent()
            .map(|folder| folder.to_path_buf());
        let selected = session.has_selection();
        let (files, size) = session.wanted();
        let (whole, _) = session.count();
        let label = match selected {
            true => plural("action.extract_files", files),
            // Some of them cannot come out.
            false if session.leaves_some() && files < whole => t!(
                "action.extract_others",
                count = telaio_app::number::format_integer(files as u64)
            )
            .into_owned(),
            false => t!("action.extract_all").into_owned(),
        };
        let info = match (self.missing_room(), &self.room) {
            (Some(missing), Some(room)) => Some((
                t!(
                    "extract.no_room",
                    missing = format::bytes(missing),
                    free = format::bytes(room.free),
                    disk = crate::state::launch::name_of(&room.mount)
                )
                .into_owned(),
                palette.danger,
            )),
            _ if selected && !narrow => Some((
                t!("extract.selected", size = format::bytes(size)).into_owned(),
                palette.fg_muted,
            )),
            _ => None,
        };
        let width = match narrow {
            true => FOLDER_FIELD_NARROW,
            false => FOLDER_FIELD_WIDTH,
        };
        let field = self.folder_field(
            "destination",
            self.short(&folder),
            &base,
            Self::folders_at_hand(beside, &self.recents.extracted),
            width,
            Self::set_destination,
            cx,
        );
        let extract = PrimaryButton::new("extract", label)
            .icon(IconName::ArchiveRestore)
            .disabled(!self.can_extract())
            .on_click(cx.listener(|this, _, window, cx| this.extract(window, cx)));
        let extract = match hint(&Extract, cx).filter(|_| !narrow) {
            Some(keys) => extract.key_hint(keys),
            None => extract,
        };
        action_bar(cx)
            .when(!narrow, |bar| bar.child(bar_label(t!("extract.in"), cx)))
            .child(field)
            .child(self.render_options(cx))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_right()
                    .text_size(px(12.0))
                    .children(info.map(|(text, color)| div().text_color(color).child(text))),
            )
            .child(extract)
            .into_any_element()
    }

    /// The options of this extraction, over their button.
    fn render_options(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let weak = cx.weak_entity();
        let opened = cx.weak_entity();
        let trigger = Button::new("options")
            .ghost()
            .size(px(CONTROL_HEIGHT))
            .rounded(px(RADIUS_SM))
            .text_color(cx.palette().fg_muted)
            .icon(Icon::new(IconName::SlidersHorizontal).with_size(px(TITLE_BUTTON_ICON_SIZE)))
            .tooltip(t!("extract.options"));
        Popover::new("extract-options")
            .anchor(Anchor::BottomLeft)
            .p_0()
            .open(self.options_open)
            .on_open_change(move |open, _, cx| {
                let open = *open;
                let _ = opened.update(cx, |view, cx| {
                    view.options_open = open;
                    cx.notify();
                });
            })
            .trigger(trigger.open_on_click())
            .content(move |_, _, cx| {
                weak.upgrade().map_or_else(
                    || div().into_any_element(),
                    |view| view.update(cx, |view, cx| view.render_options_menu(cx)),
                )
            })
    }

    fn render_options_menu(&self, cx: &mut Context<Self>) -> AnyElement {
        let weak = cx.weak_entity();
        let palette = cx.palette();
        let options = [
            OnConflict::Ask,
            OnConflict::Skip,
            OnConflict::Replace,
            OnConflict::KeepBoth,
        ]
        .map(|choice| (choice, conflict_label(choice)))
        .to_vec();
        let conflict = choice_field(
            "option-conflict",
            self.destination.on_conflict,
            options,
            CHOICE_WIDTH,
            move |choice, _, cx| {
                let _ = weak.update(cx, |view, cx| {
                    view.destination.on_conflict = choice;
                    cx.notify();
                });
            },
            cx,
        );
        let format = self
            .session()
            .map_or("", |session| session.format().label());
        let destination = &self.destination;
        let line = || div().h(px(1.0)).w_full().bg(palette.border);
        v_flex()
            .w(px(OPTIONS_WIDTH))
            .p(px(14.0))
            .gap(px(11.0))
            .text_color(palette.fg)
            .child(LabeledRow::new(t!("settings.on_conflict"), conflict))
            .child(line())
            .child(
                LabeledRow::new(
                    t!("settings.own_folder"),
                    self.option("option-folder", destination.own_folder, cx, |set, on| {
                        set.own_folder = on
                    }),
                )
                .description(t!("settings.own_folder_detail")),
            )
            .child(line())
            .child(
                LabeledRow::new(
                    t!("settings.open_folder"),
                    self.option("option-open", destination.open_folder, cx, |set, on| {
                        set.open_folder = on
                    }),
                )
                .description(t!("settings.open_folder_detail")),
            )
            .child(line())
            .child(
                LabeledRow::new(
                    t!("extract.trash", format = format),
                    self.option("option-trash", destination.trash, cx, |set, on| {
                        set.trash = on
                    }),
                )
                .description(t!("settings.trash_detail")),
            )
            .into_any_element()
    }

    fn option(
        &self,
        id: &'static str,
        on: bool,
        cx: &mut Context<Self>,
        set: fn(&mut Destination, bool),
    ) -> impl IntoElement + use<> {
        let weak = cx.weak_entity();
        switch_halo(
            SharedString::from(format!("{id}-halo")),
            Switch::new(id).checked(on).on_click(move |on, _, cx| {
                let on = *on;
                let _ = weak.update(cx, |view, cx| {
                    set(&mut view.destination, on);
                    view.look_for_room(cx);
                    cx.notify();
                });
            }),
            &cx.palette(),
        )
    }

    fn render_outcome(&self, outcome: &Outcome, cx: &mut Context<Self>) -> AnyElement {
        let palette = cx.palette();
        let (bold, rest, clean) = match outcome {
            Outcome::Extracted(report) => {
                let folder = self.short(&report.folder);
                let count = telaio_app::number::format_integer(report.files as u64);
                let bold = match report.files {
                    1 => t!("done.extracted.one", folder = folder),
                    _ => t!("done.extracted.other", count = count, folder = folder),
                };
                let mut rest = Vec::new();
                if report.skipped > 0 {
                    rest.push(plural("done.skipped", report.skipped));
                }
                if report.failed > 0 {
                    rest.push(plural("done.failed", report.failed));
                }
                (bold.into_owned(), rest.join(" "), report.failed == 0)
            }
            Outcome::Created(made) => {
                let bold = t!("done.created", folder = self.short(&made.folder)).into_owned();
                let rest = match made.skipped {
                    0 => saved(made),
                    skipped => plural("done.left_out", skipped),
                };
                (bold, rest, made.skipped == 0)
            }
        };
        let (icon, color) = match clean {
            true => (IconName::Check, palette.success),
            false => (IconName::TriangleAlert, palette.warning),
        };
        let again = match outcome {
            Outcome::Extracted(_) => GhostButton::new("again", t!("done.again")).on_click(
                cx.listener(|this, _, _, cx| {
                    this.outcome = None;
                    cx.notify();
                }),
            ),
            Outcome::Created(_) => GhostButton::new("copy", t!("action.copy"))
                .icon(IconName::Copy)
                .on_click(cx.listener(|this, _, _, cx| this.copy_archive(cx))),
        };
        action_bar(cx)
            .child(
                Icon::new(icon)
                    .flex_none()
                    .with_size(px(15.0))
                    .text_color(color),
            )
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .gap(px(5.0))
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .font_weight(FontWeight::MEDIUM)
                            .child(bold),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_color(palette.fg_muted)
                            .child(rest),
                    ),
            )
            .child(again)
            .child(
                PrimaryButton::new("open-folder", t!("action.open_folder"))
                    .icon(IconName::FolderOpen)
                    .on_click(cx.listener(|this, _, _, cx| this.open_outcome(cx))),
            )
            .into_any_element()
    }

    fn open_outcome(&mut self, cx: &mut Context<Self>) {
        match &self.outcome {
            Some(Outcome::Extracted(report)) => cx.open_with_system(&report.folder),
            Some(Outcome::Created(made)) => match made.paths.first() {
                Some(path) => cx.reveal_path(path),
                None => cx.open_with_system(&made.folder),
            },
            None => {}
        }
    }

    fn render_pending(
        &self,
        pending: usize,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let palette = cx.palette();
        let narrow = f32::from(window.viewport_size().width) < WIDE_WINDOW;
        // A TAR that is compressed is written from the start.
        let slow = self
            .session()
            .map(|session| session.format())
            .filter(|format| format.rebuilds_whole())
            .map(|format| t!("changes.slow", format = format.label()).into_owned());
        let save = PrimaryButton::new("save", t!("action.save"))
            .icon(IconName::Save)
            .on_click(cx.listener(|this, _, window, cx| this.save(window, cx)));
        let save = match hint(&Save, cx).filter(|_| !narrow) {
            Some(keys) => save.key_hint(keys),
            None => save,
        };
        action_bar(cx)
            .child(
                div()
                    .flex_none()
                    .font_weight(FontWeight::MEDIUM)
                    .child(plural("changes.pending", pending)),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(px(12.0))
                    .text_color(palette.fg_muted)
                    .children(slow.filter(|_| !narrow)),
            )
            .map(|bar| match narrow {
                true => bar.child(
                    IconButton::new("undo", IconName::Undo2)
                        .large()
                        .tooltip(t!("action.undo"))
                        .on_click(cx.listener(|this, _, _, cx| this.undo(cx))),
                ),
                false => bar.child(
                    GhostButton::new("undo", t!("action.undo"))
                        .icon(IconName::Undo2)
                        .on_click(cx.listener(|this, _, _, cx| this.undo(cx))),
                ),
            })
            .child(
                SecondaryButton::new("discard", t!("action.discard"))
                    .on_click(cx.listener(|this, _, _, cx| this.discard(cx))),
            )
            .child(save)
            .into_any_element()
    }
}

/// `It takes 107 MB less, 6 % off.`, or nothing when there is nothing to say.
pub(super) fn saved(made: &Made) -> String {
    match made.original_size.checked_sub(made.size) {
        Some(less) if made.original_size > 0 && less > 0 => {
            let share = (less as f64 / made.original_size as f64 * 100.0).round() as u8;
            t!(
                "done.saved",
                size = format::bytes(less),
                share = format::percent(share)
            )
            .into_owned()
        }
        _ => t!("done.size", size = format::bytes(made.size)).into_owned(),
    }
}
