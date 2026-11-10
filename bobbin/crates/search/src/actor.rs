use std::collections::{BTreeMap, HashSet};
use std::mem;
use std::sync::Arc;

use base32::Alphabet;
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
const PLC_PREFIX: &str = "did:plc:";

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
type HandleChanges = BTreeMap<HandleKey, HandleChange>;

enum HandleChange {
    Present(Did<DefaultStr>),
    Removed,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct HandleKey(String);

impl HandleKey {
    fn new(handle: &Handle<DefaultStr>) -> Self {
        Self(handle.as_str().to_owned())
    }

    fn as_str(&self) -> &str {
        &self.0
    }
}

impl std::ops::Deref for HandleKey {
    type Target = str;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl std::borrow::Borrow<str> for HandleKey {
    fn borrow(&self) -> &str {
        &self.0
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
    entries: Vec<[u8; 16]>,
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
    fn record_change(&mut self, handle: HandleKey, change: HandleChange) {
        let prefix = shard_prefix(handle.as_str());
        if matches!(&change, HandleChange::Removed) && !self.shards.contains_key(&prefix) {
            return;
        }
        self.shards.entry(prefix).or_insert_with(|| {
            Arc::new(IndexedActors::empty().expect("an empty actor shard must be valid"))
        });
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
        let normalized = HandleKey::new(handle);
        let previous = previous_handle.map(HandleKey::new);
        let present =
            (normalized.as_str() != INVALID_HANDLE).then(|| HandleChange::Present(did.clone()));
        let mut state = self.inner.state.write();
        if let Some(previous) = previous {
            state.record_change(previous, HandleChange::Removed);
        }
        if let Some(present) = present {
            state.record_change(normalized, present);
        }
    }

    fn identity_removed(
        &self,
        _did: &Did<DefaultStr>,
        previous_handle: Option<&Handle<DefaultStr>>,
    ) {
        let Some(previous) = previous_handle else {
            return;
        };
        let previous = HandleKey::new(previous);
        self.inner
            .state
            .write()
            .record_change(previous, HandleChange::Removed);
    }
}
fn shard_prefix(handle: &str) -> ShardPrefix {
    handle.as_bytes()[..SHARD_PREFIX_LEN]
        .try_into()
        .expect("validated handle must contain a shard prefix")
}

impl IndexedActors {
    fn empty() -> Result<Self, ActorIndexError> {
        let handles = Map::from_iter(std::iter::empty::<(String, u64)>())?;
        Ok(Self::from_parts(handles, DidTable::default()))
    }

    fn from_parts(handles: Map<Vec<u8>>, dids: DidTable) -> Self {
        // TODO: load the finished handle map from a memory-mapped file.
        let byte_size = handles.as_fst().size()
            + dids.entries.len() * mem::size_of::<[u8; 16]>()
            + dids.text.len();
        Self {
            handles,
            dids,
            byte_size,
        }
    }

    fn apply_changes(
        snapshot: &IndexedActors,
        changes: &HandleChanges,
    ) -> Result<Self, ActorIndexError> {
        let mut builder = MapBuilder::memory();
        let mut dids = DidTable::default();
        let mut indexed = snapshot.handles.stream();
        let mut changes = changes.iter().peekable();

        'indexed: while let Some((handle, did_index)) = indexed.next() {
            while let Some((changed_handle, changed_did)) = changes.peek() {
                match changed_handle.as_bytes().cmp(handle) {
                    std::cmp::Ordering::Less => {
                        if let HandleChange::Present(did) = changed_did {
                            add_indexed_actor(
                                &mut builder,
                                &mut dids,
                                changed_handle.as_bytes(),
                                did,
                            )?;
                        }
                        changes.next();
                    }
                    std::cmp::Ordering::Equal => {
                        if let HandleChange::Present(did) = changed_did {
                            add_indexed_actor(&mut builder, &mut dids, handle, did)?;
                        }
                        changes.next();
                        continue 'indexed;
                    }
                    std::cmp::Ordering::Greater => break,
                }
            }
            add_existing_actor(&mut builder, &mut dids, &snapshot.dids, handle, did_index)?;
        }
        for (handle, change) in changes {
            if let HandleChange::Present(did) = change {
                add_indexed_actor(&mut builder, &mut dids, handle.as_bytes(), did)?;
            }
        }

        let handles = Map::from_bytes(builder.into_inner()?)?;
        Ok(Self::from_parts(handles, dids))
    }
}
fn add_indexed_actor(
    builder: &mut MapBuilder<Vec<u8>>,
    dids: &mut DidTable,
    handle: &[u8],
    did: &Did<DefaultStr>,
) -> Result<(), ActorIndexError> {
    let did_index = dids.insert(did)?;
    builder.insert(handle, did_index)?;
    Ok(())
}
fn add_existing_actor(
    builder: &mut MapBuilder<Vec<u8>>,
    dids: &mut DidTable,
    source_dids: &DidTable,
    handle: &[u8],
    source_did_index: u64,
) -> Result<(), ActorIndexError> {
    let did_index = dids.copy_from(source_dids, source_did_index)?;
    builder.insert(handle, did_index)?;
    Ok(())
}

impl DidTable {
    fn insert(&mut self, did: &Did<DefaultStr>) -> Result<u64, ActorIndexError> {
        let mut slot = [0u8; 16];
        if let Some(plc) = did.strip_prefix(PLC_PREFIX).and_then(decode_plc) {
            slot[0] = 0;
            slot[1..].copy_from_slice(&plc);
        } else {
            let offset =
                u32::try_from(self.text.len()).map_err(|_| ActorIndexError::CapacityReached)?;
            let len = u32::try_from(did.len()).map_err(|_| ActorIndexError::CapacityReached)?;
            slot[0] = 1;
            slot[1..5].copy_from_slice(&offset.to_le_bytes());
            slot[5..9].copy_from_slice(&len.to_le_bytes());
            self.text.push_str(did);
        }
        let did_index = self.entries.len() as u64;
        self.entries.push(slot);
        Ok(did_index)
    }

    fn copy_from(&mut self, source: &Self, did_index: u64) -> Result<u64, ActorIndexError> {
        let mut entry = *source.entries.get(did_index as usize).ok_or_else(|| {
            ActorIndexError::InvalidDid(format!("missing DID at index {did_index}"))
        })?;
        match entry[0] {
            0 => {}
            1 => {
                let offset = u32::from_le_bytes(entry[1..5].try_into().unwrap()) as usize;
                let len = u32::from_le_bytes(entry[5..9].try_into().unwrap()) as usize;
                let did = source
                    .text
                    .get(offset..offset.saturating_add(len))
                    .ok_or_else(|| ActorIndexError::InvalidDid("DID text range".into()))?;
                let offset =
                    u32::try_from(self.text.len()).map_err(|_| ActorIndexError::CapacityReached)?;
                entry[1..5].copy_from_slice(&offset.to_le_bytes());
                self.text.push_str(did);
            }
            tag => {
                return Err(ActorIndexError::InvalidDid(format!(
                    "unknown DID tag {tag}"
                )));
            }
        }
        let did_index = self.entries.len() as u64;
        self.entries.push(entry);
        Ok(did_index)
    }

    fn get(&self, did_index: u64) -> Result<Did<DefaultStr>, ActorIndexError> {
        let entry = self.entries.get(did_index as usize).ok_or_else(|| {
            ActorIndexError::InvalidDid(format!("missing DID at index {did_index}"))
        })?;
        match entry[0] {
            0 => parse_did(format!(
                "{PLC_PREFIX}{}",
                encode_plc((&entry[1..]).try_into().unwrap())
            )),
            1 => {
                let offset = u32::from_le_bytes(entry[1..5].try_into().unwrap()) as usize;
                let len = u32::from_le_bytes(entry[5..9].try_into().unwrap()) as usize;
                let raw = self
                    .text
                    .get(offset..offset.saturating_add(len))
                    .ok_or_else(|| ActorIndexError::InvalidDid("DID text range".into()))?;
                parse_did(raw.to_owned())
            }
            tag => Err(ActorIndexError::InvalidDid(format!(
                "unknown DID tag {tag}"
            ))),
        }
    }
}

type ChangeEntry<'a> = (&'a HandleKey, &'a HandleChange);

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
    // A newer change for the same handle always wins.
    fn next(&mut self) -> Option<(&'a str, &'a HandleChange)> {
        let ordering = match (
            self.changes_being_rebuilt.peek(),
            self.recent_changes.peek(),
        ) {
            (Some((changes_being_rebuilt, _)), Some((recent_changes, _))) => {
                Some(changes_being_rebuilt.cmp(recent_changes))
            }
            (Some(_), None) => Some(std::cmp::Ordering::Less),
            (None, Some(_)) => Some(std::cmp::Ordering::Greater),
            (None, None) => None,
        }?;
        match ordering {
            std::cmp::Ordering::Less => self
                .changes_being_rebuilt
                .next()
                .map(|(handle, value)| (handle.as_str(), value)),
            std::cmp::Ordering::Equal => {
                self.changes_being_rebuilt.next();
                self.recent_changes
                    .next()
                    .map(|(handle, value)| (handle.as_str(), value))
            }
            std::cmp::Ordering::Greater => self
                .recent_changes
                .next()
                .map(|(handle, value)| (handle.as_str(), value)),
        }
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
    while output.len() < limit && (indexed.is_some() || changed.is_some()) {
        let (handle, did) = match (indexed.as_ref(), changed.as_ref()) {
            (Some((indexed_handle, did_index)), Some((changed_handle, value))) => {
                match indexed_handle.as_str().cmp(changed_handle.as_ref()) {
                    std::cmp::Ordering::Less => {
                        let result = (indexed_handle.clone(), Some(snapshot.dids.get(*did_index)?));
                        indexed = next_indexed()?;
                        result
                    }
                    std::cmp::Ordering::Equal => {
                        let result = (Handle::raw((*changed_handle).into()), changed_did(value));
                        indexed = next_indexed()?;
                        changed = changes.next();
                        result
                    }
                    std::cmp::Ordering::Greater => {
                        let result = (Handle::raw((*changed_handle).into()), changed_did(value));
                        changed = changes.next();
                        result
                    }
                }
            }
            (Some((indexed_handle, did_index)), None) => {
                let result = (indexed_handle.clone(), Some(snapshot.dids.get(*did_index)?));
                indexed = next_indexed()?;
                result
            }
            (None, Some((changed_handle, value))) => {
                let result = (Handle::raw((*changed_handle).into()), changed_did(value));
                changed = changes.next();
                result
            }
            (None, None) => break,
        };
        add_result(handle, did, output, seen_dids)?;
    }
    Ok(())
}

fn changed_did(value: &HandleChange) -> Option<Did<DefaultStr>> {
    match value {
        HandleChange::Present(did) => Some(did.clone()),
        HandleChange::Removed => None,
    }
}

fn add_result(
    handle: Handle<DefaultStr>,
    did: Option<Did<DefaultStr>>,
    output: &mut Vec<ActorSuggestion>,
    seen_dids: &mut HashSet<Did<DefaultStr>>,
) -> Result<(), ActorIndexError> {
    let Some(did) = did else {
        return Ok(());
    };
    if seen_dids.insert(did.clone()) {
        output.push(ActorSuggestion { did, handle });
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
    let handle = Handle::new_owned(String::from_utf8_lossy(handle).into_owned())
        .map_err(|error| ActorIndexError::InvalidHandle(error.to_string()))?;
    Ok(Some((handle, did_index)))
}

fn parse_did(raw: String) -> Result<Did<DefaultStr>, ActorIndexError> {
    Did::new_owned(raw).map_err(|error| ActorIndexError::InvalidDid(error.to_string()))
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

fn decode_plc(raw: &str) -> Option<[u8; 15]> {
    if raw.len() != 24 {
        return None;
    }
    base32::decode(Alphabet::Rfc4648Lower { padding: false }, raw)?
        .try_into()
        .ok()
}

fn encode_plc(raw: &[u8; 15]) -> String {
    base32::encode(Alphabet::Rfc4648Lower { padding: false }, raw)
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
