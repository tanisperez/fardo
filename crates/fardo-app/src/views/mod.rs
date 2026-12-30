//! The views. `root` holds the state and the frame of the window; each other module adds one part
//! of it to `AppView`. `small` is the window of the file managers.

mod action_bar;
mod changes;
mod compose;
mod conflict;
mod extracting;
mod fields;
mod format_icon;
mod header;
mod item_menu;
mod jobs;
mod keys;
mod logo;
mod opening;
mod outside;
mod password;
mod properties;
mod quick_look;
mod root;
mod settings;
mod shortcuts;
mod small;
mod table;
mod title_bar;
mod update;

pub use root::AppView;
pub use small::SmallView;
