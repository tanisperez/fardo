//! Extracting: where, with which options, what is asked meanwhile and how it ends.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use fardo_archive::{Error, Extracted, Extraction, OnConflict, Tested};
use gpui_kit::*;
use rust_i18n::t;
use telaio_ui::components::{ConfirmDialog, open_confirm_dialog};

use crate::state::errors;
use crate::state::launch::name_of;
use crate::state::locale::plural;
use crate::state::settings::{ExtractIn, Settings};

use super::action_bar::{Outcome, Report};
use super::header::Notice;
use super::jobs::{self, Job, Question, Work};
use super::root::{AppView, Screen};

/// Where the archive on screen is extracted and how. It starts as the settings say.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Destination {
    pub base: PathBuf,
    pub on_conflict: OnConflict,
    pub own_folder: bool,
    pub open_folder: bool,
    pub trash: bool,
}

impl Destination {
    pub(super) fn of(settings: &Settings) -> Self {
        Self {
            base: PathBuf::new(),
            on_conflict: settings.on_conflict,
            own_folder: settings.own_folder,
            open_folder: settings.open_folder,
            trash: settings.trash,
        }
    }
}

impl AppView {
    /// The folder of the settings for an archive.
    pub(super) fn first_destination(&self, archive: &Path) -> Destination {
        let beside = archive.parent().unwrap_or(Path::new("")).to_path_buf();
        let chosen = match self.settings.extract_in {
            ExtractIn::Beside => None,
            ExtractIn::Last => self.recents.extracted.first().cloned(),
            ExtractIn::Fixed => Some(self.settings.extract_folder.clone()),
        };
        Destination {
            base: chosen
                .filter(|folder| !folder.as_os_str().is_empty())
                .unwrap_or(beside),
            ..Destination::of(&self.settings)
        }
    }

    /// The folder where the files go, with the one of the archive when it needs it.
    pub(super) fn destination_folder(&self) -> Option<PathBuf> {
        let session = self.session()?;
        Some(session.destination(&self.destination.base, self.destination.own_folder))
    }

    pub(super) fn set_destination(&mut self, folder: PathBuf, cx: &mut Context<Self>) {
        self.destination.base = folder;
        self.look_for_room(cx);
        cx.notify();
    }

    /// Asks how much room the disk of the destination has.
    pub(super) fn look_for_room(&mut self, cx: &mut Context<Self>) {
        let Some(folder) = self.destination_folder() else {
            return;
        };
        let asked = folder.clone();
        let room = cx.background_spawn(async move { fardo_archive::room(&asked) });
        cx.spawn(async move |this, cx| {
            let room = room.await;
            let _ = this.update(cx, |view, cx| {
                if view.destination_folder() == Some(folder) && view.room != room {
                    view.room = room;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// What is missing in the disk of the destination for what is wanted.
    pub(super) fn missing_room(&self) -> Option<u64> {
        let (_, size) = self.session()?.wanted();
        size.checked_sub(self.room.as_ref()?.free)
            .filter(|missing| *missing > 0)
    }

    /// Whether the button that extracts works.
    pub(super) fn can_extract(&self) -> bool {
        self.job.is_none()
            && self.missing_room().is_none()
            && self.session().is_some_and(|session| session.wanted().0 > 0)
    }

    /// Asks the system for a folder.
    pub(super) fn ask_for_folder(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Self, PathBuf, &mut Window, &mut Context<Self>) + 'static,
    ) {
        let asked = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(t!("open.folder").into_owned().into()),
        });
        cx.spawn_in(window, async move |this, cx| match asked.await {
            Ok(Ok(Some(mut paths))) => {
                if let Some(folder) = paths.pop() {
                    let _ = this.update_in(cx, |view, window, cx| then(view, folder, window, cx));
                }
            }
            Ok(Err(error)) => log::warn!("the system could not ask for a folder: {error}"),
            _ => {}
        })
        .detach();
    }

    /// Extracts somewhere else, only this time.
    pub(super) fn extract_to(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.job.is_none() && self.session().is_some_and(|session| session.wanted().0 > 0) {
            self.ask_for_folder(window, cx, |view, folder, window, cx| {
                view.start_extracting(folder, false, window, cx);
            });
        }
    }

    pub(super) fn extract(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.can_extract()
            && let Some(folder) = self.destination_folder()
        {
            self.start_extracting(folder, false, window, cx);
        }
    }

    fn start_extracting(
        &mut self,
        folder: PathBuf,
        sure: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(session) = self.session().filter(|_| self.job.is_none()) else {
            return;
        };
        let targets = session.targets();
        if session.archive.needs_password(&targets) {
            self.ask_password(window, cx, move |view, window, cx| {
                view.start_extracting(folder, sure, window, cx);
            });
            return;
        }
        let growth = session.archive.listing().suspicious_growth();
        if let Some(times) = growth.filter(|_| !sure && self.settings.warn_growth) {
            self.warn_about_growth(times, folder, window, cx);
            return;
        }
        let whole = !session.has_selection();
        let archive = session.archive.clone();
        let (options, keep_attributes) = (self.destination.clone(), self.settings.keep_attributes);
        let into = folder.clone();
        self.start_job(
            Work::Extract(folder.clone()),
            move |control, asker| {
                let extraction = Extraction {
                    targets: &targets,
                    folder: &into,
                    on_conflict: options.on_conflict,
                    keep_attributes,
                    ask: &|conflict| asker.ask(conflict),
                };
                fardo_archive::extract(&archive, extraction, control)
            },
            move |view, extracted, window, cx| {
                view.extracted(folder, whole, extracted, window, cx);
            },
            window,
            cx,
        );
    }

    /// An archive can be made to fill the disk.
    fn warn_about_growth(
        &mut self,
        times: u64,
        folder: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(session) = self.session() else {
            return;
        };
        let size = session.archive.listing().total_size();
        let weak = cx.weak_entity();
        let confirm = ConfirmDialog {
            title: t!("growth.title").into(),
            text: t!(
                "growth.text",
                name = session.archive.name(),
                size = crate::state::format::bytes(size),
                times = telaio_app::number::format_integer(times)
            )
            .into(),
            confirm_label: t!("growth.extract").into(),
            destructive: true,
            show_cancel: true,
            icon: None,
            on_confirm: Rc::new(move |window, cx| {
                let folder = folder.clone();
                let _ = weak.update(cx, |view, cx| {
                    view.start_extracting(folder, true, window, cx);
                });
            }),
        };
        open_confirm_dialog(window, cx, confirm);
    }

    fn extracted(
        &mut self,
        folder: PathBuf,
        whole: bool,
        extracted: Result<Extracted, Error>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let extracted = match extracted {
            Ok(extracted) => extracted,
            Err(error) => {
                self.failed(error, cx);
                return;
            }
        };
        let Some(session) = self.session_mut() else {
            return;
        };
        let clean = extracted.failed.is_empty() && !extracted.ends_badly && extracted.skipped == 0;
        let everything = whole && clean && !session.leaves_some();
        let entries: HashSet<usize> = extracted.paths.keys().copied().collect();
        let archive = session.archive.clone();
        self.take_failures(&extracted.failed, extracted.ends_badly, cx);
        self.outcome = Some(Outcome::Extracted(Report {
            files: extracted.files,
            skipped: extracted.skipped,
            failed: extracted.failed.len(),
            folder: folder.clone(),
            whole: everything,
            entries,
        }));
        self.recents.extracted_in(self.destination.base.clone());
        self.save_recents(cx);
        if self.destination.open_folder && extracted.files > 0 {
            cx.open_with_system(&folder);
        }
        if self.destination.trash && everything {
            let trashed = cx.background_spawn(async move { archive.trash() });
            cx.spawn_in(window, async move |this, cx| {
                if let Err(error) = trashed.await {
                    let _ = this.update(cx, |view, cx| {
                        let reason = errors::message(&error);
                        let text = t!("error.trash", reason = reason).into_owned();
                        view.notify_about(Notice::Problem(text), cx);
                    });
                }
            })
            .detach();
        }
    }

    /// Notes what could not be read, and says what failed for another reason.
    fn take_failures(
        &mut self,
        failed: &[fardo_archive::Failed],
        ends_badly: bool,
        cx: &mut Context<Self>,
    ) {
        let (broken, others): (Vec<_>, Vec<_>) = failed
            .iter()
            .partition(|failed| matches!(failed.error, Error::Damaged(_)));
        if let Some(session) = self.session_mut() {
            session.set_damaged(broken.iter().map(|failed| failed.entry));
        }
        if !broken.is_empty() {
            self.notify_about(Notice::Damaged, cx);
        }
        if ends_badly && broken.is_empty() {
            self.notify_about(Notice::Truncated, cx);
        }
        if let Some(first) = others.first() {
            let reason = errors::message(&first.error);
            let count = plural("error.failed_files", others.len());
            self.notify_about(Notice::Problem(format!("{count} {reason}")), cx);
        }
    }

    /// Reads every file without writing it.
    pub(super) fn test(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(session) = self.session().filter(|_| self.job.is_none()) else {
            return;
        };
        let every = fardo_archive::every_target(&session.archive.listing().entries);
        if session.archive.needs_password(&every) {
            self.ask_password(window, cx, |view, window, cx| view.test(window, cx));
            return;
        }
        let archive = session.archive.clone();
        self.start_job(
            Work::Test,
            move |control, _| fardo_archive::test(&archive, control),
            |view, tested: Result<Tested, Error>, _, cx| match tested {
                Err(error) => view.failed(error, cx),
                Ok(tested) => {
                    let right = tested.failed.is_empty() && !tested.ends_badly;
                    view.take_failures(&tested.failed, tested.ends_badly, cx);
                    if right {
                        view.notify_about(Notice::Tested(tested.good), cx);
                    }
                }
            },
            window,
            cx,
        );
    }

    /// Something could not be done. A cancellation is not news.
    pub(super) fn failed(&mut self, error: Error, cx: &mut Context<Self>) {
        match error {
            Error::Cancelled => {}
            Error::Changed => self.notify_about(Notice::Changed, cx),
            error => {
                log::warn!("a task failed: {}", kind(&error));
                self.notify_about(Notice::Problem(errors::message(&error)), cx);
            }
        }
    }

    /// Starts something that takes a while. There is only one at a time.
    pub(super) fn start_job<T: Send + 'static>(
        &mut self,
        work: Work,
        run: impl FnOnce(&fardo_archive::Control, &jobs::Asker) -> Result<T, Error> + Send + 'static,
        then: impl FnOnce(&mut Self, Result<T, Error>, &mut Window, &mut Context<Self>) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.job.is_some() {
            return;
        }
        self.forget_news();
        self.options_open = false;
        self.finish_rename(false, window, cx);
        let control = fardo_archive::Control::new();
        self.job = Some(Job::new(work, control.clone()));
        jobs::run(
            &control,
            run,
            |view, question, window, cx| view.ask_about(question, window, cx),
            move |view, result, window, cx| {
                view.job = None;
                then(view, result, window, cx);
                cx.notify();
            },
            window,
            cx,
        );
        jobs::tick(
            |view: &mut Self| {
                if let Some(job) = &mut view.job {
                    job.sample();
                }
                view.job.is_some()
            },
            cx,
        );
        cx.notify();
    }

    fn ask_about(&mut self, question: Question, window: &mut Window, cx: &mut Context<Self>) {
        let Screen::Archive(session) = &self.screen else {
            return;
        };
        if let Some(job) = &mut self.job {
            job.asking = Some(name_of(&question.0.path));
        }
        let weak = cx.weak_entity();
        let short = self.short(question.0.path.parent().unwrap_or(Path::new("")));
        super::conflict::open(
            question,
            session.archive.listing(),
            short,
            move |cx| {
                let _ = weak.update(cx, |view, cx| {
                    if let Some(job) = &mut view.job {
                        job.asking = None;
                    }
                    cx.notify();
                });
            },
            window,
            cx,
        );
        cx.notify();
    }

    pub(super) fn cancel_job(&mut self, cx: &mut Context<Self>) {
        if let Some(job) = &self.job {
            job.control.cancel();
            cx.notify();
        }
    }

    /// A path with `~` in place of the home folder.
    pub(super) fn short(&self, path: &Path) -> String {
        crate::state::launch::short(path, self.home.as_deref())
    }
}

/// The kind of an error, for the log: its text can have a name.
pub(super) fn kind(error: &Error) -> &'static str {
    match error {
        Error::Io(_) => "the disk",
        Error::NotAnArchive => "not an archive",
        Error::Unsupported(_) => "not supported",
        Error::Outside => "it leaves the folder",
        Error::PasswordNeeded => "it needs a password",
        Error::WrongPassword => "wrong password",
        Error::Damaged(_) => "damaged",
        Error::MissingPart(_) => "a part is missing",
        Error::Changed => "it changed",
        Error::NoSpace => "no space",
        Error::Exists => "it exists",
        Error::Unreadable(_) => "a file cannot be read",
        Error::Cancelled => "cancelled",
    }
}
