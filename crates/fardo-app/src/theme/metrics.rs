//! Every size of the app, listed in `docs/design-system.md`. Views read sizes only from here or
//! from telaio.

pub use telaio_ui::metrics::*;

pub const TITLE_BAR_HEIGHT: f32 = 40.0;
pub const LOGO_SIZE: f32 = 18.0;
pub const SEARCH_WIDTH: f32 = 320.0;
pub const SEARCH_HEIGHT: f32 = 26.0;
/// Narrowest window with the search in the middle of the title bar. A narrower one has a button.
pub const SEARCH_MIN_WINDOW: f32 = 860.0;

/// The strip with the name of the archive.
pub const HEADER_HEIGHT: f32 = 62.0;
pub const HEADER_ICON: f32 = 34.0;
/// Narrowest window with every column of the table, and the labels of the header.
pub const WIDE_WINDOW: f32 = 760.0;

pub const TABLE_HEADER_HEIGHT: f32 = 32.0;
pub const TABLE_ROW_HEIGHT: f32 = 30.0;
pub const TABLE_PADDING: f32 = 8.0;
pub const TABLE_CELL_PADDING: f32 = 12.0;
pub const TABLE_INDENT: f32 = 18.0;
pub const TABLE_ICON: f32 = 15.0;
pub const TABLE_CHEVRON: f32 = 12.0;
pub const SIZE_WIDTH: f32 = 116.0;
pub const PACKED_WIDTH: f32 = 128.0;
pub const SAVING_WIDTH: f32 = 128.0;
pub const DATE_WIDTH: f32 = 180.0;
pub const SAVING_BAR: (f32, f32) = (46.0, 4.0);
pub const TAG_HEIGHT: f32 = 18.0;
pub const RENAME_WIDTH: f32 = 260.0;
pub const RENAME_HEIGHT: f32 = 24.0;

/// The bar at the bottom: where to extract, the progress and the result.
pub const ACTION_BAR_HEIGHT: f32 = 54.0;
pub const FOLDER_FIELD_WIDTH: f32 = 320.0;
pub const FOLDER_FIELD_NARROW: f32 = 220.0;
pub const OPTIONS_WIDTH: f32 = 428.0;
pub const CHOICE_WIDTH: f32 = 168.0;

/// The panel with the format of a new archive.
pub const PANEL_WIDTH: f32 = 328.0;
pub const NAME_FIELD_WIDTH: f32 = 320.0;
pub const CONTENT_WIDTH: f32 = 150.0;

pub const PASSWORD_FIELD_WIDTH: f32 = 240.0;
/// The empty window.
pub const WELCOME_WIDTH: f32 = 560.0;
pub const RECENT_HEIGHT: f32 = 44.0;

pub const CONFLICT_WIDTH: f32 = 520.0;
pub const PROPERTIES_WIDTH: f32 = 460.0;
pub const PROPERTIES_LABEL: f32 = 120.0;
pub const QUICK_LOOK: (f32, f32) = (820.0, 600.0);

/// The small window of the file managers.
pub const SMALL_WINDOW_WIDTH: f32 = 460.0;
pub const SMALL_TITLE_HEIGHT: f32 = 36.0;
pub const SMALL_ROW_HEIGHT: f32 = 80.0;
pub const SMALL_FOOTER_HEIGHT: f32 = 46.0;

/// The least width of a menu, so that the keys have room next to the names.
pub const MENU_MIN_WIDTH: f32 = 236.0;

/// The arrow of a field that opens a menu.
pub const FIELD_CHEVRON: f32 = 13.0;
pub const QUICK_LOOK_LINE: f32 = 19.0;
/// A row of the small window that asks something.
pub const SMALL_ASK_HEIGHT: f32 = 104.0;
/// The line of an error under a question.
pub const SMALL_ERROR_HEIGHT: f32 = 20.0;
pub const SMALL_ICON: f32 = 28.0;
/// The rows of the small window before it scrolls.
pub const SMALL_MOST_ROWS: usize = 5;

/// The table of formats of the settings.
pub const FORMAT_CELL: f32 = 84.0;
pub const FORMAT_ROW: f32 = 32.0;
