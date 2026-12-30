//! Fardo, the archive manager. The entry point: the command line, the settings, the log, the
//! language, the theme and the window.

// On Windows `fardo.exe` is a console subsystem binary, as ted and Hórreo: shells wait for
// `fardo --help` and read its exit code. `detach_from_console` frees the terminal when the window
// opens, and the manifest merged at release keeps Windows 11 from opening a console.

mod actions;
mod state;
mod theme;
mod views;

rust_i18n::i18n!("locales", fallback = "en");

use std::cell::Cell;
use std::path::Path;
use std::process::ExitCode;
use std::rc::Rc;

use fardo_cli::{Action, IDENTITY, Request};
use gpui_kit::component::Root;
use gpui_kit::*;
use telaio_app::{logging, window};

use state::launch::Start;
use state::quick::Order;
use state::settings::{LogLevel, Settings, ThemeChoice};
use state::window::WindowState;
use views::{AppView, SmallView};

/// The first window, in logical pixels.
const WINDOW_SIZE: (f32, f32) = (1080.0, 680.0);
/// The smallest window, in logical pixels: the name, the size and the saving of each file fit.
const MIN_WINDOW_SIZE: (f32, f32) = (520.0, 420.0);

/// Starts the app in one of its parts, for development: see `AGENTS.md`.
const OPEN_HOOK: &str = "FARDO_OPEN";

fn main() -> ExitCode {
    let start = std::time::Instant::now();
    // Before any file is read: without it Linux keeps the memory of the ones already closed.
    telaio_app::memory::give_back_large_blocks();
    let request = match fardo_cli::start(std::env::args_os().skip(1)) {
        Ok(request) => request,
        Err(code) => return code,
    };
    // On Windows a detached copy of this process opens the window and this one exits.
    if telaio_app::cli::detach_from_console() == telaio_app::cli::GuiLaunch::Relaunched {
        return ExitCode::SUCCESS;
    }

    let settings = state::settings::load_settings();
    start_log(settings.log_level);
    // Before the window opens, so its first frame is already in the right language.
    let language = state::locale::resolve(settings.language);
    state::locale::apply(language);
    log::info!("language {}", language.code());

    let current = std::env::current_dir().unwrap_or_default();
    settings.apply_to_engine();
    std::thread::spawn(state::scratch::clean);
    let work = work_of(request, &current);
    let hook = std::env::var(OPEN_HOOK)
        .ok()
        .filter(|part| !part.is_empty());

    let begin = match work {
        Work::Window(begin) => begin,
        Work::Orders(orders) => {
            run_small(settings, orders);
            return ExitCode::SUCCESS;
        }
    };
    let theme_choice = settings.theme;
    window::application().run(move |cx| {
        window::init(cx, &IDENTITY);
        actions::bind_keys(cx);
        theme::install(cx, &settings);

        let sizes = window::WindowSizes {
            default: WINDOW_SIZE,
            min: MIN_WINDOW_SIZE,
        };
        let mut options = window::options(cx, &IDENTITY, sizes);
        if cx.primary_display().is_none() {
            let (width, height) = WINDOW_SIZE;
            options.window_bounds = Some(WindowBounds::Windowed(Bounds::new(
                point(px(0.0), px(0.0)),
                size(px(width), px(height)),
            )));
        }
        let saved = state::window::load();
        if let Some(saved) = saved {
            options.window_bounds = Some(saved_window_bounds(&saved, sizes, cx));
        }
        cx.spawn(async move |cx| {
            let opened = cx.open_window(options, move |window, cx| {
                telaio_ui::ThemeChoice::from(theme_choice).apply(Some(window), cx);
                let view = cx.new(|cx| AppView::new(settings, begin, hook, window, cx));
                window.on_next_frame(move |_, _| {
                    log::debug!("first frame after {} ms", start.elapsed().as_millis());
                });
                remember_window_size(saved, &view, window, cx);
                // What is not saved is asked about before the window closes.
                let closing = view.downgrade();
                window.on_window_should_close(cx, move |window, cx| {
                    closing
                        .update(cx, |view, cx| view.should_close(window, cx))
                        .unwrap_or(true)
                });
                // Always listening: Settings can switch to "System" at any time.
                let weak = view.downgrade();
                window::follow_system_appearance(window, move |cx| {
                    weak.upgrade()
                        .is_some_and(|view| view.read(cx).settings.theme == ThemeChoice::System)
                });
                cx.new(|cx| Root::new(view, window, cx))
            });
            // Without its only window there is nothing left to do.
            #[allow(clippy::expect_used)]
            opened.await.expect("failed to open the main window");
        })
        .detach();
    });
    ExitCode::SUCCESS
}

/// What the command line asks for.
enum Work {
    Window(Start),
    /// For the small window.
    Orders(Vec<Order>),
}

fn work_of(request: Request, current: &Path) -> Work {
    let full = |paths| state::launch::absolute(&state::launch::paths(paths), current);
    let paths = full(&request.paths);
    let extract = |into: Option<std::path::PathBuf>| {
        let orders = paths.iter().map(|archive| Order::Extract {
            archive: archive.clone(),
            into: into.clone(),
        });
        Work::Orders(orders.collect())
    };
    match request.action {
        Action::Open => Work::Window(Start::Open(paths)),
        Action::Compress => Work::Window(Start::Compress(paths)),
        Action::ExtractHere => extract(None),
        Action::ExtractTo(folder) => extract(full(&[folder]).pop()),
        Action::CompressAs(format) => Work::Orders(vec![Order::Compress {
            sources: paths,
            format,
        }]),
    }
}

/// Opens the small window of the file managers.
fn run_small(settings: Settings, orders: Vec<Order>) {
    let theme_choice = settings.theme;
    window::application().run(move |cx| {
        window::init(cx, &IDENTITY);
        theme::install(cx, &settings);
        let height = SmallView::first_height(orders.len());
        let first = size(px(theme::metrics::SMALL_WINDOW_WIDTH), px(height));
        let sizes = window::WindowSizes {
            default: (first.width.into(), first.height.into()),
            min: (first.width.into(), first.height.into()),
        };
        // Not the fallback of the main windows, where the screen is not known.
        let bounds = match cx.primary_display() {
            Some(display) => Bounds::centered_at(display.visible_bounds().center(), first),
            None => Bounds::new(point(px(0.0), px(0.0)), first),
        };
        let options = WindowOptions {
            is_resizable: false,
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            // The window grows and shrinks with what it shows.
            window_min_size: None,
            ..window::options(cx, &IDENTITY, sizes)
        };
        cx.spawn(async move |cx| {
            let opened = cx.open_window(options, move |window, cx| {
                telaio_ui::ThemeChoice::from(theme_choice).apply(Some(window), cx);
                let view = cx.new(|cx| SmallView::new(settings, orders, window, cx));
                let closing = view.downgrade();
                window.on_window_should_close(cx, move |window, cx| {
                    closing
                        .update(cx, |view, cx| view.should_close(window, cx))
                        .unwrap_or(true)
                });
                let weak = view.downgrade();
                window::follow_system_appearance(window, move |cx| {
                    weak.upgrade()
                        .is_some_and(|view| view.read(cx).settings.theme == ThemeChoice::System)
                });
                cx.new(|cx| Root::new(view, window, cx))
            });
            // Without its only window there is nothing left to do.
            #[allow(clippy::expect_used)]
            opened.await.expect("failed to open the window");
        })
        .detach();
    });
}

/// Installs the logger and writes what a bug report needs first.
fn start_log(setting: LogLevel) {
    let variable = logging::env_var(&IDENTITY);
    let from_env = std::env::var(&variable).ok();
    let level = logging::startup_level(setting, from_env.as_deref());
    let path = logging::init(&IDENTITY, level.to_filter());
    log::info!(
        "Fardo {} starting on {} {}, log level {level:?}, log file {}",
        fardo_cli::version_label(),
        std::env::consts::OS,
        std::env::consts::ARCH,
        path.as_deref()
            .map_or_else(|| "none".into(), Path::to_string_lossy),
    );
    if let Some(value) = from_env.filter(|value| LogLevel::parse(value).is_none()) {
        log::warn!("ignoring {variable}={value:?}: not a log level");
    }
}

/// Where a window with a saved size opens: centered, as the first time.
fn saved_window_bounds(saved: &WindowState, sizes: window::WindowSizes, cx: &App) -> WindowBounds {
    let visible = cx.primary_display().map(|display| display.visible_bounds());
    let (width, height) = saved.fitted(
        visible.map(|area| (f32::from(area.size.width), f32::from(area.size.height))),
        sizes.min,
    );
    let size = size(px(width), px(height));
    let bounds = match visible {
        Some(area) => Bounds::centered_at(area.center(), size),
        None => Bounds::new(point(px(0.0), px(0.0)), size),
    };
    match saved.maximized {
        true => WindowBounds::Maximized(bounds),
        false => WindowBounds::Windowed(bounds),
    }
}

/// Keeps the last size in memory while it changes and saves it when the window closes.
fn remember_window_size(
    saved: Option<WindowState>,
    view: &Entity<AppView>,
    window: &mut Window,
    cx: &mut App,
) {
    // On X11 gpui asks to maximize before the window is mapped, and the request is lost.
    if saved.is_some_and(|saved| saved.maximized) && cx.compositor_name() == "X11" {
        window.on_next_frame(|window, _| {
            if !window.is_maximized() {
                window.zoom_window();
            }
        });
    }
    let wayland = cx.compositor_name() == "Wayland";
    let opened = reopening_size(wayland, window);
    let last = Rc::new(Cell::new(saved.unwrap_or(WindowState {
        width: opened.width.into(),
        height: opened.height.into(),
        maximized: false,
    })));
    let resized = last.clone();
    view.update(cx, |_, cx| {
        cx.observe_window_bounds(window, move |_, window, _| {
            let size = reopening_size(wayland, window);
            // A minimized window has no usable size: keep the one it had.
            if window.is_fullscreen()
                || !state::window::usable_size(size.width.into(), size.height.into())
            {
                return;
            }
            let mut state = resized.get();
            state.maximized = window.is_maximized();
            // A maximized window keeps the size it goes back to.
            if !state.maximized {
                state.width = size.width.into();
                state.height = size.height.into();
            }
            resized.set(state);
        })
        .detach();
    });
    cx.on_window_closed(move |_, _| state::window::save(&last.get()))
        .detach();
}

/// The size that opens the window as it is now. gpui adds the shadow of the decorations around the
/// size on X11 and takes it out of it on Wayland.
fn reopening_size(wayland: bool, window: &Window) -> Size<Pixels> {
    match wayland {
        true => window.bounds().size,
        false => window.inner_window_bounds().get_bounds().size,
    }
}
