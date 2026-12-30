//! The files of an archive in other applications: opened, copied, and what happens when somebody
//! changes one.

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use fardo_archive::{Error, Extraction, OnConflict};
use fardo_core::NodeId;
use fardo_core::tree::Update;
use gpui_kit::*;
use rust_i18n::t;

use crate::state::{clipboard, icons, scratch};

use super::action_bar::Outcome;
use super::header::Notice;
use super::jobs::Work;
use super::root::AppView;

/// A file of the archive that another application has open.
struct OpenFile {
    id: NodeId,
    path: PathBuf,
    stamp: Stamp,
}

/// What says that a file changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Stamp {
    size: u64,
    modified: Option<SystemTime>,
}

impl Stamp {
    fn of(path: &Path) -> Option<Self> {
        let data = std::fs::metadata(path).ok()?;
        Some(Self {
            size: data.len(),
            modified: data.modified().ok(),
        })
    }
}

/// The files that were opened from the archive on screen.
#[derive(Default)]
pub(super) struct Outside(Vec<OpenFile>);

impl AppView {
    /// Enter and the double click: a folder opens in place and a file in its application.
    pub(super) fn open_item(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((id, session)) = self
            .session_mut()
            .and_then(|session| Some((session.single()?, session)))
        else {
            return;
        };
        if session.tree.is_folder(id) {
            session.toggle_open(id);
            cx.notify();
            return;
        }
        // A program of a stranger does not start with a double click.
        if icons::is_program(session.tree.name(id)) {
            self.notify_about(Notice::Problem(t!("open.program").into_owned()), cx);
            return;
        }
        if let Some(open) = self.outside.0.iter().find(|open| open.id == id)
            && open.path.exists()
        {
            cx.open_with_system(&open.path);
            return;
        }
        self.bring_out(id, window, cx, move |view, path, _, cx| {
            if fardo_archive::is_archive(&path) {
                Self::open_window(&[path], cx);
                return;
            }
            cx.open_with_system(&path);
            if let Some(stamp) = Stamp::of(&path)
                && view
                    .session()
                    .is_some_and(|session| session.archive.can_modify())
            {
                view.outside.0.push(OpenFile { id, path, stamp });
            }
        });
    }

    /// Extracts one file to a folder of its own.
    pub(super) fn bring_out(
        &mut self,
        id: NodeId,
        window: &mut Window,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Self, PathBuf, &mut Window, &mut Context<Self>) + 'static,
    ) {
        let Some(session) = self.session().filter(|_| self.job.is_none()) else {
            return;
        };
        let Some(entry) = session.tree.entry(id).filter(|_| session.tree.is_saved(id)) else {
            return;
        };
        let archive = session.archive.clone();
        let encrypted = archive
            .listing()
            .entries
            .get(entry)
            .is_some_and(|entry| entry.encrypted);
        if encrypted && archive.password().is_none() {
            self.ask_password(window, cx, move |view, window, cx| {
                view.bring_out(id, window, cx, then);
            });
            return;
        }
        self.start_job(
            Work::Prepare,
            move |control, _| {
                let folder = scratch::new_folder()?;
                fardo_archive::extract_one(&archive, entry, &folder, control)
            },
            move |view, path, window, cx| match path {
                Ok(path) => then(view, path, window, cx),
                Err(error) => {
                    if matches!(error, Error::Damaged(_))
                        && let Some(session) = view.session_mut()
                    {
                        session.set_damaged([entry]);
                    }
                    view.failed(error, cx);
                }
            },
            window,
            cx,
        );
    }

    /// Extracts the selection and leaves it in the clipboard, for a file manager to paste.
    pub(super) fn copy_items(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(session) = self.session().filter(|_| self.job.is_none()) else {
            return;
        };
        if !session.has_selection() || session.wanted().0 == 0 {
            return;
        }
        let targets = session.targets();
        let archive = session.archive.clone();
        if archive.needs_password(&targets) {
            self.ask_password(window, cx, |view, window, cx| view.copy_items(window, cx));
            return;
        }
        self.start_job(
            Work::Prepare,
            move |control, _| {
                let folder = scratch::new_folder()?;
                let extraction = Extraction {
                    targets: &targets,
                    folder: &folder,
                    on_conflict: OnConflict::KeepBoth,
                    keep_attributes: true,
                    ask: &|_| fardo_archive::Answer::Cancel,
                };
                let extracted = fardo_archive::extract(&archive, extraction, control)?;
                let copied = std::fs::read_dir(&folder)?
                    .map(|item| item.map(|item| item.path()))
                    .collect::<Result<Vec<_>, _>>()?;
                if let Some(failed) = extracted.failed.into_iter().next() {
                    return Err(failed.error);
                }
                Ok(clipboard::write(&copied))
            },
            |view, copied, _, cx| match copied {
                Ok(true) => {}
                Ok(false) => {
                    view.notify_about(Notice::Problem(t!("error.clipboard").into_owned()), cx)
                }
                Err(error) => view.failed(error, cx),
            },
            window,
            cx,
        );
    }

    /// Leaves the new archive in the clipboard.
    pub(super) fn copy_archive(&mut self, cx: &mut Context<Self>) {
        if let Some(Outcome::Created(made)) = &self.outcome {
            let paths = made.paths.clone();
            cx.background_spawn(async move { clipboard::write(&paths) })
                .detach();
        }
    }

    /// Looks whether another application changed a file that was opened from here, or the archive.
    pub(super) fn look_outside(&mut self, cx: &mut Context<Self>) {
        let Some(session) = self.session().filter(|_| self.job.is_none()) else {
            return;
        };
        let (opened, archive) = (self.opened, session.archive.clone());
        let files: Vec<(NodeId, PathBuf, Stamp)> = self
            .outside
            .0
            .iter()
            .map(|open| (open.id, open.path.clone(), open.stamp))
            .collect();
        let look = cx.background_spawn(async move {
            let edited: Vec<NodeId> = files
                .into_iter()
                .filter(|(_, path, stamp)| Stamp::of(path).is_some_and(|now| now != *stamp))
                .map(|(id, _, _)| id)
                .collect();
            (edited, archive.is_current())
        });
        cx.spawn(async move |this, cx| {
            let (edited, current) = look.await;
            let _ = this.update(cx, |view, cx| {
                if view.opened != opened || view.job.is_some() {
                    return;
                }
                for id in edited {
                    view.notify_about(Notice::Edited(id), cx);
                }
                if !current {
                    view.notify_about(Notice::Changed, cx);
                }
            });
        })
        .detach();
    }

    /// The archive gets the file as the other application left it, when somebody saves.
    pub(super) fn take_edited(&mut self, id: NodeId, cx: &mut Context<Self>) {
        self.notices.retain(|notice| *notice != Notice::Edited(id));
        cx.notify();
        if !self.can_modify() {
            return;
        }
        let Some(open) = self.outside.0.iter_mut().find(|open| open.id == id) else {
            return;
        };
        let Some(stamp) = Stamp::of(&open.path) else {
            return;
        };
        open.stamp = stamp;
        let update = Update {
            source: open.path.clone(),
            size: stamp.size,
            modified: stamp
                .modified
                .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
                .map(|time| time.as_secs() as i64),
        };
        if let Some(session) = self.session_mut() {
            session.update(id, update);
        }
        self.outcome = None;
    }

    /// Where each open file is in the archive, that is about to be another one.
    pub(super) fn places_outside(&self) -> Vec<String> {
        let paths = self.session().map(|session| {
            self.outside
                .0
                .iter()
                .map(|open| session.tree.path(open.id))
                .collect()
        });
        paths.unwrap_or_default()
    }

    /// Finds the open files in the archive that was just saved.
    pub(super) fn replace_outside(&mut self, places: Vec<String>) {
        let files = std::mem::take(&mut self.outside.0);
        let Some(session) = self.session() else {
            return;
        };
        let found = files
            .into_iter()
            .zip(places)
            .filter_map(|(mut open, place)| {
                open.id = session.node_at(&place)?;
                Some(open)
            })
            .collect();
        self.outside.0 = found;
        self.notices
            .retain(|notice| !matches!(notice, Notice::Edited(_)));
    }

    /// Opens archives in windows of their own.
    pub(super) fn open_window(paths: &[PathBuf], cx: &App) {
        Self::start_window(
            paths.iter().map(|path| path.as_os_str().into()).collect(),
            cx,
        );
    }

    /// Starts Fardo again with some arguments.
    pub(super) fn start_window(arguments: Vec<std::ffi::OsString>, cx: &App) {
        cx.background_spawn(async move {
            let started = std::env::current_exe()
                .and_then(|program| std::process::Command::new(program).args(arguments).spawn());
            match started {
                // Waits for it, so it is not left behind when it closes.
                Ok(mut child) => {
                    std::thread::spawn(move || child.wait());
                }
                Err(error) => log::warn!("another window could not open: {error}"),
            }
        })
        .detach();
    }
}
