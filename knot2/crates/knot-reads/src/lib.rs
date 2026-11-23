mod dto;
mod error;
mod find;

pub use dto::{
    AnnotatedTag, BranchInfo, BranchTip, Commit, CommitChangeId, CommitOid, CommitRange, EntryKind,
    Identity, LastCommit, LogLimit, LogSkip, MAX_TREE_DEPTH, PatchRange, PathEntry, Peeled,
    SizedEntry, Submodule, TagInfo, Tree, TreeEntry, TreeOid, map_kind,
};
pub use error::ReadsError;
pub use find::{StorageObjects, object_kind, object_type};

use std::collections::BinaryHeap;
use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::ops::ControlFlow;
use std::sync::{Arc, OnceLock};
use std::time::Instant;

use gix_commitgraph::{BloomFilterSettings, bloom::BloomKey};
use gix_object::Find;
use gix_object::bstr::ByteSlice;
use knot_storage::{ObjectStore, ObjectType};
use knot_types::{ChangedFiles, ChangedFilesBudget, Listing, Oid, RepoPath, TagName, UnixSeconds};

use crate::dto::{MAX_TAG_DEPTH, identity, parse_gitmodules, subject_line};

pub type GraphLoader = Arc<dyn Fn() -> Option<gix_commitgraph::Graph> + Send + Sync>;

struct PendingName<'a> {
    name: &'a str,
    filter_keys: Vec<BloomKey>,
}

impl<'a> PendingName<'a> {
    fn in_dir(
        name: &'a str,
        dir: Option<&RepoPath>,
        settings: Option<BloomFilterSettings>,
    ) -> Self {
        Self {
            name,
            filter_keys: settings
                .map(|settings| {
                    let path = dir
                        .map(|dir| format!("{dir}/{name}"))
                        .unwrap_or_else(|| name.to_string());
                    BloomKey::from_path_with_prefixes(path.as_bytes().as_bstr(), settings)
                })
                .unwrap_or_default(),
        }
    }

    fn definitely_unchanged_in(&self, filter: &[u8]) -> bool {
        self.filter_keys
            .iter()
            .any(|key| key.contains(filter) == Some(false))
    }
}

struct KeptParent {
    id: CommitOid,
    dir_tree: Option<TreeOid>,
    bytes_loaded: bool,
}
const MASK_BITS: usize = u64::BITS as usize;

#[derive(Clone)]
struct PendingMask {
    words: Vec<u64>,
}

impl PendingMask {
    fn full(len: usize) -> Self {
        let (whole, part) = (len / MASK_BITS, len % MASK_BITS);
        Self {
            words: std::iter::repeat_n(u64::MAX, whole)
                .chain((part > 0).then(|| (1 << part) - 1))
                .collect(),
        }
    }

    fn is_empty(&self) -> bool {
        self.words.iter().all(|word| *word == 0)
    }

    fn contains(&self, index: usize) -> bool {
        self.words[index / MASK_BITS] >> (index % MASK_BITS) & 1 == 1
    }

    fn clear(&mut self, index: usize) {
        self.words[index / MASK_BITS] &= !(1 << (index % MASK_BITS));
    }

    fn and(&self, other: &Self) -> Self {
        self.zip_with(other, |left, right| left & right)
    }

    fn without(&self, other: &Self) -> Self {
        self.zip_with(other, |left, right| left & !right)
    }

    fn or_assign(&mut self, other: &Self) {
        self.words
            .iter_mut()
            .zip(&other.words)
            .for_each(|(word, other)| *word |= *other);
    }

    fn zip_with(&self, other: &Self, join: impl Fn(u64, u64) -> u64) -> Self {
        Self {
            words: self
                .words
                .iter()
                .zip(&other.words)
                .map(|(left, right)| join(*left, *right))
                .collect(),
        }
    }
}

#[derive(PartialEq, Eq, PartialOrd, Ord)]
struct Located {
    root: TreeOid,
    parents: Vec<CommitOid>,
    stamp: UnixSeconds,
}

#[derive(PartialEq, Eq, PartialOrd, Ord)]
struct Queued {
    stamp: UnixSeconds,
    commit: CommitOid,
    located: Located,
}

struct Walk<'a> {
    pending: Vec<PendingName<'a>>,
    remaining: PendingMask,
    live: HashMap<CommitOid, PendingMask>,
    queue: BinaryHeap<Queued>,
    dir: Option<&'a RepoPath>,
    kept: Option<KeptParent>,
    dir_key: Option<BloomKey>,
    attributed: HashMap<String, LastCommit>,
}

struct ParentScan {
    unresolved: PendingMask,
    here: Option<TreeOid>,
    here_loaded: bool,
    last: Option<Compared>,
}

struct Compared {
    parent: CommitOid,
    dir_tree: Option<TreeOid>,
    read: bool,
    same: PendingMask,
}

#[derive(Default)]
struct Trees {
    here: Vec<u8>,
    parent: Vec<u8>,
}

enum Stopped {
    Settled(ParentScan),
    Failed(ReadsError),
}

pub struct Reads {
    objects: StorageObjects,
    graph_loader: Option<GraphLoader>,
    shallow: Result<Box<[gix_hash::ObjectId]>, ReadsError>,
    graph: OnceLock<Option<gix_commitgraph::Graph>>,
}

impl Reads {
    pub fn new(objects: Arc<dyn ObjectStore>) -> Self {
        Self {
            objects: StorageObjects::new(objects),
            graph_loader: None,
            shallow: Ok(Vec::new().into_boxed_slice()),
            graph: OnceLock::new(),
        }
    }

    pub fn with_graph_loader(mut self, loader: Option<GraphLoader>) -> Self {
        self.graph_loader = loader;
        self
    }

    pub fn with_shallow(mut self, shallow: Result<Arc<[Oid]>, ReadsError>) -> Self {
        self.shallow = shallow.map(|set| {
            let mut raw: Vec<gix_hash::ObjectId> = set.iter().map(|oid| oid.object_id()).collect();
            raw.sort_unstable();
            raw.into_boxed_slice()
        });
        self
    }

    fn graph_cached(&self) -> Option<&gix_commitgraph::Graph> {
        self.graph
            .get_or_init(|| self.graph_loader.as_ref().and_then(|load| load()))
            .as_ref()
    }

    fn in_graph(&self, oid: Oid) -> bool {
        self.graph_cached()
            .is_some_and(|graph| graph.commit_by_id(oid.object_id()).is_some())
    }

    fn is_grafted(&self, oid: CommitOid) -> bool {
        matches!(&self.shallow, Ok(shallow) if shallow.binary_search(&oid.object_id()).is_ok())
    }

    fn skips_to(
        &self,
        oid: CommitOid,
        mask: &PendingMask,
        walk: &mut Walk<'_>,
    ) -> Option<CommitOid> {
        if self.is_grafted(oid) {
            return None;
        }
        let graph = self.graph_cached()?;
        let commit = graph.commit_by_id(oid.object_id())?;
        let filter = commit.bloom_filter()?;
        let target = CommitOid(Oid::from(
            graph.commit_at(commit.parent1().ok()??).id().to_owned(),
        ));
        let unchanged = walk
            .pending
            .iter()
            .enumerate()
            .filter(|(index, _)| mask.contains(*index))
            .all(|(_, pending)| pending.definitely_unchanged_in(filter));
        if !unchanged {
            return None;
        }
        let dir_untouched = || {
            walk.dir_key
                .as_ref()
                .is_some_and(|key| key.contains(filter) == Some(false))
        };
        walk.kept = walk
            .kept
            .take()
            .filter(|kept| kept.id == oid)
            .filter(|_| dir_untouched())
            .map(|kept| KeptParent { id: target, ..kept });
        Some(target)
    }

    fn enqueue(&self, commit: CommitOid, buffer: &mut Vec<u8>) -> Result<Queued, ReadsError> {
        let located = self.locate(commit, buffer)?;
        Ok(Queued {
            stamp: located.stamp,
            commit,
            located,
        })
    }

    fn decode_located(&self, oid: CommitOid, buffer: &mut Vec<u8>) -> Result<Located, ReadsError> {
        let commit = self.decoded_commit(oid, buffer)?;
        Ok(Located {
            root: TreeOid(hex_oid(commit.tree)?),
            parents: commit
                .parents
                .iter()
                .copied()
                .map(|raw| hex_oid(raw).map(CommitOid))
                .collect::<Result<Vec<_>, _>>()?,
            stamp: signed_time(commit.committer())?,
        })
    }

    fn require_data<'a>(
        &self,
        oid: Oid,
        buffer: &'a mut Vec<u8>,
    ) -> Result<gix_object::Data<'a>, ReadsError> {
        self.objects
            .data(&oid, buffer)?
            .ok_or(ReadsError::ObjectNotFound(oid))
    }

    fn require_kind<'a>(
        &self,
        oid: Oid,
        expected: ObjectType,
        buffer: &'a mut Vec<u8>,
    ) -> Result<&'a [u8], ReadsError> {
        let data = self.require_data(oid, buffer)?;
        if object_type(data.kind) != expected {
            return Err(ReadsError::ObjectType {
                oid,
                expected,
                actual: object_type(data.kind),
            });
        }
        Ok(data.data)
    }

    pub fn read_blob(&self, oid: Oid) -> Result<Vec<u8>, ReadsError> {
        let mut buffer = Vec::new();
        self.require_kind(oid, ObjectType::Blob, &mut buffer)?;
        Ok(buffer)
    }

    fn decoded_commit<'a>(
        &self,
        oid: CommitOid,
        buffer: &'a mut Vec<u8>,
    ) -> Result<gix_object::CommitRef<'a>, ReadsError> {
        parse_commit(gix_object::Data {
            kind: gix_object::Kind::Commit,
            data: self.require_kind(oid.oid(), ObjectType::Commit, buffer)?,
            object_hash: oid.object_id().kind(),
        })
    }

    pub fn find_commit(&self, oid: CommitOid) -> Result<Commit, ReadsError> {
        let mut buffer = Vec::new();
        let commit = self.decoded_commit(oid, &mut buffer)?;
        Self::commit_dto(oid, commit)
    }

    fn commit_dto(oid: CommitOid, commit: gix_object::CommitRef<'_>) -> Result<Commit, ReadsError> {
        let (mut pgp_signature, mut merge_tag) = (None, None);
        let extra_headers = commit
            .extra_headers
            .iter()
            .filter_map(|(name, value)| match name.as_bytes() {
                b"gpgsig" => {
                    pgp_signature = Some(value.to_string());
                    None
                }
                b"mergetag" => {
                    merge_tag = Some(value.to_string());
                    None
                }
                other => Some((String::from_utf8_lossy(other).into_owned(), value.to_vec())),
            })
            .collect();
        Ok(Commit {
            id: oid,
            tree: hex_oid(commit.tree).map(TreeOid)?,
            parents: commit
                .parents
                .iter()
                .map(|parent| hex_oid(parent).map(CommitOid))
                .collect::<Result<Vec<_>, _>>()?,
            author: identity(
                commit
                    .author()
                    .map_err(|error| ReadsError::Decode(error.to_string()))?,
            )?,
            committer: identity(
                commit
                    .committer()
                    .map_err(|error| ReadsError::Decode(error.to_string()))?,
            )?,
            message: commit.message.to_string(),
            pgp_signature,
            merge_tag,
            extra_headers,
        })
    }

    fn decode_tree<'a>(
        &self,
        tree: TreeOid,
        buffer: &'a mut Vec<u8>,
    ) -> Result<gix_object::TreeRef<'a>, ReadsError> {
        gix_object::TreeRef::from_bytes(
            self.require_kind(tree.oid(), ObjectType::Tree, buffer)?,
            tree.object_id().kind(),
        )
        .map_err(|error| ReadsError::Decode(error.to_string()))
    }

    fn map_tree_entries<T>(
        &self,
        tree: TreeOid,
        of: impl Fn(&gix_object::tree::EntryRef<'_>) -> Result<T, ReadsError>,
    ) -> Result<Vec<T>, ReadsError> {
        let mut buffer = Vec::new();
        self.decode_tree(tree, &mut buffer)?
            .entries
            .iter()
            .map(of)
            .collect()
    }

    pub fn find_tree(&self, oid: TreeOid) -> Result<Tree, ReadsError> {
        self.map_tree_entries(oid, |entry| {
            Ok(TreeEntry {
                name: entry.filename.to_string(),
                oid: Oid::from(entry.oid.to_owned()),
                kind: map_kind(entry.mode.kind()),
            })
        })
        .map(|entries| Tree { entries })
    }

    pub fn commit_tree(&self, commit: CommitOid) -> Result<TreeOid, ReadsError> {
        if let Some(graph) = self.graph_cached()
            && let Some(node) = graph.commit_by_id(commit.object_id())
        {
            return Ok(TreeOid(Oid::from(node.root_tree_id().to_owned())));
        }
        let mut buffer = Vec::new();
        let commit = self.decoded_commit(commit, &mut buffer)?;
        Ok(TreeOid(hex_oid(commit.tree)?))
    }

    pub fn peel(&self, oid: Oid, tags: &mut Vec<Oid>) -> Result<Peeled, ReadsError> {
        let mut buffer = Vec::new();
        self.peel_at(oid, tags, MAX_TAG_DEPTH, &mut buffer)
    }

    fn peel_at(
        &self,
        oid: Oid,
        tags: &mut Vec<Oid>,
        depth: usize,
        buffer: &mut Vec<u8>,
    ) -> Result<Peeled, ReadsError> {
        if depth == 0 {
            return Err(ReadsError::DepthExceeded("annotated tag chain"));
        }
        if self.in_graph(oid) {
            return Ok(Peeled::Commit(CommitOid(oid)));
        }
        let data = self.require_data(oid, buffer)?;
        match data.kind {
            gix_object::Kind::Commit => Ok(Peeled::Commit(CommitOid(oid))),
            gix_object::Kind::Tree => Ok(Peeled::Tree(TreeOid(oid))),
            gix_object::Kind::Blob => Ok(Peeled::Blob(oid)),
            gix_object::Kind::Tag => {
                tags.push(oid);
                let target = parse_tag(data)?.target();
                self.peel_at(Oid::from(target), tags, depth - 1, buffer)
            }
        }
    }

    pub fn peel_to_commit(&self, oid: Oid) -> Result<CommitOid, ReadsError> {
        match self.peel(oid, &mut Vec::new())? {
            Peeled::Commit(commit) => Ok(commit),
            Peeled::Tree(_) => Err(ReadsError::ObjectType {
                oid,
                expected: ObjectType::Commit,
                actual: ObjectType::Tree,
            }),
            Peeled::Blob(_) => Err(ReadsError::ObjectType {
                oid,
                expected: ObjectType::Commit,
                actual: ObjectType::Blob,
            }),
        }
    }

    pub fn peel_to_tree(&self, oid: Oid) -> Result<TreeOid, ReadsError> {
        let mut buffer = Vec::new();
        self.tree_at(oid, MAX_TAG_DEPTH, &mut buffer)
    }

    fn tree_at(&self, oid: Oid, depth: usize, buffer: &mut Vec<u8>) -> Result<TreeOid, ReadsError> {
        if depth == 0 {
            return Err(ReadsError::DepthExceeded("annotated tag chain"));
        }
        let data = self.require_data(oid, buffer)?;
        match data.kind {
            gix_object::Kind::Tree => Ok(TreeOid(oid)),
            gix_object::Kind::Commit => Ok(TreeOid(hex_oid(parse_commit(data)?.tree)?)),
            gix_object::Kind::Tag => {
                let target = parse_tag(data)?.target();
                self.tree_at(Oid::from(target), depth - 1, buffer)
            }
            gix_object::Kind::Blob => Err(ReadsError::ObjectType {
                oid,
                expected: ObjectType::Tree,
                actual: ObjectType::Blob,
            }),
        }
    }

    pub fn peeled_target(&self, oid: Oid) -> Result<Option<Oid>, ReadsError> {
        if self.in_graph(oid) {
            return Ok(None);
        }
        let mut buffer = Vec::new();
        let data = self.require_data(oid, &mut buffer)?;
        match data.kind {
            gix_object::Kind::Tag => {
                let target = Oid::from(parse_tag(data)?.target());
                let peeled =
                    match self.peel_at(target, &mut Vec::new(), MAX_TAG_DEPTH - 1, &mut buffer)? {
                        Peeled::Commit(id) => id.oid(),
                        Peeled::Tree(id) => id.oid(),
                        Peeled::Blob(id) => id,
                    };
                Ok(Some(peeled))
            }
            _ => Ok(None),
        }
    }

    fn commits_from(
        &self,
        start: CommitOid,
        hidden: Option<CommitOid>,
    ) -> Result<impl Iterator<Item = Result<CommitOid, ReadsError>> + '_, ReadsError> {
        let hidden = hidden
            .filter(|oid| matches!(self.objects.header(&oid.oid()), Ok(Some(_))))
            .map(|oid| oid.object_id());
        let tips = [start.object_id()];
        let shallow = match &self.shallow {
            Ok(set) => set,
            Err(error) => return Err(error.clone()),
        };
        let grafting = !shallow.is_empty();
        let mut grafted_parents_to_skip = Vec::new();
        let mut buffer = Vec::new();
        let revs = gix_traverse::commit::Simple::filtered(tips, &self.objects, move |id| {
            if !grafting {
                return true;
            }
            let id = id.to_owned();
            if let Ok(index) = grafted_parents_to_skip.binary_search(&id) {
                grafted_parents_to_skip.remove(index);
                return false;
            }
            if shallow.binary_search(&id).is_ok() {
                buffer.clear();
                if let Ok(Some(data)) = Find::try_find(&self.objects, &id, &mut buffer)
                    && data.kind == gix_object::Kind::Commit
                    && let Ok(commit) = parse_commit(data)
                {
                    grafted_parents_to_skip.extend(
                        commit
                            .parents
                            .iter()
                            .filter_map(|parent| gix_hash::ObjectId::from_hex(parent).ok()),
                    );
                    grafted_parents_to_skip.sort();
                }
            }
            true
        })
        .sorting(gix_traverse::commit::simple::Sorting::ByCommitTime(
            gix_traverse::commit::simple::CommitTimeOrder::NewestFirst,
        ))
        .map_err(|error| ReadsError::RevList(error.to_string()))?;
        let revs = match hidden {
            Some(hidden) => revs
                .hide([hidden])
                .map_err(|error| ReadsError::RevList(error.to_string()))?,
            None => revs,
        };
        let revs = match &self.graph_loader {
            Some(load) => revs.commit_graph(load()),
            None => revs,
        };
        Ok(revs.map(|info| {
            info.map(|info| CommitOid(Oid::from(info.id)))
                .map_err(|error| ReadsError::RevList(error.to_string()))
        }))
    }

    pub fn commits_between(
        &self,
        base: CommitOid,
        head: CommitOid,
        limit: LogLimit,
    ) -> Result<Vec<CommitOid>, ReadsError> {
        self.commits_from(head, Some(base))?
            .take(limit.get())
            .collect()
    }

    pub fn log_window(
        &self,
        start: CommitOid,
        skip: LogSkip,
        limit: LogLimit,
    ) -> Result<(Vec<Commit>, usize), ReadsError> {
        self.commits_from(start, None)?.enumerate().try_fold(
            (Vec::new(), 0usize),
            |(mut window, _), (index, oid)| {
                let oid = oid?;
                if index >= skip.get() && window.len() < limit.get() {
                    window.push(self.find_commit(oid)?);
                }
                Ok((window, index + 1))
            },
        )
    }

    pub fn log_window_bounded(
        &self,
        start: CommitOid,
        skip: LogSkip,
        limit: LogLimit,
    ) -> Result<Vec<Commit>, ReadsError> {
        self.commits_from(start, None)?
            .skip(skip.get())
            .take(limit.get())
            .map(|oid| oid.and_then(|oid| self.find_commit(oid)))
            .collect()
    }

    pub fn log_past_bounded(
        &self,
        start: CommitOid,
        past: CommitOid,
        limit: LogLimit,
    ) -> Result<Option<Vec<Commit>>, ReadsError> {
        let mut found = false;
        let mut window = Vec::new();
        for oid in self.commits_from(start, None)? {
            let oid = oid?;
            if found {
                if window.len() < limit.get() {
                    window.push(self.find_commit(oid)?);
                } else {
                    break;
                }
            } else if oid == past {
                found = true;
            }
        }
        Ok(found.then_some(window))
    }

    pub fn merge_base(
        &self,
        one: CommitOid,
        two: CommitOid,
    ) -> Result<Option<CommitOid>, ReadsError> {
        let mut graph: gix_revision::Graph<
            '_,
            '_,
            gix_revision::graph::Commit<gix_revision::merge_base::Flags>,
        > = gix_revision::Graph::new(&self.objects, self.graph_cached());
        match gix_revision::merge_base(one.object_id(), &[two.object_id()], &mut graph) {
            Ok(bases) => Ok(bases.map(|bases| CommitOid(Oid::from(*bases.first())))),
            Err(error) => Err(ReadsError::RevList(error.to_string())),
        }
    }

    pub fn reachable_from_public(
        &self,
        tips: &[Oid],
        target: CommitOid,
    ) -> Result<bool, ReadsError> {
        let tips: Vec<CommitOid> = tips
            .iter()
            // skip any broken refs
            .filter_map(|tip| self.peel_to_commit(*tip).ok())
            .collect();
        if tips.contains(&target) {
            return Ok(true);
        }
        let mut graph: gix_revision::Graph<
            '_,
            '_,
            gix_revision::graph::Commit<gix_revision::merge_base::Flags>,
        > = gix_revision::Graph::new(&self.objects, self.graph_cached());
        tips.iter().try_fold(false, |found, tip| {
            Ok(found
                // Traverse graph, but shouldn't be too hard on CPU
                // because `commit_graph_if_enabled` isn't directly
                // on the object db.
                || match gix_revision::merge_base(
                    target.object_id(),
                    &[tip.object_id()],
                    &mut graph,
                ) {
                    Ok(bases) => bases
                        .is_some_and(|bases| *bases.first() == target.object_id()),
                    Err(error) => return Err(ReadsError::RevList(error.to_string())),
                })
        })
    }

    pub fn branch_tip(&self, target: Oid) -> Result<BranchTip, ReadsError> {
        let mut buffer = Vec::new();
        let data = self.require_data(target, &mut buffer)?;
        match data.kind {
            gix_object::Kind::Commit => {
                let commit = Self::commit_dto(CommitOid(target), parse_commit(data)?)?;
                Ok(BranchTip::Commit(Box::new(commit)))
            }
            gix_object::Kind::Tag => {
                let tag = parse_tag(data)?;
                let (_, created_at) = tag_identity(&tag)?;
                Ok(BranchTip::Opaque {
                    id: target,
                    message: tag.message.to_string(),
                    created_at,
                })
            }
            _ => Ok(BranchTip::Opaque {
                id: target,
                message: String::new(),
                created_at: UnixSeconds::new(0),
            }),
        }
    }

    pub fn tag_info(&self, name: TagName, target: Oid) -> Result<TagInfo, ReadsError> {
        let mut buffer = Vec::new();
        let data = self.require_data(target, &mut buffer)?;
        match data.kind {
            gix_object::Kind::Tag => {
                let tag = parse_tag(data)?;
                let (tagger, created_at) = tag_identity(&tag)?;
                Ok(TagInfo {
                    name,
                    id: target,
                    created_at,
                    message: tag.message.to_string(),
                    annotated: Some(AnnotatedTag {
                        tagger,
                        pgp_signature: tag.pgp_signature.map(|signature| signature.to_string()),
                        target: Oid::from(tag.target()),
                    }),
                })
            }
            gix_object::Kind::Commit => {
                let commit = Self::commit_dto(CommitOid(target), parse_commit(data)?)?;
                Ok(TagInfo {
                    name,
                    id: target,
                    created_at: commit.committer.time,
                    message: commit.message,
                    annotated: None,
                })
            }
            _ => Ok(TagInfo {
                name,
                id: target,
                created_at: UnixSeconds::new(0),
                message: String::new(),
                annotated: None,
            }),
        }
    }

    pub fn entry_at(
        &self,
        commit: CommitOid,
        path: &RepoPath,
    ) -> Result<Option<PathEntry>, ReadsError> {
        let root = self.commit_tree(commit)?;
        self.entry_at_root(root, path)
    }

    fn entry_at_root(
        &self,
        root: TreeOid,
        path: &RepoPath,
    ) -> Result<Option<PathEntry>, ReadsError> {
        let mut current = root;
        let mut components = path.as_str().split('/').peekable();
        let mut scratch = Vec::new();
        while let Some(component) = components.next() {
            let tree = self.decode_tree(current, &mut scratch)?;
            let found = tree
                .entries
                .iter()
                .find(|entry| entry.filename.as_bstr() == component.as_bytes().as_bstr())
                .map(|entry| (Oid::from(entry.oid.to_owned()), entry.mode.kind()));
            scratch.clear();
            let Some((oid, kind)) = found else {
                return Ok(None);
            };
            if components.peek().is_some() {
                if kind != gix_object::tree::EntryKind::Tree {
                    return Ok(None);
                }
                current = TreeOid(oid);
            } else {
                return Ok(Some(PathEntry {
                    oid,
                    kind: map_kind(kind),
                }));
            }
        }
        Ok(None)
    }

    fn dir_tree_from_root(
        &self,
        root: TreeOid,
        dir: Option<&RepoPath>,
    ) -> Result<Option<TreeOid>, ReadsError> {
        let Some(dir) = dir else {
            return Ok(Some(root));
        };
        let Some(entry) = self.entry_at_root(root, dir)? else {
            return Ok(None);
        };
        Ok(entry.tree())
    }

    pub fn tree_entries(&self, tree: TreeOid) -> Result<Vec<SizedEntry>, ReadsError> {
        self.map_tree_entries(tree, |entry| {
            let oid = Oid::from(entry.oid.to_owned());
            let kind = map_kind(entry.mode.kind());
            let size = match kind {
                EntryKind::Blob | EntryKind::BlobExecutable | EntryKind::Link => self
                    .objects
                    .header(&oid)?
                    .map(|header| header.size)
                    .unwrap_or(0),
                EntryKind::Tree | EntryKind::Commit => 0,
            };
            Ok(SizedEntry {
                name: entry.filename.to_string(),
                oid,
                kind,
                size,
            })
        })
    }

    pub fn tree_entries_at(
        &self,
        commit: CommitOid,
        path: Option<&RepoPath>,
    ) -> Result<Option<Vec<SizedEntry>>, ReadsError> {
        let Some(path) = path else {
            let root = self.commit_tree(commit)?;
            return self.tree_entries(root).map(Some);
        };
        match self.entry_at(commit, path)? {
            None => Ok(None),
            Some(entry) => match entry.tree() {
                Some(tree) => self.tree_entries(tree).map(Some),
                None => match entry.kind {
                    EntryKind::Commit => Ok(None),
                    _ => Ok(Some(Vec::new())),
                },
            },
        }
    }

    pub fn last_commits(
        &self,
        start: CommitOid,
        dir: Option<&RepoPath>,
        names: &[String],
        deadline: Option<Instant>,
    ) -> Result<HashMap<String, LastCommit>, ReadsError> {
        let settings = self
            .graph_cached()
            .and_then(gix_commitgraph::Graph::bloom_filter_settings);
        let mut pending = names
            .iter()
            .map(String::as_str)
            .map(|name| PendingName::in_dir(name, dir, settings))
            .collect::<Vec<_>>();
        pending.sort_unstable_by(|left, right| left.name.cmp(right.name));
        pending.dedup_by(|left, right| left.name == right.name);
        let everything = PendingMask::full(pending.len());
        let mut walk = Walk {
            dir_key: settings.zip(dir).map(|(settings, dir)| {
                BloomKey::from_path(dir.as_str().as_bytes().as_bstr(), settings)
            }),
            dir,
            live: HashMap::from([(start, everything.clone())]),
            queue: BinaryHeap::new(),
            remaining: everything,
            pending,
            kept: None,
            attributed: HashMap::new(),
        };
        let (mut buffer, mut trees) = (Vec::new(), Trees::default());
        walk.queue.push(self.enqueue(start, &mut buffer)?);
        let flow = std::iter::from_fn(|| {
            let next = walk.queue.pop()?;
            Some(self.last_commit_step(next, deadline, &mut walk, &mut buffer, &mut trees))
        })
        .try_for_each(|step| match step {
            Ok(true) => ControlFlow::Continue(()),
            Ok(false) => ControlFlow::Break(None),
            Err(error) => ControlFlow::Break(Some(error)),
        });
        match flow {
            ControlFlow::Break(Some(error)) => Err(error),
            _ => Ok(walk.attributed),
        }
    }

    fn last_commit_step(
        &self,
        next: Queued,
        deadline: Option<Instant>,
        walk: &mut Walk<'_>,
        buffer: &mut Vec<u8>,
        trees: &mut Trees,
    ) -> Result<bool, ReadsError> {
        if walk.remaining.is_empty() || deadline.is_some_and(|deadline| Instant::now() >= deadline)
        {
            return Ok(false);
        }
        let Queued {
            commit: oid,
            located,
            ..
        } = next;
        let live = walk.live.remove(&oid).map(|mask| mask.and(&walk.remaining));
        let Some(mask) = live.filter(|mask| !mask.is_empty()) else {
            return Ok(true);
        };
        if let Some(target) = self.skips_to(oid, &mask, walk) {
            follow(&mut walk.live, &mut walk.queue, target, mask, |parent| {
                self.enqueue(parent, buffer)
            })?;
            return Ok(true);
        }
        self.visit(oid, located, mask, walk, trees, buffer)
    }

    fn locate(&self, oid: CommitOid, buffer: &mut Vec<u8>) -> Result<Located, ReadsError> {
        self.graph_cached()
            .and_then(|graph| {
                let node = graph.commit_by_id(oid.object_id())?;
                let root = TreeOid(Oid::from(node.root_tree_id().to_owned()));
                let parents = node
                    .iter_parents()
                    .map(|position| {
                        position.map(|position| {
                            CommitOid(Oid::from(graph.commit_at(position).id().to_owned()))
                        })
                    })
                    .collect::<Result<Vec<_>, _>>()
                    .ok()?;
                Some(Located {
                    root,
                    parents,
                    stamp: UnixSeconds::new(node.committer_timestamp() as i64),
                })
            })
            .map_or_else(|| self.decode_located(oid, buffer), Ok)
    }

    fn visit(
        &self,
        oid: CommitOid,
        located: Located,
        mask: PendingMask,
        walk: &mut Walk<'_>,
        trees: &mut Trees,
        buffer: &mut Vec<u8>,
    ) -> Result<bool, ReadsError> {
        let Located { root, parents, .. } = located;
        let dir = walk.dir;
        let (here, here_loaded) = match walk.kept.take().filter(|kept| kept.id == oid) {
            Some(KeptParent {
                dir_tree,
                bytes_loaded,
                ..
            }) => (dir_tree, bytes_loaded),
            None => (self.dir_tree_from_root(root, dir)?, false),
        };
        let grafted = self.is_grafted(oid);
        let Walk {
            pending,
            live,
            queue,
            remaining,
            attributed,
            ..
        } = &mut *walk;
        let kind = oid.object_id().kind();
        let scan = ParentScan {
            unresolved: mask,
            here,
            here_loaded,
            last: None,
        };
        let scanned =
            parents
                .iter()
                .filter(|_| !grafted)
                .copied()
                .try_fold(scan, |scan, parent| {
                    let compared = match self
                        .compare_against_parent(parent, dir, kind, pending, &scan, trees)
                    {
                        Ok(compared) => compared,
                        Err(error) => return ControlFlow::Break(Stopped::Failed(error)),
                    };
                    let followed = follow(
                        live,
                        queue,
                        compared.parent,
                        scan.unresolved.and(&compared.same),
                        |parent| self.enqueue(parent, buffer),
                    );
                    if let Err(error) = followed {
                        return ControlFlow::Break(Stopped::Failed(error));
                    }
                    let next = ParentScan {
                        unresolved: scan.unresolved.without(&compared.same),
                        here,
                        here_loaded: scan.here_loaded || compared.read,
                        last: Some(compared),
                    };
                    if next.unresolved.is_empty() {
                        ControlFlow::Break(Stopped::Settled(next))
                    } else {
                        ControlFlow::Continue(next)
                    }
                });
        let scan = match scanned {
            ControlFlow::Continue(scan) => {
                let commit = self.decoded_commit(oid, buffer)?;
                attribute(
                    oid,
                    &commit,
                    &scan.unresolved,
                    pending,
                    remaining,
                    attributed,
                )?;
                scan
            }
            ControlFlow::Break(Stopped::Settled(scan)) => scan,
            ControlFlow::Break(Stopped::Failed(error)) => return Err(error),
        };
        if scan.last.as_ref().is_some_and(|compared| compared.read) {
            std::mem::swap(&mut trees.here, &mut trees.parent);
        }
        walk.kept = scan.last.map(|compared| KeptParent {
            id: compared.parent,
            dir_tree: compared.dir_tree,
            bytes_loaded: compared.read || scan.here_loaded,
        });
        Ok(true)
    }

    fn compare_against_parent(
        &self,
        parent: CommitOid,
        dir: Option<&RepoPath>,
        kind: gix_hash::Kind,
        pending: &[PendingName<'_>],
        scan: &ParentScan,
        trees: &mut Trees,
    ) -> Result<Compared, ReadsError> {
        let dir_tree = self.dir_tree_from_root(self.commit_tree(parent)?, dir)?;
        let read = dir_tree != scan.here;
        let same = if read {
            if !scan.here_loaded {
                self.load_tree(scan.here, &mut trees.here)?;
            }
            self.load_tree(dir_tree, &mut trees.parent)?;
            scan.unresolved.without(&changed_entries(
                &trees.here,
                &trees.parent,
                kind,
                pending,
                &scan.unresolved,
            )?)
        } else {
            scan.unresolved.clone()
        };
        Ok(Compared {
            parent,
            dir_tree,
            read,
            same,
        })
    }
    fn load_tree(&self, tree: Option<TreeOid>, buffer: &mut Vec<u8>) -> Result<(), ReadsError> {
        buffer.clear();
        tree.map(|tree| self.require_kind(tree.oid(), ObjectType::Tree, buffer))
            .transpose()
            .map(drop)
    }

    pub fn submodules(&self, commit: CommitOid) -> Result<Vec<Submodule>, ReadsError> {
        let gitmodules = RepoPath::new(".gitmodules").expect("literal path is well-formed");
        let Some(entry) = self.entry_at(commit, &gitmodules)? else {
            return Ok(Vec::new());
        };
        if !entry.kind.is_file() {
            return Ok(Vec::new());
        }
        let raw = self.read_blob(entry.oid)?;
        Ok(parse_gitmodules(String::from_utf8_lossy(&raw).as_ref()))
    }

    pub fn changed_paths(&self, range: PatchRange) -> Result<ChangedFiles, ReadsError> {
        let kind = range.head.object_id().kind();
        let mut new_buffer = Vec::new();
        let new_tree = self.commit_tree(range.head)?;
        self.require_kind(new_tree.oid(), ObjectType::Tree, &mut new_buffer)?;
        let mut old_buffer = Vec::new();
        if let Some(base) = range.base {
            let old_tree = self.commit_tree(base)?;
            self.require_kind(old_tree.oid(), ObjectType::Tree, &mut old_buffer)?;
        }
        let lhs = gix_object::TreeRefIter::from_bytes(&old_buffer, kind);
        let rhs = gix_object::TreeRefIter::from_bytes(&new_buffer, kind);
        let mut budget = ChangedFilesBudget::new();
        let mut delegate = ChangedPathsCollector {
            recorder: gix_diff::tree::Recorder::default(),
            budget: &mut budget,
        };
        let tree_diff = gix_diff::tree(
            lhs,
            rhs,
            &mut gix_diff::tree::State::default(),
            &self.objects,
            &mut delegate,
        );
        let changed = budget.finish();
        // When the above gives us `Break`,
        // gix doesn't return partial-success
        // but instead `Error::Cancelled`.
        // So if the listing comes out truncated,
        // the "error" in `tree_diff` is our own stop-sign given
        // back at us and we ignore it on purpose.
        // If the listing is complete,
        // nothing ever asked to stop
        // and when `tree_diff` errors out it's actually
        // from the diff itself that we should believe.
        match changed.listing() {
            Listing::Truncated => Ok(changed),
            Listing::Complete => tree_diff
                .map(|_| changed)
                .map_err(|error| ReadsError::Backend(error.to_string())),
        }
    }
}

struct ChangedPathsCollector<'a> {
    recorder: gix_diff::tree::Recorder,
    budget: &'a mut ChangedFilesBudget,
}

impl gix_diff::tree::Visit for ChangedPathsCollector<'_> {
    fn pop_front_tracked_path_and_set_current(&mut self) {
        self.recorder.pop_front_tracked_path_and_set_current();
    }

    fn push_back_tracked_path_component(&mut self, component: &gix_object::bstr::BStr) {
        self.recorder.push_back_tracked_path_component(component);
    }

    fn push_path_component(&mut self, component: &gix_object::bstr::BStr) {
        self.recorder.push_path_component(component);
    }

    fn pop_path_component(&mut self) {
        self.recorder.pop_path_component();
    }

    fn visit(&mut self, change: gix_diff::tree::visit::Change) -> gix_diff::tree::visit::Action {
        let location = self.recorder.path().to_string();
        let is_tree = match &change {
            gix_diff::tree::visit::Change::Addition { entry_mode, .. }
            | gix_diff::tree::visit::Change::Deletion { entry_mode, .. } => entry_mode.is_tree(),
            gix_diff::tree::visit::Change::Modification {
                previous_entry_mode,
                entry_mode,
                ..
            } => previous_entry_mode.is_tree() || entry_mode.is_tree(),
        };
        match (is_tree, RepoPath::new(location)) {
            (true, _) => ControlFlow::Continue(()),
            (false, Ok(path)) => self.budget.admit(path),
            (false, Err(_)) => self.budget.truncate(),
        }
    }
}

fn changed_entries(
    here: &[u8],
    parent: &[u8],
    hash: gix_hash::Kind,
    pending: &[PendingName<'_>],
    live: &PendingMask,
) -> Result<PendingMask, ReadsError> {
    let mut changed = live.clone();
    let mut other = gix_object::TreeRefIter::from_bytes(parent, hash).peekable();
    gix_object::TreeRefIter::from_bytes(here, hash).try_for_each(|entry| {
        let entry = entry.map_err(|error| ReadsError::Decode(error.to_string()))?;
        std::iter::from_fn(|| {
            other.next_if(|found| found.as_ref().is_ok_and(|other| other < &entry))
        })
        .count();
        let same = match other.peek() {
            Some(Ok(other)) => {
                other.filename == entry.filename
                    && other.oid == entry.oid
                    && other.mode == entry.mode
            }
            Some(Err(error)) => return Err(ReadsError::Decode(error.to_string())),
            None => false,
        };
        let found = pending
            .binary_search_by(|pending| pending.name.as_bytes().cmp(entry.filename.as_bytes()));
        if let (true, Ok(index)) = (same, found) {
            changed.clear(index);
        }
        Ok(())
    })?;
    Ok(changed)
}

fn signed_time(
    signature: Result<gix_actor::SignatureRef<'_>, gix_object::decode::Error>,
) -> Result<UnixSeconds, ReadsError> {
    signature
        .map_err(|error| ReadsError::Decode(error.to_string()))?
        .time()
        .map(|time| UnixSeconds::new(time.seconds))
        .map_err(|error| ReadsError::Decode(error.to_string()))
}

fn follow(
    live: &mut HashMap<CommitOid, PendingMask>,
    queue: &mut BinaryHeap<Queued>,
    parent: CommitOid,
    mask: PendingMask,
    enqueue: impl FnOnce(CommitOid) -> Result<Queued, ReadsError>,
) -> Result<(), ReadsError> {
    if mask.is_empty() {
        return Ok(());
    }
    match live.entry(parent) {
        Entry::Vacant(vacant) => {
            let queued = enqueue(parent)?;
            vacant.insert(mask);
            queue.push(queued);
        }
        Entry::Occupied(mut occupied) => occupied.get_mut().or_assign(&mask),
    }
    Ok(())
}

fn attribute(
    oid: CommitOid,
    commit: &gix_object::CommitRef<'_>,
    changed: &PendingMask,
    pending: &[PendingName<'_>],
    remaining: &mut PendingMask,
    attributed: &mut HashMap<String, LastCommit>,
) -> Result<(), ReadsError> {
    let author = signed_time(commit.author())?;
    let subject = subject_line(&String::from_utf8_lossy(commit.message.as_bytes()));
    pending
        .iter()
        .enumerate()
        .filter(|(index, _)| changed.contains(*index))
        .for_each(|(index, name)| {
            attributed.insert(
                name.name.to_string(),
                LastCommit {
                    id: oid,
                    subject: subject.clone(),
                    time: author,
                },
            );
            remaining.clear(index);
        });
    Ok(())
}
fn parse_commit<'a>(data: gix_object::Data<'a>) -> Result<gix_object::CommitRef<'a>, ReadsError> {
    gix_object::CommitRef::from_bytes(data.data, data.object_hash)
        .map_err(|error| ReadsError::Decode(error.to_string()))
}

fn parse_tag<'a>(data: gix_object::Data<'a>) -> Result<gix_object::TagRef<'a>, ReadsError> {
    gix_object::TagRef::from_bytes(data.data, data.object_hash)
        .map_err(|error| ReadsError::Decode(error.to_string()))
}

fn hex_oid(raw: &gix_object::bstr::BStr) -> Result<Oid, ReadsError> {
    gix_hash::ObjectId::from_hex(raw)
        .map(Oid::from)
        .map_err(|error| ReadsError::Decode(error.to_string()))
}

fn tag_identity(
    tag: &gix_object::TagRef<'_>,
) -> Result<(Option<Identity>, UnixSeconds), ReadsError> {
    let tagger = tag
        .tagger()
        .map_err(|error| ReadsError::Decode(error.to_string()))?
        .map(identity)
        .transpose()?;
    let created_at = tagger
        .as_ref()
        .map(|tagger| tagger.time)
        .unwrap_or_else(|| UnixSeconds::new(0));
    Ok((tagger, created_at))
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::sync::Arc;

    use knot_storage::{ByteSource, ObjectStore, ObjectType, ReadLimit, StorageError};
    use knot_types::{Listing, Oid, RepoPath};

    use crate::{CommitOid, EntryKind, LogLimit, LogSkip, PatchRange, Reads, ReadsError};

    struct MemoryObjects(HashMap<Oid, (ObjectType, Vec<u8>)>);

    impl ObjectStore for MemoryObjects {
        fn header(&self, oid: &Oid) -> Result<Option<(ObjectType, u64)>, StorageError> {
            Ok(self
                .0
                .get(oid)
                .map(|(kind, bytes)| (*kind, bytes.len() as u64)))
        }

        fn read(&self, oid: &Oid, limit: ReadLimit) -> Result<Option<Vec<u8>>, StorageError> {
            Ok(self.0.get(oid).map(|(_, bytes)| match limit {
                ReadLimit::AtMost(limit) => bytes[..bytes.len().min(limit as usize)].to_vec(),
                ReadLimit::Entire => bytes.clone(),
            }))
        }

        fn reader(&self, oid: &crate::Oid) -> Result<Option<ByteSource>, StorageError> {
            Ok(self
                .0
                .get(oid)
                .map(|(_, bytes)| ByteSource::from_vec(bytes.clone())))
        }

        fn put(&self, _kind: ObjectType, _bytes: &[u8]) -> Result<crate::Oid, StorageError> {
            Err(StorageError::Unsupported("memory fixture is read-only"))
        }
    }

    fn id(seed: u8) -> Oid {
        let mut raw = [0u8; 20];
        raw[0] = seed;
        crate::Oid::from(gix_hash::ObjectId::from(raw))
    }

    fn commit(tree: u8, parents: &[u8], when: u32, message: &str) -> Vec<u8> {
        let signature = |role| format!("{role} nel <nel@oyster.cafe> {when} +0000\n");
        format!(
            "tree {}\n{}{}{}\n{message}\n",
            id(tree).object_id(),
            parents
                .iter()
                .map(|parent| format!("parent {}\n", id(*parent).object_id()))
                .collect::<String>(),
            signature("author"),
            signature("committer"),
        )
        .into_bytes()
    }

    fn tag(target: u8) -> Vec<u8> {
        format!(
            "object {}\ntype commit\ntag t\ntagger nel <nel@oyster.cafe> 0 +0000\n\nt\n",
            id(target).object_id()
        )
        .into_bytes()
    }

    fn tree(entries: &[(&str, &str, u8)]) -> Vec<u8> {
        entries
            .iter()
            .map(|(mode, name, seed)| {
                let oid = id(*seed).object_id();
                let mut entry = format!("{mode} {name}\0").into_bytes();
                entry.extend_from_slice(oid.as_bytes());
                entry
            })
            .collect::<Vec<Vec<u8>>>()
            .concat()
    }

    fn store(objects: Vec<(u8, ObjectType, Vec<u8>)>) -> Arc<dyn ObjectStore> {
        Arc::new(MemoryObjects(
            objects
                .into_iter()
                .map(|(seed, kind, bytes)| (id(seed), (kind, bytes)))
                .collect(),
        ))
    }

    fn reads(objects: &Arc<dyn ObjectStore>, shallow: &[u8]) -> Reads {
        Reads::new(Arc::clone(objects)).with_shallow(Ok(shallow
            .iter()
            .copied()
            .map(id)
            .collect::<Arc<[Oid]>>()))
    }

    fn window_of(commits: &[crate::Commit]) -> Vec<Oid> {
        commits.iter().map(|commit| commit.id.oid()).collect()
    }

    fn cid(seed: u8) -> CommitOid {
        CommitOid(id(seed))
    }

    fn log(objects: &Arc<dyn ObjectStore>, shallow: &[u8], head: u8) -> (Vec<Oid>, usize) {
        let (window, total) = reads(objects, shallow)
            .log_window(cid(head), LogSkip::new(0), LogLimit::new(50))
            .unwrap();
        (window_of(&window), total)
    }

    #[test]
    fn we_graft_log_windows_at_shallow_boundary() {
        let chain = store(vec![
            (1, ObjectType::Commit, commit(9, &[], 10, "root")),
            (2, ObjectType::Commit, commit(9, &[1], 20, "middle")),
            (3, ObjectType::Commit, commit(9, &[2], 30, "head")),
        ]);
        assert_eq!(
            log(&chain, &[], 3),
            (vec![id(3), id(2), id(1)], 3),
            "unshallow listing makes whole chain drain"
        );
        assert_eq!(
            log(&chain, &[2], 3),
            (vec![id(3), id(2)], 2),
            "we bring through the shallow commit but its parents get grafted out"
        );

        let merged = store(vec![
            (1, ObjectType::Commit, commit(9, &[], 10, "left base")),
            (2, ObjectType::Commit, commit(9, &[], 11, "right base")),
            (
                3,
                ObjectType::Commit,
                commit(9, &[1, 2], 20, "shallow merge"),
            ),
            (4, ObjectType::Commit, commit(9, &[3], 30, "head")),
        ]);
        assert_eq!(log(&merged, &[], 4).1, 4);
        assert_eq!(
            log(&merged, &[3], 4),
            (vec![id(4), id(3)], 2),
            "both/all parents of a shallow merge get grafted out, both ways"
        );
    }

    #[test]
    fn shallow_file_that_doesnt_parse_errors_out_nicely() {
        let chain = store(vec![
            (1, ObjectType::Commit, commit(9, &[], 10, "root")),
            (2, ObjectType::Commit, commit(9, &[1], 20, "head")),
        ]);
        let reads = Reads::new(chain)
            .with_shallow(Err(ReadsError::Decode("shallow file: bad hex".to_string())));
        assert!(matches!(
            reads.log_window(cid(2), LogSkip::new(0), LogLimit::new(50)),
            Err(ReadsError::Decode(message)) if message == "shallow file: bad hex"
        ));
    }

    #[test]
    fn log_does_get_bogged_down_with_freaky_past_markers() {
        let chain = store(vec![
            (1, ObjectType::Commit, commit(9, &[], 10, "root")),
            (2, ObjectType::Commit, commit(9, &[1], 20, "second")),
            (3, ObjectType::Commit, commit(9, &[2], 30, "third")),
            (4, ObjectType::Commit, commit(9, &[3], 40, "head")),
        ]);
        let reads = reads(&chain, &[]);
        assert_eq!(
            reads
                .commits_between(cid(1), cid(4), LogLimit::new(50))
                .unwrap(),
            vec![cid(4), cid(3), cid(2)],
            "we don't end up showing hidden base"
        );
        let past = reads
            .log_past_bounded(cid(4), cid(2), LogLimit::new(50))
            .unwrap();
        assert_eq!(
            past.map(|commits| window_of(&commits)),
            Some(vec![id(1)]),
            "the good window starts from a known-good marker, well, beyond the marker itself"
        );
        assert!(
            reads
                .log_past_bounded(cid(4), cid(9), LogLimit::new(50))
                .unwrap()
                .is_none(),
            "if marker never got listed then no window"
        );
    }

    #[test]
    fn tree_entries_think_of_gitlink_might_as_well_be_nothing() {
        let objects = store(vec![
            (
                2,
                ObjectType::Tree,
                tree(&[("160000", "dep", 7), ("100644", "kelp", 8)]),
            ),
            (8, ObjectType::Blob, b"kelp\n".to_vec()),
            (1, ObjectType::Commit, commit(2, &[], 10, "head")),
        ]);
        let reads = reads(&objects, &[]);
        let gitlink = reads
            .entry_at(cid(1), &RepoPath::new("dep").unwrap())
            .unwrap()
            .expect("gitlink entry itself should resolve at least");
        assert_eq!(gitlink.kind, EntryKind::Commit);
        assert_eq!(
            reads
                .tree_entries_at(cid(1), Some(&RepoPath::new("dep").unwrap()))
                .unwrap(),
            None,
            "a gitlink shouldn't in fact have a tree to list"
        );
        assert_eq!(
            reads
                .tree_entries_at(cid(1), Some(&RepoPath::new("kelp").unwrap()))
                .unwrap(),
            Some(Vec::new()),
            "a file path looks just like an empty dir"
        );
        assert!(
            reads
                .entry_at(cid(1), &RepoPath::new("kelp/inner").unwrap())
                .unwrap()
                .is_none(),
            "path that goes through what git thinks is a blob should stop"
        );
        let root = reads.tree_entries_at(cid(1), None).unwrap().unwrap();
        assert_eq!(
            root.iter()
                .map(|entry| (entry.name.as_str(), entry.kind, entry.size))
                .collect::<Vec<_>>(),
            vec![("dep", EntryKind::Commit, 0), ("kelp", EntryKind::Blob, 5)],
            "gitlinks don't have object headers"
        );
    }

    #[test]
    fn peeling_should_throw_up_when_tag_depth_too_deep() {
        let objects = store(
            vec![(1, ObjectType::Commit, commit(9, &[], 10, "root"))]
                .into_iter()
                .chain((2..=33).map(|seed| (seed, ObjectType::Tag, tag(seed + 1))))
                .chain([(34, ObjectType::Tag, tag(1))])
                .chain([(35, ObjectType::Tag, tag(1))])
                .collect(),
        );
        let reads = reads(&objects, &[]);
        assert!(matches!(
            reads.peel_to_commit(id(2)),
            Err(ReadsError::DepthExceeded("annotated tag chain"))
        ));
        assert_eq!(reads.peel_to_commit(id(35)).unwrap(), cid(1));
        assert_eq!(reads.peeled_target(id(35)).unwrap(), Some(id(1)));
        assert_eq!(
            reads.peeled_target(id(1)).unwrap(),
            None,
            "should be a tag that throws up peeled target"
        );
    }

    #[test]
    fn changed_paths_should_allow_blobs_and_skip_trees_and_truncate() {
        let objects = store(vec![
            (
                3,
                ObjectType::Tree,
                tree(&[
                    ("100644", "a", 7),
                    ("100644", "keep", 8),
                    ("40000", "sub", 11),
                ]),
            ),
            (
                4,
                ObjectType::Tree,
                tree(&[("100644", "b", 9), ("100644", "keep", 8)]),
            ),
            (1, ObjectType::Commit, commit(3, &[], 10, "base")),
            (2, ObjectType::Commit, commit(4, &[1], 20, "head")),
            (11, ObjectType::Tree, tree(&[])),
        ]);
        let changed = reads(&objects, &[])
            .changed_paths(PatchRange {
                base: Some(cid(1)),
                head: cid(2),
            })
            .unwrap();
        assert_eq!(changed.listing(), Listing::Complete);
        assert_eq!(
            changed
                .paths()
                .iter()
                .map(|path| path.as_str())
                .collect::<Vec<_>>(),
            vec!["a", "b"],
            "changes to blobs should be visible in listing but not changes to trees"
        );

        let wide: Vec<String> = (0..8300).map(|index| format!("f{index:05}")).collect();
        let entries: Vec<(&str, &str, u8)> = wide
            .iter()
            .map(|name| ("100644", name.as_str(), 9))
            .collect();
        let objects = store(vec![
            (6, ObjectType::Tree, tree(&[])),
            (8, ObjectType::Tree, tree(&entries)),
            (5, ObjectType::Commit, commit(6, &[], 10, "base")),
            (7, ObjectType::Commit, commit(8, &[5], 20, "head")),
        ]);
        let changed = reads(&objects, &[])
            .changed_paths(PatchRange {
                base: Some(cid(5)),
                head: cid(7),
            })
            .unwrap();
        assert_eq!(changed.listing(), Listing::Truncated);
        assert_eq!(
            changed.paths().len(),
            8_192,
            "listing will allow everything up to the limit and then announce everything that didn't make it in"
        );
    }

    fn subject_of(objects: &Arc<dyn ObjectStore>, shallow: &[u8], head: u8) -> String {
        reads(objects, shallow)
            .last_commits(cid(head), None, &["f".to_string()], None)
            .unwrap()["f"]
            .subject
            .clone()
    }

    #[test]
    fn shallow_boundary_commit_must_be_last_commit() {
        let objects = store(vec![
            (21, ObjectType::Blob, b"a\n".to_vec()),
            (31, ObjectType::Tree, tree(&[("100644", "f", 21)])),
            (1, ObjectType::Commit, commit(31, &[9], 10, "boundary")),
            (
                2,
                ObjectType::Commit,
                commit(31, &[1], 20, "child of the boundary"),
            ),
        ]);
        assert_eq!(subject_of(&objects, &[1], 2), "boundary");
    }
}
