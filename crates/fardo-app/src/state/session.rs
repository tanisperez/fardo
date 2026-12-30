//! The archive on screen: its tree, what is open, what is selected and how it is ordered.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use fardo_archive::Archive;
use fardo_core::tree::{Incoming, RenameError, Row, Update};
use fardo_core::{ArchiveTree, Format, NodeId, SortColumn, SortOrder, Tag};

/// An archive with its index read.
pub struct Session {
    pub archive: Arc<Archive>,
    pub tree: ArchiveTree,
    open: HashSet<NodeId>,
    selected: HashSet<NodeId>,
    /// Where the arrows start.
    cursor: Option<NodeId>,
    /// The other end of a selection with Shift.
    anchor: Option<NodeId>,
    order: SortOrder,
    query: String,
    rows: Vec<Row>,
    /// The entries that cannot be read.
    damaged: HashSet<usize>,
    /// The files and the folders there are, for the header.
    count: (usize, usize),
    /// The files that can be extracted and what they take, all of them.
    whole: (usize, u64),
    /// The same, of what is selected.
    chosen: (usize, u64),
    /// Whether it has several things loose, that need a folder.
    loose: bool,
}

impl Session {
    pub fn new(archive: Archive) -> Self {
        let tree = ArchiveTree::new(archive.listing());
        let mut session = Self {
            archive: Arc::new(archive),
            tree,
            open: HashSet::new(),
            selected: HashSet::new(),
            cursor: None,
            anchor: None,
            order: SortOrder::default(),
            query: String::new(),
            rows: Vec::new(),
            damaged: HashSet::new(),
            count: (0, 0),
            whole: (0, 0),
            chosen: (0, 0),
            loose: false,
        };
        session.count_all();
        session.refresh();
        // A folder alone says nothing: what it has is what somebody came to see.
        while let [.., last] = session.rows.as_slice()
            && session.rows.len() == last.depth + 1
            && session.tree.is_folder(last.id)
            && !session.open.contains(&last.id)
        {
            session.open.insert(last.id);
            session.refresh();
        }
        session
    }

    /// The same archive after saving it, with the same folders open.
    pub fn replaced(self, archive: Archive) -> Self {
        let paths: HashSet<String> = self.open.iter().map(|id| self.tree.path(*id)).collect();
        let mut session = Self::new(archive);
        session.order = self.order;
        session.query = self.query;
        session.refresh();
        loop {
            let closed: Vec<NodeId> = session
                .rows
                .iter()
                .map(|row| row.id)
                .filter(|id| session.tree.is_folder(*id) && !session.open.contains(id))
                .filter(|id| paths.contains(&session.tree.path(*id)))
                .collect();
            if closed.is_empty() {
                return session;
            }
            session.open.extend(closed);
            session.refresh();
            if session.is_searching() {
                return session;
            }
        }
    }

    pub fn format(&self) -> Format {
        self.archive.listing().format
    }

    pub fn rows(&self) -> &[Row] {
        &self.rows
    }

    pub fn order(&self) -> SortOrder {
        self.order
    }

    pub fn is_open(&self, id: NodeId) -> bool {
        self.open.contains(&id)
    }

    pub fn is_selected(&self, id: NodeId) -> bool {
        self.selected.contains(&id)
    }

    pub fn cursor(&self) -> Option<usize> {
        let cursor = self.cursor?;
        self.rows.iter().position(|row| row.id == cursor)
    }

    pub fn is_searching(&self) -> bool {
        !self.query.is_empty()
    }

    /// Works out the rows again, and forgets what is not on screen.
    fn refresh(&mut self) {
        self.rows = match self.query.is_empty() {
            true => self.tree.rows(&self.open, self.order),
            false => self.tree.search(&self.query, self.order),
        };
        let shown: HashSet<NodeId> = self.rows.iter().map(|row| row.id).collect();
        self.selected.retain(|id| shown.contains(id));
        self.cursor = self.cursor.filter(|id| shown.contains(id));
        self.anchor = self.anchor.filter(|id| shown.contains(id));
        self.count_selected();
    }

    /// The tree is another: counts it again. The numbers are read in every frame.
    fn count_all(&mut self) {
        self.count = self.tree.count();
        self.loose = !self.tree.has_one_root();
        let entries = self.archive.listing().entries.iter().enumerate();
        self.whole = entries
            .filter(|(index, entry)| {
                !entry.is_folder() && !entry.is_blocked() && !self.damaged.contains(index)
            })
            .fold((0, 0), |(files, size), (_, entry)| {
                (files + 1, size.saturating_add(entry.size.unwrap_or(0)))
            });
    }

    fn count_selected(&mut self) {
        self.chosen = self
            .selection()
            .into_iter()
            .filter(|id| self.tree.is_saved(*id))
            .fold((0, 0), |(files, size), id| {
                (
                    files + self.tree.files(id),
                    size.saturating_add(self.tree.size(id)),
                )
            });
    }

    /// Something changed in the tree.
    fn changed(&mut self) {
        self.count_all();
        self.refresh();
    }

    /// Notes what cannot be read.
    pub fn set_damaged(&mut self, entries: impl IntoIterator<Item = usize>) {
        self.damaged.extend(entries);
        self.count_all();
    }

    pub fn is_damaged(&self, id: NodeId) -> bool {
        let entry = self.tree.entry(id);
        entry.is_some_and(|entry| self.damaged.contains(&entry))
    }

    pub fn damaged(&self) -> usize {
        self.damaged.len()
    }

    /// What is in a path of the archive.
    pub fn node_at(&self, path: &str) -> Option<NodeId> {
        let entries = 0..self.archive.listing().entries.len();
        entries
            .filter_map(|entry| self.tree.node_of(entry))
            .find(|id| self.tree.path(*id) == path)
    }

    /// The files and the folders there are.
    pub fn count(&self) -> (usize, usize) {
        self.count
    }

    pub fn search(&mut self, text: &str) {
        let text = text.trim();
        if self.query != text {
            self.query = text.to_string();
            self.refresh();
        }
    }

    /// Orders by a column, or the other way around when it already does.
    pub fn sort_by(&mut self, column: SortColumn) {
        self.order = SortOrder {
            column,
            descending: self.order.column == column && !self.order.descending,
        };
        self.refresh();
    }

    pub fn toggle_open(&mut self, id: NodeId) {
        self.set_open(id, !self.open.contains(&id));
    }

    pub fn set_open(&mut self, id: NodeId, open: bool) {
        let changed = match open {
            true => self.tree.is_folder(id) && self.open.insert(id),
            false => self.open.remove(&id),
        };
        if changed {
            self.refresh();
        }
    }

    /// Selects a row as a click does: alone, with the others (`toggle`) or up to it (`extend`).
    pub fn click(&mut self, id: NodeId, toggle: bool, extend: bool) {
        if extend {
            self.extend_to(id, toggle);
            return;
        }
        match toggle {
            true if !self.selected.insert(id) => {
                self.selected.remove(&id);
            }
            true => {}
            false => {
                self.selected.clear();
                self.selected.insert(id);
            }
        }
        self.cursor = Some(id);
        self.anchor = Some(id);
        self.count_selected();
    }

    fn extend_to(&mut self, id: NodeId, keep: bool) {
        let place = |id: NodeId| self.rows.iter().position(|row| row.id == id);
        let from = self.anchor.and_then(place).unwrap_or(0);
        let Some(to) = place(id) else {
            return;
        };
        let range = self.rows[from.min(to)..=from.max(to)]
            .iter()
            .map(|row| row.id);
        let range: Vec<NodeId> = range.collect();
        if !keep {
            self.selected.clear();
        }
        self.selected.extend(range);
        self.cursor = Some(id);
        self.anchor = self.anchor.or_else(|| self.rows.first().map(|row| row.id));
        self.count_selected();
    }

    /// Moves the cursor with the arrows, and selects where it goes.
    pub fn move_cursor(&mut self, delta: isize, extend: bool) {
        let Some(last) = self.rows.len().checked_sub(1) else {
            return;
        };
        let next = match self.cursor() {
            Some(at) => at.saturating_add_signed(delta).min(last),
            // The keys that go to an end, from nowhere too.
            None if delta.unsigned_abs() > last => match delta > 0 {
                true => last,
                false => 0,
            },
            None if delta > 0 => 0,
            None => last,
        };
        let id = self.rows[next].id;
        self.click(id, false, extend);
    }

    /// The left arrow: it closes a folder, or goes to the one outside.
    pub fn close_or_leave(&mut self) {
        let Some(id) = self.cursor else {
            return;
        };
        if self.open.contains(&id) && !self.is_searching() {
            self.set_open(id, false);
        } else if let Some(above) = self.tree.parent(id)
            && self.rows.iter().any(|row| row.id == above)
        {
            self.click(above, false, false);
        }
    }

    /// The right arrow: it opens a folder, or goes to what it has.
    pub fn open_or_enter(&mut self) {
        let Some(id) = self.cursor else {
            return;
        };
        if !self.tree.is_folder(id) || self.is_searching() {
            return;
        }
        match self.open.contains(&id) {
            true => self.move_cursor(1, false),
            false => self.set_open(id, true),
        }
    }

    pub fn select_all(&mut self) {
        self.selected = self.rows.iter().map(|row| row.id).collect();
        self.count_selected();
    }

    /// `false` when nothing was selected.
    pub fn unselect(&mut self) -> bool {
        let any = !self.selected.is_empty();
        self.selected.clear();
        self.count_selected();
        any
    }

    /// What is selected, in the order of the screen, without what is inside of something selected.
    pub fn selection(&self) -> Vec<NodeId> {
        self.rows
            .iter()
            .map(|row| row.id)
            .filter(|id| self.selected.contains(id) && !self.is_inside_of_selected(*id))
            .collect()
    }

    fn is_inside_of_selected(&self, id: NodeId) -> bool {
        std::iter::successors(self.tree.parent(id), |above| self.tree.parent(*above))
            .any(|above| self.selected.contains(&above))
    }

    /// The only thing selected.
    pub fn single(&self) -> Option<NodeId> {
        match self.selection().as_slice() {
            [one] => Some(*one),
            _ => None,
        }
    }

    /// Whether something is selected.
    pub fn has_selection(&self) -> bool {
        !self.selected.is_empty()
    }

    /// How many files go to the disk and what they take: the ones selected, or all of them.
    pub fn wanted(&self) -> (usize, u64) {
        match self.has_selection() {
            true => self.chosen,
            false => self.whole,
        }
    }

    /// Where it is extracted when the folder is `base`.
    pub fn destination(&self, base: &Path, own_folder: bool) -> PathBuf {
        destination(base, &self.archive, self.loose, own_folder)
    }

    /// Whether some file stays when everything is extracted.
    pub fn leaves_some(&self) -> bool {
        !self.damaged.is_empty() || self.archive.listing().blocked() > 0
    }

    /// Selects what tries to leave the destination, and says where the first one is.
    pub fn select_blocked(&mut self) -> Option<usize> {
        self.search("");
        self.selected = self
            .rows
            .iter()
            .map(|row| row.id)
            .filter(|id| self.tree.tag(*id) == Some(Tag::Blocked))
            .collect();
        self.count_selected();
        self.rows.iter().position(|row| self.is_selected(row.id))
    }

    /// The folder where something new goes: the one selected, or the one of what is selected.
    pub fn target_folder(&self) -> Option<NodeId> {
        let id = self.single()?;
        match self.tree.is_folder(id) {
            true => Some(id),
            false => self.tree.parent(id),
        }
    }

    /// What goes to the disk: everything, or what is selected. What cannot be read stays, and what
    /// was never saved too.
    pub fn targets(&self) -> Vec<Option<String>> {
        let selection = self.selection();
        let selection: Vec<NodeId> = selection
            .into_iter()
            .filter(|id| self.tree.is_saved(*id))
            .collect();
        let mut targets = match selection.is_empty() {
            true => self.tree.targets(None),
            false => self.tree.targets(Some(&selection)),
        };
        for entry in &self.damaged {
            if let Some(target) = targets.get_mut(*entry) {
                *target = None;
            }
        }
        targets
    }

    /// Puts things of the disk in a folder, and shows them.
    pub fn add(&mut self, folder: Option<NodeId>, incoming: Vec<Incoming>) {
        let added = self.tree.add(folder, incoming);
        self.show(&added);
    }

    /// Makes a folder where the selection is.
    pub fn new_folder(&mut self, name: &str) -> NodeId {
        let id = self.tree.new_folder(self.target_folder(), name);
        self.show(&[id]);
        id
    }

    /// Opens the folders of some rows and selects them.
    fn show(&mut self, ids: &[NodeId]) {
        for id in ids {
            let mut above = self.tree.parent(*id);
            while let Some(folder) = above {
                self.open.insert(folder);
                above = self.tree.parent(folder);
            }
        }
        self.query.clear();
        self.changed();
        self.selected = ids.iter().copied().collect();
        self.refresh();
        self.cursor = ids.first().copied();
        self.anchor = self.cursor;
    }

    pub fn rename(&mut self, id: NodeId, name: &str) -> Result<(), RenameError> {
        let renamed = self.tree.rename(id, name.trim());
        self.changed();
        renamed
    }

    /// Takes the selection out of the archive, or puts it back when all of it was going away.
    pub fn toggle_removed(&mut self) {
        let ids = self.selection();
        match self.selection_is_removed() {
            true => self.tree.restore(&ids),
            false => self.tree.remove(&ids),
        }
        self.changed();
    }

    /// Whether everything that is selected goes away when saving.
    pub fn selection_is_removed(&self) -> bool {
        let ids = self.selection();
        !ids.is_empty() && ids.iter().all(|id| self.tree.is_removed(*id))
    }

    pub fn update(&mut self, id: NodeId, update: Update) {
        self.tree.update(id, update);
        self.changed();
    }

    pub fn undo(&mut self) {
        if self.tree.undo() {
            self.changed();
        }
    }

    pub fn discard(&mut self) {
        self.tree.discard();
        self.changed();
    }

    /// How many changes wait to be saved.
    pub fn pending(&self) -> usize {
        self.tree.changes().total()
    }
}

/// The folder where an archive is extracted: `base`, with one more of the name of the archive when
/// it has several things loose.
pub fn destination(base: &Path, archive: &Archive, loose: bool, own_folder: bool) -> PathBuf {
    match loose && own_folder {
        true => base.join(own_name(&archive.name())),
        false => base.to_path_buf(),
    }
}

/// The name of an archive without its extension nor the number of its part.
pub fn own_name(name: &str) -> String {
    let whole = fardo_core::format::strip_part_number(name).unwrap_or(name);
    let stem = Format::stem(whole).trim();
    match stem.is_empty() {
        true => whole.to_string(),
        false => stem.to_string(),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use std::fs;

    use fardo_archive::{Control, Recipe, Skip, create, incoming};
    use pretty_assertions::assert_eq;

    use super::*;

    fn session(root: &Path) -> Session {
        let folder = root.join("faro");
        fs::create_dir_all(folder.join("Datos")).unwrap();
        fs::create_dir_all(folder.join("Planos/viejos")).unwrap();
        fs::write(folder.join("Datos/a.csv"), "aaaa").unwrap();
        fs::write(folder.join("Datos/b.csv"), "bb").unwrap();
        fs::write(folder.join("Planos/p.svg"), "ppp").unwrap();
        fs::write(folder.join("LÉEME.md"), "l").unwrap();
        let sources = ["Datos", "Planos", "LÉEME.md"].map(|name| folder.join(name));
        let target = root.join("Proyecto.zip");
        let control = Control::new();
        create(
            &sources,
            &target,
            &Recipe::new(Format::Zip),
            false,
            &control,
        )
        .unwrap();
        Session::new(Archive::open(&target, None, &control).unwrap())
    }

    fn names(session: &Session) -> Vec<String> {
        let rows = session.rows().iter();
        rows.map(|row| session.tree.name(row.id).to_string())
            .collect()
    }

    fn id(session: &Session, name: &str) -> NodeId {
        let mut rows = session.rows().iter();
        rows.find(|row| session.tree.name(row.id) == name)
            .unwrap()
            .id
    }

    #[test]
    fn the_keys_go_to_an_end_from_nowhere() {
        for (delta, at) in [(3, 2), (-3, 0), (1, 0), (-1, 2)] {
            let root = tempfile::tempdir().unwrap();
            let mut session = session(root.path());
            session.move_cursor(delta, false);
            assert_eq!(session.cursor(), Some(at), "{delta}");
        }
    }

    #[test]
    fn the_arrows_walk_the_tree() {
        let root = tempfile::tempdir().unwrap();
        let mut session = session(root.path());
        assert_eq!(names(&session), ["Datos", "Planos", "LÉEME.md"]);
        session.move_cursor(1, false);
        session.open_or_enter();
        assert_eq!(
            names(&session),
            ["Datos", "a.csv", "b.csv", "Planos", "LÉEME.md"]
        );
        session.open_or_enter();
        assert_eq!(session.cursor(), Some(1));
        session.move_cursor(1, true);
        assert_eq!(session.wanted(), (2, 6));
        session.close_or_leave();
        assert_eq!(session.cursor(), Some(0));
        session.close_or_leave();
        assert_eq!(names(&session).len(), 3);
        session.move_cursor(99, false);
        assert_eq!(session.cursor(), Some(2));
    }

    #[test]
    fn a_folder_counts_once_with_what_it_has() {
        let root = tempfile::tempdir().unwrap();
        let mut session = session(root.path());
        session.toggle_open(id(&session, "Datos"));
        session.select_all();
        assert_eq!(session.selection().len(), 3);
        assert_eq!(session.wanted(), (4, 10));
        session.click(id(&session, "a.csv"), false, false);
        session.click(id(&session, "LÉEME.md"), true, false);
        assert_eq!(session.wanted(), (2, 5));
        assert_eq!(session.targets().iter().flatten().count(), 2);
        session.unselect();
        assert_eq!(session.wanted(), (4, 10));
        let entry = session.tree.entry(id(&session, "a.csv")).unwrap();
        session.set_damaged([entry]);
        assert_eq!(session.wanted(), (3, 6));
    }

    #[test]
    fn what_a_search_hides_is_not_selected() {
        let root = tempfile::tempdir().unwrap();
        let mut session = session(root.path());
        session.select_all();
        session.search("leeme");
        assert_eq!(names(&session), ["LÉEME.md"]);
        assert_eq!(session.wanted(), (1, 1));
        session.search("");
        assert_eq!(session.rows().len(), 3);
    }

    #[test]
    fn what_changes_is_shown_and_can_go_back() {
        let root = tempfile::tempdir().unwrap();
        let mut session = session(root.path());
        session.click(id(&session, "Planos"), false, false);
        let new = root.path().join("Acta.pdf");
        fs::write(&new, "acta").unwrap();
        let item = incoming(&new, Skip::default(), &Control::new()).unwrap();
        session.add(session.target_folder(), vec![item]);
        assert_eq!(names(&session)[2..4], ["viejos", "Acta.pdf"]);
        assert_eq!(session.wanted(), (0, 0), "it is not in the archive");
        session.click(id(&session, "p.svg"), false, false);
        session.toggle_removed();
        assert!(session.selection_is_removed());
        assert_eq!(session.pending(), 2);
        session.toggle_removed();
        assert_eq!(session.pending(), 1);
        session.undo();
        session.undo();
        session.undo();
        assert_eq!(session.pending(), 0);
    }

    #[test]
    fn a_saved_archive_keeps_its_folders_open() {
        let root = tempfile::tempdir().unwrap();
        let mut session = session(root.path());
        session.toggle_open(id(&session, "Planos"));
        session.toggle_open(id(&session, "viejos"));
        session.sort_by(SortColumn::Size);
        session.sort_by(SortColumn::Size);
        let before = names(&session);
        let again = Archive::open(session.archive.path(), None, &Control::new()).unwrap();
        let session = session.replaced(again);
        assert_eq!(names(&session), before);
        assert!(session.order().descending);
    }

    #[test]
    fn only_loose_things_get_a_folder() {
        assert_eq!(own_name("Proyecto faro.tar.gz"), "Proyecto faro");
        assert_eq!(own_name("Copia.part1.rar"), "Copia");
        assert_eq!(own_name("a.7z.001"), "a");
        assert_eq!(own_name(".zip"), ".zip");
        let root = tempfile::tempdir().unwrap();
        let session = session(root.path());
        let folder = |loose, own| destination(Path::new("/x"), &session.archive, loose, own);
        assert_eq!(folder(true, true), Path::new("/x/Proyecto"));
        assert_eq!(folder(false, true), Path::new("/x"));
        assert_eq!(folder(true, false), Path::new("/x"));
    }
}
