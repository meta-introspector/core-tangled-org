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

use std::collections::{HashMap, HashSet};
use std::ops::ControlFlow;
use std::sync::{Arc, OnceLock};
use std::time::Instant;

use gix_object::Find;
use gix_object::bstr::ByteSlice;
use knot_storage::{ObjectStore, ObjectType};
use knot_types::{ChangedFiles, ChangedFilesBudget, Listing, Oid, RepoPath, TagName, UnixSeconds};

use crate::dto::{MAX_TAG_DEPTH, identity, parse_gitmodules, subject_line};

pub type GraphLoader = Arc<dyn Fn() -> Option<gix_commitgraph::Graph> + Send + Sync>;

pub struct Reads {
    objects: StorageObjects,
    graph_loader: Option<GraphLoader>,
    shallow: Result<Box<[gix_hash::ObjectId]>, ReadsError>,
    graph: OnceLock<Option<gix_commitgraph::Graph>>,
}

fn sorted_shallows(oids: &Arc<[Oid]>) -> Box<[gix_hash::ObjectId]> {
    let mut raw: Vec<gix_hash::ObjectId> = oids.iter().map(|oid| oid.object_id()).collect();
    raw.sort_unstable();
    raw.into_boxed_slice()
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
        self.shallow = shallow.map(|set| sorted_shallows(&set));
        self
    }

    fn graph_cached(&self) -> Option<&gix_commitgraph::Graph> {
        self.graph
            .get_or_init(|| self.graph_loader.as_ref().and_then(|load| load()))
            .as_ref()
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

    fn contains(&self, oid: Oid) -> bool {
        matches!(self.objects.header(&oid), Ok(Some(_)))
    }

    pub fn read_blob(&self, oid: Oid) -> Result<Vec<u8>, ReadsError> {
        let mut buffer = Vec::new();
        self.require_kind(oid, ObjectType::Blob, &mut buffer)?;
        Ok(buffer)
    }

    fn decoded_commit<'a>(
        &self,
        oid: Oid,
        buffer: &'a mut Vec<u8>,
    ) -> Result<gix_object::CommitRef<'a>, ReadsError> {
        parse_commit(gix_object::Data {
            kind: gix_object::Kind::Commit,
            data: self.require_kind(oid, ObjectType::Commit, buffer)?,
            object_hash: oid.object_id().kind(),
        })
    }

    pub fn find_commit(&self, oid: CommitOid) -> Result<Commit, ReadsError> {
        let mut buffer = Vec::new();
        let commit = self.decoded_commit(oid.oid(), &mut buffer)?;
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
        oid: Oid,
        buffer: &'a mut Vec<u8>,
    ) -> Result<gix_object::TreeRef<'a>, ReadsError> {
        gix_object::TreeRef::from_bytes(
            self.require_kind(oid, ObjectType::Tree, buffer)?,
            oid.object_id().kind(),
        )
        .map_err(|error| ReadsError::Decode(error.to_string()))
    }

    fn map_tree_entries<T>(
        &self,
        tree: Oid,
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
        self.map_tree_entries(oid.oid(), |entry| {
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
        let commit = self.decoded_commit(commit.oid(), &mut buffer)?;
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
        let mut buffer = Vec::new();
        let data = self.require_data(oid, &mut buffer)?;
        match data.kind {
            gix_object::Kind::Tag => {
                let mut tags = Vec::new();
                let peeled = match self.peel(oid, &mut tags)? {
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
            .filter(|oid| self.contains(oid.oid()))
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
        let mut current = root.oid();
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
                current = oid;
            } else {
                return Ok(Some(PathEntry {
                    oid,
                    kind: map_kind(kind),
                }));
            }
        }
        Ok(None)
    }

    fn dir_tree_id(
        &self,
        commit: CommitOid,
        dir: Option<&RepoPath>,
    ) -> Result<Option<TreeOid>, ReadsError> {
        let root = self.commit_tree(commit)?;
        let Some(dir) = dir else {
            return Ok(Some(root));
        };
        let Some(entry) = self.entry_at_root(root, dir)? else {
            return Ok(None);
        };
        Ok(entry.tree())
    }

    pub fn tree_entries(&self, tree: TreeOid) -> Result<Vec<SizedEntry>, ReadsError> {
        self.map_tree_entries(tree.oid(), |entry| {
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

    fn entry_oids_of_tree(&self, tree: TreeOid) -> Result<HashMap<String, Oid>, ReadsError> {
        Ok(self
            .map_tree_entries(tree.oid(), |entry| {
                Ok((entry.filename.to_string(), Oid::from(entry.oid.to_owned())))
            })?
            .into_iter()
            .collect())
    }

    pub fn last_commits(
        &self,
        start: CommitOid,
        dir: Option<&RepoPath>,
        names: &[String],
        deadline: Option<Instant>,
    ) -> Result<HashMap<String, LastCommit>, ReadsError> {
        let mut pending: HashSet<&str> = names.iter().map(String::as_str).collect();
        let mut attributed = HashMap::new();
        let mut dir_trees: HashMap<CommitOid, Option<TreeOid>> = HashMap::new();
        let mut dir_tree_of = |commit: CommitOid| -> Result<Option<TreeOid>, ReadsError> {
            match dir_trees.get(&commit) {
                Some(known) => Ok(*known),
                None => {
                    let id = self.dir_tree_id(commit, dir)?;
                    dir_trees.insert(commit, id);
                    Ok(id)
                }
            }
        };

        let mut step = |oid: Result<CommitOid, ReadsError>| -> Result<bool, ReadsError> {
            if pending.is_empty() || deadline.is_some_and(|deadline| Instant::now() >= deadline) {
                return Ok(false);
            }
            let oid = oid?;
            let commit = self.find_commit(oid)?;
            if commit.parents.len() > 1 {
                return Ok(true);
            }
            let here_tree = dir_tree_of(oid)?;
            let parent_tree = commit
                .parents
                .first()
                .copied()
                .map(&mut dir_tree_of)
                .transpose()?
                .flatten();
            let Some(here) = here_tree else {
                return Ok(true);
            };
            if parent_tree == Some(here) {
                return Ok(true);
            }
            let here_entries = self.entry_oids_of_tree(here)?;
            let parent_entries = parent_tree
                .map(|tree| self.entry_oids_of_tree(tree))
                .transpose()?
                .unwrap_or_default();
            let changed: Vec<String> = pending
                .iter()
                .filter(|name| {
                    here_entries.contains_key(**name)
                        && here_entries.get(**name) != parent_entries.get(**name)
                })
                .map(|name| name.to_string())
                .collect();
            changed.iter().for_each(|name| {
                pending.remove(name.as_str());
            });
            changed.into_iter().for_each(|name| {
                attributed.insert(
                    name,
                    LastCommit {
                        id: oid,
                        subject: subject_line(&commit.message),
                        time: commit.author.time,
                    },
                );
            });
            Ok(true)
        };

        let flow = self.commits_from(start, None)?.try_for_each(
            |oid| -> ControlFlow<Option<ReadsError>> {
                match step(oid) {
                    Ok(true) => ControlFlow::Continue(()),
                    Ok(false) => ControlFlow::Break(None),
                    Err(error) => ControlFlow::Break(Some(error)),
                }
            },
        );
        match flow {
            ControlFlow::Break(Some(error)) => Err(error),
            _ => Ok(attributed),
        }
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
    fn last_commits_looks_like_its_from_the_newest_touching_commit() {
        let objects = store(vec![
            (11, ObjectType::Tree, tree(&[("100644", "a.rs", 21)])),
            (
                12,
                ObjectType::Tree,
                tree(&[("100644", "a.rs", 21), ("100644", "b.rs", 22)]),
            ),
            (13, ObjectType::Tree, tree(&[("40000", "src", 11)])),
            (14, ObjectType::Tree, tree(&[("40000", "src", 12)])),
            (
                15,
                ObjectType::Tree,
                tree(&[("40000", "src", 12), ("100644", "README.md", 23)]),
            ),
            (1, ObjectType::Commit, commit(13, &[], 10, "add a")),
            (2, ObjectType::Commit, commit(14, &[1], 20, "add b")),
            (3, ObjectType::Commit, commit(15, &[2], 30, "doc")),
        ]);
        let dir = RepoPath::new("src").unwrap();
        let attributed = reads(&objects, &[])
            .last_commits(
                cid(3),
                Some(&dir),
                &["a.rs".to_string(), "b.rs".to_string()],
                None,
            )
            .unwrap();
        let subject = |name: &str| attributed[name].subject.clone();
        assert_eq!(subject("a.rs"), "add a");
        assert_eq!(subject("b.rs"), "add b");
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
}
