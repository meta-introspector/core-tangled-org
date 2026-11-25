use std::collections::{BTreeMap, HashSet};
use std::mem;
use std::sync::{Arc, LazyLock};

use bobbin_types::compact::PlcDid;
use bobbin_types::identity::IdentitySink;
use jacquard_common::DefaultStr;
use jacquard_common::types::did::Did;
use jacquard_common::types::string::Handle;
use levenshtein_automata::{DFA, Distance, LevenshteinAutomatonBuilder, SINK_STATE};
use parking_lot::{Mutex, RwLock};
use tantivy_fst::{Automaton, IntoStreamer, Map, MapBuilder, Streamer};
use thiserror::Error;

const TYPO_PREFIX_MIN_CHARS: usize = 3;
const SHARD_PREFIX_LEN: usize = 2;
const INVALID_HANDLE: &str = "handle.invalid";

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ActorSuggestion {
    pub did: Did<DefaultStr>,
    pub handle: Handle<DefaultStr>,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ActorIndexStats {
    pub num_actors: u64,
    /// Encoded snapshots plus logical overlay payloads; excludes container overhead.
    pub total_bytes: u64,
}

#[derive(Debug, Error)]
pub enum ActorIndexError {
    #[error("could not build actor handle map: {0}")]
    Build(#[from] tantivy_fst::Error),
    #[error("stored actor DID is invalid: {0}")]
    InvalidDid(String),
    #[error("stored actor handle is invalid: {0}")]
    InvalidHandle(String),
    #[error("actor search worker stopped: {0}")]
    WorkerFailed(String),
    #[error("actor DID table is full")]
    CapacityReached,
}

#[derive(Clone)]
pub struct ActorIndex {
    inner: Arc<ActorIndexInner>,
}

struct ActorIndexInner {
    state: RwLock<ActorIndexState>,
    rebuilding: Mutex<()>,
    typo_matcher: LevenshteinAutomatonBuilder,
}

struct ActorIndexState {
    // Fixed-width prefixes preserve global lexical order between immutable shards.
    shards: BTreeMap<ShardPrefix, Arc<IndexedActors>>,
    // These changes stay visible while their shards are rebuilt.
    changes_being_rebuilt: Option<Arc<ShardChanges>>,
    // Identity changes that arrived after the current rebuild started.
    recent_changes: ShardChanges,
}

type ShardPrefix = [u8; SHARD_PREFIX_LEN];
type ShardChanges = BTreeMap<ShardPrefix, HandleChanges>;
type HandleChanges = BTreeMap<CanonicalHandle, HandleChange>;

enum HandleChange {
    Present(Did<DefaultStr>),
    Removed,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct CanonicalHandle(Handle<DefaultStr>);

impl CanonicalHandle {
    fn new(handle: &Handle<DefaultStr>) -> Option<Self> {
        let canonical = if handle.as_str().bytes().any(|b| b.is_ascii_uppercase()) {
            Handle::new_owned(handle.as_str()).ok()?
        } else {
            handle.clone()
        };
        (canonical.as_str() != INVALID_HANDLE).then_some(Self(canonical))
    }

    fn shard(&self) -> ShardPrefix {
        self.as_bytes()[..SHARD_PREFIX_LEN].try_into().unwrap()
    }
}

impl Ord for CanonicalHandle {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.0.as_str().cmp(other.0.as_str())
    }
}

impl PartialOrd for CanonicalHandle {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl std::ops::Deref for CanonicalHandle {
    type Target = str;

    fn deref(&self) -> &Self::Target {
        self.0.as_str()
    }
}

impl std::borrow::Borrow<str> for CanonicalHandle {
    fn borrow(&self) -> &str {
        self
    }
}

struct IndexedActors {
    handles: Map<Vec<u8>>,
    dids: DidTable,
    byte_size: usize,
}

// A PLC DID fits directly in one entry. Other DID forms point into `text`.
#[derive(Default)]
struct DidTable {
    entries: Vec<DidEntry>,
    text: String,
}

struct TypoMatcher<'a>(&'a DFA);

impl Automaton for TypoMatcher<'_> {
    type State = u32;

    fn start(&self) -> Self::State {
        self.0.initial_state()
    }

    fn is_match(&self, state: &Self::State) -> bool {
        matches!(self.0.distance(*state), Distance::Exact(_))
    }

    fn can_match(&self, state: &Self::State) -> bool {
        *state != SINK_STATE
    }

    fn accept(&self, state: &Self::State, byte: u8) -> Self::State {
        self.0.transition(*state, byte)
    }
}

impl ActorIndex {
    pub fn new() -> Self {
        Self {
            inner: Arc::new(ActorIndexInner {
                typo_matcher: LevenshteinAutomatonBuilder::new(1, true),
                state: RwLock::new(ActorIndexState {
                    shards: BTreeMap::new(),
                    changes_being_rebuilt: None,
                    recent_changes: BTreeMap::new(),
                }),
                rebuilding: Mutex::new(()),
            }),
        }
    }

    pub async fn suggest(
        &self,
        query: &str,
        limit: u32,
    ) -> Result<Vec<ActorSuggestion>, ActorIndexError> {
        if limit == 0 {
            return Ok(Vec::new());
        }
        let normalized = query.trim().trim_start_matches('@').to_ascii_lowercase();
        if normalized.is_empty() {
            return Ok(Vec::new());
        }
        let index = self.clone();
        match tokio::task::spawn_blocking(move || {
            index.suggest_blocking(&normalized, limit as usize)
        })
        .await
        {
            Ok(result) => result,
            Err(error) if error.is_panic() => std::panic::resume_unwind(error.into_panic()),
            Err(error) => Err(ActorIndexError::WorkerFailed(error.to_string())),
        }
    }

    pub fn rebuild(&self) -> Result<ActorIndexStats, ActorIndexError> {
        self.rebuild_after_freeze(|| {})
    }

    fn rebuild_after_freeze(
        &self,
        after_freeze: impl FnOnce(),
    ) -> Result<ActorIndexStats, ActorIndexError> {
        let _rebuild_guard = self.inner.rebuilding.lock();
        let (snapshots, changes_being_rebuilt) = {
            let mut state = self.inner.state.write();
            if state.recent_changes.is_empty() {
                return Ok(stats_locked(&state));
            }
            let changes_being_rebuilt = Arc::new(mem::take(&mut state.recent_changes));
            let snapshots = changes_being_rebuilt
                .keys()
                .map(|prefix| {
                    (
                        *prefix,
                        state
                            .shards
                            .get(prefix)
                            .expect("changed actor shard must exist")
                            .clone(),
                    )
                })
                .collect::<Vec<_>>();
            state.changes_being_rebuilt = Some(changes_being_rebuilt.clone());
            (snapshots, changes_being_rebuilt)
        };
        after_freeze();

        // Building can take time, so identity updates continue in `recent_changes`.
        let built = snapshots
            .into_iter()
            .map(|(prefix, snapshot)| {
                IndexedActors::apply_changes(
                    &snapshot,
                    changes_being_rebuilt
                        .get(&prefix)
                        .expect("changed actor shard must have changes"),
                )
                .map(|snapshot| (prefix, Arc::new(snapshot)))
            })
            .collect::<Result<Vec<_>, _>>();
        match built {
            Ok(shards) => {
                let mut state = self.inner.state.write();
                state.shards.extend(shards);
                state.changes_being_rebuilt = None;
                Ok(stats_locked(&state))
            }
            Err(error) => {
                let mut state = self.inner.state.write();
                state.changes_being_rebuilt = None;
                let frozen = Arc::try_unwrap(changes_being_rebuilt)
                    .unwrap_or_else(|_| unreachable!("rebuild batch must be uniquely owned"));
                for (prefix, changes) in frozen {
                    let recent = state.recent_changes.entry(prefix).or_default();
                    for (handle, value) in changes {
                        recent.entry(handle).or_insert(value);
                    }
                }
                Err(error)
            }
        }
    }

    fn suggest_blocking(
        &self,
        normalized: &str,
        limit: usize,
    ) -> Result<Vec<ActorSuggestion>, ActorIndexError> {
        let state = self.inner.state.read();
        let mut output = Vec::with_capacity(limit);
        let mut seen_dids = HashSet::with_capacity(limit);
        collect_exact_matches(&state, normalized, limit, &mut output, &mut seen_dids)?;
        if output.len() == limit || normalized.chars().count() < TYPO_PREFIX_MIN_CHARS {
            return Ok(output);
        }
        collect_typo_matches(
            &state,
            &self.inner.typo_matcher,
            normalized,
            limit,
            &mut output,
            &mut seen_dids,
        )?;
        Ok(output)
    }
}

impl Default for ActorIndex {
    fn default() -> Self {
        Self::new()
    }
}
impl ActorIndexState {
    fn record_change(&mut self, handle: CanonicalHandle, change: HandleChange) {
        let prefix = handle.shard();
        if matches!(&change, HandleChange::Removed) && !self.shards.contains_key(&prefix) {
            return;
        }
        self.shards
            .entry(prefix)
            .or_insert_with(IndexedActors::empty);
        self.recent_changes
            .entry(prefix)
            .or_default()
            .insert(handle, change);
    }
}

impl IdentitySink for ActorIndex {
    fn identity_changed(
        &self,
        did: &Did<DefaultStr>,
        previous_handle: Option<&Handle<DefaultStr>>,
        handle: &Handle<DefaultStr>,
    ) {
        let normalized = CanonicalHandle::new(handle);
        let previous = previous_handle.and_then(CanonicalHandle::new);
        let mut state = self.inner.state.write();
        if let Some(previous) = previous {
            state.record_change(previous, HandleChange::Removed);
        }
        if let Some(key) = normalized {
            state.record_change(key, HandleChange::Present(did.clone()));
        }
    }

    fn identity_removed(
        &self,
        _did: &Did<DefaultStr>,
        previous_handle: Option<&Handle<DefaultStr>>,
    ) {
        let Some(previous) = previous_handle.and_then(CanonicalHandle::new) else {
            return;
        };
        self.inner
            .state
            .write()
            .record_change(previous, HandleChange::Removed);
    }
}
impl IndexedActors {
    fn empty() -> Arc<Self> {
        static EMPTY: LazyLock<Arc<IndexedActors>> = LazyLock::new(|| {
            let builder = MapBuilder::new(Vec::new()).expect("building a map in a Vec cannot fail");
            Arc::new(
                IndexedActors::finish(builder, DidTable::default())
                    .expect("an empty actor shard must be valid"),
            )
        });
        Arc::clone(&EMPTY)
    }

    fn finish(builder: MapBuilder<Vec<u8>>, mut dids: DidTable) -> Result<Self, ActorIndexError> {
        // fst Map retains the builder's whole Vec capacity, not just the encoded slice
        let mut bytes = builder.into_inner()?;
        bytes.shrink_to_fit();
        let handles = Map::from_bytes(bytes)?;
        dids.entries.shrink_to_fit();
        dids.text.shrink_to_fit();
        let byte_size = handles.as_fst().size()
            + dids.entries.len() * mem::size_of::<DidEntry>()
            + dids.text.len();
        Ok(Self {
            handles,
            dids,
            byte_size,
        })
    }

    fn apply_changes(
        snapshot: &IndexedActors,
        changes: &HandleChanges,
    ) -> Result<Self, ActorIndexError> {
        let mut builder = MapBuilder::new(Vec::with_capacity(snapshot.handles.as_fst().size()))?;
        let mut dids = DidTable::default();
        let mut indexed = snapshot.handles.stream();
        let mut changes = changes.iter().peekable();

        'indexed: while let Some((handle, did_index)) = indexed.next() {
            while let Some(&(key, change)) = changes.peek() {
                let order = key.as_bytes().cmp(handle);
                if order.is_gt() {
                    break;
                }
                change.append(key, &mut builder, &mut dids)?;
                changes.next();
                if order.is_eq() {
                    continue 'indexed;
                }
            }
            builder.insert(handle, dids.copy_from(&snapshot.dids, did_index)?)?;
        }
        for (key, change) in changes {
            change.append(key, &mut builder, &mut dids)?;
        }
        Self::finish(builder, dids)
    }
}

impl HandleChange {
    fn append(
        &self,
        key: &CanonicalHandle,
        builder: &mut MapBuilder<Vec<u8>>,
        dids: &mut DidTable,
    ) -> Result<(), ActorIndexError> {
        if let Self::Present(did) = self {
            builder.insert(key.as_bytes(), dids.insert(did)?)?;
        }
        Ok(())
    }
}

#[derive(Clone, Copy)]
enum DidEntry {
    Plc(PlcDid),
    Text { start: [u8; 4], end: [u8; 4] },
}

const _: () = assert!(mem::size_of::<DidEntry>() == 16);

impl DidTable {
    fn insert(&mut self, did: &Did<DefaultStr>) -> Result<u64, ActorIndexError> {
        let entry = match PlcDid::pack(did.as_str()) {
            Some(plc) => DidEntry::Plc(plc),
            None => self.append_text(did.as_str())?,
        };
        Ok(self.push(entry))
    }

    fn append_text(&mut self, text: &str) -> Result<DidEntry, ActorIndexError> {
        let start = u32::try_from(self.text.len()).map_err(|_| ActorIndexError::CapacityReached)?;
        let len = u32::try_from(text.len()).map_err(|_| ActorIndexError::CapacityReached)?;
        let end = start
            .checked_add(len)
            .ok_or(ActorIndexError::CapacityReached)?;
        self.text.push_str(text);
        Ok(DidEntry::Text {
            start: start.to_ne_bytes(),
            end: end.to_ne_bytes(),
        })
    }

    fn push(&mut self, entry: DidEntry) -> u64 {
        let index = self.entries.len() as u64;
        self.entries.push(entry);
        index
    }

    fn entry(&self, index: u64) -> Result<DidEntry, ActorIndexError> {
        self.entries
            .get(index as usize)
            .copied()
            .ok_or_else(|| ActorIndexError::InvalidDid(format!("missing DID at index {index}")))
    }

    fn text(&self, start: [u8; 4], end: [u8; 4]) -> &str {
        &self.text[u32::from_ne_bytes(start) as usize..u32::from_ne_bytes(end) as usize]
    }

    fn copy_from(&mut self, source: &Self, index: u64) -> Result<u64, ActorIndexError> {
        let entry = match source.entry(index)? {
            DidEntry::Text { start, end } => self.append_text(source.text(start, end))?,
            plc => plc,
        };
        Ok(self.push(entry))
    }

    fn get(&self, index: u64) -> Result<Did<DefaultStr>, ActorIndexError> {
        match self.entry(index)? {
            DidEntry::Plc(plc) => Ok(plc.into()),
            DidEntry::Text { start, end } => Did::new_owned(self.text(start, end))
                .map_err(|error| ActorIndexError::InvalidDid(error.to_string())),
        }
    }
}

type ChangeEntry<'a> = (&'a CanonicalHandle, &'a HandleChange);

struct ChangeCursor<'a, I>
where
    I: Iterator<Item = ChangeEntry<'a>>,
{
    changes_being_rebuilt: std::iter::Peekable<I>,
    recent_changes: std::iter::Peekable<I>,
}

impl<'a, I> ChangeCursor<'a, I>
where
    I: Iterator<Item = ChangeEntry<'a>>,
{
    fn next(&mut self) -> Option<ChangeEntry<'a>> {
        match (
            self.changes_being_rebuilt.peek(),
            self.recent_changes.peek(),
        ) {
            (Some((frozen, _)), Some((recent, _))) => match frozen.cmp(recent) {
                std::cmp::Ordering::Less => return self.changes_being_rebuilt.next(),
                std::cmp::Ordering::Equal => {
                    self.changes_being_rebuilt.next();
                }
                std::cmp::Ordering::Greater => {}
            },
            (_, None) => return self.changes_being_rebuilt.next(),
            (None, Some(_)) => {}
        }
        self.recent_changes.next()
    }
}

fn exact_changes<'a>(
    changes_being_rebuilt: Option<&'a HandleChanges>,
    recent_changes: Option<&'a HandleChanges>,
    prefix: &'a str,
) -> ChangeCursor<'a, impl Iterator<Item = ChangeEntry<'a>> + 'a> {
    fn matching<'a>(
        changes: Option<&'a HandleChanges>,
        prefix: &'a str,
    ) -> impl Iterator<Item = ChangeEntry<'a>> + 'a {
        changes.into_iter().flat_map(move |changes| {
            changes
                .range::<str, _>((
                    std::ops::Bound::Included(prefix),
                    std::ops::Bound::Unbounded,
                ))
                .take_while(move |(handle, _)| handle.starts_with(prefix))
        })
    }
    ChangeCursor {
        changes_being_rebuilt: matching(changes_being_rebuilt, prefix).peekable(),
        recent_changes: matching(recent_changes, prefix).peekable(),
    }
}

fn typo_changes<'a>(
    changes_being_rebuilt: Option<&'a HandleChanges>,
    recent_changes: Option<&'a HandleChanges>,
    matcher: &'a DFA,
) -> ChangeCursor<'a, impl Iterator<Item = ChangeEntry<'a>> + 'a> {
    fn matching<'a>(
        changes: Option<&'a HandleChanges>,
        matcher: &'a DFA,
    ) -> impl Iterator<Item = ChangeEntry<'a>> + 'a {
        changes.into_iter().flat_map(move |changes| {
            changes.iter().filter(move |(handle, _)| {
                matches!(matcher.eval(handle.as_bytes()), Distance::Exact(_))
            })
        })
    }
    ChangeCursor {
        changes_being_rebuilt: matching(changes_being_rebuilt, matcher).peekable(),
        recent_changes: matching(recent_changes, matcher).peekable(),
    }
}

fn matcher_can_match_shard(matcher: &DFA, shard: &ShardPrefix) -> bool {
    shard.iter().fold(matcher.initial_state(), |state, byte| {
        matcher.transition(state, *byte)
    }) != SINK_STATE
}

fn collect_exact_matches(
    state: &ActorIndexState,
    prefix: &str,
    limit: usize,
    output: &mut Vec<ActorSuggestion>,
    seen_dids: &mut HashSet<Did<DefaultStr>>,
) -> Result<(), ActorIndexError> {
    let bytes = prefix.as_bytes();
    let start = [bytes[0], bytes.get(1).copied().unwrap_or(0)];
    let end = [bytes[0], bytes.get(1).copied().unwrap_or(u8::MAX)];
    for (shard_prefix, snapshot) in state.shards.range(start..=end) {
        collect_exact_shard(
            snapshot,
            state
                .changes_being_rebuilt
                .as_deref()
                .and_then(|changes| changes.get(shard_prefix)),
            state.recent_changes.get(shard_prefix),
            prefix,
            limit,
            output,
            seen_dids,
        )?;
        if output.len() == limit {
            break;
        }
    }
    Ok(())
}

fn collect_exact_shard(
    snapshot: &IndexedActors,
    changes_being_rebuilt: Option<&HandleChanges>,
    recent_changes: Option<&HandleChanges>,
    prefix: &str,
    limit: usize,
    output: &mut Vec<ActorSuggestion>,
    seen_dids: &mut HashSet<Did<DefaultStr>>,
) -> Result<(), ActorIndexError> {
    let mut range = snapshot.handles.range().ge(prefix.as_bytes());
    if let Some(end) = prefix_end(prefix.as_bytes()) {
        range = range.lt(end);
    }
    let mut stream = range.into_stream();
    collect_matches(
        snapshot,
        limit,
        output,
        seen_dids,
        || stored_handle(&mut stream),
        exact_changes(changes_being_rebuilt, recent_changes, prefix),
    )
}

fn collect_typo_matches(
    state: &ActorIndexState,
    builder: &LevenshteinAutomatonBuilder,
    query: &str,
    limit: usize,
    output: &mut Vec<ActorSuggestion>,
    seen_dids: &mut HashSet<Did<DefaultStr>>,
) -> Result<(), ActorIndexError> {
    let matcher = builder.build_prefix_dfa(query);
    for (shard_prefix, snapshot) in &state.shards {
        if !matcher_can_match_shard(&matcher, shard_prefix) {
            continue;
        }
        collect_typo_shard(
            snapshot,
            state
                .changes_being_rebuilt
                .as_deref()
                .and_then(|changes| changes.get(shard_prefix)),
            state.recent_changes.get(shard_prefix),
            &matcher,
            limit,
            output,
            seen_dids,
        )?;
        if output.len() == limit {
            break;
        }
    }
    Ok(())
}

fn collect_typo_shard(
    snapshot: &IndexedActors,
    changes_being_rebuilt: Option<&HandleChanges>,
    recent_changes: Option<&HandleChanges>,
    matcher: &DFA,
    limit: usize,
    output: &mut Vec<ActorSuggestion>,
    seen_dids: &mut HashSet<Did<DefaultStr>>,
) -> Result<(), ActorIndexError> {
    let mut stream = snapshot.handles.search(TypoMatcher(matcher)).into_stream();
    collect_matches(
        snapshot,
        limit,
        output,
        seen_dids,
        || stored_handle(&mut stream),
        typo_changes(changes_being_rebuilt, recent_changes, matcher),
    )
}

fn collect_matches<'a, I>(
    snapshot: &IndexedActors,
    limit: usize,
    output: &mut Vec<ActorSuggestion>,
    seen_dids: &mut HashSet<Did<DefaultStr>>,
    mut next_indexed: impl FnMut() -> Result<Option<(Handle<DefaultStr>, u64)>, ActorIndexError>,
    mut changes: ChangeCursor<'a, I>,
) -> Result<(), ActorIndexError>
where
    I: Iterator<Item = ChangeEntry<'a>>,
{
    let mut indexed = next_indexed()?;
    let mut changed = changes.next();
    while output.len() < limit {
        let order = match (&indexed, changed) {
            (Some((handle, _)), Some((key, _))) => handle.as_str().cmp(key),
            (Some(_), None) => std::cmp::Ordering::Less,
            (None, Some(_)) => std::cmp::Ordering::Greater,
            (None, None) => break,
        };
        let (handle, did) = if order.is_lt() {
            let (handle, slot) = indexed.take().unwrap();
            indexed = next_indexed()?;
            (handle, snapshot.dids.get(slot)?)
        } else {
            if order.is_eq() {
                indexed = next_indexed()?;
            }
            let (handle, value) = changed.unwrap();
            changed = changes.next();
            let HandleChange::Present(did) = value else {
                continue;
            };
            (handle.0.clone(), did.clone())
        };
        if seen_dids.insert(did.clone()) {
            output.push(ActorSuggestion { did, handle });
        }
    }
    Ok(())
}

fn stored_handle<'s, S>(
    stream: &'s mut S,
) -> Result<Option<(Handle<DefaultStr>, u64)>, ActorIndexError>
where
    S: Streamer<'s, Item = (&'s [u8], u64)>,
{
    let Some((handle, did_index)) = stream.next() else {
        return Ok(None);
    };
    let handle = Handle::new_owned(String::from_utf8_lossy(handle))
        .map_err(|error| ActorIndexError::InvalidHandle(error.to_string()))?;
    Ok(Some((handle, did_index)))
}

fn prefix_end(prefix: &[u8]) -> Option<Vec<u8>> {
    let mut end = prefix.to_vec();
    while let Some(last) = end.pop() {
        if last != u8::MAX {
            end.push(last + 1);
            return Some(end);
        }
    }
    None
}

fn stats_locked(state: &ActorIndexState) -> ActorIndexStats {
    let change_bytes = state
        .changes_being_rebuilt
        .iter()
        .flat_map(|changes| changes.values())
        .chain(state.recent_changes.values())
        .flat_map(|changes| changes.iter())
        .map(|(handle, value)| {
            handle.len()
                + mem::size_of::<HandleChange>()
                + match value {
                    HandleChange::Present(did) => did.len(),
                    HandleChange::Removed => 0,
                }
        })
        .sum::<usize>();
    ActorIndexStats {
        num_actors: state
            .shards
            .values()
            .map(|shard| shard.handles.len() as u64)
            .sum(),
        total_bytes: (state
            .shards
            .values()
            .map(|shard| shard.byte_size)
            .sum::<usize>()
            + change_bytes) as u64,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bobbin_testkit::{did, handle};

    #[tokio::test]
    async fn exact_results_come_before_typo_matches_and_survive_a_rebuild() {
        let index = ActorIndex::new();
        index.identity_changed(
            &did("did:plc:aaaaaaaaaaaaaaaaaaaaaaaa"),
            None,
            &handle("dawn.example.com"),
        );
        index.identity_changed(
            &did("did:plc:bbbbbbbbbbbbbbbbbbbbbbbb"),
            None,
            &handle("fawn.example.com"),
        );
        let before = index.suggest("dawn", 10).await.unwrap();
        assert_eq!(
            before
                .iter()
                .map(|actor| actor.handle.as_str())
                .collect::<Vec<_>>(),
            vec!["dawn.example.com", "fawn.example.com"]
        );
        index.rebuild().unwrap();
        assert_eq!(index.suggest("dawn", 10).await.unwrap(), before);
    }

    #[tokio::test]
    async fn mixed_case_wire_handles_match_and_remove_canonical_keys() {
        use jacquard_common::deps::codegen::serde::{
            Deserialize,
            de::value::{Error, StrDeserializer},
        };

        let wire_handle = |raw: &str| -> Handle<DefaultStr> {
            Handle::deserialize(StrDeserializer::<Error>::new(raw)).unwrap()
        };
        let index = ActorIndex::new();
        let actor = did("did:web:actor.example.com");
        let mixed_case = wire_handle("Dawn.example.com");
        assert_eq!(mixed_case.as_str(), "Dawn.example.com");
        index.identity_changed(&actor, None, &mixed_case);
        for query in ["dawn", "da", "fawn"] {
            let suggestions = index.suggest(query, 10).await.unwrap();
            assert_eq!(suggestions.len(), 1);
            assert_eq!(suggestions[0].handle.as_str(), "dawn.example.com");
        }

        index.rebuild().unwrap();
        assert_eq!(index.suggest("dawn", 10).await.unwrap()[0].did, actor);
        index.identity_removed(&actor, Some(&wire_handle("DAWN.example.com")));
        index.identity_changed(&actor, None, &wire_handle("dawn.LOCAL"));
        assert!(index.suggest("dawn", 10).await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn rebuild_keeps_changes_that_arrive_while_it_runs() {
        let index = ActorIndex::new();
        index.identity_changed(
            &did("did:web:actor.example.com"),
            None,
            &handle("actor.example.com"),
        );
        let (frozen_tx, frozen_rx) = std::sync::mpsc::channel();
        let (resume_tx, resume_rx) = std::sync::mpsc::channel();
        let index_being_rebuilt = index.clone();
        let rebuilding = std::thread::spawn(move || {
            index_being_rebuilt
                .rebuild_after_freeze(move || {
                    frozen_tx.send(()).unwrap();
                    resume_rx.recv().unwrap();
                })
                .unwrap()
        });
        frozen_rx.recv().unwrap();
        index.identity_changed(
            &did("did:web:late.example.com"),
            None,
            &handle("late.example.com"),
        );
        resume_tx.send(()).unwrap();
        rebuilding.join().unwrap();

        let suggestions = index.suggest("late", 10).await.unwrap();
        assert_eq!(suggestions.len(), 1);
        assert_eq!(suggestions[0].handle.as_str(), "late.example.com");
    }
    #[tokio::test]
    async fn earlier_removals_do_not_hide_later_changes_at_small_limits() {
        let index = ActorIndex::new();
        let actor = did("did:web:a1.example.com");
        let indexed = handle("a1.example.com");
        index.identity_changed(&actor, None, &indexed);
        index.rebuild().unwrap();

        index.identity_removed(
            &did("did:web:a0.example.com"),
            Some(&handle("a0.example.com")),
        );
        index.identity_removed(&actor, Some(&indexed));
        index.identity_changed(
            &did("did:web:a2.example.com"),
            None,
            &handle("a2.example.com"),
        );

        assert_eq!(
            index.suggest("a", 1).await.unwrap()[0].handle.as_str(),
            "a2.example.com"
        );
    }

    #[tokio::test]
    async fn rename_deactivation_and_invalid_handle_override_indexed_values() {
        let index = ActorIndex::new();
        let actor = did("did:plc:aaaaaaaaaaaaaaaaaaaaaaaa");
        let old = handle("old.example.com");
        let new = handle("new.example.com");
        index.identity_changed(&actor, None, &old);
        index.rebuild().unwrap();
        index.identity_changed(&actor, Some(&old), &new);
        assert!(index.suggest("old", 10).await.unwrap().is_empty());
        assert_eq!(index.suggest("new", 10).await.unwrap()[0].did, actor);
        index.identity_removed(&actor, Some(&new));
        assert!(index.suggest("new", 10).await.unwrap().is_empty());
        index.identity_changed(&actor, None, &handle(INVALID_HANDLE));
        assert!(index.suggest("handle", 10).await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn rebuild_replaces_only_dirty_shards() {
        let index = ActorIndex::new();
        let first = did("did:web:first.example.com");
        let second = did("did:web:second.example.com");
        let untouched = did("did:web:untouched.example.com");
        let old = handle("aa.example.com");
        let new = handle("ac.example.com");
        index.identity_changed(&first, None, &old);
        index.identity_changed(&second, None, &handle("ab.example.com"));
        index.identity_changed(&untouched, None, &handle("ba.example.com"));
        index.rebuild().unwrap();

        let (ab_before, ba_before) = {
            let state = index.inner.state.read();
            (state.shards[b"ab"].clone(), state.shards[b"ba"].clone())
        };
        index.identity_changed(&first, Some(&old), &new);
        index.rebuild().unwrap();

        {
            let state = index.inner.state.read();
            assert!(Arc::ptr_eq(&ab_before, &state.shards[b"ab"]));
            assert!(Arc::ptr_eq(&ba_before, &state.shards[b"ba"]));
        }
        assert_eq!(
            index
                .suggest("a", 10)
                .await
                .unwrap()
                .into_iter()
                .map(|actor| actor.handle.as_str().to_owned())
                .collect::<Vec<_>>(),
            ["ab.example.com", "ac.example.com"]
        );
    }

    #[test]
    fn did_table_round_trips_plc_and_web_dids() {
        let plc = "did:plc:abcdefghijklmnopqrstuvwx";
        let web = "did:web:example.com";
        let mut dids = DidTable::default();
        let plc_index = dids.insert(&did(plc)).unwrap();
        assert!(dids.text.is_empty(), "did:plc stays in one fixed entry");
        let web_index = dids.insert(&did(web)).unwrap();
        assert_eq!(dids.text, web, "did:web uses the text side table");
        assert_eq!(dids.get(plc_index).unwrap(), did(plc));
        assert_eq!(dids.get(web_index).unwrap(), did(web));

        let mut copied = DidTable::default();
        assert_eq!(copied.copy_from(&dids, plc_index).unwrap(), 0);
        assert_eq!(copied.copy_from(&dids, web_index).unwrap(), 1);
        assert_eq!(copied.get(0).unwrap(), did(plc));
        assert_eq!(copied.get(1).unwrap(), did(web));
    }
}
