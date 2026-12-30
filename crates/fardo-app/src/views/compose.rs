//! A new archive: what goes in, its format and where it is made.

use std::path::PathBuf;
use std::rc::Rc;

use fardo_archive::{Archive, Control, Error};
use fardo_core::{Filter, Format, Level};
use gpui_kit::assets::IconName;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::slider::{SliderEvent, SliderState};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::*;
use gpui_kit::prelude::*;
use gpui_kit::*;
use rust_i18n::t;
use telaio_ui::components::{
    ConfirmDialog, HoverInput, IconButton, InlineMessage, InlineMessageKind, PrimaryButton,
    SecondaryButton, open_confirm_dialog, switch_halo,
};

use crate::actions::*;
use crate::state::form::{self, Form, Split};
use crate::state::launch::name_of;
use crate::state::settings::{Choice, CreateIn};
use crate::state::{format, icons};
use crate::theme::PaletteExt;
use crate::theme::metrics::{
    CONTENT_WIDTH, CONTROL_HEIGHT, FOLDER_FIELD_NARROW, FOLDER_FIELD_WIDTH, HEADER_ICON,
    NAME_FIELD_WIDTH, PANEL_WIDTH, RADIUS_MD, SCROLLBAR_GUTTER, SIZE_WIDTH, TABLE_CELL_PADDING,
    TABLE_HEADER_HEIGHT, TABLE_ICON, TABLE_PADDING, TABLE_ROW_HEIGHT, WIDE_WINDOW,
};

use super::action_bar::{Made, Outcome, action_bar, bar_label};
use super::fields::choice_field;
use super::format_icon::format_icon;
use super::header::strip;
use super::jobs::Work;
use super::keys::hint;
use super::password::{password_field, password_input};
use super::root::{AppView, Screen};

/// The formats with a card of their own.
const CARDS: [Format; 4] = [
    Format::Zip,
    Format::SevenZ,
    Format::Tar(Some(Filter::Zstd)),
    Format::Tar(Some(Filter::Gzip)),
];
/// The room of the button that takes something out.
const REMOVE_WIDTH: f32 = 36.0;

/// The archive that is being prepared, with its fields.
pub(super) struct Compose {
    pub form: Form,
    name: Entity<InputState>,
    password: Entity<InputState>,
    level: Entity<SliderState>,
    /// Somebody wrote the name: it stays.
    named: bool,
    /// Somebody chose the folder.
    placed: bool,
    scroll: UniformListScrollHandle,
    _changed: [Subscription; 3],
}

/// What the interface says of a level.
pub(super) fn level_label(level: Level) -> String {
    match level {
        Level::Fastest => t!("level.fastest"),
        Level::Fast => t!("level.fast"),
        Level::Normal => t!("level.normal"),
        Level::High => t!("level.high"),
        Level::Maximum => t!("level.maximum"),
    }
    .into_owned()
}

fn split_label(split: Split) -> String {
    match split.size() {
        None => t!("split.none").into_owned(),
        Some(size) => t!("split.parts", size = format::bytes(size)).into_owned(),
    }
}

impl AppView {
    fn compose_mut(&mut self) -> Option<&mut Compose> {
        match &mut self.screen {
            Screen::Compose(compose) => Some(compose),
            _ => None,
        }
    }

    /// Asks what goes into a new archive, or prepares one with nothing yet.
    pub(super) fn ask_new(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.compose(Vec::new(), window, cx);
    }

    /// Prepares a new archive. A window with something to lose opens another one.
    pub(super) fn compose(
        &mut self,
        paths: Vec<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.is_pending() {
            let arguments = std::iter::once("--compress".into())
                .chain(paths.into_iter().map(PathBuf::into_os_string));
            Self::start_window(arguments.collect(), cx);
            return;
        }
        if matches!(self.screen, Screen::Compose(_)) && !paths.is_empty() {
            self.add_to_form(paths, window, cx);
            return;
        }
        self.leave_screen(window, cx);
        let settings = &self.settings;
        let form = Form::new(settings.format, settings.level, PathBuf::new());
        let name = cx.new(|cx| InputState::new(window, cx).placeholder(t!("compose.name")));
        let password = password_input(t!("compose.no_password"), window, cx);
        let place = Level::ALL
            .iter()
            .position(|level| *level == form.level)
            .unwrap_or(0);
        let level = cx.new(|_| {
            SliderState::new()
                .min(0.0)
                .max((Level::ALL.len() - 1) as f32)
                .step(1.0)
                .default_value(place as f32)
        });
        let changed = [
            cx.subscribe_in(&name, window, |view, _, event, window, cx| match event {
                InputEvent::Change => {
                    if let Some(compose) = view.compose_mut() {
                        compose.named = true;
                    }
                    cx.notify();
                }
                InputEvent::PressEnter { .. } => view.compress(window, cx),
                _ => {}
            }),
            cx.subscribe_in(
                &password,
                window,
                |view, _, event, window, cx| match event {
                    InputEvent::Change => cx.notify(),
                    InputEvent::PressEnter { .. } => view.compress(window, cx),
                    _ => {}
                },
            ),
            cx.subscribe(&level, |view, _, event, cx| {
                if let SliderEvent::Change(value) = event
                    && let Some(level) = Level::ALL.get(value.end().round() as usize)
                    && let Some(compose) = view.compose_mut()
                {
                    compose.form.level = *level;
                    cx.notify();
                }
            }),
        ];
        self.screen = Screen::Compose(Box::new(Compose {
            form,
            name,
            password,
            level,
            named: false,
            placed: false,
            scroll: UniformListScrollHandle::new(),
            _changed: changed,
        }));
        self.add_to_form(paths, window, cx);
        cx.notify();
    }

    /// The folder of the settings for what goes in.
    fn first_folder(&self, paths: &[PathBuf]) -> PathBuf {
        let last = match self.settings.create_in {
            CreateIn::Beside => None,
            CreateIn::Last => self.recents.created.first().cloned(),
        };
        last.or_else(|| form::beside(paths))
            .or_else(dirs::document_dir)
            .or_else(|| self.home.clone())
            .unwrap_or_default()
    }

    pub(super) fn add_to_form(
        &mut self,
        paths: Vec<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.job.is_some() {
            return;
        }
        let skip = self.settings.skip();
        let Some(compose) = self.compose_mut() else {
            return;
        };
        let added = compose.form.add(paths);
        let sources = compose.form.sources();
        let (named, placed, name) = (compose.named, compose.placed, compose.name.clone());
        if !placed {
            let folder = self.first_folder(&sources);
            if let Some(compose) = self.compose_mut() {
                compose.form.folder = folder;
            }
        }
        if !named && let Some(suggested) = form::suggested_name(&sources) {
            name.update(cx, |name, cx| name.set_value(suggested, window, cx));
            // It was not somebody who wrote it.
            if let Some(compose) = self.compose_mut() {
                compose.named = false;
            }
        }
        cx.notify();
        if added.is_empty() {
            return;
        }
        let opened = self.opened;
        cx.spawn(async move |this, cx| {
            for path in added {
                let count = path.clone();
                let measured = cx
                    .background_spawn(async move {
                        fardo_archive::measure(&count, skip, &Control::new())
                            .inspect_err(|error| {
                                log::debug!("not counted: {}", super::extracting::kind(error))
                            })
                            .ok()
                    })
                    .await;
                let shown = this.update(cx, |view, cx| {
                    if view.opened != opened {
                        return false;
                    }
                    if let Some(compose) = view.compose_mut() {
                        compose.form.measured(&path, measured);
                        cx.notify();
                    }
                    true
                });
                if !shown.unwrap_or(false) {
                    return;
                }
            }
        })
        .detach();
    }

    fn set_form_folder(&mut self, folder: PathBuf, cx: &mut Context<Self>) {
        if let Some(compose) = self.compose_mut() {
            compose.form.folder = folder;
            compose.placed = true;
            cx.notify();
        }
    }

    fn change_form(&mut self, cx: &mut Context<Self>, change: impl FnOnce(&mut Form)) {
        if self.job.is_none()
            && let Some(compose) = self.compose_mut()
        {
            change(&mut compose.form);
            cx.notify();
        }
    }

    pub(super) fn compress(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.start_compressing(false, window, cx);
    }

    fn start_compressing(&mut self, replace: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Screen::Compose(compose) = &self.screen else {
            return;
        };
        let name = compose.name.read(cx).value();
        if self.job.is_some() || compose.form.items.is_empty() || !is_name(&name) {
            return;
        }
        let password = compose.password.read(cx).value();
        let recipe = compose.form.recipe(&password, self.settings.skip());
        let (sources, target) = (compose.form.sources(), compose.form.target(&name));
        let folder = compose.form.folder.clone();
        let made = target.clone();
        self.start_job(
            Work::Compress,
            move |control, _| {
                let created = fardo_archive::create(&sources, &target, &recipe, replace, control)?;
                let first = created.paths.first().unwrap_or(&target);
                let archive = Archive::open(first, recipe.password.as_deref(), &Control::new())?;
                Ok((created, archive))
            },
            move |view, created, window, cx| match created {
                Ok((created, archive)) => {
                    view.recents.created_in(folder.clone());
                    view.show_archive(archive, window, cx);
                    // The one just made is not extracted here: only its result matters.
                    view.outcome = Some(Outcome::Created(Made {
                        paths: created.paths,
                        folder,
                        size: created.size,
                        original_size: created.original_size,
                        skipped: created.skipped.len(),
                    }));
                }
                Err(Error::Exists) => view.ask_to_replace(name_of(&made), window, cx),
                Err(error) => view.failed(error, cx),
            },
            window,
            cx,
        );
    }

    fn ask_to_replace(&mut self, name: String, window: &mut Window, cx: &mut Context<Self>) {
        let weak = cx.weak_entity();
        let confirm = ConfirmDialog {
            title: t!("compose.exists").into(),
            text: t!("compose.exists_detail", name = name).into(),
            confirm_label: t!("conflict.replace").into(),
            destructive: true,
            show_cancel: true,
            icon: None,
            on_confirm: Rc::new(move |window, cx| {
                let _ = weak.update(cx, |view, cx| view.start_compressing(true, window, cx));
            }),
        };
        open_confirm_dialog(window, cx, confirm);
    }

    pub(super) fn render_compose(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Screen::Compose(compose) = &self.screen else {
            return div().into_any_element();
        };
        let palette = cx.palette();
        let narrow = f32::from(window.viewport_size().width) < WIDE_WINDOW;
        let busy = self.job.is_some();
        let form = &compose.form;
        let (files, size, whole) = form.total();
        let total = match (form.items.is_empty(), whole) {
            (true, _) => String::new(),
            (_, false) => t!("compose.counting").into_owned(),
            _ => format!(
                "{} · {}",
                format::files(files as usize),
                format::bytes(size)
            ),
        };
        let mono = cx.theme().mono_font_family.clone();
        let name = Input::new(&compose.name)
            .map(Styled::h_full)
            .disabled(busy)
            .suffix(
                div()
                    .font_family(mono)
                    .text_size(px(12.0))
                    .text_color(palette.fg_muted)
                    .child(form.format.extension()),
            );
        let header = strip(cx)
            .child(format_icon(Some(form.format), HEADER_ICON))
            .when(!narrow, |strip| {
                strip.child(
                    div()
                        .flex_none()
                        .text_size(px(15.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(t!("compose.title")),
                )
            })
            .child(
                div()
                    .w(px(NAME_FIELD_WIDTH))
                    .h(px(CONTROL_HEIGHT))
                    .min_w_0()
                    .child(
                        HoverInput::new("compose-name", &compose.name, name)
                            .focus_halo(true)
                            .h_full(),
                    ),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_right()
                    .text_size(px(12.0))
                    .text_color(palette.fg_muted)
                    .child(total),
            );
        let notices = self.render_notices(cx);
        let content = h_flex()
            .flex_1()
            .min_h_0()
            .items_stretch()
            .when(busy, |content| content.opacity(0.45))
            .child(self.render_items(compose, busy, narrow, cx))
            .child(self.render_panel(compose, busy, cx));
        v_flex()
            .flex_1()
            .min_h_0()
            .child(header)
            .children(notices)
            .child(content)
            .child(match busy {
                true => self.render_job(cx),
                false => self.render_compose_bar(compose, narrow, cx),
            })
            .into_any_element()
    }

    fn render_items(
        &self,
        compose: &Compose,
        busy: bool,
        narrow: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let palette = cx.palette();
        let count = compose.form.items.len();
        let head = |width: f32| div().flex_none().w(px(width)).px(px(TABLE_CELL_PADDING));
        let header = h_flex()
            .flex_none()
            .h(px(TABLE_HEADER_HEIGHT))
            .mx(px(TABLE_PADDING))
            .items_center()
            .border_b_1()
            .border_color(palette.border)
            .text_size(px(11.5))
            .font_weight(FontWeight::MEDIUM)
            .text_color(palette.fg_muted)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .px(px(TABLE_CELL_PADDING))
                    .child(t!("table.name")),
            )
            .when(!narrow, |row| {
                row.child(head(CONTENT_WIDTH).child(t!("table.content")))
            })
            .child(head(SIZE_WIDTH).text_right().child(t!("table.size")))
            .child(div().w(px(REMOVE_WIDTH)));
        let list = uniform_list(
            "items",
            count,
            cx.processor(move |view, range: std::ops::Range<usize>, _, cx| {
                range
                    .map(|index| view.render_item(index, busy, narrow, cx))
                    .collect::<Vec<_>>()
            }),
        )
        .track_scroll(&compose.scroll)
        .size_full()
        .pl(px(TABLE_PADDING))
        .pr(px(SCROLLBAR_GUTTER));
        let (accent, subtle) = (palette.accent_text, palette.accent_subtle);
        v_flex()
            .id("compose-items")
            .flex_1()
            .min_w_0()
            .drag_over::<ExternalPaths>(move |style, _, _, _| {
                style.bg(subtle).border_1().border_color(accent)
            })
            .child(header)
            .child(
                div()
                    .relative()
                    // As tall as what it has, until there is no more room.
                    .h(px(count as f32 * TABLE_ROW_HEIGHT))
                    .min_h_0()
                    .flex_shrink(1.0)
                    .child(list)
                    .child(telaio_ui::components::scrollbar::list_overlay(
                        &compose.scroll,
                        "items-scrollbar",
                        &palette,
                    )),
            )
            .child(
                h_flex()
                    .flex_none()
                    .flex_wrap()
                    .p(px(12.0))
                    .pl(px(TABLE_PADDING + TABLE_CELL_PADDING))
                    .gap(px(8.0))
                    .items_center()
                    .child(
                        SecondaryButton::new("add-files", t!("action.add_files"))
                            .icon(IconName::FilePlus)
                            .disabled(busy)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.ask_to_add(false, window, cx)
                            })),
                    )
                    .child(
                        SecondaryButton::new("add-folder", t!("action.add_folder"))
                            .icon(IconName::FolderPlus)
                            .disabled(busy)
                            .on_click(
                                cx.listener(|this, _, window, cx| {
                                    this.ask_to_add(true, window, cx)
                                }),
                            ),
                    )
                    .child(
                        div()
                            .ml(px(4.0))
                            .text_size(px(12.0))
                            .text_color(palette.fg_muted)
                            .child(t!("compose.or_drop")),
                    ),
            )
            .into_any_element()
    }

    fn render_item(
        &self,
        index: usize,
        busy: bool,
        narrow: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Screen::Compose(compose) = &self.screen else {
            return div().into_any_element();
        };
        let Some(item) = compose.form.items.get(index) else {
            return div().into_any_element();
        };
        let palette = cx.palette();
        let mono = cx.theme().mono_font_family.clone();
        let name = name_of(&item.path);
        let folder = item.measured.is_some_and(|measured| measured.folder);
        let icon = match folder {
            true => IconName::Folder,
            false => icons::of_file(&name),
        };
        let cell = |width: f32| {
            div()
                .flex_none()
                .w(px(width))
                .px(px(TABLE_CELL_PADDING))
                .truncate()
                .text_size(px(12.0))
                .text_color(palette.fg_muted)
        };
        let hover = palette.hover;
        let path = item.path.clone();
        h_flex()
            .id(("item", index))
            .w_full()
            .h(px(TABLE_ROW_HEIGHT))
            .items_center()
            .rounded(px(crate::theme::metrics::RADIUS_SM))
            .hover(move |style| style.bg(hover))
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .px(px(TABLE_CELL_PADDING))
                    .gap(px(7.0))
                    .items_center()
                    .child(
                        Icon::new(icon)
                            .flex_none()
                            .with_size(px(TABLE_ICON))
                            .text_color(match folder {
                                true => palette.accent_text,
                                false => palette.fg_muted,
                            }),
                    )
                    .child(div().min_w_0().truncate().child(name)),
            )
            .when(!narrow, |row| {
                let files = item.measured.filter(|measured| measured.folder);
                row.child(
                    cell(CONTENT_WIDTH)
                        .children(files.map(|measured| format::files(measured.files as usize))),
                )
            })
            .child(
                cell(SIZE_WIDTH)
                    .text_right()
                    .font_family(mono)
                    .children(item.measured.map(|measured| format::bytes(measured.size))),
            )
            .child(
                div().w(px(REMOVE_WIDTH)).flex().justify_center().child(
                    IconButton::new(("item-remove", index), IconName::X)
                        .tooltip(t!("action.remove_item"))
                        .disabled(busy)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            let path = path.clone();
                            this.change_form(cx, |form| form.remove(&path));
                        })),
                ),
            )
            .into_any_element()
    }

    /// The panel with how the archive is made.
    fn render_panel(&self, compose: &Compose, busy: bool, cx: &mut Context<Self>) -> AnyElement {
        let palette = cx.palette();
        let form = &compose.form;
        let title = |text: SharedString| {
            div()
                .text_size(px(12.5))
                .font_weight(FontWeight::MEDIUM)
                .child(text)
        };
        let small = |text: String| {
            div()
                .text_size(px(11.5))
                .text_color(palette.fg_muted)
                .child(text)
        };
        let head = |name: SharedString, value: String| {
            h_flex()
                .justify_between()
                .items_center()
                .child(title(name))
                .child(small(value))
        };
        let section = || v_flex().w_full().gap(px(8.0));
        let card = |format: Format, cx: &mut Context<Self>| {
            self.render_card(format, form.format == format, busy, cx)
        };
        let more: Vec<(Format, String)> = std::iter::once((form.format, t!("compose.more")))
            .filter(|(format, _)| CARDS.contains(format))
            .map(|(format, label)| (format, label.into_owned()))
            .chain(
                Format::CREATABLE
                    .into_iter()
                    .filter(|format| !CARDS.contains(format))
                    .map(|format| (format, format.label().to_string())),
            )
            .collect();
        let (weak, weak_split) = (cx.weak_entity(), cx.weak_entity());
        let full = PANEL_WIDTH - 33.0;
        let more = choice_field(
            "more-formats",
            form.format,
            more,
            full,
            move |format, _, cx| {
                let _ = weak.update(cx, |view, cx| {
                    view.change_form(cx, |form| form.format = format)
                });
            },
            cx,
        );
        let formats = section()
            .child(title(t!("compose.format").into()))
            .child(
                h_flex()
                    .gap(px(6.0))
                    .items_stretch()
                    .child(card(CARDS[0], cx))
                    .child(card(CARDS[1], cx)),
            )
            .child(
                h_flex()
                    .gap(px(6.0))
                    .items_stretch()
                    .child(card(CARDS[2], cx))
                    .child(card(CARDS[3], cx)),
            )
            .child(more);
        let levels = form.format.has_levels();
        let level = section()
            .child(head(
                t!("compose.level").into(),
                match levels {
                    true => level_label(form.level),
                    false => t!("level.none").into_owned(),
                },
            ))
            .child(
                telaio_ui::components::Slider::new(&compose.level)
                    .accessibility_label(t!("compose.level"))
                    .disabled(busy || !levels),
            )
            .child(
                h_flex()
                    .justify_between()
                    .child(small(t!("compose.faster").into_owned()))
                    .child(small(t!("compose.smaller").into_owned())),
            );
        let has_password = !compose.password.read(cx).value().is_empty();
        let secret = match form.format.can_encrypt() {
            false => {
                section()
                    .child(title(t!("compose.password").into()))
                    .child(InlineMessage::new(
                        InlineMessageKind::Info,
                        t!("compose.no_tar_password"),
                    ))
            }
            true => section()
                .child(head(t!("compose.password").into(), "AES-256".to_string()))
                .child(password_field(&compose.password, None, cx))
                .when(form.format.can_hide_names(), |section| {
                    let weak = cx.weak_entity();
                    let switch = Switch::new("hide-names")
                        .checked(form.hide_names && has_password)
                        .disabled(!has_password || busy)
                        .on_click(move |on, _, cx| {
                            let on = *on;
                            let _ = weak.update(cx, |view, cx| {
                                view.change_form(cx, |form| form.hide_names = on)
                            });
                        });
                    section.child(
                        h_flex()
                            .justify_between()
                            .items_center()
                            .text_size(px(12.5))
                            .when(!has_password, |row| row.text_color(palette.fg_muted))
                            .child(t!("compose.hide_names"))
                            .child(switch_halo("hide-names-halo", switch, &palette)),
                    )
                }),
        };
        let split = section()
            .child(title(t!("compose.split").into()))
            .child(choice_field(
                "split",
                form.split,
                Split::ALL
                    .iter()
                    .map(|(split, _)| (*split, split_label(*split)))
                    .collect(),
                full,
                move |split, _, cx| {
                    let _ = weak_split.update(cx, |view, cx| {
                        view.change_form(cx, |form| form.split = split)
                    });
                },
                cx,
            ));
        v_flex()
            .id("compose-panel")
            .flex_none()
            .w(px(PANEL_WIDTH))
            .px(px(16.0))
            .py(px(14.0))
            .gap(px(18.0))
            .overflow_y_scroll()
            .bg(palette.surface)
            .border_l_1()
            .border_color(palette.border)
            .child(formats)
            .child(level)
            .child(secret)
            .child(split)
            .into_any_element()
    }

    fn render_card(
        &self,
        format: Format,
        selected: bool,
        busy: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let palette = cx.palette();
        let detail = match format {
            Format::Zip => t!("format.zip"),
            Format::SevenZ => t!("format.7z"),
            Format::Tar(Some(Filter::Zstd)) => t!("format.zst"),
            _ => t!("format.gz"),
        };
        let (hover, pressed) = (palette.border_hover, palette.pressed);
        v_flex()
            .id(SharedString::from(format!("format-{}", format.label())))
            .flex_1()
            .min_w_0()
            .px(px(10.0))
            .py(px(8.0))
            .gap(px(2.0))
            .justify_center()
            .rounded(px(RADIUS_MD))
            .border_1()
            .border_color(match selected {
                true => palette.accent,
                false => palette.border,
            })
            .bg(match selected {
                true => palette.accent_subtle,
                false => palette.raised,
            })
            .when(!busy, |card| {
                card.cursor_pointer()
                    .when(!selected, |card| {
                        card.hover(move |style| style.border_color(hover))
                    })
                    .active(move |style| style.bg(pressed))
            })
            .child(
                div()
                    .text_size(px(12.5))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(format.label()),
            )
            .child(
                div()
                    .text_size(px(11.5))
                    .line_height(px(15.0))
                    .text_color(palette.fg_muted)
                    .child(detail),
            )
            .on_click(
                cx.listener(move |this, _, _, cx| {
                    this.change_form(cx, |form| form.format = format)
                }),
            )
    }

    fn render_compose_bar(
        &self,
        compose: &Compose,
        narrow: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let palette = cx.palette();
        let form = &compose.form;
        let name = compose.name.read(cx).value();
        let folders = Self::folders_at_hand(form::beside(&form.sources()), &self.recents.created);
        let field = self.folder_field(
            "create-in",
            self.short(&form.folder),
            &form.folder,
            folders,
            match narrow {
                true => FOLDER_FIELD_NARROW,
                false => FOLDER_FIELD_WIDTH,
            },
            Self::set_form_folder,
            cx,
        );
        let extension = form.format.extension();
        let info = match (is_name(&name), form.split) {
            (false, _) if !name.is_empty() => t!("changes.invalid_name").into_owned(),
            (_, Split::None) => String::new(),
            _ => t!("compose.parts", extension = extension).into_owned(),
        };
        let compress = PrimaryButton::new("compress", t!("action.compress"))
            .icon(IconName::Archive)
            .disabled(form.items.is_empty() || !is_name(&name))
            .on_click(cx.listener(|this, _, window, cx| this.compress(window, cx)));
        let compress = match hint(&Compress, cx).filter(|_| !narrow) {
            Some(keys) => compress.key_hint(keys),
            None => compress,
        };
        action_bar(cx)
            .when(!narrow, |bar| {
                bar.child(bar_label(t!("compose.save_in"), cx))
            })
            .child(field)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_right()
                    .text_size(px(12.0))
                    .text_color(palette.fg_muted)
                    .child(info),
            )
            .child(compress)
            .into_any_element()
    }
}

fn is_name(name: &str) -> bool {
    fardo_core::path::is_valid_name(name.trim())
}
