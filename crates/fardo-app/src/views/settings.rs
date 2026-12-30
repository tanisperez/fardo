//! The Settings modal (`Ctrl+,`). Every control applies its change at once and saves it.

use std::path::PathBuf;

use fardo_archive::OnConflict;
use fardo_core::{Format, Level};
use gpui_kit::assets::IconName;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::*;
use gpui_kit::prelude::*;
use gpui_kit::*;
use rust_i18n::t;
use telaio_ui::components::{
    GhostButton, LabeledRow, NumberStepper, SearchableSelect, SecondaryButton, SegmentedControl,
    SegmentedItem, SelectHandle, SelectOption, SettingsCategory, SettingsLayout, ThemeCard,
    ThemePicker, on_pick, pick, select_state, set_options, settings_dialog, settings_section,
    switch_halo,
};
use telaio_ui::fonts::font_options;

use crate::state::associations;
use crate::state::launch;
use crate::state::locale::{self, LanguageChoice};
use crate::state::settings::{
    self, Choice, CreateIn, ExtractIn, Settings, ThemeChoice, UI_FONT_SIZE_RANGE, UI_FONT_SIZE_STEP,
};
use crate::theme::metrics::{FORMAT_CELL, FORMAT_ROW, SELECT_WIDTH};
use crate::theme::{self, PaletteExt};

use super::action_bar::conflict_label;
use super::fields::choice_field;
use super::logo::logo;
use super::root::AppView;

const ABOUT_ICON: f32 = 48.0;
const BUNDLED_FONT: &str = "Geist";

/// The parts of the modal.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum Category {
    #[default]
    Appearance,
    Extract,
    Compress,
    Formats,
    Shortcuts,
    About,
}

impl Category {
    const ALL: [Category; 6] = [
        Category::Appearance,
        Category::Extract,
        Category::Compress,
        Category::Formats,
        Category::Shortcuts,
        Category::About,
    ];

    fn icon(self) -> IconName {
        match self {
            Category::Appearance => IconName::Palette,
            Category::Extract => IconName::ArchiveRestore,
            Category::Compress => IconName::Archive,
            Category::Formats => IconName::FileArchive,
            Category::Shortcuts => IconName::Keyboard,
            Category::About => IconName::Info,
        }
    }

    fn label(self) -> SharedString {
        let label = match self {
            Category::Appearance => t!("settings.category.appearance"),
            Category::Extract => t!("settings.category.extract"),
            Category::Compress => t!("settings.category.compress"),
            Category::Formats => t!("settings.category.formats"),
            Category::Shortcuts => t!("settings.category.shortcuts"),
            Category::About => t!("settings.category.about"),
        };
        label.into_owned().into()
    }

    /// The part a debug hook asks for: `settings-about`.
    pub(super) fn parse(text: &str) -> Option<Self> {
        Some(match text {
            "settings" | "settings-appearance" => Category::Appearance,
            "settings-extract" => Category::Extract,
            "settings-compress" => Category::Compress,
            "settings-formats" => Category::Formats,
            "settings-shortcuts" => Category::Shortcuts,
            "settings-about" => Category::About,
            _ => return None,
        })
    }
}

/// What the modal needs while it is open.
#[derive(Default)]
pub(super) struct SettingsPage {
    pub category: Category,
    scroll: ScrollHandle,
    /// The formats that open with Fardo, once the system says it.
    associated: Vec<Format>,
    selects: Option<Selects>,
}

struct Selects {
    language: SelectHandle,
    font: SelectHandle,
    installed: Vec<String>,
    _picked: [Subscription; 2],
}

impl AppView {
    pub(super) fn open_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if window.has_active_dialog(cx) {
            return;
        }
        self.settings_page.scroll.set_offset(Point::default());
        self.settings_page.selects = Some(self.new_selects(window, cx));
        self.look_for_associations(cx);
        let weak = cx.weak_entity();
        window.open_dialog(cx, move |dialog, window, _| {
            let weak = weak.clone();
            settings_dialog(dialog, window, move |_, cx| {
                weak.upgrade().map_or_else(
                    || div().into_any_element(),
                    |view| view.update(cx, |view, cx| view.render_settings(cx)),
                )
            })
        });
    }

    fn new_selects(&self, window: &mut Window, cx: &mut Context<Self>) -> Selects {
        let installed = cx.text_system().all_font_names();
        let key = language_key(self.settings.language);
        let language = select_state(languages(), Some(key), false, window, cx);
        let font = select_state(
            fonts(&installed, &self.settings.ui_font),
            Some(&self.settings.ui_font),
            true,
            window,
            cx,
        );
        let language_picked = on_pick(&language, window, cx, |view, key, window, cx| {
            if let Some(choice) = LanguageChoice::parse(key) {
                locale::apply(locale::resolve(choice));
                view.change(window, cx, |settings| settings.language = choice);
                view.relabel_selects(window, cx);
            }
        });
        let font_picked = on_pick(&font, window, cx, |view, name, window, cx| {
            let name = name.to_string();
            view.change(window, cx, |settings| settings.ui_font = name);
        });
        Selects {
            language,
            font,
            installed,
            _picked: [language_picked, font_picked],
        }
    }

    /// The lists in the language of now, with the values of now.
    fn relabel_selects(&self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(selects) = &self.settings_page.selects {
            let font = &self.settings.ui_font;
            set_options(&selects.language, languages(), false, window, cx);
            let key = language_key(self.settings.language);
            pick(&selects.language, key, window, cx);
            let options = fonts(&selects.installed, font);
            set_options(&selects.font, options, true, window, cx);
            pick(&selects.font, font, window, cx);
        }
    }

    /// Changes the settings, applies them to everything that reads them and saves them.
    fn change(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        change: impl FnOnce(&mut Settings),
    ) {
        change(&mut self.settings);
        theme::apply_settings(cx, &self.settings);
        telaio_ui::ThemeChoice::from(self.settings.theme).apply(Some(window), cx);
        let check = self.settings.check_updates;
        self.updater
            .update(cx, |updater, cx| updater.set_check_setting(check, cx));
        self.settings.apply_to_engine();
        self.save_settings(cx);
        cx.refresh_windows();
        cx.notify();
    }

    fn reset_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.change(window, cx, |settings| {
            // What the modal does not show is not reset by it.
            *settings = Settings {
                log_level: settings.log_level,
                extract_folder: std::mem::take(&mut settings.extract_folder),
                ..Settings::default()
            }
        });
        locale::apply(locale::resolve(self.settings.language));
        self.relabel_selects(window, cx);
    }

    fn render_settings(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let category = self.settings_page.category;
        let sections = match category {
            Category::Appearance => self.appearance_sections(cx),
            Category::Extract => self.extract_sections(cx),
            Category::Compress => self.compress_sections(cx),
            Category::Formats => self.format_sections(cx),
            Category::Shortcuts => self.shortcut_sections(cx),
            Category::About => self.about_sections(cx),
        };
        let selected = Category::ALL
            .iter()
            .position(|other| *other == category)
            .unwrap_or(0);
        let weak = cx.weak_entity();
        let path = settings::settings_path();
        let shown = path
            .as_deref()
            .map(|path| launch::short(path, self.home.as_deref()))
            .unwrap_or_default();
        let mono = cx.theme().mono_font_family.clone();
        SettingsLayout::new("settings")
            .title(t!("settings.title"))
            .categories(
                Category::ALL
                    .map(|category| SettingsCategory::new(category.icon(), category.label())),
            )
            .selected(selected)
            .on_select(move |index, _, cx| {
                let _ = weak.update(cx, |view, cx| {
                    if let Some(category) = Category::ALL.get(index) {
                        view.settings_page.category = *category;
                        view.settings_page.scroll.set_offset(Point::default());
                        cx.notify();
                    }
                });
            })
            .scroll_handle(self.settings_page.scroll.clone())
            .heading(category.label())
            .sections(sections)
            // All of it at the end: telaio does not let the start shrink, and in a narrow window it
            // would push the buttons out.
            .footer(
                div(),
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .justify_between()
                    .gap(px(8.0))
                    .child(
                        div()
                            .font_family(mono)
                            .text_size(px(11.5))
                            .text_color(cx.palette().fg_muted)
                            .max_w(px(240.0))
                            .min_w_0()
                            .truncate()
                            .child(shown),
                    )
                    .child(
                        h_flex()
                            .flex_none()
                            .gap(px(8.0))
                            .child(
                                GhostButton::new("settings-reset", t!("settings.reset")).on_click(
                                    cx.listener(|view, _, window, cx| {
                                        view.reset_settings(window, cx)
                                    }),
                                ),
                            )
                            .children(path.map(|path| {
                                SecondaryButton::new("settings-file", t!("settings.open_file"))
                                    .icon(IconName::ExternalLink)
                                    .on_click(cx.listener(move |view, _, _, cx| {
                                        // A first run has not written it yet.
                                        settings::save_settings(&view.settings);
                                        cx.open_with_system(&path);
                                    }))
                            })),
                    ),
            )
            .into_any_element()
    }

    fn appearance_sections(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let settings = &self.settings;
        let cards = [
            (ThemeChoice::System, "theme-system"),
            (ThemeChoice::Light, "theme-light"),
            (ThemeChoice::Dark, "theme-dark"),
        ]
        .map(|(choice, id)| {
            ThemeCard::new(id, choice.into())
                .selected(choice == settings.theme)
                .on_click(cx.listener(move |view, _, window, cx| {
                    view.change(window, cx, |settings| settings.theme = choice)
                }))
        });
        let weak = cx.weak_entity();
        let picker = ThemePicker::new("settings-color-theme", settings.color_theme).on_select(
            move |theme, window, cx| {
                let _ = weak.update(cx, |view, cx| {
                    view.change(window, cx, |settings| settings.color_theme = theme)
                });
            },
        );
        let size = self
            .stepper(
                "settings-font-size",
                settings.ui_font_size,
                cx,
                |s, value| s.ui_font_size = value,
            )
            .step(UI_FONT_SIZE_STEP)
            .range(*UI_FONT_SIZE_RANGE.start(), *UI_FONT_SIZE_RANGE.end())
            .format(|value| format!("{value} px"));
        let mut rows = settings_section(None);
        if let Some(selects) = &self.settings_page.selects {
            rows = rows
                .child(
                    LabeledRow::new(
                        t!("settings.language"),
                        SearchableSelect::new("settings-language", &selects.language)
                            .width(SELECT_WIDTH),
                    )
                    .description(t!("settings.language_detail")),
                )
                .child(LabeledRow::new(
                    t!("settings.font"),
                    SearchableSelect::new("settings-font", &selects.font).width(SELECT_WIDTH),
                ));
        }
        rows = rows.child(LabeledRow::new(t!("settings.font_size"), size));
        if cfg!(target_os = "linux") {
            rows = rows.child(LabeledRow::new(
                t!("settings.rounded_corners"),
                self.toggle("rounded-corners", settings.rounded_corners, cx, |s, on| {
                    s.rounded_corners = on
                }),
            ));
        }
        vec![
            settings_section(Some(t!("settings.mode").into()))
                .child(h_flex().gap(px(12.0)).children(cards))
                .into_any_element(),
            settings_section(Some(t!("settings.color_theme").into()))
                .child(picker)
                .into_any_element(),
            rows.into_any_element(),
        ]
    }

    fn extract_sections(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let settings = &self.settings;
        let place = self.choices(
            "settings-extract-in",
            settings.extract_in,
            |choice| {
                match choice {
                    ExtractIn::Beside => t!("settings.extract_in.beside"),
                    ExtractIn::Last => t!("settings.extract_in.last"),
                    ExtractIn::Fixed => t!("settings.extract_in.fixed"),
                }
                .into_owned()
            },
            |s, choice| s.extract_in = choice,
            cx,
        );
        let weak = cx.weak_entity();
        let conflict = choice_field(
            "settings-on-conflict",
            settings.on_conflict,
            OnConflict::ALL
                .iter()
                .map(|(choice, _)| (*choice, conflict_label(*choice)))
                .collect(),
            SELECT_WIDTH,
            move |choice, window, cx| {
                let _ = weak.update(cx, |view, cx| {
                    view.change(window, cx, |settings| settings.on_conflict = choice)
                });
            },
            cx,
        );
        let fixed = (settings.extract_in == ExtractIn::Fixed).then(|| {
            let folder = &settings.extract_folder;
            let shown = match folder.as_os_str().is_empty() {
                true => t!("settings.no_folder").into_owned(),
                false => self.short(folder),
            };
            LabeledRow::new(
                t!("settings.extract_folder"),
                SecondaryButton::new("settings-extract-folder", t!("settings.choose"))
                    .icon(IconName::FolderOpen)
                    .on_click(cx.listener(|view, _, window, cx| {
                        view.ask_for_folder(window, cx, |view, folder: PathBuf, window, cx| {
                            view.change(window, cx, |settings| settings.extract_folder = folder)
                        })
                    })),
            )
            .description(shown)
        });
        let switches = settings_section(None)
            .child(
                LabeledRow::new(
                    t!("settings.own_folder"),
                    self.toggle("own-folder", settings.own_folder, cx, |s, on| {
                        s.own_folder = on
                    }),
                )
                .description(t!("settings.own_folder_detail")),
            )
            .child(
                LabeledRow::new(
                    t!("settings.open_folder"),
                    self.toggle("open-folder", settings.open_folder, cx, |s, on| {
                        s.open_folder = on
                    }),
                )
                .description(t!("settings.open_folder_detail")),
            )
            .child(
                LabeledRow::new(
                    t!("settings.trash"),
                    self.toggle("trash", settings.trash, cx, |s, on| s.trash = on),
                )
                .description(t!("settings.trash_detail")),
            )
            .child(
                LabeledRow::new(
                    t!("settings.keep_attributes"),
                    self.toggle("keep-attributes", settings.keep_attributes, cx, |s, on| {
                        s.keep_attributes = on
                    }),
                )
                .description(t!("settings.keep_attributes_detail")),
            )
            .child(
                LabeledRow::new(
                    t!("settings.warn_growth"),
                    self.toggle("warn-growth", settings.warn_growth, cx, |s, on| {
                        s.warn_growth = on
                    }),
                )
                .description(t!("settings.warn_growth_detail")),
            );
        vec![
            settings_section(None)
                .child(LabeledRow::new(t!("settings.extract_in"), place))
                .children(fixed)
                .child(LabeledRow::new(t!("settings.on_conflict"), conflict))
                .into_any_element(),
            switches.into_any_element(),
        ]
    }

    fn compress_sections(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let settings = &self.settings;
        let weak = cx.weak_entity();
        let format = choice_field(
            "settings-format",
            settings.format,
            Format::CREATABLE
                .into_iter()
                .map(|format| (format, format.label().to_string()))
                .collect(),
            SELECT_WIDTH,
            move |format, window, cx| {
                let _ = weak.update(cx, |view, cx| {
                    view.change(window, cx, |settings| settings.format = format)
                });
            },
            cx,
        );
        let weak = cx.weak_entity();
        let level = choice_field(
            "settings-level",
            settings.level,
            Level::ALL
                .iter()
                .map(|level| (*level, super::compose::level_label(*level)))
                .collect(),
            SELECT_WIDTH,
            move |level, window, cx| {
                let _ = weak.update(cx, |view, cx| {
                    view.change(window, cx, |settings| settings.level = level)
                });
            },
            cx,
        );
        let place = self.choices(
            "settings-create-in",
            settings.create_in,
            |choice| {
                match choice {
                    CreateIn::Beside => t!("settings.create_in.beside"),
                    CreateIn::Last => t!("settings.extract_in.last"),
                }
                .into_owned()
            },
            |s, choice| s.create_in = choice,
            cx,
        );
        let threads = self
            .stepper(
                "settings-threads",
                settings.threads as f32,
                cx,
                |s, value| s.threads = value as u32,
            )
            .step(1.0)
            .range(0.0, fardo_archive::available_threads() as f32)
            .format(|value| match value as u32 {
                0 => t!("settings.automatic").into_owned(),
                count => count.to_string(),
            });
        vec![
            settings_section(None)
                .child(LabeledRow::new(t!("settings.format"), format))
                .child(
                    LabeledRow::new(t!("settings.level"), level)
                        .description(t!("settings.level_detail")),
                )
                .child(LabeledRow::new(t!("settings.create_in"), place))
                .into_any_element(),
            settings_section(None)
                .child(
                    LabeledRow::new(
                        t!("settings.skip_system"),
                        self.toggle("skip-system", settings.skip_system, cx, |s, on| {
                            s.skip_system = on
                        }),
                    )
                    .description(t!("settings.skip_system_detail")),
                )
                .child(
                    LabeledRow::new(
                        t!("settings.skip_git"),
                        self.toggle("skip-git", settings.skip_git, cx, |s, on| s.skip_git = on),
                    )
                    .description(t!("settings.skip_git_detail")),
                )
                .child(
                    LabeledRow::new(t!("settings.threads"), threads)
                        .description(t!("settings.threads_detail")),
                )
                .into_any_element(),
        ]
    }

    fn format_sections(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let palette = cx.palette();
        let head = |text: SharedString| div().flex_none().w(px(FORMAT_CELL)).child(text);
        let mark = |yes: bool| {
            div().flex_none().w(px(FORMAT_CELL)).children(yes.then(|| {
                Icon::new(IconName::Check)
                    .with_size(px(14.0))
                    .text_color(palette.success)
            }))
        };
        let header = h_flex()
            .h(px(FORMAT_ROW))
            .border_b_1()
            .border_color(palette.border)
            .text_size(px(11.5))
            .font_weight(FontWeight::MEDIUM)
            .text_color(palette.fg_muted)
            .child(div().flex_1().child(t!("formats.format")))
            .child(head(t!("formats.extract").into()))
            .child(head(t!("formats.compress").into()))
            .child(head(t!("formats.password").into()))
            .when(associations::CAN_CHANGE, |row| {
                row.child(head(t!("formats.associate").into()))
            });
        let rows = associations::GROUPS
            .iter()
            .enumerate()
            .map(|(index, group)| {
                let format = group.format;
                let on = self.settings_page.associated.contains(&format);
                let password = format.can_encrypt() || format == Format::Rar;
                h_flex()
                    .h(px(FORMAT_ROW))
                    .items_center()
                    .when(index > 0, |row| {
                        row.border_t_1().border_color(palette.border)
                    })
                    .child(
                        h_flex()
                            .flex_1()
                            .min_w_0()
                            .gap(px(8.0))
                            .child(div().flex_none().child(group.name))
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .text_size(px(11.5))
                                    .text_color(palette.fg_muted)
                                    .child(group.extensions),
                            ),
                    )
                    .child(mark(true))
                    .child(mark(format.can_create()))
                    .child(mark(password))
                    .when(associations::CAN_CHANGE, |row| {
                        let weak = cx.weak_entity();
                        let switch = Switch::new(("associate", index)).checked(on).on_click(
                            move |on, _, cx| {
                                let on = *on;
                                let _ = weak.update(cx, |view, cx| view.associate(index, on, cx));
                            },
                        );
                        row.child(div().flex_none().w(px(FORMAT_CELL)).child(switch_halo(
                            ("associate-halo", index),
                            switch,
                            &palette,
                        )))
                    })
            });
        let mut section = settings_section(None).child(v_flex().child(header).children(rows));
        if cfg!(windows) {
            section = section.child(
                LabeledRow::new(
                    t!("formats.windows"),
                    SecondaryButton::new("default-apps", t!("formats.windows_open"))
                        .icon(IconName::ExternalLink)
                        .on_click(|_, _, cx| cx.open_url("ms-settings:defaultapps")),
                )
                .description(t!("formats.windows_detail")),
            );
        }
        vec![
            section
                .child(
                    div()
                        .text_size(px(12.0))
                        .text_color(palette.fg_muted)
                        .child(t!("formats.rar")),
                )
                .into_any_element(),
        ]
    }

    /// Asks the system which formats open with Fardo.
    fn look_for_associations(&mut self, cx: &mut Context<Self>) {
        if !associations::CAN_CHANGE {
            return;
        }
        let asked = cx.background_spawn(async { associations::current() });
        cx.spawn(async move |this, cx| {
            let associated = asked.await;
            let _ = this.update(cx, |view, cx| {
                view.settings_page.associated = associated;
                cx.notify();
            });
        })
        .detach();
    }

    fn associate(&mut self, index: usize, on: bool, cx: &mut Context<Self>) {
        let Some(group) = associations::GROUPS.get(index) else {
            return;
        };
        // What the switch says until the system answers.
        let associated = &mut self.settings_page.associated;
        associated.retain(|format| *format != group.format);
        if on {
            associated.push(group.format);
        }
        cx.notify();
        let done = cx.background_spawn(async move { associations::set(group, on) });
        cx.spawn(async move |this, cx| {
            done.await;
            let _ = this.update(cx, |view, cx| view.look_for_associations(cx));
        })
        .detach();
    }

    fn shortcut_sections(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        vec![
            settings_section(None)
                .child(
                    LabeledRow::new(
                        t!("action.shortcuts"),
                        SecondaryButton::new("settings-shortcuts", t!("settings.see_shortcuts"))
                            .icon(IconName::Keyboard)
                            .on_click(cx.listener(|view, _, window, cx| {
                                window.close_dialog(cx);
                                view.open_shortcuts(window, cx);
                            })),
                    )
                    .description(t!("settings.shortcuts_detail")),
                )
                .into_any_element(),
        ]
    }

    fn about_sections(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let platform = format!("{} {}", std::env::consts::OS, std::env::consts::ARCH);
        let mono = cx.theme().mono_font_family.clone();
        let palette = cx.palette();
        let header = telaio_app::about::header_with_logo(
            &fardo_cli::display_identity(),
            &platform,
            &palette,
            &mono,
            logo(ABOUT_ICON).into_any_element(),
        );
        let mut sections = vec![header];
        if self.updater.read(cx).enabled() {
            let check = self.toggle("check-updates", self.settings.check_updates, cx, |s, on| {
                s.check_updates = on
            });
            let now = SecondaryButton::new("check-now", t!("about.check_now"))
                .icon(IconName::RefreshCw)
                .on_click(cx.listener(|view, _, window, cx| view.check_for_updates(window, cx)));
            sections.push(
                settings_section(Some(t!("about.updates").into()))
                    .child(LabeledRow::new(t!("about.check"), check))
                    .child(LabeledRow::new(t!("about.look"), now))
                    .into_any_element(),
            );
        }
        sections.push(
            div()
                .text_color(palette.fg_muted)
                .child(t!("about.detail"))
                .into_any_element(),
        );
        sections
    }

    /// A switch that sets one field.
    fn toggle(
        &self,
        id: &'static str,
        on: bool,
        cx: &mut Context<Self>,
        set: fn(&mut Settings, bool),
    ) -> impl IntoElement + use<> {
        let weak = cx.weak_entity();
        switch_halo(
            SharedString::from(format!("{id}-halo")),
            Switch::new(id).checked(on).on_click(move |on, window, cx| {
                let on = *on;
                let _ = weak.update(cx, |view, cx| {
                    view.change(window, cx, |settings| set(settings, on))
                });
            }),
            &cx.palette(),
        )
    }

    /// A number that sets one field.
    fn stepper(
        &self,
        id: &'static str,
        value: f32,
        cx: &mut Context<Self>,
        set: fn(&mut Settings, f32),
    ) -> NumberStepper {
        let weak = cx.weak_entity();
        NumberStepper::new(id, value).on_change(move |value, window, cx| {
            let _ = weak.update(cx, |view, cx| {
                view.change(window, cx, |settings| set(settings, value))
            });
        })
    }

    /// The values of a setting side by side.
    fn choices<T: Choice>(
        &self,
        id: &'static str,
        current: T,
        label: impl Fn(T) -> String,
        set: fn(&mut Settings, T),
        cx: &mut Context<Self>,
    ) -> SegmentedControl {
        T::ALL
            .iter()
            .fold(SegmentedControl::new(id), |control, (choice, _)| {
                let (weak, choice) = (cx.weak_entity(), *choice);
                control.item(
                    SegmentedItem::new(label(choice))
                        .selected(choice == current)
                        .on_click(move |window, cx| {
                            let _ = weak.update(cx, |view, cx| {
                                view.change(window, cx, |settings| set(settings, choice))
                            });
                        }),
                )
            })
    }
}

fn language_key(choice: LanguageChoice) -> &'static str {
    choice.language().map_or("auto", |language| language.code())
}

fn languages() -> Vec<SelectOption> {
    LanguageChoice::ALL
        .into_iter()
        .map(|choice| {
            let label = match choice.language() {
                Some(language) => language.native_name().to_string(),
                None => t!("settings.automatic").into_owned(),
            };
            SelectOption::new(language_key(choice), label)
        })
        .collect()
}

fn fonts(installed: &[String], current: &str) -> Vec<SelectOption> {
    font_options(BUNDLED_FONT, installed, current)
        .into_iter()
        .map(|name| {
            let label = match name == BUNDLED_FONT {
                true => t!("settings.font_bundled", name = name.as_str()).into_owned(),
                false => name.clone(),
            };
            SelectOption::new(name, label)
        })
        .collect()
}
