use std::path::Path;

use axum::extract::State;
use gix::ObjectId;
use itertools::Itertools as _;
use jacquard_axum::{ExtractXrpc, XrpcResponse};
use jacquard_common::types::collection::Collection as _;
use jacquard_common::types::ident::AtIdentifier;
use jacquard_common::types::nsid::Nsid;
use jacquard_common::types::string::{AtUri, Cid, Did, RecordKey, Rkey};
use jacquard_common::{SmolStr, ToSmolStr as _};
use knot_cob2::index::OriginIndex;
use knot_cob2::{Address, Store};
use knot_types::{Oid, RecordBody};
use lexicons::org_tangled::temp::repo::list_record_origins;
use lexicons::org_tangled::temp::track::list_ticket_events::{
    self, ListTicketEventsOutputEventsItem as TicketEvent,
};
use lexicons::org_tangled::track::ticket::Ticket;
use lexicons::sh_tangled::repo::list_cob_versions;

use crate::{
    AppState,
    blocking::{BlockingKind, blocking},
    error::XrpcError,
};

const DEFAULT_LIMIT: i64 = 100;
const MAX_LIMIT: i64 = 500;
const MAX_EVENTS_LIMIT: i64 = 1000;
const DEFAULT_ORIGINS_LIMIT: i64 = 500;
const MAX_ORIGINS_LIMIT: i64 = 1000;

fn internal(e: impl std::fmt::Display) -> XrpcError {
    XrpcError::Internal(e.to_string())
}

pub(crate) async fn list_cob_versions(
    State(state): State<AppState>,
    ExtractXrpc(args): ExtractXrpc<list_cob_versions::ListCobVersionsRequest>,
) -> Result<XrpcResponse<list_cob_versions::ListCobVersionsRequest>, XrpcError> {
    let uri = args.uri;
    let invalid = |m: &str| XrpcError::InvalidRequest(m.to_owned());
    let AtIdentifier::Did(did) = uri.authority() else {
        return Err(invalid("the URI's authority must be a DID"));
    };
    let did = Did::new_owned(did.as_str()).map_err(|_| invalid("invalid DID"))?;
    tracing::Span::current().record("repo", did.as_str());
    let (Some(collection), Some(rkey)) = (uri.collection(), uri.rkey()) else {
        return Err(invalid("the URI must name a record"));
    };
    let address = Address::new(
        versioned(collection.as_str())?,
        Rkey::new_owned(rkey.as_str()).map_err(|_| invalid("invalid rkey"))?,
    );
    let newest_first = match args.order.as_deref() {
        None | Some("" | "asc") => false,
        Some("desc") => true,
        Some(_) => return Err(invalid("order must be 'asc' or 'desc'")),
    };
    let limit = args.limit.unwrap_or(DEFAULT_LIMIT);
    if !(1..=MAX_LIMIT).contains(&limit) {
        return Err(XrpcError::InvalidRequest(format!(
            "limit must be between 1 and {MAX_LIMIT}"
        )));
    }
    let offset = args
        .cursor
        .as_deref()
        .map(|cursor| {
            cursor
                .parse::<usize>()
                .map_err(|_| XrpcError::InvalidRequest(format!("invalid cursor {cursor:?}")))
        })
        .transpose()?
        .unwrap_or(0);
    let path = state.layout.repo_path(&did);

    blocking(&state.blocking, BlockingKind::Git, move || {
        versions(
            &path,
            &did,
            uri,
            &address,
            newest_first,
            offset,
            limit as usize,
        )
    })
    .await?
    .map(XrpcResponse)
}

pub(crate) async fn list_record_origins(
    State(state): State<AppState>,
    ExtractXrpc(args): ExtractXrpc<list_record_origins::ListRecordOriginsRequest>,
) -> Result<XrpcResponse<list_record_origins::ListRecordOriginsRequest>, XrpcError> {
    let did = Did::new_owned(args.repo.as_str())
        .map_err(|_| XrpcError::InvalidRequest("invalid DID".to_owned()))?;
    tracing::Span::current().record("repo", did.as_str());
    let collection = versioned(args.collection.as_str())?;
    let limit = args.limit.unwrap_or(DEFAULT_ORIGINS_LIMIT);
    if !(1..=MAX_ORIGINS_LIMIT).contains(&limit) {
        return Err(XrpcError::InvalidRequest(format!(
            "limit must be between 1 and {MAX_ORIGINS_LIMIT}"
        )));
    }
    let after = args
        .cursor
        .as_deref()
        .map(|cursor| {
            Rkey::new_owned(cursor)
                .map_err(|_| XrpcError::InvalidRequest(format!("invalid cursor {cursor:?}")))
        })
        .transpose()?;
    let path = state.layout.repo_path(&did);

    blocking(&state.blocking, BlockingKind::Git, move || {
        let (origins, cursor) = origins(&path, &did, &collection, after.as_ref(), limit as usize)?;
        Ok(list_record_origins::ListRecordOriginsOutput {
            collection: args.collection,
            cursor,
            origins,
            repo: args.repo,
            extra_data: Default::default(),
        })
    })
    .await?
    .map(XrpcResponse)
}

pub(crate) async fn list_ticket_events(
    State(state): State<AppState>,
    ExtractXrpc(args): ExtractXrpc<list_ticket_events::ListTicketEventsRequest>,
) -> Result<XrpcResponse<list_ticket_events::ListTicketEventsRequest>, XrpcError> {
    let uri = args.ticket;
    let invalid = |m: &str| XrpcError::InvalidRequest(m.to_owned());
    let AtIdentifier::Did(did) = uri.authority() else {
        return Err(invalid("the URI's authority must be a DID"));
    };
    let did = Did::new_owned(did.as_str()).map_err(|_| invalid("invalid DID"))?;
    tracing::Span::current().record("repo", did.as_str());
    let (Some(collection), Some(rkey)) = (uri.collection(), uri.rkey()) else {
        return Err(invalid("the URI must name a record"));
    };
    if collection.as_str() != <Ticket>::NSID {
        return Err(invalid("the URI must name a ticket"));
    }
    let address = Address::new(
        Nsid::new_static(<Ticket>::NSID).map_err(internal)?,
        Rkey::new_owned(rkey.as_str()).map_err(|_| invalid("invalid rkey"))?,
    );
    let limit = args.limit.unwrap_or(DEFAULT_LIMIT);
    if !(1..=MAX_EVENTS_LIMIT).contains(&limit) {
        return Err(XrpcError::InvalidRequest(format!(
            "limit must be between 1 and {MAX_EVENTS_LIMIT}"
        )));
    }
    let after = args
        .cursor
        .as_deref()
        .map(|cursor| {
            cursor
                .split_once(':')
                .and_then(|(commit, sent)| {
                    Some((
                        ObjectId::from_hex(commit.as_bytes()).ok()?,
                        sent.parse().ok()?,
                    ))
                })
                .ok_or_else(|| XrpcError::InvalidRequest(format!("invalid cursor {cursor:?}")))
        })
        .transpose()?;
    let path = state.layout.repo_path(&did);

    blocking(&state.blocking, BlockingKind::Git, move || {
        let (events, cursor) = ticket_events(&path, &did, &address, after, limit as usize)?;
        Ok(list_ticket_events::ListTicketEventsOutput {
            cursor,
            events,
            extra_data: Default::default(),
        })
    })
    .await?
    .map(XrpcResponse)
}

/// Newest first. A cursor is `<commit>:<sent>`: the version whose events continue and how
/// many of them earlier pages already carried, so new edits don't shift later pages.
fn ticket_events(
    path: &Path,
    did: &Did,
    address: &Address,
    after: Option<(ObjectId, usize)>,
    limit: usize,
) -> Result<(Vec<TicketEvent>, Option<SmolStr>), XrpcError> {
    let not_found = || XrpcError::TicketNotFound(format!("no ticket at {address:?}"));
    let (repo, store) = chain(path).map_err(|e| match e {
        XrpcError::RepoNotFound { detail } => XrpcError::TicketNotFound(detail),
        e => e,
    })?;
    // ponytail: decodes the whole history on every page; index the events if tickets grow long
    let mut live = Vec::new();
    for version in store.list_record_versions(address).map_err(internal)? {
        let (body, editor) = stamped(&repo, version.blob, did)?;
        if body.is_tombstone() {
            // a deleted ticket has no changelog; an older deletion is skipped over
            if live.is_empty() {
                return Err(not_found());
            }
            continue;
        }
        let ticket: Ticket = serde_ipld_dagcbor::from_slice(body.as_bytes()).map_err(internal)?;
        live.push((version.commit, version.time, editor, ticket));
    }
    if live.is_empty() {
        return Err(not_found());
    }

    let mut events = Vec::new();
    let mut found = after.is_none();
    for ((commit, time, editor, new), (.., old)) in live.iter().tuple_windows() {
        let mut sent = 0;
        if !found {
            match after {
                Some((after, n)) if after == *commit => (found, sent) = (true, n),
                _ => continue,
            }
        }
        let diff = TicketEvent::from_diff(editor.clone(), time.clone(), old, new);
        for (i, event) in diff.into_iter().enumerate().skip(sent) {
            if events.len() == limit {
                return Ok((events, Some(format!("{commit}:{i}").into())));
            }
            events.push(event);
        }
    }
    if !found {
        return Err(XrpcError::InvalidRequest(
            "the cursor names no version of this ticket".to_owned(),
        ));
    }
    Ok((events, None))
}

/// One version per chain commit that wrote the record.
fn versions(
    path: &Path,
    did: &Did,
    uri: AtUri,
    address: &Address,
    newest_first: bool,
    offset: usize,
    limit: usize,
) -> Result<list_cob_versions::ListCobVersionsOutput, XrpcError> {
    let (repo, store) = chain(path)?;
    let mut versions = store.list_record_versions(address).map_err(internal)?;
    if versions.is_empty() {
        return Err(XrpcError::NotFound(format!(
            "no record at {}",
            uri.as_str()
        )));
    }
    if !newest_first {
        versions.reverse();
    }
    let total = versions.len();
    let end = offset.saturating_add(limit).min(total);
    let versions = versions
        .into_iter()
        .skip(offset)
        .take(limit)
        .map(|version| {
            let (body, editor) = stamped(&repo, version.blob, did)?;
            Ok(list_cob_versions::Version {
                change_id: version.commit.to_smolstr(),
                cid: (!body.is_tombstone()).then(|| Cid::ipld(version.cid)),
                created_at: version.time,
                editor,
                extra_data: Default::default(),
            })
        })
        .collect::<Result<Vec<_>, XrpcError>>()?;
    Ok(list_cob_versions::ListCobVersionsOutput {
        cursor: (end < total).then(|| end.to_smolstr()),
        total: Some(total as i64),
        uri,
        versions,
        extra_data: Default::default(),
    })
}

fn origins(
    path: &Path,
    did: &Did,
    collection: &Nsid,
    after: Option<&Rkey>,
    limit: usize,
) -> Result<(Vec<list_record_origins::Origin>, Option<SmolStr>), XrpcError> {
    let (repo, store) = chain(path)?;
    let index_path = OriginIndex::path(repo.git().git_dir());
    let mut index = OriginIndex::load(&index_path);
    index.catch_up_to_tip(&store).map_err(internal)?;
    if let Err(error) = index.save(&index_path) {
        tracing::warn!(%error, "couldn't save the origin index");
    }
    let mut page: Vec<_> = index
        .list_in_collection_after(collection, after)
        .take(limit + 1)
        .collect();
    let more = page.len() > limit;
    page.truncate(limit);
    let cursor = more
        .then(|| page.last().map(|(address, _)| address.rkey.to_smolstr()))
        .flatten();
    let origins = page
        .into_iter()
        .map(|(address, origin)| {
            Ok(list_record_origins::Origin {
                rkey: RecordKey::any_owned(address.rkey.as_str()).map_err(internal)?,
                author: stamped(&repo, origin.blob, did)?.1,
                change_id: origin.commit.to_smolstr(),
                created_at: origin.time.clone(),
                extra_data: Default::default(),
            })
        })
        .collect::<Result<Vec<_>, XrpcError>>()?;
    Ok((origins, cursor))
}

fn versioned(collection: &str) -> Result<Nsid, XrpcError> {
    if !knot_cobs::social_collections()
        .iter()
        .any(|social| social.as_str() == collection)
    {
        return Err(XrpcError::InvalidRequest(format!(
            "{collection} isn't a versioned collection"
        )));
    }
    Nsid::new_owned(collection).map_err(internal)
}

fn chain(path: &Path) -> Result<(knot_git::Repo, Store), XrpcError> {
    if !path.exists() {
        return Err(XrpcError::RepoNotFound {
            detail: format!("no mirror at {}", path.display()),
        });
    }
    let repo = knot_git::Repo::open(path).map_err(|e| XrpcError::RepoNotFound {
        detail: e.to_string(),
    })?;
    let store = Store::open(repo.git().clone());
    Ok((repo, store))
}

/// Records written without an `x-tngl-editor` name the repo itself.
fn stamped(
    repo: &knot_git::Repo,
    blob: ObjectId,
    did: &Did,
) -> Result<(RecordBody, Did), XrpcError> {
    let body =
        RecordBody::new(repo.read_blob(Oid::from(blob)).map_err(internal)?).map_err(internal)?;
    let editor = serde_ipld_dagcbor::from_slice::<knot_cobs::Editor>(body.as_bytes())
        .map_err(internal)?
        .editor;
    let editor = match editor {
        Some(editor) => Did::new_owned(editor.as_str()).map_err(internal)?,
        None => did.clone(),
    };
    Ok((body, editor))
}

#[cfg(test)]
mod tests {
    use jacquard_common::types::datetime::Datetime;
    use jacquard_common::types::integer::LimitedU32;
    use jacquard_common::types::tid::Tid;
    use jacquard_common::types::value::{Data, Object};
    use knot_cob2::index::MstIndex;

    use super::*;

    struct Mirror {
        dir: tempfile::TempDir,
        store: Store,
        mst: MstIndex,
        time: Datetime,
    }

    fn repo() -> Did {
        Did::new_owned("did:plc:repo").unwrap()
    }

    fn collection() -> Nsid {
        versioned(knot_cobs::social_collections()[0].as_str()).unwrap()
    }

    fn at(rkey: &str) -> Address {
        Address::new(collection(), Rkey::new_owned(rkey).unwrap())
    }

    fn by(editor: Option<&str>) -> Object {
        let mut record = Object([("$type".into(), Data::from(collection().as_str()))].into());
        if let Some(editor) = editor {
            record.0.insert("x-tngl-editor".into(), Data::from(editor));
        }
        record
    }

    fn ticket(editor: &str, title: &str, state: &str, assignees: &[&str]) -> Object {
        serde_json::from_value(serde_json::json!({
            "$type": <Ticket>::NSID,
            "x-tngl-editor": editor,
            "title": { "$type": "org.tangled.markup.markdown#inline", "text": title },
            "state": state,
            "createdAt": "2026-01-01T00:00:00Z",
            "assignees": assignees,
        }))
        .unwrap()
    }

    fn erased() -> Object {
        serde_ipld_dagcbor::from_slice(RecordBody::tombstone(None).as_bytes()).unwrap()
    }

    impl Mirror {
        fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            let store = Store::open(gix::init_bare(dir.path()).unwrap());
            Self {
                dir,
                store,
                mst: MstIndex::default(),
                time: Datetime::new(
                    chrono::DateTime::from_timestamp(1_700_000_000, 0)
                        .unwrap()
                        .fixed_offset(),
                ),
            }
        }

        fn put(&mut self, rkey: &str, record: Object) -> String {
            let mut tx = self.store.begin(&mut self.mst).unwrap();
            let expect = tx.cid_after_this_write(&at(rkey)).unwrap();
            tx.put(at(rkey), expect, record).unwrap();
            self.time = Datetime::new(*self.time.as_ref() + chrono::Duration::seconds(1));
            let rev = Tid::from_datetime(LimitedU32::MIN, self.time.as_ref().to_utc());
            let key = k256::ecdsa::SigningKey::from_slice(&[7; 32]).unwrap();
            let committed = tx.commit(&repo(), &key, |_| rev, &self.time).unwrap();
            committed.id.to_string()
        }

        fn versions(&self, rkey: &str) -> Vec<list_cob_versions::Version> {
            let uri = AtUri::new_owned(format!("at://{}/{}/{rkey}", repo().as_str(), collection()))
                .unwrap();
            versions(self.dir.path(), &repo(), uri, &at(rkey), false, 0, 100)
                .unwrap()
                .versions
        }

        fn events(
            &self,
            rkey: &str,
            after: Option<&str>,
            limit: usize,
        ) -> Result<(Vec<(String, String)>, Option<SmolStr>), XrpcError> {
            let after = after.map(|cursor| {
                let (commit, sent) = cursor.split_once(':').unwrap();
                (
                    ObjectId::from_hex(commit.as_bytes()).unwrap(),
                    sent.parse().unwrap(),
                )
            });
            let (events, cursor) =
                ticket_events(self.dir.path(), &repo(), &at(rkey), after, limit)?;
            let events = events
                .into_iter()
                .map(|event| match event {
                    TicketEvent::EventAssigned(e) => ("assigned".into(), e.actor.as_str().into()),
                    TicketEvent::EventLabeled(e) => ("labeled".into(), e.actor.as_str().into()),
                    TicketEvent::EventTitleChanged(e) => (
                        format!("title {}", e.to.text.as_str()),
                        e.actor.as_str().into(),
                    ),
                    TicketEvent::EventStateChanged(e) => (
                        format!("state {}", e.state.as_str()),
                        e.actor.as_str().into(),
                    ),
                    _ => unreachable!(),
                })
                .collect();
            Ok((events, cursor))
        }

        fn origins(
            &self,
            after: Option<&str>,
            limit: usize,
        ) -> (Vec<(String, String, String)>, Option<SmolStr>) {
            let after = after.map(|rkey| Rkey::new_owned(rkey).unwrap());
            let (origins, cursor) = origins(
                self.dir.path(),
                &repo(),
                &collection(),
                after.as_ref(),
                limit,
            )
            .unwrap();
            let origins = origins
                .into_iter()
                .map(|o| {
                    (
                        o.rkey.0.as_str().to_owned(),
                        o.author.as_str().to_owned(),
                        o.change_id.to_string(),
                    )
                })
                .collect();
            (origins, cursor)
        }
    }

    #[test]
    fn versions_read_oldest_first_from_the_chain() {
        let mut mirror = Mirror::new();
        let opened = mirror.put("a", by(Some("did:plc:amy")));
        mirror.put("b", by(Some("did:plc:bob")));
        let edited = mirror.put("a", by(Some("did:plc:maintainer")));
        let deleted = mirror.put("a", erased());

        let versions = mirror.versions("a");
        let seen: Vec<_> = versions
            .iter()
            .map(|v| {
                (
                    v.change_id.to_string(),
                    v.editor.as_str().to_owned(),
                    v.cid.is_some(),
                )
            })
            .collect();
        assert_eq!(
            seen,
            [
                (opened, "did:plc:amy".to_owned(), true),
                (edited, "did:plc:maintainer".to_owned(), true),
                (deleted, repo().as_str().to_owned(), false),
            ]
        );
    }

    #[test]
    fn origins_name_the_first_editor_and_page_by_rkey() {
        let mut mirror = Mirror::new();
        let c = mirror.put("c", by(Some("did:plc:cat")));
        let a = mirror.put("a", by(Some("did:plc:amy")));
        mirror.put("a", by(Some("did:plc:maintainer")));
        let b = mirror.put("b", by(None));

        let (first, cursor) = mirror.origins(None, 2);
        assert_eq!(
            first,
            [
                ("a".to_owned(), "did:plc:amy".to_owned(), a),
                ("b".to_owned(), repo().as_str().to_owned(), b),
            ]
        );
        assert_eq!(cursor.as_deref(), Some("b"));
        let (rest, cursor) = mirror.origins(Some("b"), 2);
        assert_eq!(rest, [("c".to_owned(), "did:plc:cat".to_owned(), c)]);
        assert_eq!(cursor, None);
    }

    #[test]
    fn ticket_events_read_newest_first_and_page_by_version() {
        let mut mirror = Mirror::new();
        mirror.put("a", ticket("did:plc:amy", "crash", "open", &[]));
        mirror.put("b", ticket("did:plc:bob", "other", "open", &[]));
        mirror.put(
            "a",
            ticket(
                "did:plc:maintainer",
                "crash on boot",
                "open",
                &["did:plc:amy"],
            ),
        );
        let closed = mirror.put(
            "a",
            ticket("did:plc:amy", "crash on boot", "closed", &["did:plc:amy"]),
        );

        let amy = || "did:plc:amy".to_owned();
        let maintainer = || "did:plc:maintainer".to_owned();
        let (all, cursor) = mirror.events("a", None, 100).unwrap();
        assert_eq!(
            all,
            [
                ("state closed".to_owned(), amy()),
                ("assigned".to_owned(), maintainer()),
                ("title crash on boot".to_owned(), maintainer()),
            ]
        );
        assert_eq!(cursor, None);

        let (first, cursor) = mirror.events("a", None, 2).unwrap();
        assert_eq!(first, all[..2]);
        let cursor = cursor.unwrap();
        // a later edit doesn't shift the page the cursor points at
        mirror.put(
            "a",
            ticket("did:plc:amy", "crash on boot", "open", &["did:plc:amy"]),
        );
        let (rest, cursor) = mirror.events("a", Some(&cursor), 2).unwrap();
        assert_eq!(rest, all[2..]);
        assert_eq!(cursor, None);

        let stale = format!("{closed}:9");
        assert!(mirror.events("b", Some(&stale), 2).is_err());
    }

    #[test]
    fn deleted_ticket_is_not_found() {
        let mut mirror = Mirror::new();
        mirror.put("a", ticket("did:plc:amy", "crash", "open", &[]));
        mirror.put("a", erased());
        assert!(matches!(
            mirror.events("a", None, 10),
            Err(XrpcError::TicketNotFound(_))
        ));
        assert!(matches!(
            mirror.events("missing", None, 10),
            Err(XrpcError::TicketNotFound(_))
        ));
    }

    #[test]
    fn unmirrored_repo_is_not_found() {
        let missing = Path::new("/nonexistent/knotmirror/repo");
        assert!(matches!(
            origins(missing, &repo(), &collection(), None, 10),
            Err(XrpcError::RepoNotFound { .. })
        ));
    }

    #[test]
    fn unknown_collection_is_invalid() {
        assert!(matches!(
            versioned("app.bsky.feed.post"),
            Err(XrpcError::InvalidRequest(_))
        ));
    }
}
