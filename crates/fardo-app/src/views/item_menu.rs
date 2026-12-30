//! The menu of the right click, on what is selected or on the empty part of the list.

use gpui_kit::assets::IconName;
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::component::*;
use gpui_kit::*;
use rust_i18n::t;

use crate::actions::*;
use crate::theme::metrics::MENU_MIN_WIDTH;

use super::root::AppView;

fn item(icon: IconName, label: impl Into<SharedString>, action: impl Action) -> PopupMenuItem {
    PopupMenuItem::new(label)
        .icon(Icon::new(icon))
        .action(Box::new(action))
}

impl AppView {
    /// Builds the menu for what is selected, which the right click has just set.
    pub(super) fn item_menu(
        view: &Entity<Self>,
        menu: PopupMenu,
        cx: &mut Context<PopupMenu>,
    ) -> PopupMenu {
        let state = view.read(cx);
        let menu = menu
            .action_context(state.focus.clone())
            .min_w(px(MENU_MIN_WIDTH));
        let Some(session) = state.session() else {
            return menu;
        };
        let busy = state.job.is_some();
        let modifiable = session.archive.can_modify();
        if !session.has_selection() {
            let menu = menu.item(
                item(IconName::ArchiveRestore, t!("action.extract_all"), Extract).disabled(busy),
            );
            if !modifiable {
                return menu;
            }
            return menu
                .separator()
                .item(item(IconName::FilePlus, t!("action.add_files"), AddFiles).disabled(busy))
                .item(item(IconName::FolderPlus, t!("action.add_folder"), AddFolder).disabled(busy))
                .item(item(IconName::Folder, t!("action.new_folder"), NewFolder).disabled(busy));
        }
        let single = session.single();
        let saved = session.wanted().0 > 0;
        let file = single.is_some_and(|id| !session.tree.is_folder(id));
        let menu = menu
            .item(
                item(IconName::ExternalLink, t!("action.open"), OpenItem)
                    .disabled(busy || single.is_none()),
            )
            .item(
                item(IconName::Eye, t!("action.quick_look"), QuickLook)
                    .disabled(busy || !file || !saved),
            )
            .separator()
            .item(
                item(IconName::ArchiveRestore, t!("action.extract"), Extract)
                    .disabled(busy || !saved),
            )
            .item(
                item(IconName::FolderOutput, t!("action.extract_to"), ExtractTo)
                    .disabled(busy || !saved),
            )
            .item(item(IconName::Copy, t!("action.copy"), CopyItems).disabled(busy || !saved))
            .separator();
        let menu = match modifiable {
            false => menu,
            true => {
                let renameable = single.is_some_and(|id| session.tree.can_rename(id));
                let (label, icon) = match session.selection_is_removed() {
                    true => (t!("action.put_back"), IconName::Undo2),
                    false => (t!("action.remove"), IconName::Trash),
                };
                let remove = item(icon, label, RemoveItems).disabled(busy);
                let remove = match session.selection_is_removed() {
                    true => remove,
                    false => remove.danger(),
                };
                menu.item(
                    item(IconName::FolderPlus, t!("action.new_folder"), NewFolder).disabled(busy),
                )
                .item(
                    item(IconName::Pencil, t!("action.rename"), RenameItem)
                        .disabled(busy || !renameable),
                )
                .item(remove)
                .separator()
            }
        };
        menu.item(item(
            IconName::Info,
            t!("action.properties"),
            ShowProperties,
        ))
    }
}
