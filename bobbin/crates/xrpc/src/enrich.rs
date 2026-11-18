use std::collections::{HashMap, HashSet};

use axum::{
    Json,
    body::{Body, to_bytes},
    extract::State,
    http::{HeaderMap, Request, StatusCode},
    response::{IntoResponse as _, Response},
};
use bobbin_types::edges::REACTION_KIND;
use bobbin_types::ids::{EdgeKey, SubjectRef, nsid_static, owner_did_from_aturi};
use bobbin_types::org_tangled::query::enrich_response::{
    Labels, ReactionSummary, Reactions, ViewerReaction,
};
use futures::stream::{self, StreamExt as _};
use jacquard_common::Bos;
use jacquard_common::DefaultStr;
use jacquard_common::IntoStatic;
use jacquard_common::types::did::Did;
use jacquard_common::types::ident::AtIdentifier;
use jacquard_common::types::nsid::Nsid;
use jacquard_common::types::string::{AtUri, Cid};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use tower::ServiceExt;

use crate::auth::Verified;
use crate::recordpath::{RecordPath, walk_path};
use crate::view::build_repo_view_basic;
use crate::{
    AppState, FETCH_CONCURRENCY, SubjectShape, XrpcError, mirror_kind, no_store, subject_shape,
    viewer,
};

pub const TYPE_COUNT: &str = "org.tangled.query.enrichResponse#count";
pub const TYPE_DISTINCT_AUTHORS: &str = "org.tangled.query.enrichResponse#distinctAuthors";
pub const TYPE_VIEWER: &str = "org.tangled.query.enrichResponse#viewer";
/// output of upstream blue.microcosm.identity.resolveMiniDoc
pub const TYPE_MINIDOC: &str = "blue.microcosm.identity.resolveMiniDoc";
pub const TYPE_REPO_VIEW_BASIC: &str = "org.tangled.repo.defs#repoViewBasic";
/// old web builds still ask for this
pub const TYPE_REPO_VIEW_BASIC_LEGACY: &str = "sh.tangled.repo.defs#repoViewBasic";
pub const TYPE_LABELS: &str = "org.tangled.query.enrichResponse#labels";
pub const TYPE_REACTIONS: &str = "org.tangled.query.enrichResponse#reactions";

const REACTORS_PER_KIND: usize = 10;

const KNOWN_TYPES: [&str; 8] = [
    TYPE_COUNT,
    TYPE_DISTINCT_AUTHORS,
    TYPE_VIEWER,
    TYPE_MINIDOC,
    TYPE_REPO_VIEW_BASIC,
    TYPE_REPO_VIEW_BASIC_LEGACY,
    TYPE_LABELS,
    TYPE_REACTIONS,
];

/// a payload type nsid, with an optional #fragment for lexicon defs. the raw
/// string is kept because it echoes into the data map as the payload key
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct PayloadType {
    raw: String,
    nsid: Nsid<DefaultStr>,
    #[allow(dead_code)]
    fragment: Option<String>,
}

impl PayloadType {
    pub fn parse(raw: &str) -> Result<Self, String> {
        let (nsid, fragment) = match raw.split_once('#') {
            Some((nsid, fragment)) => {
                let valid = !fragment.is_empty()
                    && fragment.starts_with(|c: char| c.is_ascii_alphabetic())
                    && fragment.chars().all(|c| c.is_ascii_alphanumeric());
                if !valid {
                    return Err(format!("invalid fragment #{fragment}"));
                }
                (nsid, Some(fragment.to_owned()))
            }
            None => (raw, None),
        };
        let nsid = Nsid::new_owned(nsid).map_err(|e| format!("invalid nsid: {e}"))?;
        Ok(Self {
            raw: raw.to_owned(),
            nsid,
            fragment,
        })
    }

    fn as_str(&self) -> &str {
        &self.raw
    }
}

impl<'de> Deserialize<'de> for PayloadType {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let raw = String::deserialize(deserializer)?;
        Self::parse(&raw).map_err(serde::de::Error::custom)
    }
}

impl Serialize for PayloadType {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        serializer.serialize_str(&self.raw)
    }
}

/// the paths the edge index can back: a record's reference field, or its
/// authoring repo. `.` is the record the reference names, which only views read
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SourcePath {
    Subject,
    Repo,
    Itself,
}

/// a "collection:path" link source. raw echoes into the data map verbatim
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct LinkSource {
    raw: String,
    collection: Nsid<DefaultStr>,
    path: SourcePath,
}

impl LinkSource {
    pub fn parse(raw: &str) -> Result<Self, String> {
        let (collection, path) = match raw.split_once(':') {
            Some((collection, path)) if !collection.is_empty() && !path.is_empty() => {
                (collection, path)
            }
            _ => return Err("expected \"collection:path\"".to_owned()),
        };
        let collection =
            Nsid::new_owned(collection).map_err(|e| format!("invalid collection: {e}"))?;
        let path = match path {
            "subject" => SourcePath::Subject,
            ".repo" => SourcePath::Repo,
            "." => SourcePath::Itself,
            _ if path.starts_with('.') => {
                return Err("envelope field not index-backed; try .repo".to_owned());
            }
            _ => {
                return Err(
                    "path not index-backed; only `subject` and `.repo` are supported".to_owned(),
                );
            }
        };
        Ok(Self {
            raw: raw.to_owned(),
            collection,
            path,
        })
    }

    fn as_str(&self) -> &str {
        &self.raw
    }
}

impl<'de> Deserialize<'de> for LinkSource {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let raw = String::deserialize(deserializer)?;
        Self::parse(&raw).map_err(serde::de::Error::custom)
    }
}

impl Serialize for LinkSource {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        serializer.serialize_str(&self.raw)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Envelope {
    Itself,
    Repo,
    Rkey,
}

#[derive(Debug)]
struct Target {
    path: RecordPath,
    envelope: Envelope,
}

impl Target {
    fn parse(raw: &str) -> Result<Self, String> {
        let (path, envelope) = match raw.split_once(':') {
            None => (raw, Envelope::Itself),
            Some((path, ".")) => (path, Envelope::Itself),
            Some((path, ".repo")) => (path, Envelope::Repo),
            Some((path, ".rkey")) => (path, Envelope::Rkey),
            Some((_, other)) => {
                return Err(format!(
                    "unknown envelope {other:?}, only `.`, `.repo` and `.rkey` are supported"
                ));
            }
        };
        Ok(Self {
            path: RecordPath::parse(path)?,
            envelope,
        })
    }

    fn pick(&self, reference: SubjectRef) -> Option<SubjectRef> {
        match self.envelope {
            Envelope::Itself => Some(reference),
            Envelope::Repo => repo_did(&reference).map(SubjectRef::Did),
            Envelope::Rkey => {
                let rkey = reference.as_uri()?.rkey()?;
                Did::new_owned(rkey.as_ref()).ok().map(SubjectRef::Did)
            }
        }
    }
}

#[derive(Debug, Deserialize)]
pub struct LinkDescriptor {
    /// constellation link source
    source: LinkSource,
    /// nsid of the sidecar payload to produce for this source
    #[serde(rename = "type")]
    ty: PayloadType,
    /// record paths into the inner response selecting targets for this payload
    #[serde(default)]
    targets: Option<Vec<String>>,
}

#[derive(Debug, Deserialize)]
pub struct EnrichInput {
    xrpc: String,
    #[serde(default)]
    params: Option<Map<String, Value>>,
    enrich: Vec<LinkDescriptor>,
    #[serde(default)]
    viewer: Option<Did>,
}

pub async fn enrich(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(input): Json<EnrichInput>,
) -> Result<Response, XrpcError> {
    let reader = viewer::reader(&headers, &state);
    let named = reader.is_some();
    let answer = Json(enriched(state, reader, input).await?).into_response();
    // the inner answer's cache-control is gone, and anything run as a viewer may be theirs alone
    Ok(if named { no_store(answer) } else { answer })
}

async fn enriched(
    state: AppState,
    reader: Option<(&str, Verified)>,
    input: EnrichInput,
) -> Result<Value, XrpcError> {
    let (token, verified) = reader.unzip();
    let mut seen_descriptors = HashSet::new();
    let mut descriptors = Vec::new();
    for (descriptor_index, descriptor) in input.enrich.iter().enumerate() {
        if !KNOWN_TYPES.contains(&descriptor.ty.as_str()) {
            return Err(descriptor_error(&descriptor.source, "unknown enrich type"));
        }
        validate_source(&descriptor.source, &descriptor.ty)?;
        if descriptor.ty.as_str() == TYPE_VIEWER && input.viewer.is_none() {
            return Err(descriptor_error(
                &descriptor.source,
                "viewer payloads require a viewer param",
            ));
        }
        let targets = descriptor
            .targets
            .as_ref()
            .map(|targets| {
                targets
                    .iter()
                    .enumerate()
                    .map(|(target_index, path)| {
                        Target::parse(path).map_err(|e| {
                            XrpcError::InvalidParams(format!(
                                "enrich[{descriptor_index}].targets[{target_index}] {path:?}: {e}"
                            ))
                        })
                    })
                    .collect::<Result<Vec<_>, _>>()
            })
            .transpose()?;
        if seen_descriptors.insert((
            &descriptor.source,
            &descriptor.ty,
            descriptor.targets.as_deref(),
        )) {
            descriptors.push((descriptor, targets));
        }
    }

    let nsid =
        Nsid::new_owned(&input.xrpc).map_err(|e| XrpcError::InvalidParams(format!("xrpc: {e}")))?;
    let inner = run_inner(&state, &nsid, input.params.unwrap_or_default(), token).await?;
    if descriptors.is_empty() {
        return Ok(json!({ "output": inner, "data": {} }));
    }

    let mut data = Map::new();
    let mut refs_by_targets: HashMap<Option<&[String]>, Vec<SubjectRef>> = HashMap::new();
    let mut minidoc_targets: HashMap<Did<DefaultStr>, Vec<LinkSource>> = HashMap::new();
    let mut view_targets: HashMap<SubjectRef, Vec<(LinkSource, PayloadType)>> = HashMap::new();
    let mut reaction_targets: Vec<(SubjectRef, LinkSource)> = Vec::new();
    for (descriptor, targets) in descriptors {
        let refs = refs_by_targets
            .entry(descriptor.targets.as_deref())
            .or_insert_with(|| {
                let mut refs: Vec<SubjectRef> = Vec::new();
                let mut seen: HashSet<SubjectRef> = HashSet::new();
                match &targets {
                    Some(targets) => {
                        for target in targets {
                            for node in walk_path(&target.path, [&inner]) {
                                if let Some(reference) = ref_of(node).and_then(|r| target.pick(r))
                                    && seen.insert(reference.clone())
                                {
                                    refs.push(reference);
                                }
                            }
                        }
                    }
                    None => discover_refs(&inner, &mut refs, &mut seen),
                }
                // the authority of every at-uri is a reference too
                // this lets each enrich address record authors
                let authorities: Vec<SubjectRef> = refs
                    .iter()
                    .filter_map(|reference| repo_did(reference).map(SubjectRef::Did))
                    .collect();
                for authority in authorities {
                    if seen.insert(authority.clone()) {
                        refs.push(authority);
                    }
                }
                refs
            });
        for reference in refs.iter() {
            let Some(subject) = applicable_subject(descriptor, reference)? else {
                continue;
            };
            match descriptor.ty.as_str() {
                TYPE_COUNT | TYPE_DISTINCT_AUTHORS | TYPE_VIEWER => {
                    let private = repo_did(&subject)
                        .is_some_and(|did| state.private.refuses(&did, verified.as_ref()));
                    let kind = edge_kind(&descriptor.source)?;
                    let key = EdgeKey::new(kind, subject.clone());
                    let result = match (private, descriptor.ty.as_str()) {
                        (true, TYPE_VIEWER) => Value::Null,
                        (true, _) => Value::from(0u64),
                        (false, TYPE_COUNT) => Value::from(state.edges.count(&key)),
                        (false, TYPE_DISTINCT_AUTHORS) => {
                            Value::from(state.edges.count_distinct_authors(&key))
                        }
                        (false, _) => {
                            let viewer = input.viewer.as_ref().expect("viewer param present");
                            match state.edges.viewer_source(&key, viewer) {
                                Some(uri) => Value::String(uri.to_string()),
                                None => Value::Null,
                            }
                        }
                    };
                    put(
                        &mut data,
                        subject.as_str(),
                        descriptor.source.as_str(),
                        descriptor.ty.as_str(),
                        result,
                    );
                }
                TYPE_MINIDOC => {
                    if let Some(target) = repo_did(&subject) {
                        push_unique(
                            minidoc_targets.entry(target).or_default(),
                            &descriptor.source,
                        );
                    }
                }
                TYPE_LABELS => {
                    let Some(moderation) = state.moderation.as_ref() else {
                        continue;
                    };
                    let labels = moderation.labels(&subject);
                    if labels.is_empty() {
                        continue;
                    }
                    let payload = serde_json::to_value(Labels {
                        labels,
                        extra_data: None,
                    })
                    .map_err(|e| XrpcError::Internal(format!("labels encode: {e}")))?;
                    put(
                        &mut data,
                        subject.as_str(),
                        descriptor.source.as_str(),
                        descriptor.ty.as_str(),
                        payload,
                    );
                }
                TYPE_REACTIONS => {
                    push_unique(&mut reaction_targets, &(subject, descriptor.source.clone()));
                }
                TYPE_REPO_VIEW_BASIC | TYPE_REPO_VIEW_BASIC_LEGACY => {
                    push_unique(
                        view_targets.entry(subject).or_default(),
                        &(descriptor.source.clone(), descriptor.ty.clone()),
                    );
                }
                _ => unreachable!("validated above!"),
            }
        }
    }

    let viewer = input.viewer.as_ref();
    let verified = verified.as_ref();
    let views: Vec<_> = stream::iter(view_targets.into_iter().map(|(subject, asked)| {
        let state = &state;
        async move {
            let view = hydrate_repo_view(state, viewer, verified, &subject).await?;
            Some((subject, asked, view))
        }
    }))
    .buffer_unordered(FETCH_CONCURRENCY)
    .filter_map(std::future::ready)
    .collect()
    .await;
    for (subject, asked, view) in views {
        for (source, ty) in asked {
            put(
                &mut data,
                subject.as_str(),
                source.as_str(),
                ty.as_str(),
                view.clone(),
            );
        }
    }

    for (subject, source, payload) in reactions(&state, viewer, reaction_targets).await {
        for reactor in payload.reactions.iter().flat_map(|r| &r.reactors) {
            push_unique(minidoc_targets.entry(reactor.clone()).or_default(), &source);
        }
        let payload = serde_json::to_value(payload)
            .map_err(|e| XrpcError::Internal(format!("reactions encode: {e}")))?;
        put(
            &mut data,
            subject.as_str(),
            source.as_str(),
            TYPE_REACTIONS,
            payload,
        );
    }

    let docs = cached_minidocs(&state, minidoc_targets);
    for (target, sources, doc) in docs {
        for source in sources {
            put(
                &mut data,
                target.as_str(),
                source.as_str(),
                TYPE_MINIDOC,
                doc.clone(),
            );
        }
    }

    Ok(json!({ "output": inner, "data": data }))
}

fn push_unique<T: PartialEq + Clone>(items: &mut Vec<T>, item: &T) {
    if !items.contains(item) {
        items.push(item.clone());
    }
}

fn put(data: &mut Map<String, Value>, reference: &str, source: &str, ty: &str, payload: Value) {
    let per_ref = data
        .entry(reference.to_owned())
        .or_insert_with(|| Value::Object(Map::new()));
    let Value::Object(per_ref) = per_ref else {
        return;
    };
    let per_source = per_ref
        .entry(source.to_owned())
        .or_insert_with(|| Value::Object(Map::new()));
    if let Value::Object(per_source) = per_source {
        per_source.insert(ty.to_owned(), payload);
    }
}

async fn reactions(
    state: &AppState,
    viewer: Option<&Did<DefaultStr>>,
    targets: Vec<(SubjectRef, LinkSource)>,
) -> Vec<(SubjectRef, LinkSource, Reactions)> {
    if targets.is_empty() {
        return Vec::new();
    }
    let keys: Vec<EdgeKey> = targets
        .iter()
        .map(|(subject, _)| EdgeKey::new(nsid_static(REACTION_KIND), subject.clone()))
        .collect();
    let mine = viewer
        .map(|viewer| state.edges.viewer_reactions(&keys, viewer))
        .unwrap_or_default();
    let own_uris: Vec<AtUri<DefaultStr>> = mine
        .values()
        .flatten()
        .map(|(_, uri)| uri.clone())
        .collect();
    let cids: HashMap<AtUri<DefaultStr>, Cid<DefaultStr>> =
        stream::iter(own_uris.into_iter().map(|uri| async move {
            let expected = crate::ExpectedNsid::from_static(REACTION_KIND);
            let (body, _) = crate::resolve(state, None, expected, uri.clone())
                .await
                .ok()?;
            Some((uri, body.cid.clone()))
        }))
        .buffer_unordered(FETCH_CONCURRENCY)
        .filter_map(std::future::ready)
        .collect()
        .await;
    targets
        .into_iter()
        .zip(keys)
        .filter_map(|((subject, source), key)| {
            let summaries = state.edges.reaction_summaries(&key, REACTORS_PER_KIND);
            if summaries.is_empty() {
                return None;
            }
            let own = mine.get(&key);
            let reactions = summaries
                .into_iter()
                .map(|summary| ReactionSummary {
                    reaction: summary.kind.wire().into(),
                    count: i64::try_from(summary.count).unwrap_or(i64::MAX),
                    reactors: summary.reactors,
                    viewer: own
                        .and_then(|own| own.iter().find(|(kind, _)| *kind == summary.kind))
                        .map(|(_, uri)| ViewerReaction {
                            cid: cids.get(uri).cloned(),
                            uri: uri.clone(),
                            extra_data: None,
                        }),
                    extra_data: None,
                })
                .collect();
            Some((
                subject,
                source,
                Reactions {
                    reactions,
                    extra_data: None,
                },
            ))
        })
        .collect()
}

fn cached_minidocs(
    state: &AppState,
    targets: HashMap<Did<DefaultStr>, Vec<LinkSource>>,
) -> Vec<(Did<DefaultStr>, Vec<LinkSource>, Value)> {
    targets
        .into_iter()
        .filter_map(|(did, sources)| {
            state
                .identity
                .get_by_did(&did)
                .ok()
                .and_then(|doc| serde_json::to_value(doc).ok())
                .map(|doc| (did, sources, doc))
        })
        .collect()
}

/// a repo that can't be built is left out, so one broken record leaves a gap
/// instead of failing the whole page
async fn hydrate_repo_view(
    state: &AppState,
    viewer: Option<&Did<DefaultStr>>,
    verified: Option<&Verified>,
    subject: &SubjectRef,
) -> Option<Value> {
    let view = match subject {
        SubjectRef::Did(did) => build_repo_view_basic(state, viewer, verified, did)
            .await
            .ok()?,
        SubjectRef::Uri(uri) if view_type(&uri.collection()?).is_some() => {
            build_repo_view_basic(state, viewer, verified, &owner_did_from_aturi(uri)?)
                .await
                .ok()?
        }
        SubjectRef::Uri(_) => return None,
        SubjectRef::Global => return None,
    };
    serde_json::to_value(view).ok()
}

fn is_repo_view(ty: &str) -> bool {
    ty == TYPE_REPO_VIEW_BASIC || ty == TYPE_REPO_VIEW_BASIC_LEGACY
}

/// the only place enrich knows which collections have views
fn view_type<S: Bos<str> + AsRef<str>>(collection: &Nsid<S>) -> Option<&'static str> {
    match collection.as_str() {
        "org.tangled.repo.manifest" => Some(TYPE_REPO_VIEW_BASIC),
        _ => None,
    }
}

fn descriptor_error(source: &LinkSource, msg: &str) -> XrpcError {
    XrpcError::InvalidParams(format!("enrich {}: {msg}", source.as_str()))
}

fn validate_source(source: &LinkSource, ty: &PayloadType) -> Result<(), XrpcError> {
    if ty.as_str() == TYPE_REACTIONS {
        return if source.collection.as_ref() == REACTION_KIND && source.path == SourcePath::Subject
        {
            Ok(())
        } else {
            Err(descriptor_error(
                source,
                "reactions are counted on their subject; try org.tangled.feed.reaction:subject",
            ))
        };
    }
    if ty.as_str() == TYPE_LABELS {
        return match source.path {
            SourcePath::Itself | SourcePath::Repo => Ok(()),
            SourcePath::Subject => Err(descriptor_error(
                source,
                "labels are on the record itself or its repo; try collection:. or collection:.repo",
            )),
        };
    }
    match source.path {
        SourcePath::Itself => match view_type(&source.collection) {
            Some(_) if is_repo_view(ty.as_str()) => Ok(()),
            Some(view) => Err(descriptor_error(
                source,
                &format!("the record itself only hydrates into {view}"),
            )),
            None => Err(descriptor_error(
                source,
                "collection has no view to hydrate",
            )),
        },
        _ if is_repo_view(ty.as_str()) => Err(descriptor_error(
            source,
            "views hydrate the record itself; try collection:.",
        )),
        SourcePath::Subject => subject_shape(&source.collection)
            .map(|_| ())
            .ok_or_else(|| descriptor_error(source, "unknown collection")),
        // minidocs read the uri's authority straight out of the response, only
        // edge payloads need the author index
        SourcePath::Repo if ty.as_str() == TYPE_MINIDOC => Ok(()),
        SourcePath::Repo => mirror_kind(&source.collection)
            .map(|_| ())
            .ok_or_else(|| descriptor_error(source, "collection has no author index")),
    }
}

fn repo_did(reference: &SubjectRef) -> Option<Did<DefaultStr>> {
    match reference {
        SubjectRef::Did(did) => Some(did.clone()),
        SubjectRef::Uri(uri) => match uri.authority() {
            AtIdentifier::Did(did) => Some(did.clone().into_static()),
            AtIdentifier::Handle(_) => None,
        },
        SubjectRef::Global => None,
    }
}

/// the subject an edge lookup or payload should be keyed by, or None if the
/// descriptor's shape doesn't apply to this ref, eg. a did-only source asked
/// about an at-uri. `.repo` sources normalize to the repo did
fn applicable_subject(
    descriptor: &LinkDescriptor,
    reference: &SubjectRef,
) -> Result<Option<SubjectRef>, XrpcError> {
    match descriptor.source.path {
        SourcePath::Subject => {
            let (_, shape) = subject_shape(&descriptor.source.collection)
                .ok_or_else(|| descriptor_error(&descriptor.source, "unknown collection"))?;
            Ok(shape_accepts(shape, reference).then(|| reference.clone()))
        }
        SourcePath::Repo => Ok(repo_did(reference).map(SubjectRef::Did)),
        // repos are mostly referenced by their repo did, not their record uri
        SourcePath::Itself => Ok(match reference {
            SubjectRef::Did(_) if descriptor.ty.as_str() == TYPE_LABELS => None,
            SubjectRef::Did(_) => Some(reference.clone()),
            SubjectRef::Uri(uri) => uri
                .collection()
                .is_some_and(|c| c.as_ref() == descriptor.source.collection.as_ref())
                .then(|| reference.clone()),
            SubjectRef::Global => None,
        }),
    }
}

/// the edge kind behind a source for stats payloads
fn edge_kind(source: &LinkSource) -> Result<Nsid<DefaultStr>, XrpcError> {
    let kind = match source.path {
        SourcePath::Subject => subject_shape(&source.collection)
            .map(|(nsid, _)| nsid)
            .ok_or_else(|| descriptor_error(source, "unknown collection"))?,
        SourcePath::Repo => mirror_kind(&source.collection)
            .ok_or_else(|| descriptor_error(source, "collection has no author index"))?,
        SourcePath::Itself => return Err(descriptor_error(source, "not index-backed")),
    };
    Ok(nsid_static(kind))
}

/// mismatch means skip, not reject
fn shape_accepts(shape: SubjectShape, reference: &SubjectRef) -> bool {
    match (shape, reference) {
        (SubjectShape::BareDid, SubjectRef::Did(_)) => true,
        (SubjectShape::Collection(expected), SubjectRef::Uri(uri)) => {
            uri.collection().is_some_and(|c| c.as_ref() == expected)
        }
        (SubjectShape::OneOfCollections(allowed), SubjectRef::Uri(uri))
        | (SubjectShape::BareDidOrOneOfCollections(allowed), SubjectRef::Uri(uri)) => uri
            .collection()
            .is_some_and(|c| allowed.contains(&c.as_ref())),
        (SubjectShape::BareDidOrOneOfCollections(_), SubjectRef::Did(_)) => true,
        (SubjectShape::BareDidOrAnyAtUri, SubjectRef::Did(_)) => true,
        (SubjectShape::BareDidOrAnyAtUri, SubjectRef::Uri(_)) => true,
        (SubjectShape::AnyAtUri, SubjectRef::Uri(_)) => true,
        _ => false,
    }
}

/// a value counts as a reference if it is a did string or an at-uri string
/// with collection and rkey, or a {uri, cid} strong ref
fn ref_of(value: &Value) -> Option<SubjectRef> {
    let candidate = match value {
        Value::String(s) => Some(s.as_str()),
        Value::Object(o) => o
            .get("uri")
            .and_then(Value::as_str)
            .filter(|_| o.contains_key("cid")),
        _ => None,
    };
    let candidate = candidate?;
    if candidate.starts_with("did:") {
        Did::<DefaultStr>::new_owned(candidate)
            .ok()
            .map(SubjectRef::Did)
    } else if candidate.starts_with("at://") {
        AtUri::<DefaultStr>::new_owned(candidate)
            .ok()
            .filter(|u| {
                matches!(u.authority(), AtIdentifier::Did(_))
                    && u.collection().is_some()
                    && u.rkey().is_some()
            })
            .map(SubjectRef::Uri)
    } else {
        None
    }
}

fn collect_ref(value: &Value, refs: &mut Vec<SubjectRef>, seen: &mut HashSet<SubjectRef>) {
    if let Some(reference) = ref_of(value)
        && seen.insert(reference.clone())
    {
        refs.push(reference);
    }
}

fn discover_refs(value: &Value, refs: &mut Vec<SubjectRef>, seen: &mut HashSet<SubjectRef>) {
    collect_ref(value, refs, seen);
    match value {
        Value::Array(items) => {
            for item in items {
                discover_refs(item, refs, seen);
            }
        }
        Value::Object(map) => {
            for v in map.values() {
                discover_refs(v, refs, seen);
            }
        }
        _ => {}
    }
}

// a cookie's token goes in as the header because the inner request never leaves the process
async fn run_inner(
    state: &AppState,
    nsid: &Nsid<DefaultStr>,
    params: Map<String, Value>,
    token: Option<&str>,
) -> Result<Value, XrpcError> {
    let qs = encode_params(&params);
    let uri = format!("/xrpc/{nsid}?{qs}");
    let mut request = Request::builder().method("GET").uri(&uri);
    if let Some(token) = token {
        request = request.header(viewer::X_TANGLED_VIEWER, token);
    }
    let request = request
        .body(Body::empty())
        .map_err(|e| XrpcError::Internal(format!("inner request: {e}")))?;
    let response = state
        .self_router()
        .oneshot(request)
        .await
        .map_err(|e| XrpcError::Internal(format!("inner dispatch: {e}")))?;
    if response.status() == StatusCode::NOT_FOUND {
        let bytes = to_bytes(response.into_body(), usize::MAX)
            .await
            .map_err(|e| XrpcError::Internal(format!("inner response: {e}")))?;
        return Err(bytes
            .is_empty()
            .then(|| XrpcError::InvalidParams(format!("unknown or unenrichable query: {nsid}")))
            .unwrap_or(XrpcError::NotFound));
    }
    finish(response).await
}

fn encode_params(params: &Map<String, Value>) -> String {
    let mut out = url::form_urlencoded::Serializer::new(String::new());
    for (key, value) in params {
        match value {
            Value::Array(items) => {
                for item in items {
                    if let Some(scalar) = scalar_str(item) {
                        out.append_pair(key, &scalar);
                    }
                }
            }
            _ => {
                if let Some(scalar) = scalar_str(value) {
                    out.append_pair(key, &scalar);
                }
            }
        }
    }
    out.finish()
}

fn scalar_str(value: &Value) -> Option<String> {
    match value {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        Value::Bool(b) => Some(b.to_string()),
        _ => None,
    }
}

async fn finish(resp: Response) -> Result<Value, XrpcError> {
    let status = resp.status();
    let bytes = to_bytes(resp.into_body(), usize::MAX)
        .await
        .map_err(|e| XrpcError::Internal(format!("inner response: {e}")))?;
    if !status.is_success() {
        let msg = String::from_utf8_lossy(&bytes).into_owned();
        return Err(match status {
            StatusCode::BAD_REQUEST => match invalid_query_message(&bytes) {
                Some(query_msg) => XrpcError::InvalidQuery(query_msg),
                None => XrpcError::InvalidParams(msg),
            },
            StatusCode::NOT_FOUND => XrpcError::NotFound,
            StatusCode::SERVICE_UNAVAILABLE => XrpcError::Overloaded,
            _ => XrpcError::UpstreamUnavailable(format!("inner query ({status}): {msg}")),
        });
    }
    serde_json::from_slice(&bytes)
        .map_err(|e| XrpcError::Internal(format!("inner response decode: {e}")))
}

#[derive(Deserialize)]
struct InnerError {
    error: String,
    message: String,
}

/// gets the message of an inner InvalidQuery error
fn invalid_query_message(body: &[u8]) -> Option<String> {
    let inner: InnerError = serde_json::from_slice(body).ok()?;
    (inner.error == "InvalidQuery").then_some(inner.message)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn inner_invalid_query_keeps_its_message() {
        let body = br#"{"error":"InvalidQuery","message":"`is:nope` is not valid"}"#;
        assert_eq!(
            invalid_query_message(body).as_deref(),
            Some("`is:nope` is not valid")
        );
        assert!(invalid_query_message(br#"{"error":"InvalidRequest","message":"x"}"#).is_none());
        assert!(invalid_query_message(b"not json").is_none());
    }

    #[test]
    fn collects_dids_uris_and_strong_refs() {
        let mut refs = Vec::new();
        let mut seen = HashSet::new();
        collect_ref(&json!("did:plc:abc"), &mut refs, &mut seen);
        collect_ref(
            &json!("at://did:plc:abc/sh.tangled.repo/x"),
            &mut refs,
            &mut seen,
        );
        collect_ref(
            &json!({"uri": "at://did:plc:abc/sh.tangled.repo/y", "cid": "bafy"}),
            &mut refs,
            &mut seen,
        );
        collect_ref(&json!("at://did:plc:abc"), &mut refs, &mut seen);
        collect_ref(&json!("oppi.li"), &mut refs, &mut seen);
        collect_ref(&json!("did:plc:abc"), &mut refs, &mut seen);
        assert_eq!(refs.len(), 3);
    }

    #[test]
    fn targets_pick_a_ref_or_its_envelope() {
        let follow = json!({"uri": "at://did:plc:fan/org.tangled.graph.follow/did:plc:star"});
        let pick = |raw: &str| {
            let target = Target::parse(raw).unwrap();
            walk_path(&target.path, [&follow])
                .into_iter()
                .filter_map(|node| ref_of(node).and_then(|r| target.pick(r)))
                .map(|r| r.as_str().to_owned())
                .collect::<Vec<_>>()
        };
        let whole = "at://did:plc:fan/org.tangled.graph.follow/did:plc:star";
        assert_eq!(pick("uri"), [whole]);
        assert_eq!(pick("uri:."), [whole]);
        assert_eq!(pick("uri:.repo"), ["did:plc:fan"]);
        assert_eq!(pick("uri:.rkey"), ["did:plc:star"]);
        let star = json!({"uri": "at://did:plc:fan/org.tangled.feed.star/3kabc"});
        let target = Target::parse("uri:.rkey").unwrap();
        assert!(target.pick(ref_of(&star["uri"]).unwrap()).is_none());
        assert!(Target::parse("uri:.collection").is_err());
        assert!(Target::parse("uri:subject").is_err());
    }

    #[test]
    fn repo_did_normalizes_uri_authorities() {
        let uri = SubjectRef::Uri(AtUri::new_owned("at://did:plc:abc/sh.tangled.repo/x").unwrap());
        let bare = SubjectRef::Did(Did::new_owned("did:plc:abc").unwrap());
        assert_eq!(
            repo_did(&uri).as_ref().map(|d| d.as_str()),
            Some("did:plc:abc")
        );
        assert_eq!(
            repo_did(&bare).as_ref().map(|d| d.as_str()),
            Some("did:plc:abc")
        );
        assert_eq!(repo_did(&SubjectRef::Global), None);
    }

    #[test]
    fn parses_link_sources_and_payload_types() {
        let source = LinkSource::parse("org.tangled.feed.star:subject").unwrap();
        assert_eq!(source.collection.as_ref(), "org.tangled.feed.star");
        assert_eq!(source.path, SourcePath::Subject);
        let source = LinkSource::parse("org.tangled.graph.follow:.repo").unwrap();
        assert_eq!(source.path, SourcePath::Repo);
        assert!(LinkSource::parse("org.tangled.feed.star").is_err());
        assert!(LinkSource::parse("org.tangled.feed.star:.rkey").is_err());
        assert!(LinkSource::parse("not an nsid:subject").is_err());
        let source = LinkSource::parse("sh.tangled.repo:.").unwrap();
        assert_eq!(source.path, SourcePath::Itself);

        let ty = PayloadType::parse(TYPE_MINIDOC).unwrap();
        assert_eq!(ty.nsid.as_ref(), "blue.microcosm.identity.resolveMiniDoc");
        assert_eq!(ty.fragment.as_deref(), None);
        let ty = PayloadType::parse(TYPE_COUNT).unwrap();
        assert_eq!(ty.nsid.as_ref(), "org.tangled.query.enrichResponse");
        assert_eq!(ty.fragment.as_deref(), Some("count"));
        assert!(PayloadType::parse("org.tangled.query.enrichResponse#").is_err());
        assert!(PayloadType::parse("nope#count").is_err());
    }

    #[test]
    fn labels_read_the_record_or_its_repo() {
        let labels = PayloadType::parse(TYPE_LABELS).unwrap();
        for ok in [
            "org.tangled.actor.profile:.",
            "org.tangled.feed.comment:.repo",
        ] {
            assert!(validate_source(&LinkSource::parse(ok).unwrap(), &labels).is_ok());
        }
        let subject = LinkSource::parse("org.tangled.feed.star:subject").unwrap();
        assert!(validate_source(&subject, &labels).is_err());
    }
}
