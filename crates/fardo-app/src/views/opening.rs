//! Opening an archive: the empty window with the last ones, the wait, the password of the names
//! and what went wrong.

use std::path::{Path, PathBuf};

use fardo_archive::{Archive, Control, Error};
use fardo_core::Format;
use gpui_kit::assets::IconName;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::*;
use gpui_kit::prelude::*;
use gpui_kit::*;
use rust_i18n::t;
use telaio_ui::components::{
    EmptyState, IconButton, PrimaryButton, ProgressBar, SecondaryButton, SectionLabel,
};

use crate::actions::*;
use crate::state::launch::name_of;
use crate::state::session::Session;
use crate::state::{errors, format, icons};
use crate::theme::PaletteExt;
use crate::theme::metrics::{
    HEADER_ICON, PASSWORD_FIELD_WIDTH, RADIUS_LG, RADIUS_SM, RECENT_HEIGHT, WELCOME_WIDTH,
};

use super::extracting::kind;
use super::format_icon::format_icon;
use super::header::{Notice, name_and_detail, strip};
use super::jobs;
use super::keys::hint;
use super::password::{password_field, password_input};
use super::root::{AppView, Screen};

/// An archive whose index is being read.
pub(super) struct Opening {
    pub path: PathBuf,
    pub control: Control,
}

impl Drop for Opening {
    /// Another one opens, or the window closes: nobody waits for this one.
    fn drop(&mut self) {
        self.control.cancel();
    }
}

/// An archive that does not say what it has without a password.
pub(super) struct Locked {
    pub path: PathBuf,
    size: u64,
    input: Entity<InputState>,
    error: Option<String>,
    checking: bool,
    _typed: Subscription,
}

impl AppView {
    pub(super) fn ask_to_open(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.ask_for_paths(false, window, cx, |view, paths, window, cx| {
            view.open_paths(paths, window, cx);
        });
    }

    /// Opens an archive, or prepares a new one with everything else. More archives open in windows
    /// of their own, and so does the first when this window has something to lose.
    pub(super) fn open_paths(
        &mut self,
        paths: Vec<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if paths.is_empty() {
            return;
        }
        let looked = cx.background_spawn(async move {
            let archives = paths
                .iter()
                .all(|path| !path.is_dir() && (!path.exists() || fardo_archive::is_archive(path)));
            (paths, archives)
        });
        cx.spawn_in(window, async move |this, cx| {
            let (mut paths, archives) = looked.await;
            let _ = this.update_in(cx, |view, window, cx| {
                if !archives {
                    view.compose(paths, window, cx);
                    return;
                }
                if !view.is_pending() {
                    view.open(paths.remove(0), window, cx);
                }
                for path in paths {
                    Self::open_window(&[path], cx);
                }
            });
        })
        .detach();
    }

    /// Reads an archive again, as it is now in the disk.
    pub(super) fn open_again(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.job.is_none()
            && let Some(session) = self.session()
        {
            let path = session.archive.path().to_path_buf();
            self.open(path, window, cx);
        }
    }

    pub(super) fn open(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        self.leave_screen(window, cx);
        let control = Control::new();
        self.screen = Screen::Opening(Opening {
            path: path.clone(),
            control: control.clone(),
        });
        let opened = self.opened;
        let read = path.clone();
        let archive = cx.background_spawn(async move {
            let archive = Archive::open(&read, None, &control);
            // Building the tree of a large archive takes a while too.
            archive.map(|archive| Box::new(Session::new(archive)))
        });
        cx.spawn_in(window, async move |this, cx| {
            let session = archive.await;
            let _ = this.update_in(cx, |view, window, cx| {
                if view.opened != opened {
                    return;
                }
                match session {
                    Ok(session) => view.show_session(session, window, cx),
                    Err(Error::PasswordNeeded) => view.lock(path, window, cx),
                    Err(Error::Cancelled) => view.screen = Screen::Empty,
                    Err(error) => {
                        log::warn!("an archive cannot be opened: {}", kind(&error));
                        if matches!(&error, Error::Io(io) if io.kind() == std::io::ErrorKind::NotFound)
                        {
                            view.recents.forget(&path);
                            view.save_recents(cx);
                        }
                        view.screen = Screen::Failed(path, errors::message(&error));
                    }
                }
                cx.notify();
            });
        })
        .detach();
        jobs::tick(
            |view: &mut Self| matches!(view.screen, Screen::Opening(_)),
            cx,
        );
        cx.notify();
    }

    /// Forgets everything of the archive that was on screen.
    pub(super) fn leave_screen(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.opened += 1;
        self.outcome = None;
        self.rename = None;
        self.notices.clear();
        self.outside = Default::default();
        self.options_open = false;
        self.room = None;
        self.close_search(window, cx);
        self.scroll = UniformListScrollHandle::new();
    }

    /// Shows an archive that is already open.
    pub(super) fn show_archive(
        &mut self,
        archive: Archive,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.leave_screen(window, cx);
        self.show_session(Box::new(Session::new(archive)), window, cx);
    }

    fn show_session(&mut self, session: Box<Session>, window: &mut Window, cx: &mut Context<Self>) {
        let archive = &session.archive;
        let listing = archive.listing();
        let path = archive.path().to_path_buf();
        log::info!(
            "opened a {} with {} entries",
            listing.format.label(),
            listing.entries.len()
        );
        self.notices.clear();
        if listing.truncated {
            self.notices.push(Notice::Truncated);
        }
        if listing.blocked() > 0 {
            self.notices.push(Notice::Blocked);
        }
        // Of one that is cut, that is what there is to know.
        if !archive.can_modify() && !listing.truncated {
            self.notices.push(Notice::ReadOnly);
        }
        self.destination = self.first_destination(&path);
        self.screen = Screen::Archive(session);
        self.recents.add(path, chrono::Utc::now().timestamp());
        self.save_recents(cx);
        self.look_for_room(cx);
        self.focus.focus(window, cx);
        cx.notify();
    }

    fn lock(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let input = password_input(t!("password.placeholder"), window, cx);
        let typed = cx.subscribe_in(&input, window, |view, _, event, window, cx| match event {
            InputEvent::PressEnter { .. } => view.unlock(window, cx),
            InputEvent::Change => {
                if let Screen::Locked(locked) = &mut view.screen {
                    locked.error = None;
                    cx.notify();
                }
            }
            _ => {}
        });
        input.update(cx, |input, cx| input.focus(window, cx));
        // The file was just read: this is a moment.
        let size = std::fs::metadata(&path).map_or(0, |data| data.len());
        self.screen = Screen::Locked(Locked {
            path,
            size,
            input,
            error: None,
            checking: false,
            _typed: typed,
        });
    }

    fn unlock(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let opened = self.opened;
        let Screen::Locked(locked) = &mut self.screen else {
            return;
        };
        let password = locked.input.read(cx).value();
        if locked.checking || password.is_empty() {
            return;
        }
        locked.checking = true;
        let path = locked.path.clone();
        let session = cx.background_spawn(async move {
            Archive::open(&path, Some(&password), &Control::new())
                .map(|archive| Box::new(Session::new(archive)))
        });
        cx.spawn_in(window, async move |this, cx| {
            let session = session.await;
            let _ = this.update_in(cx, |view, window, cx| {
                if view.opened != opened {
                    return;
                }
                match session {
                    Ok(session) => view.show_session(session, window, cx),
                    Err(error) => {
                        if let Screen::Locked(locked) = &mut view.screen {
                            locked.checking = false;
                            locked.error = Some(errors::message(&error));
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn centered() -> Div {
        v_flex()
            .flex_1()
            .min_h_0()
            .items_center()
            .justify_center()
            .p(px(24.0))
    }

    /// The name of a file that is not open.
    fn path_strip(path: &Path, detail: String, cx: &App) -> Div {
        let name = name_of(path);
        strip(cx)
            .child(format_icon(icons::format_of(&name), HEADER_ICON))
            .child(name_and_detail(name, detail, cx))
    }

    pub(super) fn render_opening(&self, cx: &mut Context<Self>) -> AnyElement {
        let Screen::Opening(opening) = &self.screen else {
            return div().into_any_element();
        };
        let progress = opening.control.progress();
        // The time it takes to read an index is only seen when there is something to count.
        let share = (progress.total > 0 && progress.done > 0)
            .then_some(progress.done as f64 / progress.total as f64)
            .map(|share| share as f32);
        v_flex()
            .flex_1()
            .min_h_0()
            .child(Self::path_strip(
                &opening.path,
                t!("open.reading").into_owned(),
                cx,
            ))
            .child(Self::centered().children(share.map(|share| {
                h_flex()
                    .w_full()
                    .max_w(px(WELCOME_WIDTH))
                    .gap(px(8.0))
                    .items_center()
                    .child(ProgressBar::new(share))
                    .child(
                        IconButton::new("opening-cancel", IconName::X)
                            .large()
                            .tooltip(t!("action.cancel"))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.leave_screen(window, cx);
                                this.screen = Screen::Empty;
                            })),
                    )
            })))
            .into_any_element()
    }

    pub(super) fn render_failed(&self, cx: &mut Context<Self>) -> AnyElement {
        let Screen::Failed(path, reason) = &self.screen else {
            return div().into_any_element();
        };
        let again = path.clone();
        let folder = path.parent().map(|folder| self.short(folder));
        v_flex()
            .flex_1()
            .min_h_0()
            .child(Self::path_strip(path, folder.unwrap_or_default(), cx))
            .child(
                Self::centered().child(
                    EmptyState::new(t!("open.failed"))
                        .icon(IconName::PackageX)
                        .description(reason.clone())
                        .action(
                            h_flex()
                                .gap(px(8.0))
                                .child(
                                    PrimaryButton::new("failed-retry", t!("open.retry"))
                                        .icon(IconName::RefreshCw)
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.open(again.clone(), window, cx);
                                        })),
                                )
                                .child(
                                    SecondaryButton::new("failed-other", t!("open.another"))
                                        .icon(IconName::FolderOpen)
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.ask_to_open(window, cx)
                                        })),
                                ),
                        ),
                ),
            )
            .into_any_element()
    }

    pub(super) fn render_locked(&self, _: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let Screen::Locked(locked) = &self.screen else {
            return div().into_any_element();
        };
        let name = name_of(&locked.path);
        let label = icons::format_of(&name).map_or("", Format::label);
        let detail = t!(
            "password.detail",
            format = label,
            size = format::bytes(locked.size)
        );
        v_flex()
            .flex_1()
            .min_h_0()
            .child(Self::path_strip(&locked.path, detail.into_owned(), cx))
            .child(
                Self::centered().child(
                    EmptyState::new(t!("password.locked"))
                        .icon(IconName::Lock)
                        .description(t!("password.locked_detail"))
                        .action(
                            h_flex()
                                .gap(px(8.0))
                                .items_start()
                                .child(div().w(px(PASSWORD_FIELD_WIDTH)).child(password_field(
                                    &locked.input,
                                    locked.error.clone(),
                                    cx,
                                )))
                                .child(
                                    PrimaryButton::new("unlock", t!("action.open"))
                                        .disabled(locked.checking)
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.unlock(window, cx)
                                        })),
                                ),
                        ),
                ),
            )
            .into_any_element()
    }

    pub(super) fn render_welcome(&self, cx: &mut Context<Self>) -> AnyElement {
        let palette = cx.palette();
        let open = PrimaryButton::new("welcome-open", t!("action.open"))
            .icon(IconName::FolderOpen)
            .on_click(cx.listener(|this, _, window, cx| this.ask_to_open(window, cx)));
        let open = match hint(&OpenArchive, cx) {
            Some(keys) => open.key_hint(keys),
            None => open,
        };
        let new = SecondaryButton::new("welcome-new", t!("action.new"))
            .icon(IconName::Plus)
            .on_click(cx.listener(|this, _, window, cx| this.ask_new(window, cx)));
        let new = match hint(&NewArchive, cx) {
            Some(keys) => new.key_hint(keys),
            None => new,
        };
        let (accent, subtle) = (palette.accent_text, palette.accent_subtle);
        let target = v_flex()
            .id("welcome-drop")
            .w_full()
            .py(px(36.0))
            .px(px(24.0))
            .items_center()
            .rounded(px(RADIUS_LG))
            .border_1()
            .border_dashed()
            .border_color(palette.border_strong)
            .drag_over::<ExternalPaths>(move |style, _, _, _| style.border_color(accent).bg(subtle))
            .on_drop(cx.listener(|this, paths: &ExternalPaths, window, cx| {
                cx.stop_propagation();
                this.open_paths(paths.paths().to_vec(), window, cx);
            }))
            .child(
                EmptyState::new(t!("welcome.title"))
                    .icon(IconName::PackageOpen)
                    .description(t!("welcome.text"))
                    .action(h_flex().gap(px(8.0)).child(open).child(new)),
            );
        let recents: Vec<AnyElement> = self
            .recents
            .archives
            .iter()
            .enumerate()
            .map(|(index, recent)| self.render_recent(index, &recent.path, recent.opened, cx))
            .collect();
        Self::centered()
            .id("welcome")
            .overflow_y_scroll()
            .child(
                v_flex()
                    .w_full()
                    .max_w(px(WELCOME_WIDTH))
                    .gap(px(24.0))
                    .child(target)
                    .when(!recents.is_empty(), |column| {
                        column.child(
                            v_flex()
                                .child(
                                    div()
                                        .px(px(10.0))
                                        .pb(px(6.0))
                                        .child(SectionLabel::new(t!("welcome.recent"))),
                                )
                                .children(recents),
                        )
                    }),
            )
            .into_any_element()
    }

    fn render_recent(
        &self,
        index: usize,
        path: &Path,
        opened: i64,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let palette = cx.palette();
        let name = name_of(path);
        let folder = path.parent().map(|folder| self.short(folder));
        let (hover, pressed) = (palette.hover, palette.pressed);
        let path = path.to_path_buf();
        h_flex()
            .id(("recent", index))
            .h(px(RECENT_HEIGHT))
            .px(px(10.0))
            .gap(px(12.0))
            .items_center()
            .rounded(px(RADIUS_SM))
            .cursor_pointer()
            .hover(move |style| style.bg(hover))
            .active(move |style| style.bg(pressed))
            .child(format_icon(icons::format_of(&name), 24.0))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .child(div().truncate().line_height(px(18.0)).child(name))
                    .child(
                        div()
                            .truncate()
                            .text_size(px(11.5))
                            .line_height(px(15.0))
                            .text_color(palette.fg_muted)
                            .children(folder),
                    ),
            )
            .child(
                div()
                    .flex_none()
                    .text_size(px(12.0))
                    .text_color(palette.fg_muted)
                    .child(format::recent_date(opened)),
            )
            .on_click(cx.listener(move |this, _, window, cx| this.open(path.clone(), window, cx)))
            .into_any_element()
    }
}
