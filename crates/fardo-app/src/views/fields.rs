//! A field that opens a menu: a folder, or a value of a few.

use std::path::{Path, PathBuf};

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenu, PopupMenuItem};
use gpui_kit::component::*;
use gpui_kit::prelude::*;
use gpui_kit::*;
use rust_i18n::t;
use telaio_ui::components::OpenOnClickExt as _;

use crate::state::launch::tail;
use crate::theme::PaletteExt;
use crate::theme::metrics::{CONTROL_HEIGHT, FIELD_CHEVRON, RADIUS_SM};

use super::root::AppView;

/// The longest path of a menu.
const MENU_LETTERS: usize = 56;

/// The button that looks as a field, with what it holds and its arrow.
fn field(
    id: impl Into<ElementId>,
    icon: Option<IconName>,
    text: String,
    width: f32,
    cx: &App,
) -> Button {
    let palette = cx.palette();
    Button::new(id)
        .ghost()
        .h(px(CONTROL_HEIGHT))
        .w(px(width))
        .px(px(9.0))
        .rounded(px(RADIUS_SM))
        .border_1()
        .border_color(palette.border)
        .bg(palette.raised)
        .child(
            h_flex()
                .w_full()
                .min_w_0()
                .gap(px(7.0))
                .items_center()
                .text_color(palette.fg)
                .children(icon.map(|icon| {
                    Icon::new(icon)
                        .flex_none()
                        .with_size(px(14.0))
                        .text_color(palette.fg_muted)
                }))
                .child(
                    // Of a path, the end is what matters.
                    div()
                        .flex_1()
                        .min_w_0()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis_start()
                        .text_left()
                        .child(text),
                )
                .child(
                    Icon::new(IconName::ChevronDown)
                        .flex_none()
                        .with_size(px(FIELD_CHEVRON))
                        .text_color(palette.fg_muted),
                ),
        )
}

/// The values of something, to choose one.
pub(super) fn choice_field<T, F>(
    id: &'static str,
    current: T,
    options: Vec<(T, String)>,
    width: f32,
    pick: F,
    cx: &App,
) -> impl IntoElement + use<T, F>
where
    T: Copy + PartialEq + 'static,
    F: Fn(T, &mut Window, &mut App) + Clone + 'static,
{
    let label = options
        .iter()
        .find(|(value, _)| *value == current)
        .map(|(_, label)| label.clone())
        .unwrap_or_default();
    field(id, None, label, width, cx)
        .open_on_click()
        .dropdown_menu(move |menu, _, _| {
            options
                .iter()
                .fold(menu.min_w(px(width)), |menu, (value, label)| {
                    let (pick, value) = (pick.clone(), *value);
                    menu.item(
                        PopupMenuItem::new(label.clone())
                            .checked(value == current)
                            .on_click(move |_, window, cx| pick(value, window, cx)),
                    )
                })
        })
}

/// What a folder field does with the one somebody chose.
type SetFolder = fn(&mut AppView, PathBuf, &mut Context<AppView>);

impl AppView {
    #[allow(clippy::too_many_arguments)]
    /// A folder, with the ones at hand in its menu. `shown` is what the field says, and `current`
    /// the one that has the check.
    pub(super) fn folder_field(
        &self,
        id: &'static str,
        shown: String,
        current: &Path,
        folders: Vec<PathBuf>,
        width: f32,
        set: SetFolder,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let weak = cx.weak_entity();
        let current = current.to_path_buf();
        let folders: Vec<(PathBuf, String)> = folders
            .into_iter()
            .map(|folder| {
                let short = tail(&self.short(&folder), MENU_LETTERS);
                (folder, short)
            })
            .collect();
        field(id, Some(IconName::Folder), shown, width, cx)
            .open_on_click()
            .dropdown_menu_with_anchor(Anchor::BottomLeft, move |menu, _, _| {
                folder_menu(menu.min_w(px(width)), &folders, &current, &weak, set)
            })
    }

    /// The folders to offer: the first ones, the usual ones and the last ones.
    pub(super) fn folders_at_hand(first: Option<PathBuf>, last: &[PathBuf]) -> Vec<PathBuf> {
        let usual = [
            dirs::download_dir(),
            dirs::desktop_dir(),
            dirs::document_dir(),
        ];
        let mut folders: Vec<PathBuf> = Vec::new();
        let all = first
            .into_iter()
            .chain(usual.into_iter().flatten())
            .chain(last.iter().cloned());
        for folder in all {
            if !folder.as_os_str().is_empty() && !folders.contains(&folder) {
                folders.push(folder);
            }
        }
        folders
    }
}

fn folder_menu(
    menu: PopupMenu,
    folders: &[(PathBuf, String)],
    current: &Path,
    view: &WeakEntity<AppView>,
    set: SetFolder,
) -> PopupMenu {
    let menu = folders.iter().fold(menu, |menu, (folder, short)| {
        let (view, chosen) = (view.clone(), folder.clone());
        menu.item(
            PopupMenuItem::new(short.clone())
                .checked(folder == current)
                .on_click(move |_, _, cx| {
                    let _ = view.update(cx, |view, cx| set(view, chosen.clone(), cx));
                }),
        )
    });
    let view = view.clone();
    menu.separator().item(
        PopupMenuItem::new(t!("open.other_folder"))
            .icon(Icon::new(IconName::FolderOpen))
            .on_click(move |_, window, cx| {
                let _ = view.update(cx, |view, cx| {
                    view.ask_for_folder(window, cx, move |view, folder, _, cx| {
                        set(view, folder, cx)
                    });
                });
            }),
    )
}
