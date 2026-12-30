//! What the archive has: a tree in a table, with its order, its selection and what changes.

use fardo_core::{NodeId, SortColumn, Tag, tree::Row};
use gpui_kit::assets::IconName;
use gpui_kit::component::menu::ContextMenuExt as _;
use gpui_kit::component::*;
use gpui_kit::prelude::*;
use gpui_kit::*;
use rust_i18n::t;
use telaio_ui::Tone;
use telaio_ui::components::scrollbar::list_overlay;

use crate::actions::*;
use crate::state::session::Session;
use crate::state::{format, icons};
use crate::theme::metrics::{
    DATE_WIDTH, PACKED_WIDTH, RADIUS_SM, RADIUS_XS, SAVING_BAR, SAVING_WIDTH, SCROLLBAR_GUTTER,
    SIZE_WIDTH, TABLE_CELL_PADDING, TABLE_CHEVRON, TABLE_HEADER_HEIGHT, TABLE_ICON, TABLE_INDENT,
    TABLE_PADDING, TABLE_ROW_HEIGHT, TABLE_SORT_ICON_SIZE, TAG_HEIGHT, WIDE_WINDOW,
};
use crate::theme::{Palette, PaletteExt};

use super::root::AppView;

/// The columns after the name.
const COLUMNS: [(SortColumn, f32); 4] = [
    (SortColumn::Size, SIZE_WIDTH),
    (SortColumn::Packed, PACKED_WIDTH),
    (SortColumn::Saving, SAVING_WIDTH),
    (SortColumn::Modified, DATE_WIDTH),
];

/// Whether a column fits in a narrow window.
fn is_shown(column: SortColumn, narrow: bool) -> bool {
    !narrow || matches!(column, SortColumn::Size | SortColumn::Saving)
}

fn is_number(column: SortColumn) -> bool {
    matches!(column, SortColumn::Size | SortColumn::Packed)
}

fn title(column: SortColumn) -> SharedString {
    match column {
        SortColumn::Name => t!("table.name"),
        SortColumn::Size => t!("table.size"),
        SortColumn::Packed => t!("table.packed"),
        SortColumn::Saving => t!("table.saving"),
        SortColumn::Modified => t!("table.modified"),
    }
    .into()
}

/// A small label next to a name.
fn tag(label: SharedString, tone: Tone, palette: &Palette) -> AnyElement {
    let (color, background) = palette.tone_colors(tone);
    div()
        .flex()
        .flex_none()
        .items_center()
        .h(px(TAG_HEIGHT))
        .px(px(6.0))
        .rounded(px(RADIUS_XS))
        .bg(background)
        .text_color(color)
        .text_size(px(11.0))
        .font_weight(FontWeight::MEDIUM)
        .child(label)
        .into_any_element()
}

/// How much is saved, as a bar and a number.
fn saving(value: u8, palette: &Palette) -> AnyElement {
    let (width, height) = SAVING_BAR;
    h_flex()
        .gap(px(8.0))
        .items_center()
        .child(
            div()
                .flex_none()
                .w(px(width))
                .h(px(height))
                .rounded(px(height / 2.0))
                .bg(palette.border_strong)
                .overflow_hidden()
                .child(
                    div()
                        .h_full()
                        .w(relative(f32::from(value) / 100.0))
                        .rounded(px(height / 2.0))
                        .bg(palette.fg_muted),
                ),
        )
        .child(format::percent(value))
        .into_any_element()
}

impl AppView {
    /// The archive with its header, its notices and its bar.
    pub(super) fn render_archive(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        v_flex()
            .flex_1()
            .min_h_0()
            .children(self.render_header(window, cx))
            .children(self.render_notices(cx))
            .child(self.render_table(window, cx))
            .child(self.render_action_bar(window, cx))
            .into_any_element()
    }

    fn render_table(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(session) = self.session() else {
            return div().into_any_element();
        };
        let palette = cx.palette();
        let narrow = f32::from(window.viewport_size().width) < WIDE_WINDOW;
        let count = session.rows().len();
        let list = uniform_list(
            ("list", self.opened),
            count,
            cx.processor(move |view, range: std::ops::Range<usize>, _, cx| {
                let Some(session) = view.session() else {
                    return Vec::new();
                };
                let rows = session.rows().get(range).unwrap_or_default().to_vec();
                rows.iter()
                    .map(|row| view.render_row(row, narrow, cx))
                    .collect::<Vec<_>>()
            }),
        )
        .track_scroll(&self.scroll)
        .size_full()
        .pl(px(TABLE_PADDING))
        .pr(px(SCROLLBAR_GUTTER));
        let nothing = (count == 0).then(|| match session.is_searching() {
            true => t!("table.not_found"),
            false => t!("table.empty"),
        });
        let view = cx.entity();
        let menu = cx.entity();
        div()
            .id("table")
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .track_focus(&self.focus)
            // While a name is written, the keys are of its field.
            .when(self.rename.is_none(), |table| table.key_context(LIST))
            .on_action(cx.listener(|this, _: &OpenItem, window, cx| this.open_item(window, cx)))
            .on_action(cx.listener(|this, _: &QuickLook, window, cx| this.quick_look(window, cx)))
            .on_action(cx.listener(|this, _: &CopyItems, window, cx| this.copy_items(window, cx)))
            .on_action(cx.listener(|this, _: &PasteItems, window, cx| this.paste(window, cx)))
            .on_action(
                cx.listener(|this, _: &RenameItem, window, cx| this.rename_selected(window, cx)),
            )
            .on_action(cx.listener(|this, _: &RemoveItems, _, cx| this.toggle_removed(cx)))
            .on_action(cx.listener(|this, _: &Undo, _, cx| this.undo(cx)))
            .on_action(
                cx.listener(|this, _: &ShowProperties, window, cx| this.properties(window, cx)),
            )
            .on_action(cx.listener(|this, _: &SelectAll, _, cx| {
                this.with_rows(cx, |session, _| session.select_all())
            }))
            .on_action(cx.listener(|this, _: &MoveUp, _, cx| this.move_by(-1, false, cx)))
            .on_action(cx.listener(|this, _: &MoveDown, _, cx| this.move_by(1, false, cx)))
            .on_action(cx.listener(|this, _: &ExtendUp, _, cx| this.move_by(-1, true, cx)))
            .on_action(cx.listener(|this, _: &ExtendDown, _, cx| this.move_by(1, true, cx)))
            .on_action(cx.listener(|this, _: &PageUp, window, cx| {
                this.move_by(-Self::page(window), false, cx)
            }))
            .on_action(cx.listener(|this, _: &PageDown, window, cx| {
                this.move_by(Self::page(window), false, cx)
            }))
            .on_action(cx.listener(|this, _: &GoToStart, _, cx| {
                this.with_rows(cx, |session, rows| session.move_cursor(-rows, false))
            }))
            .on_action(cx.listener(|this, _: &GoToEnd, _, cx| {
                this.with_rows(cx, |session, rows| session.move_cursor(rows, false))
            }))
            .on_action(cx.listener(|this, _: &GoOut, _, cx| {
                this.with_rows(cx, |session, _| session.close_or_leave())
            }))
            .on_action(cx.listener(|this, _: &GoIn, _, cx| {
                this.with_rows(cx, |session, _| session.open_or_enter())
            }))
            .child(self.render_columns(narrow, cx))
            .child(
                div()
                    .id("rows")
                    .relative()
                    .flex_1()
                    .min_h_0()
                    // The empty part of the list: nothing is selected.
                    .on_mouse_down(MouseButton::Left, {
                        let view = view.clone();
                        move |_, window, cx| Self::press_nothing(&view, window, cx)
                    })
                    .on_mouse_down(MouseButton::Right, move |_, window, cx| {
                        Self::press_nothing(&view, window, cx)
                    })
                    .child(list)
                    .children(nothing.map(|text| {
                        div()
                            .absolute()
                            .inset_0()
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_color(palette.fg_muted)
                            .child(text)
                    }))
                    .child(list_overlay(&self.scroll, "table-scrollbar", &palette))
                    .context_menu(move |entries, _, cx| Self::item_menu(&menu, entries, cx)),
            )
            .into_any_element()
    }

    fn press_nothing(view: &Entity<Self>, window: &mut Window, cx: &mut App) {
        if window.default_prevented() {
            return;
        }
        view.update(cx, |this, cx| {
            this.focus.focus(window, cx);
            if let Some(session) = this.session_mut()
                && session.unselect()
            {
                cx.notify();
            }
        });
    }

    /// Changes the session, shows where the cursor is and paints. The function gets how many rows
    /// there are too.
    fn with_rows(&mut self, cx: &mut Context<Self>, change: impl FnOnce(&mut Session, isize)) {
        if let Some(session) = self.session_mut() {
            let rows = session.rows().len() as isize;
            change(session, rows);
            let cursor = session.cursor();
            if let Some(cursor) = cursor {
                self.scroll.scroll_to_item(cursor, ScrollStrategy::Nearest);
            }
            cx.notify();
        }
    }

    fn move_by(&mut self, delta: isize, extend: bool, cx: &mut Context<Self>) {
        self.with_rows(cx, |session, _| session.move_cursor(delta, extend));
    }

    /// The rows of a page, about.
    fn page(window: &Window) -> isize {
        let height = f32::from(window.viewport_size().height);
        ((height / TABLE_ROW_HEIGHT) as isize - 8).max(1)
    }

    fn render_columns(&self, narrow: bool, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let palette = cx.palette();
        let cells = COLUMNS
            .into_iter()
            .filter(|(column, _)| is_shown(*column, narrow))
            .map(|(column, width)| {
                self.render_column(column, cx)
                    .w(px(width))
                    .when(is_number(column), |cell| cell.justify_end())
            })
            .collect::<Vec<_>>();
        div()
            .flex_none()
            .pl(px(TABLE_PADDING))
            .pr(px(SCROLLBAR_GUTTER))
            .child(
                h_flex()
                    .h(px(TABLE_HEADER_HEIGHT))
                    .items_center()
                    .border_b_1()
                    .border_color(palette.border)
                    .text_size(px(11.5))
                    .child(self.render_column(SortColumn::Name, cx).flex_1().min_w_0())
                    .children(cells),
            )
    }

    fn render_column(&self, column: SortColumn, cx: &mut Context<Self>) -> Div {
        let palette = cx.palette();
        let order = self
            .session()
            .map(|session| session.order())
            .unwrap_or_default();
        let sorted = order.column == column;
        let hover = palette.hover;
        let pressed = palette.pressed;
        h_flex()
            .flex_none()
            .px(px(TABLE_CELL_PADDING - 5.0))
            .items_center()
            .child(
                h_flex()
                    .id(("sort", column as usize))
                    .h(px(22.0))
                    .px(px(5.0))
                    .gap(px(5.0))
                    .items_center()
                    .rounded(px(RADIUS_XS))
                    .cursor_pointer()
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(match sorted {
                        true => palette.fg,
                        false => palette.fg_muted,
                    })
                    .hover(move |style| style.bg(hover))
                    .active(move |style| style.bg(pressed))
                    .child(title(column))
                    .when(sorted, |cell| {
                        let icon = match order.descending {
                            true => IconName::ChevronDown,
                            false => IconName::ChevronUp,
                        };
                        cell.child(
                            Icon::new(icon)
                                .with_size(px(TABLE_SORT_ICON_SIZE))
                                .text_color(palette.fg_muted),
                        )
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.with_rows(cx, |session, _| session.sort_by(column))
                    })),
            )
    }

    fn render_row(&self, row: &Row, narrow: bool, cx: &mut Context<Self>) -> AnyElement {
        let Some(session) = self.session() else {
            return div().into_any_element();
        };
        let tree = &session.tree;
        let id = row.id;
        let palette = cx.palette();
        let mono = cx.theme().mono_font_family.clone();
        let selected = session.is_selected(id);
        let removed = tree.is_removed(id);
        let blocked = tree.tag(id) == Some(Tag::Blocked);
        let faded = removed || blocked || session.is_damaged(id);
        let folder = tree.is_folder(id);
        let (hover, accent) = (palette.hover, palette.accent_subtle);
        let edge = palette.accent_text;
        let cell = |width: f32| {
            div()
                .flex_none()
                .w(px(width))
                .px(px(TABLE_CELL_PADDING))
                .truncate()
                .text_size(px(12.0))
                .text_color(palette.fg_muted)
        };
        let icon = match folder {
            true if session.is_open(id) && !session.is_searching() => IconName::FolderOpen,
            true => IconName::Folder,
            false if tree.is_link(id) => IconName::FileSymlink,
            false => icons::of_file(tree.name(id)),
        };
        let name = match self.rename.as_ref().filter(|rename| rename.id == id) {
            Some(rename) => self.render_rename(rename, cx),
            None => {
                // The path says what a blocked one wants, and where a found one is.
                let text: SharedString = match session.is_searching() {
                    true => tree.path(id).into(),
                    false => tree.name(id).to_string().into(),
                };
                div()
                    .min_w_0()
                    .truncate()
                    .when(removed, |name| name.line_through())
                    .child(text)
                    .into_any_element()
            }
        };
        let cells: Vec<Div> = COLUMNS
            .into_iter()
            .filter(|(column, _)| is_shown(*column, narrow))
            .map(|(column, width)| match column {
                SortColumn::Size => cell(width)
                    .text_right()
                    .font_family(mono.clone())
                    .child(format::bytes(tree.size(id))),
                SortColumn::Packed => cell(width)
                    .text_right()
                    .font_family(mono.clone())
                    .children(tree.packed(id).map(format::bytes)),
                SortColumn::Saving => {
                    cell(width).children(tree.saving(id).map(|value| saving(value, &palette)))
                }
                SortColumn::Modified => cell(width).child(format::date(tree.modified(id))),
                SortColumn::Name => cell(width),
            })
            .collect();
        let target = match folder {
            true => Some(id),
            false => tree.parent(id),
        };
        let line = h_flex()
            .id(("row", id.index()))
            .w_full()
            .h(px(TABLE_ROW_HEIGHT))
            .items_center()
            .rounded(px(RADIUS_SM))
            .map(|line| match selected {
                true => line.bg(palette.accent_subtle),
                false => line.hover(move |style| style.bg(hover)),
            })
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .pl(px(TABLE_CELL_PADDING + row.depth as f32 * TABLE_INDENT))
                    .pr(px(TABLE_CELL_PADDING))
                    .gap(px(7.0))
                    .items_center()
                    .text_color(match (selected, faded) {
                        (_, true) => palette.fg_muted,
                        (true, _) => palette.accent_text,
                        _ => palette.fg,
                    })
                    .child(self.render_chevron(id, cx))
                    .child(
                        Icon::new(icon)
                            .flex_none()
                            .with_size(px(TABLE_ICON))
                            .text_color(match folder {
                                true => palette.accent_text,
                                false => palette.fg_muted,
                            }),
                    )
                    .child(name)
                    .children(self.render_mark(id, &palette)),
            )
            .children(cells)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    this.press_row(id, event, window, cx);
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, _, window, cx| this.press_right(id, window, cx)),
            )
            .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                cx.stop_propagation();
                this.click_row(id, event, window, cx);
            }));
        if !self.can_modify() {
            return line.into_any_element();
        }
        // What is dropped on a folder goes into it; on a file, next to it.
        line.drag_over::<ExternalPaths>(move |style, _, _, _| match folder {
            true => style.bg(accent).border_y_1().border_color(edge),
            false => style,
        })
        .on_drop(cx.listener(move |this, paths: &ExternalPaths, window, cx| {
            cx.stop_propagation();
            this.drop_paths(paths.paths().to_vec(), target, window, cx);
        }))
        .into_any_element()
    }

    /// The press selects, but one that is already selected waits for the release.
    fn press_row(
        &mut self,
        id: NodeId,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.focus.focus(window, cx);
        let (toggle, extend) = (event.modifiers.secondary(cx), event.modifiers.shift);
        if let Some(session) = self.session_mut()
            && (toggle || extend || !session.is_selected(id))
        {
            session.click(id, toggle, extend);
            cx.notify();
        }
    }

    /// The menu is of everything that is selected, or of the row under the pointer.
    fn press_right(&mut self, id: NodeId, window: &mut Window, cx: &mut Context<Self>) {
        // The event goes on, to the menu: this tells the list that a row took it.
        window.prevent_default();
        self.focus.focus(window, cx);
        if let Some(session) = self.session_mut()
            && !session.is_selected(id)
        {
            session.click(id, false, false);
            cx.notify();
        }
    }

    fn click_row(
        &mut self,
        id: NodeId,
        event: &ClickEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let modifiers = event.modifiers();
        if modifiers.secondary(cx) || modifiers.shift {
            return;
        }
        if event.click_count() == 2 {
            self.open_item(window, cx);
        } else if let Some(session) = self.session_mut() {
            session.click(id, false, false);
            cx.notify();
        }
    }

    /// The arrow that opens a folder in place, or its room for a file.
    fn render_chevron(&self, id: NodeId, cx: &mut Context<Self>) -> AnyElement {
        let room = div().flex_none().w(px(TABLE_CHEVRON));
        let Some(session) = self.session() else {
            return room.into_any_element();
        };
        if !session.tree.is_folder(id) || session.is_searching() {
            return room.into_any_element();
        }
        let palette = cx.palette();
        let icon = match session.is_open(id) {
            true => IconName::ChevronDown,
            false => IconName::ChevronRight,
        };
        let hover = palette.hover;
        room.id(("chevron", id.index()))
            // Easier to hit than its drawing.
            .h(px(TABLE_ROW_HEIGHT - 8.0))
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(RADIUS_XS))
            .text_color(palette.fg_muted)
            .hover(move |style| style.bg(hover))
            .active(|style| style.opacity(0.7))
            .child(Icon::new(icon).with_size(px(TABLE_CHEVRON)))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                if let Some(session) = this.session_mut() {
                    session.toggle_open(id);
                    cx.notify();
                }
            }))
            .into_any_element()
    }

    /// What goes after a name: what is wrong with it, what changes or how its extraction goes.
    fn render_mark(&self, id: NodeId, palette: &Palette) -> Option<AnyElement> {
        let session = self.session()?;
        if session.is_damaged(id) {
            return Some(tag(t!("tag.damaged").into(), Tone::Danger, palette));
        }
        let change = session.tree.tag(id).map(|change| match change {
            Tag::New => (t!("tag.new"), Tone::Success),
            Tag::Updated => (t!("tag.updated"), Tone::Success),
            Tag::Renamed => (t!("tag.renamed"), Tone::Info),
            Tag::Removed => (t!("tag.removed"), Tone::Danger),
            Tag::Blocked => (t!("tag.blocked"), Tone::Warning),
        });
        if let Some((label, tone)) = change {
            return Some(tag(label.into(), tone, palette));
        }
        let entry = session.tree.entry(id);
        let done = match (&self.job, &self.outcome) {
            (Some(job), _) => entry.is_some_and(|entry| job.finished.contains(&entry)),
            (None, Some(outcome)) => match entry {
                Some(entry) if !session.tree.is_folder(id) => outcome.has(entry),
                _ => outcome.is_whole(),
            },
            _ => false,
        };
        done.then(|| {
            Icon::new(IconName::Check)
                .flex_none()
                .with_size(px(13.0))
                .text_color(palette.success)
                .into_any_element()
        })
    }
}
