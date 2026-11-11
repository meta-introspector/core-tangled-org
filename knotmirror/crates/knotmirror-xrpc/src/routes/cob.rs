use axum::extract::State;
use gix::ObjectId;
use jacquard_axum::{ExtractXrpc, XrpcResponse};
use jacquard_common::types::ident::AtIdentifier;
use jacquard_common::types::nsid::Nsid;
use jacquard_common::types::string::{AtUri, Cid, Did, RecordKey, Rkey};
use jacquard_common::{SmolStr, ToSmolStr as _};
use knot_cob2::index::OriginIndex;
use knot_cob2::{Address, Store};
use knot_types::{Oid, RecordBody};
use lexicons::org_tangled::temp::repo::list_record_origins;
use lexicons::sh_tangled::repo::list_cob_versions;

use crate::{
    AppState,
    blocking::{BlockingKind, blocking},
    error::XrpcError,
    gate::Reader,
};

const DEFAULT_LIMIT: i64 = 100;
const MAX_LIMIT: i64 = 500;
const DEFAULT_ORIGINS_LIMIT: i64 = 500;
const MAX_ORIGINS_LIMIT: i64 = 1000;

fn internal(e: impl std::fmt::Display) -> XrpcError {
    XrpcError::Internal(e.to_string())
}

pub(crate) async fn list_cob_versions(
    State(state): State<AppState>,
    reader: Reader,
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
    let source = reader.source(&state, &[&did]).await;

    blocking(&state.blocking, BlockingKind::Git, move || {
        versions(
            &source.open_knot(&did)?,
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
    reader: Reader,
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
    let source = reader.source(&state, &[&did]).await;

    blocking(&state.blocking, BlockingKind::Git, move || {
        let repo = source.open_knot(&did)?;
        let (origins, cursor) = origins(&repo, &did, &collection, after.as_ref(), limit as usize)?;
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

/// One version per chain commit that wrote the record.
fn versions(
    repo: &knot_git::Repo,
    did: &Did,
    uri: AtUri,
    address: &Address,
    newest_first: bool,
    offset: usize,
    limit: usize,
) -> Result<list_cob_versions::ListCobVersionsOutput, XrpcError> {
    let store = Store::open(repo.git().clone());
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
            let (body, editor) = stamped(repo, version.blob, did)?;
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
    repo: &knot_git::Repo,
    did: &Did,
    collection: &Nsid,
    after: Option<&Rkey>,
    limit: usize,
) -> Result<(Vec<list_record_origins::Origin>, Option<SmolStr>), XrpcError> {
    let store = Store::open(repo.git().clone());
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
                author: stamped(repo, origin.blob, did)?.1,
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

        async fn put(&mut self, rkey: &str, record: Object) -> String {
            let mut tx = self.store.begin(&mut self.mst).await.unwrap();
            let expect = tx.cid_after_this_write(&at(rkey)).unwrap();
            tx.put(at(rkey), expect, record).unwrap();
            self.time = Datetime::new(*self.time.as_ref() + chrono::Duration::seconds(1));
            let rev = Tid::from_datetime(LimitedU32::MIN, self.time.as_ref().to_utc());
            let key = k256::ecdsa::SigningKey::from_slice(&[7; 32]).unwrap();
            let committed = tx.commit(&repo(), &key, |_| rev, &self.time).await.unwrap();
            committed.id.to_string()
        }

        fn git(&self) -> knot_git::Repo {
            knot_git::Repo::open(self.dir.path()).unwrap()
        }

        fn versions(&self, rkey: &str) -> Vec<list_cob_versions::Version> {
            let uri = AtUri::new_owned(format!("at://{}/{}/{rkey}", repo().as_str(), collection()))
                .unwrap();
            versions(&self.git(), &repo(), uri, &at(rkey), false, 0, 100)
                .unwrap()
                .versions
        }

        fn origins(
            &self,
            after: Option<&str>,
            limit: usize,
        ) -> (Vec<(String, String, String)>, Option<SmolStr>) {
            let after = after.map(|rkey| Rkey::new_owned(rkey).unwrap());
            let (origins, cursor) = origins(
                &self.git(),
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

    #[tokio::test]
    async fn versions_read_oldest_first_from_the_chain() {
        let mut mirror = Mirror::new();
        let opened = mirror.put("a", by(Some("did:plc:amy"))).await;
        mirror.put("b", by(Some("did:plc:bob"))).await;
        let edited = mirror.put("a", by(Some("did:plc:maintainer"))).await;
        let deleted = mirror.put("a", erased()).await;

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

    #[tokio::test]
    async fn origins_name_the_first_editor_and_page_by_rkey() {
        let mut mirror = Mirror::new();
        let c = mirror.put("c", by(Some("did:plc:cat"))).await;
        let a = mirror.put("a", by(Some("did:plc:amy"))).await;
        mirror.put("a", by(Some("did:plc:maintainer"))).await;
        let b = mirror.put("b", by(None)).await;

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
    fn unmirrored_repo_is_not_found() {
        let dir = tempfile::tempdir().unwrap();
        let source = crate::gate::Source::Public(std::sync::Arc::new(
            knotmirror_git::layout::Layout::new(dir.path().to_path_buf()),
        ));
        let missing = Did::new_owned("did:plc:absent").unwrap();
        assert!(matches!(
            source.open_knot(&missing),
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
