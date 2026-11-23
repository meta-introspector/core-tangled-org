// TODO: replace the whole thing with knot-storage

use gix::ObjectId;
use gix::bstr::{BStr, BString, ByteSlice};
use gix::commitgraph::{Graph, Position};
use gix::diff::tree::Recorder;
use gix::diff::tree::recorder::Change;
use gix::object::tree::EntryKind;
use gix::objs::TreeRefIter;
use gix::refs::FullNameRef;

#[derive(Debug)]
pub enum Error {
    RefMoved,
    Internal(Box<dyn std::error::Error + Send + Sync>),
}

impl<E: std::error::Error + Send + Sync + 'static> From<E> for Error {
    fn from(error: E) -> Self {
        Self::Internal(Box::new(error))
    }
}

pub struct Repository {
    repo: gix::Repository,
    graph: Option<Graph>,
}

pub struct LogEntry {
    pub id: ObjectId,
    pub parent: Option<ObjectId>,
    pub time: gix::date::Time,
}

struct Walked {
    entry: LogEntry,
    position: Option<Position>,
    parent_position: Option<Position>,
}

impl Repository {
    pub fn open(repo: gix::Repository) -> Self {
        let graph = repo.commit_graph().ok();
        Self { repo, graph }
    }

    pub fn ref_target(&self, name: &FullNameRef) -> Result<Option<ObjectId>, Error> {
        Ok(self
            .repo
            .try_find_reference(name.as_partial_name())?
            .map(|mut reference| reference.peel_to_id())
            .transpose()?
            .map(|id| id.detach()))
    }

    pub fn read_blob(&self, id: ObjectId) -> Result<Vec<u8>, Error> {
        Ok(self.repo.find_blob(id)?.detach().data)
    }

    pub fn put_blob(&self, bytes: &[u8]) -> Result<ObjectId, Error> {
        Ok(self.repo.write_blob(bytes)?.detach())
    }

    pub fn blob_at(&self, commit: ObjectId, path: &BStr) -> Result<Option<ObjectId>, Error> {
        let tree = self.repo.find_commit(commit)?.tree()?;
        Ok(tree
            .lookup_entry(path.split_str("/"))?
            .map(|entry| entry.object_id()))
    }

    pub fn ls_tree(&self, commit: ObjectId) -> Result<Vec<(BString, ObjectId)>, Error> {
        let tree = self.repo.find_commit(commit)?.tree()?;
        let mut recorder = gix::traverse::tree::Recorder::default();
        tree.traverse().breadthfirst(&mut recorder)?;
        Ok(recorder
            .records
            .into_iter()
            .filter(|entry| entry.mode.is_blob())
            .map(|entry| (entry.filepath, entry.oid))
            .collect())
    }

    pub fn ls_subtree(
        &self,
        commit: ObjectId,
        dir: &BStr,
    ) -> Result<Vec<(BString, ObjectId)>, Error> {
        let tree = self.repo.find_commit(commit)?.tree()?;
        let Some(entry) = tree.lookup_entry(dir.split_str("/"))? else {
            return Ok(Vec::new());
        };
        let mut recorder = gix::traverse::tree::Recorder::default();
        entry
            .object()?
            .into_tree()
            .traverse()
            .breadthfirst(&mut recorder)?;
        Ok(recorder
            .records
            .into_iter()
            .filter(|entry| entry.mode.is_blob())
            .map(|entry| (entry.filepath, entry.oid))
            .collect())
    }

    pub fn changed_blobs(
        &self,
        from: Option<ObjectId>,
        to: ObjectId,
    ) -> Result<Vec<(BString, Option<ObjectId>)>, Error> {
        let new = self.repo.find_commit(to)?.tree()?;
        let old = from
            .map(|commit| -> Result<_, Error> { Ok(self.repo.find_commit(commit)?.tree()?) })
            .transpose()?;
        let mut recorder = Recorder::default();
        gix::diff::tree(
            TreeRefIter::from_bytes(
                old.as_ref().map_or(&[][..], |tree| &tree.data),
                new.id.kind(),
            ),
            TreeRefIter::from_bytes(&new.data, new.id.kind()),
            &mut gix::diff::tree::State::default(),
            &self.repo.objects,
            &mut recorder,
        )?;
        Ok(recorder
            .records
            .into_iter()
            .filter_map(|change| match change {
                Change::Addition {
                    path,
                    entry_mode,
                    oid,
                    ..
                }
                | Change::Modification {
                    path,
                    entry_mode,
                    oid,
                    ..
                } if entry_mode.is_blob() => Some((path, Some(oid))),
                Change::Deletion {
                    path, entry_mode, ..
                } if entry_mode.is_blob() => Some((path, None)),
                _ => None,
            })
            .collect())
    }

    pub fn log(
        &self,
        from: Option<ObjectId>,
    ) -> impl Iterator<Item = Result<LogEntry, Error>> + '_ {
        self.walk(from)
            .map(|walked| walked.map(|walked| walked.entry))
    }

    pub fn log_with_path(
        &self,
        from: ObjectId,
        path: &BStr,
    ) -> Result<Vec<(LogEntry, ObjectId)>, Error> {
        let Some(mut blob) = self.blob_at(from, path)? else {
            return Ok(Vec::new());
        };
        let bloom_keys = self.graph.as_ref().and_then(|graph| {
            let settings = graph.bloom_filter_settings()?;
            Some(gix::commitgraph::bloom::BloomKey::from_path_with_prefixes(
                path, settings,
            ))
        });
        let mut versions = Vec::new();
        for walked in self.walk(Some(from)) {
            let walked = walked?;
            let path_untouched_by_commit = match (&self.graph, walked.position, &bloom_keys) {
                (Some(graph), Some(position), Some(keys)) => {
                    graph.commit_at(position).maybe_contains_all_keys(keys) == Some(false)
                }
                _ => false,
            };
            let parent_blob = match walked.entry.parent {
                None => None,
                Some(_) if path_untouched_by_commit => Some(blob),
                Some(parent) => self.blob_at(parent, path)?,
            };
            if parent_blob == Some(blob) {
                continue;
            }
            versions.push((walked.entry, blob));
            match parent_blob {
                Some(previous) => blob = previous,
                None => break,
            }
        }
        Ok(versions)
    }

    pub fn commit_changes(
        &self,
        signature: &gix::actor::Signature,
        ref_name: &FullNameRef,
        changes: impl IntoIterator<Item = (BString, Option<ObjectId>)>,
        parent: Option<ObjectId>,
    ) -> Result<ObjectId, Error> {
        let base = match parent {
            Some(parent) => self.repo.find_commit(parent)?.tree_id()?.detach(),
            None => ObjectId::empty_tree(self.repo.object_hash()),
        };
        let mut tree = self.repo.edit_tree(base)?;
        for (path, blob) in changes {
            match blob {
                Some(blob) => tree.upsert(path, EntryKind::Blob, blob)?,
                None => tree.remove(path)?,
            };
        }
        let tree = tree.write()?.detach();
        let (mut author, mut committer) = Default::default();
        match self.repo.commit_as(
            signature.to_ref(&mut committer),
            signature.to_ref(&mut author),
            ref_name.to_owned(),
            "",
            tree,
            parent,
        ) {
            Ok(id) => Ok(id.detach()),
            Err(_) if self.ref_target(ref_name)? != parent => Err(Error::RefMoved),
            Err(error) => Err(error.into()),
        }
    }

    fn walk(&self, from: Option<ObjectId>) -> impl Iterator<Item = Result<Walked, Error>> + '_ {
        let mut next = from.map(|id| self.walked(id));
        std::iter::from_fn(move || {
            let walked = match next.take()? {
                Ok(walked) => walked,
                Err(error) => return Some(Err(error)),
            };
            next = self.walked_parent(&walked).transpose();
            Some(Ok(walked))
        })
    }

    fn walked(&self, id: ObjectId) -> Result<Walked, Error> {
        if let Some((graph, position)) = self
            .graph
            .as_ref()
            .and_then(|graph| Some((graph, graph.lookup(id)?)))
        {
            return Self::walked_in_graph(graph, position);
        }
        let commit = self.repo.find_commit(id)?;
        Ok(Walked {
            entry: LogEntry {
                id,
                parent: commit.parent_ids().next().map(|parent| parent.detach()),
                time: commit.time()?,
            },
            position: None,
            parent_position: None,
        })
    }

    fn walked_in_graph(graph: &Graph, position: Position) -> Result<Walked, Error> {
        let commit = graph.commit_at(position);
        let parent_position = commit.parent1()?;
        Ok(Walked {
            entry: LogEntry {
                id: commit.id().to_owned(),
                parent: parent_position.map(|parent| graph.id_at(parent).to_owned()),
                time: gix::date::Time::new(commit.committer_timestamp() as i64, 0),
            },
            position: Some(position),
            parent_position,
        })
    }

    fn walked_parent(&self, walked: &Walked) -> Result<Option<Walked>, Error> {
        match (&self.graph, walked.parent_position, walked.entry.parent) {
            (Some(graph), Some(position), _) => Ok(Some(Self::walked_in_graph(graph, position)?)),
            (_, _, Some(parent)) => Ok(Some(self.walked(parent)?)),
            (_, _, None) => Ok(None),
        }
    }
}
