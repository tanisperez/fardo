//! The entries of an archive as folders and files, with the changes that wait to be saved.
//!
//! The nodes never go away: a change only says how to see them, so undoing one gives the previous
//! [`Changes`] back. A node is always after its folder, so whatever goes up or down the tree is one
//! pass over the nodes, without recursion: a hostile archive can have folders thousands deep.

use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::PathBuf;

use telaio_text::natural_cmp;

use crate::entry::EntryKind;
use crate::{Addition, EntryChange, Listing, Plan, path};

/// A file or a folder of the tree.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct NodeId(u32);

impl NodeId {
    /// Its place among the nodes, that never changes.
    pub fn index(self) -> usize {
        self.0 as usize
    }
}

/// What a node is, whatever its changes are.
#[derive(Debug, Clone)]
struct Node {
    name: String,
    parent: Option<NodeId>,
    children: Vec<NodeId>,
    folder: bool,
    link: bool,
    /// The entry of the archive. A folder can have none, when only the paths of its files say it.
    entry: Option<usize>,
    /// Added by itself, not as part of a folder that was added.
    top: bool,
    /// Where its bytes are, for one that was added.
    source: Option<PathBuf>,
    size: u64,
    packed: Option<u64>,
    modified: Option<i64>,
    blocked: bool,
    encrypted: bool,
}

/// A file of the disk that takes the place of one of the archive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Update {
    /// The file of the disk.
    pub source: PathBuf,
    /// Its size.
    pub size: u64,
    /// When it changed, in seconds since 1970.
    pub modified: Option<i64>,
}

/// The changes that wait to be saved.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Changes {
    added: BTreeSet<NodeId>,
    updated: BTreeMap<NodeId, Update>,
    renamed: BTreeMap<NodeId, String>,
    removed: BTreeSet<NodeId>,
}

/// How many changes there are of each kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ChangeCount {
    /// Files and folders that were added.
    pub added: usize,
    /// Files with new content.
    pub updated: usize,
    /// Entries with another name.
    pub renamed: usize,
    /// Entries that go away.
    pub removed: usize,
}

impl ChangeCount {
    /// Every change.
    pub fn total(self) -> usize {
        self.added + self.updated + self.renamed + self.removed
    }
}

/// What the row of a node says next to its name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Tag {
    /// It is not in the archive yet.
    New,
    /// Its content is replaced when saving.
    Updated,
    /// Its name changes when saving.
    Renamed,
    /// It goes away when saving.
    Removed,
    /// It is never extracted.
    Blocked,
}

/// The columns that order the tree.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash)]
pub enum SortColumn {
    /// The name.
    #[default]
    Name,
    /// The size of the file.
    Size,
    /// What it takes in the archive.
    Packed,
    /// How much of the size is saved.
    Saving,
    /// The date.
    Modified,
}

/// The order of the tree.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SortOrder {
    /// The column.
    pub column: SortColumn,
    /// Whether the biggest goes first.
    pub descending: bool,
}

/// A row of the tree on screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Row {
    /// What it shows.
    pub id: NodeId,
    /// How many folders it is inside of.
    pub depth: usize,
}

/// Something of the disk that goes into the archive, with everything it has inside.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Incoming {
    /// Its name.
    pub name: String,
    /// The file or folder of the disk. `None` for a folder made here.
    pub source: Option<PathBuf>,
    /// Whether it is a folder.
    pub folder: bool,
    /// The size of a file.
    pub size: u64,
    /// When it changed, in seconds since 1970.
    pub modified: Option<i64>,
    /// What a folder has.
    pub children: Vec<Incoming>,
}

/// Why a name was not changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RenameError {
    /// It is empty or has a bar.
    Invalid,
    /// Something in the same folder has it.
    Taken,
}

/// What is worked out from the nodes and the changes, again after each change.
#[derive(Debug, Clone, Default)]
struct Seen {
    /// It is not there: undone, or inside of something that is not there.
    hidden: bool,
    /// It goes away, or its folder does.
    removed: bool,
    /// Its path is another one.
    moved: bool,
    size: u64,
    packed: Option<u64>,
    modified: Option<i64>,
    files: usize,
}

/// The tree of an archive and its changes.
#[derive(Debug, Clone)]
pub struct ArchiveTree {
    nodes: Vec<Node>,
    roots: Vec<NodeId>,
    /// The nodes before this one come from the archive.
    base: usize,
    node_of: Vec<NodeId>,
    changes: Changes,
    history: Vec<Changes>,
    seen: Vec<Seen>,
}

impl ArchiveTree {
    /// The tree of what an archive lists.
    pub fn new(listing: &Listing) -> Self {
        let mut tree = Self {
            nodes: Vec::with_capacity(listing.entries.len()),
            roots: Vec::new(),
            base: 0,
            node_of: Vec::with_capacity(listing.entries.len()),
            changes: Changes::default(),
            history: Vec::new(),
            seen: Vec::new(),
        };
        let mut folders: HashMap<(Option<NodeId>, &str), NodeId> = HashMap::new();
        for (index, entry) in listing.entries.iter().enumerate() {
            let folder = entry.is_folder();
            let Ok(parts) = path::split(&entry.path) else {
                let id = tree.push(Node {
                    blocked: true,
                    ..Node::of_entry(entry.path.clone(), None, index, listing)
                });
                tree.node_of.push(id);
                continue;
            };
            let (name, above) = match parts.split_last() {
                Some((name, above)) => (*name, above),
                None => continue,
            };
            let mut parent = None;
            for part in above {
                parent = Some(
                    *folders
                        .entry((parent, part))
                        .or_insert_with(|| tree.push(Node::folder(part.to_string(), parent))),
                );
            }
            let id = if folder {
                let id = *folders
                    .entry((parent, name))
                    .or_insert_with(|| tree.push(Node::folder(name.to_string(), parent)));
                let node = &mut tree.nodes[id.index()];
                node.entry = Some(index);
                node.modified = entry.modified;
                id
            } else {
                tree.push(Node::of_entry(name.to_string(), parent, index, listing))
            };
            tree.node_of.push(id);
        }
        tree.base = tree.nodes.len();
        tree.look();
        tree
    }

    fn push(&mut self, node: Node) -> NodeId {
        let id = NodeId(u32::try_from(self.nodes.len()).unwrap_or(u32::MAX));
        match node.parent {
            Some(parent) => self.nodes[parent.index()].children.push(id),
            None => self.roots.push(id),
        }
        self.nodes.push(node);
        id
    }

    /// Works out [`Seen`] again.
    fn look(&mut self) {
        let mut seen: Vec<Seen> = Vec::with_capacity(self.nodes.len());
        for (index, node) in self.nodes.iter().enumerate() {
            let id = NodeId(index as u32);
            let above = node.parent.map(|parent| &seen[parent.index()]);
            let changes = &self.changes;
            let ours = index >= self.base;
            let removed = changes.removed.contains(&id);
            let update = changes.updated.get(&id);
            seen.push(Seen {
                hidden: above.is_some_and(|above| above.hidden)
                    || (ours && (removed || (node.top && !changes.added.contains(&id)))),
                removed: removed || above.is_some_and(|above| above.removed),
                moved: changes.renamed.contains_key(&id) || above.is_some_and(|above| above.moved),
                size: update.map_or(node.size, |update| update.size),
                packed: match update {
                    Some(_) => None,
                    None if node.folder => Some(0),
                    None => node.packed,
                },
                modified: update.map_or(node.modified, |update| update.modified),
                files: usize::from(!node.folder),
            });
        }
        for index in (0..self.nodes.len()).rev() {
            let Some(parent) = self.nodes[index].parent else {
                continue;
            };
            let own = seen[index].clone();
            if own.hidden || self.changes.removed.contains(&NodeId(index as u32)) {
                continue;
            }
            let above = &mut seen[parent.index()];
            above.size = above.size.saturating_add(own.size);
            above.packed = above
                .packed
                .zip(own.packed)
                .map(|(a, b)| a.saturating_add(b));
            above.modified = above.modified.max(own.modified);
            above.files += own.files;
        }
        self.seen = seen;
    }

    fn node(&self, id: NodeId) -> &Node {
        &self.nodes[id.index()]
    }

    fn state(&self, id: NodeId) -> &Seen {
        &self.seen[id.index()]
    }

    /// The name of a node, with its change.
    pub fn name(&self, id: NodeId) -> &str {
        match self.changes.renamed.get(&id) {
            Some(name) => name,
            None => &self.node(id).name,
        }
    }

    /// The path of a node inside of the archive, with the changes of its folders.
    pub fn path(&self, id: NodeId) -> String {
        let mut names = vec![self.name(id)];
        let mut above = self.node(id).parent;
        while let Some(folder) = above {
            names.push(self.name(folder));
            above = self.node(folder).parent;
        }
        names.reverse();
        names.join("/")
    }

    /// The folder a node is in.
    pub fn parent(&self, id: NodeId) -> Option<NodeId> {
        self.node(id).parent
    }

    /// Whether it is a folder.
    pub fn is_folder(&self, id: NodeId) -> bool {
        self.node(id).folder
    }

    /// Whether it is a link.
    pub fn is_link(&self, id: NodeId) -> bool {
        self.node(id).link
    }

    /// Whether it needs a password.
    pub fn is_encrypted(&self, id: NodeId) -> bool {
        self.node(id).encrypted
    }

    /// The entry of the archive a node comes from.
    pub fn entry(&self, id: NodeId) -> Option<usize> {
        self.node(id).entry
    }

    /// The node of an entry.
    pub fn node_of(&self, entry: usize) -> Option<NodeId> {
        self.node_of.get(entry).copied()
    }

    /// The size of a file, or of everything in a folder.
    pub fn size(&self, id: NodeId) -> u64 {
        self.state(id).size
    }

    /// What it takes in the archive, when every part of it is known.
    pub fn packed(&self, id: NodeId) -> Option<u64> {
        self.state(id).packed
    }

    /// How many files it has: one for a file.
    pub fn files(&self, id: NodeId) -> usize {
        self.state(id).files
    }

    /// The date of a file, or the latest one of a folder.
    pub fn modified(&self, id: NodeId) -> Option<i64> {
        self.state(id).modified
    }

    /// How much of the size is saved, from 0 to 100.
    pub fn saving(&self, id: NodeId) -> Option<u8> {
        saving(self.size(id), self.packed(id)?)
    }

    /// Whether it goes away when saving, by itself or with its folder.
    pub fn is_removed(&self, id: NodeId) -> bool {
        self.state(id).removed
    }

    /// Whether it is in the archive already, not added and waiting.
    pub fn is_saved(&self, id: NodeId) -> bool {
        id.index() < self.base
    }

    /// What the row says next to the name.
    pub fn tag(&self, id: NodeId) -> Option<Tag> {
        if self.changes.removed.contains(&id) {
            Some(Tag::Removed)
        } else if self.changes.added.contains(&id) {
            Some(Tag::New)
        } else if !self.is_saved(id) {
            None
        } else if self.changes.updated.contains_key(&id) {
            Some(Tag::Updated)
        } else if self.changes.renamed.contains_key(&id) {
            Some(Tag::Renamed)
        } else if self.node(id).blocked {
            Some(Tag::Blocked)
        } else {
            None
        }
    }

    /// The files and the folders there are, without the ones that go away.
    pub fn count(&self) -> (usize, usize) {
        let mut count = (0, 0);
        for (node, seen) in self.nodes.iter().zip(&self.seen) {
            if !seen.hidden && !seen.removed {
                if node.folder {
                    count.1 += 1;
                } else {
                    count.0 += 1;
                }
            }
        }
        count
    }

    /// Whether everything is inside of one folder, or is one file. Then extracting it needs no
    /// folder of its own.
    pub fn has_one_root(&self) -> bool {
        let mut roots = self
            .roots
            .iter()
            .filter(|id| !self.state(**id).hidden && !self.node(**id).blocked);
        roots.next().is_some() && roots.next().is_none()
    }

    /// The rows on screen: the open folders with what they have, in order.
    pub fn rows(&self, open: &HashSet<NodeId>, order: SortOrder) -> Vec<Row> {
        let mut rows = Vec::new();
        let mut pending: Vec<Row> = Vec::new();
        self.stack(&self.roots, 0, order, &mut pending);
        while let Some(row) = pending.pop() {
            rows.push(row);
            if self.node(row.id).folder && open.contains(&row.id) {
                self.stack(
                    &self.node(row.id).children,
                    row.depth + 1,
                    order,
                    &mut pending,
                );
            }
        }
        rows
    }

    /// Puts some siblings on the stack, the first one on top.
    fn stack(&self, ids: &[NodeId], depth: usize, order: SortOrder, pending: &mut Vec<Row>) {
        let there = ids.iter().copied().filter(|id| !self.state(*id).hidden);
        let ids = self.sorted(there, order);
        pending.extend(ids.into_iter().rev().map(|id| Row { id, depth }));
    }

    /// Some nodes in order.
    fn sorted(&self, ids: impl Iterator<Item = NodeId>, order: SortOrder) -> Vec<NodeId> {
        // The folded name is worked out once for each node, not once for each comparison.
        let mut keyed: Vec<(String, NodeId)> = ids.map(|id| (fold(self.name(id)), id)).collect();
        keyed.sort_by(|a, b| self.compare(a, b, order));
        keyed.into_iter().map(|(_, id)| id).collect()
    }

    /// The files whose name has a text, whatever the case and the accents, in order.
    pub fn search(&self, text: &str, order: SortOrder) -> Vec<Row> {
        let text = fold(text.trim());
        let found = (0..self.nodes.len())
            .map(|index| NodeId(index as u32))
            .filter(|id| !self.node(*id).folder && !self.state(*id).hidden)
            .filter(|id| fold(self.name(*id)).contains(&text));
        let found = self.sorted(found, order);
        found.into_iter().map(|id| Row { id, depth: 0 }).collect()
    }

    /// Folders first; then the column, and the name when it is the same.
    fn compare(&self, a: &(String, NodeId), b: &(String, NodeId), order: SortOrder) -> Ordering {
        let by_name = || natural_cmp(&a.0, &b.0);
        let (a, b) = (a.1, b.1);
        let folders = self.node(b).folder.cmp(&self.node(a).folder);
        let column = match order.column {
            SortColumn::Name => by_name(),
            SortColumn::Size => self.size(a).cmp(&self.size(b)),
            SortColumn::Packed => self.packed(a).cmp(&self.packed(b)),
            SortColumn::Saving => self.saving(a).cmp(&self.saving(b)),
            SortColumn::Modified => self.modified(a).cmp(&self.modified(b)),
        };
        let column = if order.descending {
            column.reverse()
        } else {
            column
        };
        folders.then(column).then_with(by_name).then(a.cmp(&b))
    }

    /// The changes, by kind.
    pub fn changes(&self) -> ChangeCount {
        let saved = |id: &&NodeId| self.is_saved(**id);
        let removed = &self.changes.removed;
        ChangeCount {
            added: self.changes.added.len(),
            updated: self.changes.updated.len(),
            renamed: self
                .changes
                .renamed
                .keys()
                .filter(saved)
                .filter(|id| !removed.contains(id))
                .count(),
            removed: removed.iter().filter(saved).count(),
        }
    }

    /// Whether something waits to be saved.
    pub fn has_changes(&self) -> bool {
        self.changes().total() > 0
    }

    /// Changes something, and remembers how it was.
    fn change<T>(&mut self, change: impl FnOnce(&mut Self) -> T) -> T {
        let before = self.changes.clone();
        let result = change(self);
        if before != self.changes {
            self.history.push(before);
            self.look();
        }
        result
    }

    /// Takes the last change back. `false` when there is none.
    pub fn undo(&mut self) -> bool {
        let Some(before) = self.history.pop() else {
            return false;
        };
        self.changes = before;
        self.look();
        true
    }

    /// Forgets every change.
    pub fn discard(&mut self) {
        self.changes = Changes::default();
        self.history.clear();
        self.look();
    }

    /// What is in a folder with a name, whatever goes away left out.
    fn child_named(&self, folder: Option<NodeId>, name: &str) -> Option<NodeId> {
        let siblings = match folder {
            Some(folder) => &self.node(folder).children,
            None => &self.roots,
        };
        siblings
            .iter()
            .copied()
            .find(|id| self.is_there(*id) && !self.node(*id).blocked && self.name(*id) == name)
    }

    /// Whether a node is there and stays, with the changes of this moment.
    fn is_there(&self, id: NodeId) -> bool {
        let gone = self.changes.removed.contains(&id);
        !gone && (self.is_saved(id) || !self.node(id).top || self.changes.added.contains(&id))
    }

    /// The folder to add into: `folder`, or the closest one above it that stays.
    fn target_folder(&self, folder: Option<NodeId>) -> Option<NodeId> {
        let mut folder = folder;
        while let Some(id) = folder {
            let seen = self.state(id);
            if self.node(id).folder && !seen.removed && !seen.hidden {
                return Some(id);
            }
            folder = self.node(id).parent;
        }
        None
    }

    /// Adds files and folders of the disk. A folder that is there gets what it lacks, and a file
    /// that is there is updated. Returns what was added or changed.
    pub fn add(&mut self, folder: Option<NodeId>, incoming: Vec<Incoming>) -> Vec<NodeId> {
        let folder = self.target_folder(folder);
        self.change(|tree| {
            incoming
                .into_iter()
                .map(|item| tree.add_one(folder, item))
                .collect()
        })
    }

    fn add_one(&mut self, folder: Option<NodeId>, mut item: Incoming) -> NodeId {
        if let Some(there) = self.child_named(folder, &item.name) {
            let both_folders = self.node(there).folder && item.folder;
            let both_files = !self.node(there).folder && !item.folder;
            if both_folders {
                for child in std::mem::take(&mut item.children) {
                    self.add_one(Some(there), child);
                }
                return there;
            }
            if both_files && self.is_saved(there) {
                if let Some(source) = item.source {
                    self.changes.updated.insert(
                        there,
                        Update {
                            source,
                            size: item.size,
                            modified: item.modified,
                        },
                    );
                }
                return there;
            }
            if both_files {
                // It was added a moment ago: the last one wins.
                if self.node(there).top {
                    self.changes.added.remove(&there);
                } else {
                    self.changes.removed.insert(there);
                }
            } else {
                item.name =
                    path::free_name(&item.name, |name| self.child_named(folder, name).is_some());
            }
        }
        let id = self.push_incoming(folder, item, true);
        self.changes.added.insert(id);
        id
    }

    /// Makes the nodes of something added, and returns the first one.
    fn push_incoming(&mut self, folder: Option<NodeId>, item: Incoming, top: bool) -> NodeId {
        let first = NodeId(u32::try_from(self.nodes.len()).unwrap_or(u32::MAX));
        let mut pending = vec![(folder, item, top)];
        while let Some((parent, item, top)) = pending.pop() {
            let id = self.push(Node {
                name: item.name,
                parent,
                children: Vec::new(),
                folder: item.folder,
                link: false,
                entry: None,
                top,
                source: item.source,
                size: item.size,
                packed: None,
                modified: item.modified,
                blocked: false,
                encrypted: false,
            });
            pending.extend(
                item.children
                    .into_iter()
                    .map(|child| (Some(id), child, false)),
            );
        }
        first
    }

    /// Makes an empty folder, with a name that is free.
    pub fn new_folder(&mut self, folder: Option<NodeId>, name: &str) -> NodeId {
        let folder = self.target_folder(folder);
        let name = path::free_name(name, |name| self.child_named(folder, name).is_some());
        self.change(|tree| {
            let id = tree.push_incoming(
                folder,
                Incoming {
                    name,
                    source: None,
                    folder: true,
                    size: 0,
                    modified: None,
                    children: Vec::new(),
                },
                true,
            );
            tree.changes.added.insert(id);
            id
        })
    }

    /// Whether the name of a node can change.
    pub fn can_rename(&self, id: NodeId) -> bool {
        !self.is_removed(id) && !self.node(id).blocked
    }

    /// Gives a node another name.
    pub fn rename(&mut self, id: NodeId, name: &str) -> Result<(), RenameError> {
        let name = name.trim();
        if !path::is_valid_name(name) || !self.can_rename(id) {
            return Err(RenameError::Invalid);
        }
        if self
            .child_named(self.node(id).parent, name)
            .is_some_and(|other| other != id)
        {
            return Err(RenameError::Taken);
        }
        self.change(|tree| {
            if tree.node(id).name == name {
                tree.changes.renamed.remove(&id);
            } else {
                tree.changes.renamed.insert(id, name.to_string());
            }
        });
        Ok(())
    }

    /// Takes nodes out of the archive. One that was only added is simply gone.
    pub fn remove(&mut self, ids: &[NodeId]) {
        self.change(|tree| {
            for id in ids {
                if !tree.is_saved(*id) && tree.node(*id).top {
                    tree.changes.added.remove(id);
                } else {
                    tree.changes.removed.insert(*id);
                    tree.changes.updated.remove(id);
                }
            }
        });
    }

    /// Puts back nodes that were going away, when nothing took their name.
    pub fn restore(&mut self, ids: &[NodeId]) {
        self.change(|tree| {
            for id in ids {
                let taken = tree
                    .child_named(tree.node(*id).parent, tree.name(*id))
                    .is_some();
                if !taken {
                    tree.changes.removed.remove(id);
                }
            }
        });
    }

    /// Changes the content of a file for the one of the disk.
    pub fn update(&mut self, id: NodeId, update: Update) {
        if self.node(id).folder || self.is_removed(id) {
            return;
        }
        self.change(|tree| tree.changes.updated.insert(id, update));
    }

    /// What saving does with each entry, and what it adds.
    pub fn plan(&self) -> Plan {
        let entries = self
            .node_of
            .iter()
            .map(|id| {
                let seen = self.state(*id);
                if seen.removed {
                    EntryChange::Remove
                } else if let Some(update) = self.changes.updated.get(id) {
                    EntryChange::Replace {
                        path: self.path(*id),
                        source: update.source.clone(),
                    }
                } else if seen.moved {
                    EntryChange::Rename(self.path(*id))
                } else {
                    EntryChange::Keep
                }
            })
            .collect();
        let additions = (self.base..self.nodes.len())
            .map(|index| NodeId(index as u32))
            .filter(|id| !self.state(*id).hidden && !self.state(*id).removed)
            .map(|id| Addition {
                path: self.path(id),
                source: self.node(id).source.clone(),
                folder: self.node(id).folder,
            })
            .collect();
        Plan { entries, additions }
    }

    /// Where each entry is extracted, relative to the destination, and `None` for the ones that
    /// are not. With `ids`, only them and what they have inside, without the folders that all of
    /// them share: extracting `Plans/plan.svg` leaves `plan.svg`.
    pub fn targets(&self, ids: Option<&[NodeId]>) -> Vec<Option<String>> {
        let mut wanted = vec![ids.is_none(); self.nodes.len()];
        let mut shared: Option<Vec<NodeId>> = None;
        for id in ids.unwrap_or_default() {
            wanted[id.index()] = true;
            let folders = self.folders_above(*id);
            shared = Some(match shared {
                None => folders,
                Some(shared) => {
                    let same = shared
                        .iter()
                        .zip(&folders)
                        .take_while(|(a, b)| a == b)
                        .count();
                    folders[..same].to_vec()
                }
            });
        }
        for index in 0..self.nodes.len() {
            if let Some(parent) = self.nodes[index].parent {
                wanted[index] |= wanted[parent.index()];
            }
        }
        let skipped: usize = shared
            .unwrap_or_default()
            .iter()
            .map(|id| self.name(*id).len() + 1)
            .sum();
        self.node_of
            .iter()
            .map(|id| {
                let node = self.node(*id);
                (wanted[id.index()] && !node.blocked && !self.is_removed(*id))
                    .then(|| self.path(*id).split_off(skipped))
            })
            .collect()
    }

    /// The folders a node is inside of, the outer one first.
    fn folders_above(&self, id: NodeId) -> Vec<NodeId> {
        let mut folders = Vec::new();
        let mut above = self.node(id).parent;
        while let Some(folder) = above {
            folders.push(folder);
            above = self.node(folder).parent;
        }
        folders.reverse();
        folders
    }
}

impl Node {
    fn folder(name: String, parent: Option<NodeId>) -> Self {
        Self {
            name,
            parent,
            children: Vec::new(),
            folder: true,
            link: false,
            entry: None,
            top: false,
            source: None,
            size: 0,
            packed: None,
            modified: None,
            blocked: false,
            encrypted: false,
        }
    }

    fn of_entry(name: String, parent: Option<NodeId>, index: usize, listing: &Listing) -> Self {
        let entry = &listing.entries[index];
        Self {
            name,
            parent,
            children: Vec::new(),
            folder: entry.is_folder(),
            link: matches!(entry.kind, EntryKind::Link(_)),
            entry: Some(index),
            top: false,
            source: None,
            size: entry.size.unwrap_or_default(),
            packed: entry.packed,
            modified: entry.modified,
            blocked: false,
            encrypted: entry.encrypted,
        }
    }
}

/// A name to order and to search: in lower case and without the accents of the western languages,
/// so that `LÉEME` goes next to `leer`.
fn fold(name: &str) -> String {
    name.chars()
        .flat_map(char::to_lowercase)
        .map(|letter| match letter {
            'á' | 'à' | 'â' | 'ä' | 'ã' | 'å' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'í' | 'ì' | 'î' | 'ï' => 'i',
            'ó' | 'ò' | 'ô' | 'ö' | 'õ' => 'o',
            'ú' | 'ù' | 'û' | 'ü' => 'u',
            'ñ' => 'n',
            'ç' => 'c',
            letter => letter,
        })
        .collect()
}

/// How much of a size is saved, from 0 to 100. `None` for something empty.
pub fn saving(size: u64, packed: u64) -> Option<u8> {
    if size == 0 {
        return None;
    }
    let left = (packed as f64 / size as f64).min(1.0);
    Some(((1.0 - left) * 100.0).round() as u8)
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;
    use crate::{Entry, Format};

    fn file(path: &str, size: u64, packed: u64) -> Entry {
        Entry {
            size: Some(size),
            packed: Some(packed),
            modified: Some(size as i64),
            ..Entry::new(path, EntryKind::File)
        }
    }

    fn listing(entries: Vec<Entry>) -> Listing {
        Listing {
            format: Format::Zip,
            entries,
            archive_size: 100,
            parts: 1,
            hides_names: false,
            version: None,
            truncated: false,
        }
    }

    fn lighthouse() -> ArchiveTree {
        ArchiveTree::new(&listing(vec![
            file("Plans/plan10.svg", 100, 20),
            file("Plans/plan2.svg", 50, 50),
            Entry::new("Plans/", EntryKind::Folder),
            file("Report.odt", 300, 100),
            file("Data/deep/tide.csv", 10, 5),
            file("../../.ssh/authorized_keys", 1, 1),
        ]))
    }

    /// The rows as `  name`, with every folder open.
    fn shown(tree: &ArchiveTree) -> Vec<String> {
        let all = (0..tree.nodes.len()).map(|index| NodeId(index as u32));
        tree.rows(&all.collect(), SortOrder::default())
            .into_iter()
            .map(|row| format!("{}{}", "  ".repeat(row.depth), tree.name(row.id)))
            .collect()
    }

    fn find(tree: &ArchiveTree, path: &str) -> NodeId {
        (0..tree.nodes.len())
            .map(|index| NodeId(index as u32))
            .find(|id| tree.path(*id) == path && !tree.state(*id).hidden)
            .expect(path)
    }

    fn incoming(name: &str) -> Incoming {
        Incoming {
            name: name.to_string(),
            source: Some(PathBuf::from("/disk").join(name)),
            folder: false,
            size: 7,
            modified: Some(9),
            children: Vec::new(),
        }
    }

    #[test]
    fn folders_first_and_the_numbers_in_their_order() {
        assert_eq!(
            shown(&lighthouse()),
            [
                "Data",
                "  deep",
                "    tide.csv",
                "Plans",
                "  plan2.svg",
                "  plan10.svg",
                "../../.ssh/authorized_keys",
                "Report.odt",
            ]
        );
    }

    #[test]
    fn a_folder_adds_up_what_it_has() {
        let tree = lighthouse();
        let plans = find(&tree, "Plans");
        assert_eq!((tree.size(plans), tree.packed(plans)), (150, Some(70)));
        assert_eq!((tree.files(plans), tree.modified(plans)), (2, Some(100)));
        assert_eq!(tree.saving(plans), Some(53));
        assert_eq!(tree.count(), (5, 3));
        assert_eq!(tree.entry(plans), Some(2));
        assert!(!tree.has_one_root());
    }

    #[test]
    fn a_column_orders_inside_of_each_folder() {
        let tree = lighthouse();
        let order = SortOrder {
            column: SortColumn::Size,
            descending: true,
        };
        let names: Vec<_> = tree
            .rows(&HashSet::new(), order)
            .into_iter()
            .map(|row| tree.name(row.id).to_string())
            .collect();
        assert_eq!(
            names,
            ["Plans", "Data", "Report.odt", "../../.ssh/authorized_keys"]
        );
        let found: Vec<_> = tree
            .search(" PLAN", SortOrder::default())
            .into_iter()
            .map(|row| tree.path(row.id))
            .collect();
        assert_eq!(found, ["Plans/plan2.svg", "Plans/plan10.svg"]);
    }

    #[test]
    fn what_is_added_waits_and_can_be_undone() {
        let mut tree = lighthouse();
        let plans = find(&tree, "Plans");
        let added = tree.add(
            Some(plans),
            vec![incoming("act.pdf"), incoming("plan2.svg")],
        );
        assert_eq!(tree.tag(added[0]), Some(Tag::New));
        assert_eq!(tree.tag(added[1]), Some(Tag::Updated));
        assert_eq!(tree.size(plans), 100 + 7 + 7);
        assert_eq!(tree.packed(plans), None);
        assert_eq!(tree.changes().total(), 2);
        assert!(tree.undo());
        assert!(!tree.has_changes() && !tree.undo());
        assert!(!shown(&tree).contains(&"  act.pdf".to_string()));
    }

    #[test]
    fn a_folder_that_is_there_gets_what_it_lacks() {
        let mut tree = lighthouse();
        let folder = Incoming {
            folder: true,
            children: vec![incoming("plan2.svg"), incoming("new.svg")],
            ..incoming("Plans")
        };
        tree.add(None, vec![folder]);
        assert_eq!(tree.changes().added, 1);
        assert_eq!(tree.changes().updated, 1);
        let plan = tree.plan();
        assert_eq!(plan.additions.len(), 1);
        assert_eq!(plan.additions[0].path, "Plans/new.svg");
        assert_eq!(
            plan.entries[1],
            EntryChange::Replace {
                path: "Plans/plan2.svg".into(),
                source: "/disk/plan2.svg".into(),
            }
        );
    }

    #[test]
    fn a_folder_with_another_name_moves_what_it_has() {
        let mut tree = lighthouse();
        let plans = find(&tree, "Plans");
        assert_eq!(tree.rename(plans, "Drawings"), Ok(()));
        assert_eq!(tree.rename(plans, "Report.odt"), Err(RenameError::Taken));
        assert_eq!(tree.rename(plans, "a/b"), Err(RenameError::Invalid));
        tree.add(Some(plans), vec![incoming("new.svg")]);
        let plan = tree.plan();
        assert_eq!(
            plan.entries[0],
            EntryChange::Rename("Drawings/plan10.svg".into())
        );
        assert_eq!(plan.entries[2], EntryChange::Rename("Drawings".into()));
        assert_eq!(plan.entries[3], EntryChange::Keep);
        assert_eq!(plan.additions[0].path, "Drawings/new.svg");
        assert_eq!(tree.rename(plans, "Plans"), Ok(()));
        assert_eq!(tree.changes().renamed, 0);
    }

    #[test]
    fn what_is_removed_stays_on_screen_until_it_is_saved() {
        let mut tree = lighthouse();
        let plans = find(&tree, "Plans");
        tree.remove(&[plans]);
        assert_eq!(tree.tag(plans), Some(Tag::Removed));
        let inside = find(&tree, "Plans/plan2.svg");
        assert!(tree.is_removed(inside));
        assert_eq!(tree.changes().removed, 1);
        assert_eq!(tree.plan().entries[0], EntryChange::Remove);
        assert_eq!(tree.count(), (3, 2));
        assert_eq!(tree.targets(None)[0], None);
        // What is added goes to the closest folder that stays.
        tree.add(Some(plans), vec![incoming("new.svg")]);
        assert_eq!(tree.plan().additions[0].path, "new.svg");
        tree.restore(&[plans]);
        assert_eq!(tree.tag(plans), None);
    }

    #[test]
    fn what_was_only_added_is_simply_gone() {
        let mut tree = lighthouse();
        let folder = Incoming {
            folder: true,
            children: vec![incoming("a.txt"), incoming("b.txt")],
            ..incoming("New")
        };
        let ids = tree.add(None, vec![folder]);
        let inside = find(&tree, "New/a.txt");
        tree.remove(&[inside]);
        assert_eq!(tree.changes().total(), 1);
        assert_eq!(tree.plan().additions.len(), 2);
        tree.remove(&ids);
        assert!(!tree.has_changes());
        assert!(tree.plan().additions.is_empty());
    }

    #[test]
    fn a_new_folder_finds_a_free_name() {
        let mut tree = lighthouse();
        let first = tree.new_folder(None, "New folder");
        let second = tree.new_folder(None, "New folder");
        assert_eq!(tree.name(first), "New folder");
        assert_eq!(tree.name(second), "New folder (2)");
        let inside = tree.new_folder(Some(first), "New folder");
        assert_eq!(tree.path(inside), "New folder/New folder");
        tree.discard();
        assert!(!tree.has_changes());
    }

    #[test]
    fn only_what_is_selected_is_extracted_from_where_it_is() {
        let tree = lighthouse();
        let targets = |paths: &[&str]| -> Vec<String> {
            let ids: Vec<_> = paths.iter().map(|path| find(&tree, path)).collect();
            tree.targets(Some(&ids)).into_iter().flatten().collect()
        };
        assert_eq!(targets(&["Plans/plan2.svg"]), ["plan2.svg"]);
        assert_eq!(
            targets(&["Plans"]),
            ["Plans/plan10.svg", "Plans/plan2.svg", "Plans"]
        );
        assert_eq!(
            targets(&["Plans/plan2.svg", "Data/deep/tide.csv"]),
            ["Plans/plan2.svg", "Data/deep/tide.csv"]
        );
        // The one that climbs is never there.
        assert_eq!(tree.targets(None).into_iter().flatten().count(), 5);
        assert_eq!(targets(&["../../.ssh/authorized_keys"]), [""; 0]);
    }

    #[test]
    fn a_hostile_depth_is_not_a_problem() {
        let deep = "a/".repeat(20_000) + "file";
        let mut tree = ArchiveTree::new(&listing(vec![file(&deep, 5, 5)]));
        assert_eq!(tree.size(NodeId(0)), 5);
        assert_eq!(shown(&tree).len(), 20_001);
        assert!(tree.has_one_root());
        tree.remove(&[NodeId(0)]);
        assert_eq!(tree.plan().entries, [EntryChange::Remove]);
    }

    #[test]
    fn the_accents_and_the_case_do_not_count() {
        let entries = ["Zeta", "LÉEME.md", "leer", "Ácido"].map(|name| file(name, 1, 1));
        let tree = ArchiveTree::new(&listing(entries.into()));
        assert_eq!(shown(&tree), ["Ácido", "LÉEME.md", "leer", "Zeta"]);
        assert_eq!(tree.search("leeme", SortOrder::default()).len(), 1);
    }

    #[test]
    fn the_saving_is_a_percentage() {
        assert_eq!(saving(100, 25), Some(75));
        assert_eq!(saving(100, 130), Some(0));
        assert_eq!(saving(0, 0), None);
    }
}
