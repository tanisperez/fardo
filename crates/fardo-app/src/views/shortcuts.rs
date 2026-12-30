//! The sheet with every key (`F1`), read from the bindings.

use gpui_kit::*;
use rust_i18n::t;
use telaio_ui::components::{Shortcut, ShortcutGroup, open_shortcuts_dialog};

use crate::actions::*;

use super::keys::hint;
use super::root::AppView;

/// The keys of the app in groups.
fn groups(cx: &App) -> Vec<ShortcutGroup> {
    let row = |label: &str, action: &dyn Action| {
        let keys = hint(action, cx).unwrap_or_default();
        Shortcut::new(t!(label), &keys.split('+').collect::<Vec<_>>())
    };
    vec![
        ShortcutGroup {
            title: t!("shortcuts.archive").into_owned(),
            shortcuts: vec![
                row("action.open_archive", &OpenArchive),
                row("action.new_archive", &NewArchive),
                row("action.extract", &Extract),
                row("action.extract_to", &ExtractTo),
                row("action.compress", &Compress),
                row("action.test", &Test),
                row("action.find", &Find),
            ],
        },
        ShortcutGroup {
            title: t!("shortcuts.items").into_owned(),
            shortcuts: vec![
                row("action.open", &OpenItem),
                row("action.quick_look", &QuickLook),
                row("action.copy", &CopyItems),
                row("action.properties", &ShowProperties),
                row("action.select_all", &SelectAll),
                row("shortcuts.in", &GoIn),
                row("shortcuts.out", &GoOut),
            ],
        },
        ShortcutGroup {
            title: t!("shortcuts.change").into_owned(),
            shortcuts: vec![
                row("action.paste", &PasteItems),
                row("action.new_folder", &NewFolder),
                row("action.rename", &RenameItem),
                row("action.remove", &RemoveItems),
                row("action.undo", &Undo),
                row("action.save", &Save),
            ],
        },
        ShortcutGroup {
            title: fardo_cli::IDENTITY.name.to_string(),
            shortcuts: vec![row("settings.title", &OpenSettings), Shortcut::open_sheet()],
        },
    ]
}

impl AppView {
    pub(super) fn open_shortcuts(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        open_shortcuts_dialog(groups(cx), window, cx);
    }
}
