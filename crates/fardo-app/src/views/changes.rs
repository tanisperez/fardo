//! Changing an archive: what is added, renamed and removed waits in the tree until it is saved.

use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

use fardo_archive::{Archive, Control, Recipe};
use fardo_core::tree::RenameError;
use fardo_core::{Format, NodeId};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::*;
use gpui_kit::prelude::*;
use gpui_kit::*;
use rust_i18n::t;
use telaio_ui::components::{
    ConfirmDialog, GhostButton, HoverInput, ModalPlacement, PrimaryButton, SecondaryButton,
    framed_dialog, modal_body, modal_footer, modal_header, open_confirm_dialog,
};
use telaio_ui::metrics::MODAL_WIDTH_DEFAULT;

use crate::state::form::own_target;
use crate::state::format;
use crate::state::locale::plural;
use crate::state::session::Session;
use crate::theme::PaletteExt;
use crate::theme::metrics::{RENAME_HEIGHT, RENAME_WIDTH};

use super::action_bar::{Made, Outcome};
use super::header::Notice;
use super::jobs::Work;
use super::root::{AppView, Screen};

/// How often a window that closes looks whether the task cleaned what it left.
const CLEAN_UP: Duration = Duration::from_millis(50);

/// A name while it is written.
pub(super) struct Rename {
    pub id: NodeId,
    input: Entity<InputState>,
    /// The name cannot be that one.
    invalid: bool,
    _typed: Subscription,
}

impl AppView {
    /// Asks the system for files, or for folders, and adds them where the selection is.
    pub(super) fn ask_to_add(
        &mut self,
        folders: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let composing = matches!(self.screen, Screen::Compose(_));
        if self.job.is_some() || !(composing || self.can_modify()) {
            return;
        }
        let target = self.session().and_then(Session::target_folder);
        self.ask_for_paths(folders, window, cx, move |view, paths, window, cx| {
            view.take_paths(paths, target, window, cx);
        });
    }

    /// Asks the system for some paths.
    pub(super) fn ask_for_paths(
        &mut self,
        folders: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Self, Vec<PathBuf>, &mut Window, &mut Context<Self>) + 'static,
    ) {
        let asked = cx.prompt_for_paths(PathPromptOptions {
            files: !folders,
            directories: folders,
            multiple: true,
            prompt: None,
        });
        cx.spawn_in(window, async move |this, cx| match asked.await {
            Ok(Ok(Some(paths))) => {
                let _ = this.update_in(cx, |view, window, cx| then(view, paths, window, cx));
            }
            Ok(Err(error)) => log::warn!("the system could not ask for files: {error}"),
            _ => {}
        })
        .detach();
    }

    /// What was dropped goes into the archive, when it can change. If not, it is opened.
    pub(super) fn drop_paths(
        &mut self,
        paths: Vec<PathBuf>,
        folder: Option<NodeId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match self.screen {
            Screen::Compose(_) => self.take_paths(paths, None, window, cx),
            Screen::Archive(_) if self.can_modify() => self.take_paths(paths, folder, window, cx),
            _ => self.open_paths(paths, window, cx),
        }
    }

    /// Adds files of the disk to the archive on screen, or to the one that is being prepared.
    fn take_paths(
        &mut self,
        paths: Vec<PathBuf>,
        folder: Option<NodeId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if matches!(self.screen, Screen::Compose(_)) {
            self.add_to_form(paths, window, cx);
            return;
        }
        if !self.can_modify() {
            return;
        }
        let (opened, skip) = (self.opened, self.settings.skip());
        // The archive inside of itself would never end.
        let own = self
            .session()
            .map(|session| session.archive.paths().to_vec());
        let own = own.unwrap_or_default();
        let read = cx.background_spawn(async move {
            let control = Control::new();
            let mut incoming = Vec::new();
            let mut problem = None;
            for path in paths.iter().filter(|path| !own.contains(path)) {
                match fardo_archive::incoming(path, skip, &control) {
                    Ok(item) => incoming.push(item),
                    Err(error) => problem = Some(error),
                }
            }
            (incoming, problem)
        });
        cx.spawn(async move |this, cx| {
            let (incoming, problem) = read.await;
            let _ = this.update(cx, |view, cx| {
                if view.opened != opened || !view.can_modify() {
                    return;
                }
                if let Some(session) = view.session_mut()
                    && !incoming.is_empty()
                {
                    session.add(folder, incoming);
                    view.show_cursor();
                }
                if let Some(error) = problem {
                    view.failed(error, cx);
                }
                view.outcome = None;
                cx.notify();
            });
        })
        .detach();
    }

    /// Adds the files of the clipboard.
    pub(super) fn paste(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.can_modify() {
            return;
        }
        let target = self.session().and_then(Session::target_folder);
        let read = cx.background_spawn(async { crate::state::clipboard::read() });
        cx.spawn_in(window, async move |this, cx| {
            let paths = read.await;
            let _ = this.update_in(cx, |view, window, cx| {
                if !paths.is_empty() {
                    view.take_paths(paths, target, window, cx);
                }
            });
        })
        .detach();
    }

    /// Scrolls to the row of the cursor.
    fn show_cursor(&mut self) {
        if let Some(cursor) = self.session().and_then(Session::cursor) {
            self.scroll.scroll_to_item(cursor, ScrollStrategy::Nearest);
        }
    }

    pub(super) fn new_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.can_modify() {
            return;
        }
        self.finish_rename(true, window, cx);
        self.outcome = None;
        let Some(session) = self.session_mut() else {
            return;
        };
        let id = session.new_folder(&t!("changes.new_folder"));
        self.show_cursor();
        self.start_rename(id, window, cx);
    }

    pub(super) fn rename_selected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let id = self
            .session()
            .and_then(|session| session.single().filter(|id| session.tree.can_rename(*id)));
        if let Some(id) = id.filter(|_| self.can_modify()) {
            self.start_rename(id, window, cx);
        }
    }

    fn start_rename(&mut self, id: NodeId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(session) = self.session() else {
            return;
        };
        let name = session.tree.name(id).to_string();
        // The extension stays out of the selection, so typing keeps it.
        let stem = match session.tree.is_folder(id) {
            true => name.len(),
            false => fardo_core::path::split_extension(&name).0.len(),
        };
        let input = cx.new(|cx| {
            let mut input = InputState::new(window, cx);
            input.set_value(name, window, cx);
            input.set_selected_range(0..stem, cx);
            input
        });
        let typed = cx.subscribe_in(&input, window, |view, _, event, window, cx| match event {
            InputEvent::PressEnter { .. } => view.finish_rename(true, window, cx),
            // As every file manager: a click elsewhere keeps the new name.
            InputEvent::Blur if window.is_window_active() => {
                view.finish_rename(true, window, cx);
                if view.rename.take().is_some() {
                    cx.notify();
                }
            }
            InputEvent::Change => {
                if let Some(rename) = &mut view.rename {
                    rename.invalid = false;
                }
            }
            _ => {}
        });
        // After the menu that started it has closed and given the focus back.
        let focus = input.clone();
        window.defer(cx, move |window, cx| {
            focus.update(cx, |input, cx| input.focus(window, cx));
        });
        self.outcome = None;
        self.rename = Some(Rename {
            id,
            input,
            invalid: false,
            _typed: typed,
        });
        cx.notify();
    }

    /// Ends writing a name, keeping it or not. One that cannot be stays to be corrected.
    pub(super) fn finish_rename(
        &mut self,
        keep: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(rename) = &self.rename else {
            return;
        };
        let field = rename.input.focus_handle(cx);
        if keep {
            let (id, name) = (rename.id, rename.input.read(cx).value());
            let renamed = match self.session_mut() {
                Some(session) if session.tree.name(id) != name.trim() => session.rename(id, &name),
                _ => Ok(()),
            };
            if let Err(error) = renamed {
                if let Some(rename) = &mut self.rename {
                    rename.invalid = true;
                }
                let text = match error {
                    RenameError::Invalid => t!("changes.invalid_name"),
                    RenameError::Taken => t!("changes.name_taken", name = name.trim()),
                };
                self.notify_about(Notice::Problem(text.into_owned()), cx);
                return;
            }
        }
        self.rename = None;
        // Unless something else took the focus.
        if window.focused(cx).is_none_or(|focused| focused == field) {
            self.focus.focus(window, cx);
        }
        self.show_cursor();
        cx.notify();
    }

    pub(super) fn render_rename(&self, rename: &Rename, cx: &mut Context<Self>) -> AnyElement {
        let field = Input::new(&rename.input)
            .h(px(RENAME_HEIGHT))
            .text_size(px(13.0));
        div()
            .id("rename")
            .w(px(RENAME_WIDTH))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .capture_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                if event.keystroke.key == "escape" {
                    cx.stop_propagation();
                    this.finish_rename(false, window, cx);
                }
            }))
            .child(HoverInput::new("rename-input", &rename.input, field).invalid(rename.invalid))
            .into_any_element()
    }

    pub(super) fn toggle_removed(&mut self, cx: &mut Context<Self>) {
        if self.can_modify()
            && let Some(session) = self.session_mut()
            && session.has_selection()
        {
            session.toggle_removed();
            self.outcome = None;
            cx.notify();
        }
    }

    pub(super) fn undo(&mut self, cx: &mut Context<Self>) {
        if self.can_modify()
            && let Some(session) = self.session_mut()
        {
            session.undo();
            cx.notify();
        }
    }

    pub(super) fn discard(&mut self, cx: &mut Context<Self>) {
        if self.can_modify()
            && let Some(session) = self.session_mut()
        {
            session.discard();
            cx.notify();
        }
    }

    pub(super) fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.save_changes(false, window, cx);
    }

    /// Writes the changes, and then closes the window when somebody was leaving.
    fn save_changes(&mut self, leave: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.finish_rename(true, window, cx);
        let Some(session) = self.session().filter(|_| self.job.is_none()) else {
            return;
        };
        let pending = session.pending();
        if pending == 0 {
            return;
        }
        let archive = session.archive.clone();
        if archive.listing().is_encrypted() && archive.password().is_none() {
            self.ask_password(window, cx, move |view, window, cx| {
                view.save_changes(leave, window, cx);
            });
            return;
        }
        let (plan, level) = (session.tree.plan(), self.settings.level);
        self.start_job(
            Work::Save,
            move |control, _| {
                let made = fardo_archive::modify(&archive, &plan, level, control)?;
                // The changes are on the disk: nothing can stop now.
                let opened = Archive::open(archive.path(), archive.password(), &Control::new())?;
                Ok((made, opened))
            },
            move |view, saved, window, cx| match saved {
                Ok((made, archive)) => {
                    let places = view.places_outside();
                    let screen = std::mem::replace(&mut view.screen, Screen::Empty);
                    if let Screen::Archive(session) = screen {
                        view.screen = Screen::Archive(Box::new(session.replaced(archive)));
                    }
                    view.replace_outside(places);
                    view.notices.retain(|notice| *notice != Notice::Changed);
                    if made.skipped.is_empty() {
                        view.notify_about(Notice::Saved(pending), cx);
                    } else {
                        let text = plural("done.left_out", made.skipped.len());
                        view.notify_about(Notice::Problem(text), cx);
                    }
                    view.look_for_room(cx);
                    if leave {
                        window.remove_window();
                    }
                }
                Err(error) => view.failed(error, cx),
            },
            window,
            cx,
        );
    }

    /// Makes a 7Z beside an archive that cannot change, and opens it.
    pub(super) fn convert(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(session) = self.session().filter(|_| self.job.is_none()) else {
            return;
        };
        let archive = session.archive.clone();
        if archive.needs_password(&fardo_archive::every_target(&archive.listing().entries)) {
            self.ask_password(window, cx, |view, window, cx| view.convert(window, cx));
            return;
        }
        let recipe = Recipe {
            level: self.settings.level,
            password: archive.password().map(str::to_string),
            hide_names: archive.listing().hides_names,
            ..Recipe::new(Format::SevenZ)
        };
        self.start_job(
            Work::Convert,
            move |control, _| {
                let target = own_target(archive.path(), Format::SevenZ);
                let (made, failed) =
                    fardo_archive::convert(&archive, &target, &recipe, false, control)?;
                let opened = made.paths.first().unwrap_or(&target);
                let password = recipe.password.as_deref();
                let opened = Archive::open(opened, password, &Control::new())?;
                Ok((made, failed.len(), opened))
            },
            |view, made, window, cx| match made {
                Ok((made, failed, archive)) => {
                    let folder = archive.path().parent().map(|folder| folder.to_path_buf());
                    view.show_archive(archive, window, cx);
                    view.outcome = Some(Outcome::Created(Made {
                        paths: made.paths,
                        folder: folder.unwrap_or_default(),
                        size: made.size,
                        original_size: made.original_size,
                        skipped: made.skipped.len() + failed,
                    }));
                }
                Err(error) => view.failed(error, cx),
            },
            window,
            cx,
        );
    }

    /// Whether the window can close now. What is not saved is asked about, and a task that runs
    /// cleans what it left half done first.
    pub fn should_close(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        self.finish_rename(true, window, cx);
        if self.job.is_some() {
            let weak = cx.weak_entity();
            let confirm = ConfirmDialog {
                title: t!("close.busy").into(),
                text: t!("close.busy_detail").into(),
                confirm_label: t!("close.stop").into(),
                destructive: true,
                show_cancel: true,
                icon: None,
                on_confirm: Rc::new(move |window, cx| {
                    let _ = weak.update(cx, |view, cx| view.close_after_job(window, cx));
                }),
            };
            open_confirm_dialog(window, cx, confirm);
            return false;
        }
        if self.session().is_some_and(|session| session.pending() > 0) {
            self.ask_to_save(window, cx);
            return false;
        }
        true
    }

    fn close_after_job(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.cancel_job(cx);
        cx.spawn_in(window, async move |this, cx| {
            while this
                .update(cx, |view, _| view.job.is_some())
                .unwrap_or(false)
            {
                cx.background_executor().timer(CLEAN_UP).await;
            }
            let _ = cx.update(|window, _| window.remove_window());
        })
        .detach();
    }

    fn ask_to_save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(session) = self.session() else {
            return;
        };
        let count = session.tree.changes();
        let text = t!(
            "close.text",
            name = session.archive.name(),
            pending = plural("changes.pending", count.total()),
            changes = format::changes(count)
        );
        let text = SharedString::from(text.into_owned());
        let weak = cx.weak_entity();
        window.open_dialog(cx, move |dialog, window, _| {
            let (text, weak, enter) = (text.clone(), weak.clone(), weak.clone());
            framed_dialog(
                dialog.on_ok(move |_, window, cx| {
                    let _ = enter.update(cx, |view, cx| view.save_changes(true, window, cx));
                    true
                }),
                MODAL_WIDTH_DEFAULT,
                None,
                ModalPlacement::DEFAULT,
                window,
                move |_, cx| {
                    let save = weak.clone();
                    v_flex()
                        .child(modal_header(t!("close.title"), cx))
                        .child(
                            modal_body()
                                .child(div().text_color(cx.palette().fg_muted).child(text.clone())),
                        )
                        .child(
                            modal_footer(cx)
                                .child(
                                    GhostButton::new("close-discard", t!("close.discard"))
                                        .on_click(|_, window, _| window.remove_window()),
                                )
                                .child(div().flex_1())
                                .child(
                                    SecondaryButton::new("close-cancel", t!("action.cancel"))
                                        .on_click(|_, window, cx| window.close_dialog(cx)),
                                )
                                .child(
                                    PrimaryButton::new("close-save", t!("action.save"))
                                        .autofocus()
                                        .on_click(move |_, window, cx| {
                                            window.close_dialog(cx);
                                            let _ = save.update(cx, |view, cx| {
                                                view.save_changes(true, window, cx)
                                            });
                                        }),
                                ),
                        )
                        .into_any_element()
                },
            )
        });
    }
}
