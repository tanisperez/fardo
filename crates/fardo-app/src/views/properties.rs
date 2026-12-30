//! What is known of the selection, or of the whole archive (`Alt+Enter`).

use fardo_core::NodeId;
use gpui_kit::component::*;
use gpui_kit::prelude::*;
use gpui_kit::*;
use rust_i18n::t;
use telaio_ui::components::{ModalPlacement, framed_dialog, modal_body, modal_header};

use crate::state::format;
use crate::state::locale::plural;
use crate::state::session::Session;
use crate::theme::PaletteExt;
use crate::theme::metrics::{PROPERTIES_LABEL, PROPERTIES_WIDTH};

use super::root::AppView;

type Rows = Vec<(SharedString, String)>;

impl AppView {
    pub(super) fn properties(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(session) = self.session() else {
            return;
        };
        let (title, rows) = match (session.single(), session.has_selection()) {
            (Some(id), _) => (session.tree.name(id).to_string(), item_rows(session, id)),
            (None, true) => {
                let (files, size) = session.wanted();
                (
                    plural("extract.items", session.selection().len()),
                    vec![
                        row("table.content", format::files(files)),
                        row("table.size", format::bytes(size)),
                    ],
                )
            }
            (None, false) => (session.archive.name(), self.archive_rows(session)),
        };
        let title = SharedString::from(title);
        window.open_dialog(cx, move |dialog, window, _| {
            let (title, rows) = (title.clone(), rows.clone());
            framed_dialog(
                dialog,
                PROPERTIES_WIDTH,
                None,
                ModalPlacement::DEFAULT,
                window,
                move |_, cx| render(&title, &rows, cx),
            )
        });
    }

    fn archive_rows(&self, session: &Session) -> Rows {
        let archive = &session.archive;
        let listing = archive.listing();
        let folder = archive.path().parent().map(|folder| self.short(folder));
        let (files, _) = session.count();
        let mut rows = vec![
            row(
                "properties.format",
                match listing.version {
                    Some(version) => format!("{} {version}", listing.format.label()),
                    None => listing.format.label().to_string(),
                },
            ),
            row("properties.folder", folder.unwrap_or_default()),
            row("table.content", format::files(files)),
            row("table.size", format::bytes(listing.total_size())),
            row("table.packed", format::bytes(listing.archive_size)),
        ];
        if listing.parts > 1 {
            rows.push(row(
                "properties.parts",
                telaio_app::number::format_integer(listing.parts as u64),
            ));
        }
        rows.push(row(
            "properties.password",
            yes_or_no(listing.is_encrypted()),
        ));
        rows
    }
}

fn row(label: &str, value: String) -> (SharedString, String) {
    (t!(label).into_owned().into(), value)
}

fn yes_or_no(yes: bool) -> String {
    match yes {
        true => t!("properties.yes"),
        false => t!("properties.no"),
    }
    .into_owned()
}

fn item_rows(session: &Session, id: NodeId) -> Rows {
    let tree = &session.tree;
    let entry = tree
        .entry(id)
        .and_then(|entry| session.archive.listing().entries.get(entry));
    let mut rows = vec![row("properties.path", tree.path(id))];
    if tree.is_folder(id) {
        rows.push(row("table.content", format::files(tree.files(id))));
    }
    rows.push(row("table.size", format::bytes(tree.size(id))));
    if let Some(packed) = tree.packed(id) {
        rows.push(row("table.packed", format::bytes(packed)));
    }
    if let Some(saving) = tree.saving(id) {
        rows.push(row("table.saving", format::percent(saving)));
    }
    if tree.modified(id).is_some() {
        rows.push(row("table.modified", format::date(tree.modified(id))));
    }
    if let Some(entry) = entry {
        if let Some(mode) = entry.mode {
            rows.push(row("properties.mode", format!("{:o}", mode & 0o7777)));
        }
        if let Some(crc) = entry.crc {
            rows.push(row("properties.crc", format!("{crc:08X}")));
        }
        if !entry.is_folder() {
            rows.push(row("properties.password", yes_or_no(entry.encrypted)));
        }
    }
    rows
}

fn render(title: &SharedString, rows: &Rows, cx: &App) -> AnyElement {
    let palette = cx.palette();
    v_flex()
        .child(modal_header(title.clone(), cx))
        .child(
            modal_body()
                .gap(px(9.0))
                .children(rows.iter().map(|(label, value)| {
                    h_flex()
                        .items_start()
                        .gap(px(12.0))
                        .child(
                            div()
                                .flex_none()
                                .w(px(PROPERTIES_LABEL))
                                .text_color(palette.fg_muted)
                                .child(label.clone()),
                        )
                        .child(div().flex_1().min_w_0().child(value.clone()))
                })),
        )
        .into_any_element()
}
