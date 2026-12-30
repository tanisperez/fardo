//! `AppView`: the state of the window and its frame. The other modules of `views` add its parts.

use std::path::PathBuf;

use fardo_archive::Room;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::*;
use gpui_kit::prelude::*;
use gpui_kit::*;
use telaio_app::update::Updater;
use telaio_app::window::WindowCorners as _;

use crate::actions::*;
use crate::state::launch::{Start, name_of};
use crate::state::recents::{self, Recents};
use crate::state::session::Session;
use crate::state::settings::Settings;
use crate::theme::PaletteExt;

use super::action_bar::Outcome;
use super::changes::Rename;
use super::compose::Compose;
use super::extracting::Destination;
use super::header::Notice;
use super::jobs::Job;
use super::opening::{Locked, Opening};
use super::outside::Outside;
use super::settings::{Category, SettingsPage};

/// What the window shows.
pub(super) enum Screen {
    Empty,
    Opening(Opening),
    /// The names of the archive are encrypted.
    Locked(Locked),
    Failed(PathBuf, String),
    Archive(Box<Session>),
    Compose(Box<Compose>),
}

/// The window.
pub struct AppView {
    pub settings: Settings,
    pub(super) home: Option<PathBuf>,
    pub(super) focus: FocusHandle,
    pub(super) screen: Screen,
    /// Tells an archive from the ones before it, for what comes late.
    pub(super) opened: usize,
    pub(super) job: Option<Job>,
    pub(super) outcome: Option<Outcome>,
    pub(super) notices: Vec<Notice>,
    pub(super) recents: Recents,

    pub(super) destination: Destination,
    pub(super) options_open: bool,
    /// The room of the disk of the destination.
    pub(super) room: Option<Room>,
    pub(super) search: Entity<InputState>,
    /// Whether a narrow window shows the search.
    pub(super) searching: bool,
    pub(super) scroll: UniformListScrollHandle,
    pub(super) rename: Option<Rename>,
    /// The files that another application has open.
    pub(super) outside: Outside,

    pub(super) settings_page: SettingsPage,
    pub(super) updater: Entity<Updater>,
    title: String,
    _subscriptions: [Subscription; 3],
}

impl AppView {
    /// `hook` is the part of the app to start in, for development.
    pub fn new(
        settings: Settings,
        start: Start,
        hook: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        // Another application may have changed the files that were opened from the archive.
        let activation = cx.observe_window_activation(window, |this, window, cx| {
            if window.is_window_active() {
                this.look_outside(cx);
                this.look_for_room(cx);
            }
        });
        // A dialog that a menu opened gives the focus back to the menu, which is gone: without this,
        // no key works until something is clicked.
        let focus_lost = cx.on_focus_lost(window, |this, window, cx| {
            if !window.has_active_dialog(cx) {
                this.focus.focus(window, cx);
            }
        });
        let search = cx
            .new(|cx| InputState::new(window, cx).placeholder(rust_i18n::t!("search.placeholder")));
        let searched = cx.subscribe_in(&search, window, |this, input, event, _, cx| {
            if matches!(event, InputEvent::Change) {
                let text = input.read(cx).value();
                if let Some(session) = this.session_mut() {
                    session.search(&text);
                    cx.notify();
                }
            }
        });
        let mut view = Self {
            home: dirs::home_dir(),
            focus,
            screen: Screen::Empty,
            opened: 0,
            job: None,
            outcome: None,
            notices: Vec::new(),
            recents: recents::load(),
            destination: Destination::of(&settings),
            options_open: false,
            room: None,
            search,
            searching: false,
            scroll: UniformListScrollHandle::new(),
            rename: None,
            outside: Outside::default(),
            settings_page: SettingsPage::default(),
            updater: Self::new_updater(settings.check_updates, cx),
            title: String::new(),
            _subscriptions: [activation, focus_lost, searched],
            settings,
        };
        view.start(start, window, cx);
        if let Some(hook) = hook {
            // The window needs its root first.
            cx.on_next_frame(window, move |view, window, cx| {
                view.start_in(&hook, window, cx)
            });
        }
        view
    }

    fn start(&mut self, start: Start, window: &mut Window, cx: &mut Context<Self>) {
        match start {
            Start::Open(paths) => self.open_paths(paths, window, cx),
            Start::Compress(paths) => self.compose(paths, window, cx),
        }
    }

    /// Opens a part of the app at startup, asked by `FARDO_OPEN`.
    fn start_in(&mut self, part: &str, window: &mut Window, cx: &mut Context<Self>) {
        match part {
            "options" => self.options_open = true,
            "shortcuts" => self.open_shortcuts(window, cx),
            part => match Category::parse(part) {
                Some(category) => {
                    self.settings_page.category = category;
                    self.open_settings(window, cx);
                }
                None => log::warn!("FARDO_OPEN={part} is not a part of the app"),
            },
        }
        cx.notify();
    }

    /// The archive on screen.
    pub(super) fn session(&self) -> Option<&Session> {
        match &self.screen {
            Screen::Archive(session) => Some(session),
            _ => None,
        }
    }

    pub(super) fn session_mut(&mut self) -> Option<&mut Session> {
        match &mut self.screen {
            Screen::Archive(session) => Some(session),
            _ => None,
        }
    }

    /// Whether the archive can change now.
    pub(super) fn can_modify(&self) -> bool {
        self.job.is_none()
            && self
                .session()
                .is_some_and(|session| session.archive.can_modify())
    }

    /// Whether something would be lost if the window closed.
    pub(super) fn is_pending(&self) -> bool {
        self.job.is_some() || self.session().is_some_and(|session| session.pending() > 0)
    }

    /// Writes the settings in the background.
    pub(super) fn save_settings(&self, cx: &mut Context<Self>) {
        let settings = self.settings.clone();
        cx.background_spawn(async move { crate::state::settings::save_settings(&settings) })
            .detach();
    }

    pub(super) fn save_recents(&self, cx: &mut Context<Self>) {
        let recents = self.recents.clone();
        cx.background_spawn(async move { recents::save(&recents) })
            .detach();
    }

    /// Escape: the search goes first, then the result of the last task, and then the selection.
    fn dismiss(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.session().is_some_and(Session::is_searching) || self.searching {
            self.close_search(window, cx);
        } else if self.outcome.take().is_none()
            && let Some(session) = self.session_mut()
        {
            session.unselect();
        }
        cx.notify();
    }

    fn update_title(&mut self, window: &mut Window) {
        let app = fardo_cli::IDENTITY.name;
        let title = match &self.screen {
            Screen::Archive(session) => format!("{} - {app}", session.archive.name()),
            Screen::Opening(Opening { path, .. }) | Screen::Failed(path, _) => {
                format!("{} - {app}", name_of(path))
            }
            Screen::Locked(locked) => format!("{} - {app}", name_of(&locked.path)),
            Screen::Compose(_) => format!("{} - {app}", rust_i18n::t!("compose.title")),
            Screen::Empty => app.to_string(),
        };
        if title != self.title {
            window.set_window_title(&title);
            self.title = title;
        }
    }

    fn render_content(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        match &self.screen {
            Screen::Empty => self.render_welcome(cx),
            Screen::Opening(_) => self.render_opening(cx),
            Screen::Failed(..) => self.render_failed(cx),
            Screen::Locked(_) => self.render_locked(window, cx),
            Screen::Archive(_) => self.render_archive(window, cx),
            Screen::Compose(_) => self.render_compose(window, cx),
        }
    }
}

impl Render for AppView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        log::trace!("render AppView");
        self.update_title(window);
        let palette = cx.palette();
        v_flex()
            .id("app")
            .key_context("App")
            // The table has the focus of an archive. Without one the keys still need a place.
            .when(self.session().is_none(), |app| app.track_focus(&self.focus))
            .relative()
            .size_full()
            .bg(palette.bg)
            .window_corners(window, cx)
            .text_color(palette.fg)
            .on_action(
                cx.listener(|this, _: &OpenArchive, window, cx| this.ask_to_open(window, cx)),
            )
            .on_action(cx.listener(|this, _: &NewArchive, window, cx| this.ask_new(window, cx)))
            .on_action(
                cx.listener(|this, _: &OpenSettings, window, cx| this.open_settings(window, cx)),
            )
            .on_action(
                cx.listener(|this, _: &OpenShortcuts, window, cx| this.open_shortcuts(window, cx)),
            )
            .on_action(cx.listener(|this, _: &Find, window, cx| this.open_search(window, cx)))
            .on_action(cx.listener(|this, _: &Dismiss, window, cx| this.dismiss(window, cx)))
            .on_action(cx.listener(|this, _: &Extract, window, cx| this.extract(window, cx)))
            .on_action(cx.listener(|this, _: &ExtractTo, window, cx| this.extract_to(window, cx)))
            .on_action(cx.listener(|this, _: &Test, window, cx| this.test(window, cx)))
            .on_action(
                cx.listener(|this, _: &AddFiles, window, cx| this.ask_to_add(false, window, cx)),
            )
            .on_action(
                cx.listener(|this, _: &AddFolder, window, cx| this.ask_to_add(true, window, cx)),
            )
            .on_action(cx.listener(|this, _: &NewFolder, window, cx| this.new_folder(window, cx)))
            .on_action(cx.listener(|this, _: &Save, window, cx| this.save(window, cx)))
            .on_action(cx.listener(|this, _: &Compress, window, cx| this.compress(window, cx)))
            .on_drop(cx.listener(|this, paths: &ExternalPaths, window, cx| {
                this.drop_paths(paths.paths().to_vec(), None, window, cx)
            }))
            .child(drops_after_a_key())
            .child(self.render_title_bar(window, cx))
            .child(self.render_content(window, cx))
    }
}

/// After a key, gpui 0.3.0 takes nothing as being under the pointer until the mouse moves, and
/// files dragged from another application do not count as a move: what is dropped is lost. This
/// sends the first step of the drag again, as the move of the mouse it is.
fn drops_after_a_key() -> impl IntoElement {
    canvas(
        |_, _, _| (),
        |_, _, window, _| {
            window.on_mouse_event(|event: &MouseMoveEvent, phase, window, cx| {
                if phase == DispatchPhase::Capture
                    && cx.has_active_drag()
                    && window.last_input_was_keyboard()
                {
                    let event = PlatformInput::MouseMove(event.clone());
                    window.defer(cx, move |window, cx| {
                        window.dispatch_event(event, cx);
                    });
                }
            });
        },
    )
    .absolute()
    .size_0()
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use std::fs;

    use fardo_archive::{Archive, Control, Recipe, create};
    use fardo_core::Format;
    // One by one: a glob brings the `test` of gpui, which hides the one of Rust.
    use gpui_kit::{
        AppContext as _, Entity, ExternalPaths, FileDropEvent, TestAppContext, VisualTestContext,
        point, px,
    };

    use super::{AppView, Screen};
    use crate::state::launch::Start;
    use crate::state::session::Session;
    use crate::state::settings::Settings;

    /// A window with an archive of one file, `a.txt`.
    fn window<'a>(
        root: &std::path::Path,
        cx: &'a mut TestAppContext,
    ) -> (Entity<AppView>, &'a mut VisualTestContext) {
        fs::write(root.join("a.txt"), "a").unwrap();
        let target = root.join("a.zip");
        let recipe = Recipe::new(Format::Zip);
        create(
            &[root.join("a.txt")],
            &target,
            &recipe,
            false,
            &Control::new(),
        )
        .unwrap();
        let archive = Archive::open(&target, None, &Control::new()).unwrap();
        let settings = Settings {
            check_updates: false,
            ..Settings::default()
        };
        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::theme::install(cx, &settings);
        });
        let mut made = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let view = cx.new(|cx| {
                let mut view = AppView::new(settings, Start::Open(Vec::new()), None, window, cx);
                view.screen = Screen::Archive(Box::new(Session::new(archive)));
                view
            });
            made = Some(view.clone());
            gpui_kit::component::Root::new(view, window, cx)
        });
        cx.update(|window, cx| window.draw(cx).clear(cx));
        (made.unwrap(), cx)
    }

    /// gpui believes that nothing is under the pointer after a key, and a drop is not a move of
    /// the mouse that takes it out of there.
    #[gpui_kit::test]
    fn a_drop_after_a_key_goes_into_the_archive(cx: &mut TestAppContext) {
        let root = tempfile::tempdir().unwrap();
        fs::write(root.path().join("b.txt"), "b").unwrap();
        let (view, cx) = window(root.path(), cx);
        cx.simulate_keystrokes("escape");
        let position = point(px(300.0), px(500.0));
        cx.simulate_event(FileDropEvent::Entered {
            position,
            paths: ExternalPaths(vec![root.path().join("b.txt")].into()),
        });
        cx.simulate_event(FileDropEvent::Pending { position });
        cx.simulate_event(FileDropEvent::Submit { position });
        cx.run_until_parked();
        view.read_with(cx, |view, _| {
            assert_eq!(view.session().unwrap().rows().len(), 2);
        });
    }
}
