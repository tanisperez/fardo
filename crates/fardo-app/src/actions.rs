//! The actions of the app and their keys. The keys of the list work only while the focus is on it
//! (the `List` context), so typing in a field never touches the archive.

use gpui_kit::{App, KeyBinding, actions};

actions!(
    fardo,
    [
        OpenArchive,
        NewArchive,
        OpenSettings,
        OpenShortcuts,
        Find,
        /// Goes back: from the search, or from what is selected.
        Dismiss,
        Extract,
        /// Asks for the folder first.
        ExtractTo,
        AddFiles,
        AddFolder,
        Test,
        Save,
        Undo,
        /// Makes the archive that is being prepared.
        Compress,
        OpenItem,
        QuickLook,
        CopyItems,
        /// Adds the files of the clipboard.
        PasteItems,
        NewFolder,
        RenameItem,
        /// Takes the selection out of the archive, or puts it back.
        RemoveItems,
        ShowProperties,
        SelectAll,
        MoveUp,
        MoveDown,
        ExtendUp,
        ExtendDown,
        PageUp,
        PageDown,
        GoToStart,
        GoToEnd,
        /// Closes a folder, or goes to the one outside.
        GoOut,
        /// Opens a folder, or goes to what it has.
        GoIn,
    ]
);

/// The key context of the list of an archive.
pub const LIST: &str = "List";

/// Registers every key. The hints of the interface read them back ([`crate::views::keys`]).
pub fn bind_keys(cx: &mut App) {
    let list = Some(LIST);
    cx.bind_keys([
        KeyBinding::new("ctrl-o", OpenArchive, None),
        KeyBinding::new("ctrl-n", NewArchive, None),
        KeyBinding::new("ctrl-,", OpenSettings, None),
        KeyBinding::new(
            telaio_ui::components::OPEN_SHORTCUTS_KEYSTROKE,
            OpenShortcuts,
            None,
        ),
        KeyBinding::new("ctrl-f", Find, None),
        KeyBinding::new("ctrl-e", Extract, None),
        KeyBinding::new("ctrl-shift-e", ExtractTo, None),
        KeyBinding::new("ctrl-s", Save, None),
        KeyBinding::new("ctrl-enter", Compress, None),
        KeyBinding::new("ctrl-t", Test, None),
        KeyBinding::new("ctrl-shift-n", NewFolder, None),
        KeyBinding::new("escape", Dismiss, list),
        KeyBinding::new("ctrl-z", Undo, list),
        KeyBinding::new("enter", OpenItem, list),
        KeyBinding::new("space", QuickLook, list),
        KeyBinding::new("ctrl-c", CopyItems, list),
        KeyBinding::new("ctrl-v", PasteItems, list),
        KeyBinding::new("f2", RenameItem, list),
        KeyBinding::new("delete", RemoveItems, list),
        KeyBinding::new("alt-enter", ShowProperties, list),
        KeyBinding::new("ctrl-a", SelectAll, list),
        KeyBinding::new("up", MoveUp, list),
        KeyBinding::new("down", MoveDown, list),
        KeyBinding::new("shift-up", ExtendUp, list),
        KeyBinding::new("shift-down", ExtendDown, list),
        KeyBinding::new("pageup", PageUp, list),
        KeyBinding::new("pagedown", PageDown, list),
        KeyBinding::new("home", GoToStart, list),
        KeyBinding::new("end", GoToEnd, list),
        KeyBinding::new("left", GoOut, list),
        KeyBinding::new("right", GoIn, list),
    ]);
}
