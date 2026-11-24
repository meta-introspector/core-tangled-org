use std::collections::BTreeMap;
use std::collections::btree_map::Entry;
use std::path::Path;

use axum::extract::State;
use bobbin_runtime::visibility::Visibility;
use gix::bstr::ByteSlice as _;
use jacquard_axum::{ExtractXrpc, XrpcResponse};
use jacquard_common::ToSmolStr as _;
use jacquard_common::types::ident::AtIdentifier;
use jacquard_common::types::string::{Cid, Datetime, Did, RecordKey, Rkey};
use knot_cob::{CobStore, HistoryModel};
use knot_cobs::{Social as _, SocialChange};
use knot_types::{ChangeId, CobId, Oid, SubjectNumber, TypeName, UnixSeconds};
use lexicons::org_tangled::temp::repo::list_record_origins;
use lexicons::sh_tangled::repo::list_cob_versions;

use crate::{AppState, error::XrpcError, gate::Reader, metrics::BlockingKind};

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
    let type_name = versioned_type(collection.as_str())?;
    let rkey = rkey.as_str().to_owned();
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
    let limit = limit as usize;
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
    let path = reader.source(&state, &[&did]).await.repo_path(&did);
    if !path.exists() {
        return Err(XrpcError::RepoNotFound {
            detail: format!("no mirror at {}", path.display()),
        });
    }

    crate::metrics::blocking(BlockingKind::Git, move || {
        let repo = knot_git::Repo::open(&path).map_err(|e| XrpcError::RepoNotFound {
            detail: e.to_string(),
        })?;
        Visibility::Public.resolve();
        let object = object_at(&repo, &type_name, &rkey)?
            .ok_or_else(|| XrpcError::NotFound(format!("no record at {}", uri.as_str())))?;
        let changes = CobStore::new(&repo)
            .changes_of(&type_name, object, HistoryModel::Convergent, None)
            .map_err(internal)?
            .changes;
        let total = changes.len();
        let end = offset.saturating_add(limit).min(total);
        let versions = (offset.min(end)..end)
            .map(|at| &changes[if newest_first { total - 1 - at } else { at }])
            .map(|change| {
                let payload = knot_cobs::decode_social(change.payload()).map_err(internal)?;
                let emission = payload.emission();
                Ok(list_cob_versions::Version {
                    change_id: change.id.to_smolstr(),
                    cid: emission.produces().map(|cid| Cid::ipld(cid.cid())),
                    created_at: Datetime::new(
                        chrono::DateTime::from_timestamp(emission.at().get(), 0)
                            .unwrap_or_default()
                            .fixed_offset(),
                    ),
                    editor: Did::new_owned(emission.author().as_str()).map_err(internal)?,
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
    })
    .await
    .map_err(internal)?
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
    let type_name = versioned_type(args.collection.as_str())?;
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
            RecordKey::<Rkey>::any_owned(cursor)
                .map(|_| cursor.to_owned())
                .map_err(|_| XrpcError::InvalidRequest(format!("invalid cursor {cursor:?}")))
        })
        .transpose()?;
    let path = reader.source(&state, &[&did]).await.repo_path(&did);

    crate::metrics::blocking(BlockingKind::Git, move || {
        let (page, more) = origins_page(&path, &type_name, limit as usize, after.as_deref())?;
        let cursor = more
            .then(|| page.last().map(|(rkey, _)| rkey.to_smolstr()))
            .flatten();
        let origins = page
            .into_iter()
            .map(|(rkey, root)| {
                let at = root.creation.created_at.get();
                Ok(list_record_origins::Origin {
                    rkey: RecordKey::any_owned(&rkey).map_err(internal)?,
                    author: Did::new_owned(root.creation.author.as_str()).map_err(internal)?,
                    change_id: ChangeId::new(root.object.oid()).to_smolstr(),
                    created_at: Datetime::new(
                        chrono::DateTime::from_timestamp(at, 0)
                            .unwrap_or_default()
                            .fixed_offset(),
                    ),
                    extra_data: Default::default(),
                })
            })
            .collect::<Result<Vec<_>, XrpcError>>()?;
        Ok(list_record_origins::ListRecordOriginsOutput {
            collection: args.collection,
            cursor,
            origins,
            repo: args.repo,
            extra_data: Default::default(),
        })
    })
    .await
    .map_err(internal)?
    .map(XrpcResponse)
}

fn versioned_type(collection: &str) -> Result<TypeName, XrpcError> {
    if !knot_cobs::social_collections()
        .iter()
        .any(|social| social.as_str() == collection)
    {
        return Err(XrpcError::InvalidRequest(format!(
            "{collection} isn't a versioned collection"
        )));
    }
    TypeName::new(collection).map_err(internal)
}

fn origins_page(
    path: &Path,
    type_name: &TypeName,
    limit: usize,
    after: Option<&str>,
) -> Result<(Vec<(String, SettledRoot)>, bool), XrpcError> {
    if !path.exists() {
        return Err(XrpcError::RepoNotFound {
            detail: format!("no mirror at {}", path.display()),
        });
    }
    let repo = knot_git::Repo::open(path).map_err(|e| XrpcError::RepoNotFound {
        detail: e.to_string(),
    })?;
    Visibility::Public.resolve();
    let mut page: Vec<_> = settled_roots(&repo, type_name, None, after)?
        .into_iter()
        .take(limit + 1)
        .collect();
    let more = page.len() > limit;
    page.truncate(limit);
    Ok((page, more))
}

// picks the same root as the listing, so fetching one ticket and listing them agree
fn object_at(
    repo: &knot_git::Repo,
    type_name: &TypeName,
    rkey: &str,
) -> Result<Option<CobId>, XrpcError> {
    Ok(settled_roots(repo, type_name, Some(rkey), None)?
        .remove(rkey)
        .map(|root| root.object))
}

struct SettledRoot {
    object: CobId,
    creation: knot_cobs::Creation,
}

impl SettledRoot {
    fn rank(&self) -> (SubjectNumber, UnixSeconds, CobId) {
        (self.creation.number, self.creation.created_at, self.object)
    }
}

// racing creates can leave two roots for one rkey. the lowest (number, created at, id) wins, same as knot-index
fn settled_roots(
    repo: &knot_git::Repo,
    type_name: &TypeName,
    only: Option<&str>,
    after: Option<&str>,
) -> Result<BTreeMap<String, SettledRoot>, XrpcError> {
    let git = repo.git();
    let prefix = format!("refs/cobs/{}/", type_name.as_str());
    let refs = git.references().map_err(internal)?;
    let mut settled: BTreeMap<String, SettledRoot> = BTreeMap::new();
    for reference in refs.prefixed(prefix.as_str()).map_err(internal)? {
        let reference = reference.map_err(internal)?;
        let name = reference.name().as_bstr();
        let Some(object) = name
            .strip_prefix(prefix.as_bytes())
            .and_then(|hex| Oid::from_hex(hex.to_str().ok()?).ok())
            .map(CobId::new)
        else {
            continue;
        };
        let Some(SocialChange::Open { creation, .. }) = root_payload(git, object)? else {
            continue;
        };
        let rkey = creation.address.rkey().as_str().to_owned();
        if only.is_some_and(|only| only != rkey)
            || after.is_some_and(|after| rkey.as_str() <= after)
        {
            continue;
        }
        let candidate = SettledRoot { object, creation };
        match settled.entry(rkey) {
            Entry::Vacant(slot) => {
                slot.insert(candidate);
            }
            Entry::Occupied(mut slot) if candidate.rank() < slot.get().rank() => {
                slot.insert(candidate);
            }
            Entry::Occupied(_) => {}
        }
    }
    Ok(settled)
}

/// The root change's payload; the object's id is its root commit.
fn root_payload(
    git: &gix::Repository,
    object: CobId,
) -> Result<Option<knot_cobs::AnySocialChange>, XrpcError> {
    let Some(commit) = git
        .find_object(object.oid().object_id())
        .ok()
        .and_then(|found| found.try_into_commit().ok())
    else {
        return Ok(None);
    };
    let tree = commit.tree().map_err(internal)?;
    let Some(entry) = tree.find_entry("payload") else {
        return Ok(None);
    };
    let blob = entry.object().map_err(internal)?;
    Ok(knot_cobs::decode_social(&blob.data).ok())
}

#[cfg(test)]
mod tests {
    use super::*;
    use knot_cob::{Approved, CobHome, Materialized, Record, WriteContext};
    use knot_cobs::{Creation, Editing, TicketChange, TicketCob};
    use knot_record::Prose;
    use knot_record::ticket::{TicketRecord, TicketState, TicketTitle, ticket_collection};
    use knot_runtime::{K256Signer, SeededEntropy};
    use knot_types::{
        AccountDid, ContributionPermission, ContributionPolicy, RecordAddress, RecordBody,
        RecordCid, RecordRkey, RepoDid, RepoRole, SubjectNumber, Tid, UnixSeconds,
    };

    const T0: i64 = 1_700_000_000;

    struct Fixture {
        _dir: tempfile::TempDir,
        layout: knot_git::Layout,
        repo: RepoDid,
        signer: K256Signer,
    }

    fn account(name: &str) -> AccountDid {
        AccountDid::new(format!("did:plc:{name}")).unwrap()
    }

    fn rkey(index: u64) -> RecordRkey {
        RecordRkey::minted(Tid::from_time(1_700_000_000_000_000 + index, 0))
    }

    fn body(owner: &AccountDid, revision: u32) -> RecordBody {
        let prose = Prose::new(
            TicketTitle::new(format!("revision {revision}")).unwrap(),
            None,
        );
        TicketRecord::new(
            prose,
            TicketState::Open,
            None,
            None,
            None,
            None,
            UnixSeconds::new(T0),
            owner.clone(),
        )
        .unwrap()
        .body()
        .unwrap()
    }

    fn ticket(state: TicketState) -> knot_cobs::Ticket {
        knot_cobs::Ticket {
            state,
            tangled_labels: None,
            assignees: None,
        }
    }

    impl Fixture {
        fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            let layout = knot_git::Layout::new(dir.path().join("repos"));
            let repo = RepoDid::new("did:plc:repo").unwrap();
            layout.create(&repo).unwrap();
            Self {
                _dir: dir,
                layout,
                repo,
                signer: K256Signer::generate(&SeededEntropy::new(9)),
            }
        }

        fn path(&self) -> std::path::PathBuf {
            self.layout.repo_path(&self.repo).unwrap()
        }

        fn context<'a>(&'a self, actor: &'a AccountDid) -> WriteContext<'a> {
            WriteContext::new(
                actor,
                &self.repo,
                ContributionPermission::new(
                    knot_types::Blocked::No,
                    RepoRole::Owner,
                    ContributionPolicy::Collaborators,
                ),
            )
        }

        fn open(&self, author: &str, index: u64, number: u32, at: i64) -> CobId {
            let author = account(author);
            let record = Record::version(body(&author, 0));
            let repo = self.layout.open(&self.repo).unwrap();
            let cx = self.context(&author);
            let change = TicketChange::Open {
                creation: Creation {
                    address: RecordAddress::new(ticket_collection(), rkey(index)),
                    author: author.clone(),
                    number: SubjectNumber::new(number).unwrap(),
                    parent: None,
                    created_at: UnixSeconds::new(at),
                    produces: body(&author, 0).cid(),
                },
                body: ticket(TicketState::Open),
            };
            let approved = Approved::signed_by(&cx, Materialized { change, record }).unwrap();
            CobStore::new(&repo)
                .create_approved::<TicketCob>(
                    &CobHome::from(&self.repo),
                    &approved,
                    &self.signer,
                    UnixSeconds::new(at),
                )
                .unwrap()
                .object
        }

        fn edit(&self, object: CobId, editor: &str, opener: &str, revision: u32) {
            let (editor, opener) = (account(editor), account(opener));
            let repo = self.layout.open(&self.repo).unwrap();
            let cx = self.context(&editor);
            let at = T0 + i64::from(revision) * 100;
            let from: RecordCid = body(&opener, revision - 1).cid();
            let record = Record::version(body(&opener, revision));
            let change = TicketChange::Edit {
                editing: Editing {
                    author: editor.clone(),
                    from,
                    produces: body(&opener, revision).cid(),
                    edited_at: UnixSeconds::new(at),
                },
                body: ticket(TicketState::Closed),
            };
            let approved = Approved::signed_by(&cx, Materialized { change, record }).unwrap();
            CobStore::new(&repo)
                .append_approved::<TicketCob>(
                    &CobHome::from(&self.repo),
                    object,
                    &approved,
                    &self.signer,
                    UnixSeconds::new(at),
                )
                .unwrap();
        }

        fn origins(&self, limit: usize, after: Option<&str>) -> (Vec<(String, SettledRoot)>, bool) {
            origins_page(&self.path(), &ticket_type(), limit, after).unwrap()
        }
    }

    fn ticket_type() -> TypeName {
        versioned_type(ticket_collection().as_str()).unwrap()
    }

    fn rkeys(page: &[(String, SettledRoot)]) -> Vec<&str> {
        page.iter().map(|(rkey, _)| rkey.as_str()).collect()
    }

    #[test]
    fn lists_each_opener_sorted_by_rkey() {
        let fixture = Fixture::new();
        fixture.open("zed", 3, 3, T0 + 3);
        fixture.open("amy", 1, 1, T0 + 1);
        fixture.open("bob", 2, 2, T0 + 2);

        let (page, more) = fixture.origins(10, None);
        assert!(!more);
        let expected: Vec<String> = [1, 2, 3].map(|i| rkey(i).as_str().to_owned()).into();
        assert_eq!(rkeys(&page), expected);
        let authors: Vec<&str> = page
            .iter()
            .map(|(_, root)| root.creation.author.as_str())
            .collect();
        assert_eq!(authors, ["did:plc:amy", "did:plc:bob", "did:plc:zed"]);
    }

    #[test]
    fn later_editors_never_replace_the_opener() {
        let fixture = Fixture::new();
        let object = fixture.open("amy", 1, 1, T0);
        fixture.edit(object, "maintainer", "amy", 1);
        fixture.edit(object, "other", "amy", 2);

        let (page, _) = fixture.origins(10, None);
        assert_eq!(page.len(), 1);
        let (_, root) = &page[0];
        assert_eq!(root.creation.author.as_str(), "did:plc:amy");
        assert_eq!(root.object, object);
        let changes = CobStore::new(&fixture.layout.open(&fixture.repo).unwrap())
            .changes_of(&ticket_type(), object, HistoryModel::Convergent, None)
            .unwrap()
            .changes;
        assert_eq!(changes.len(), 3);
    }

    #[test]
    fn lowest_root_wins_an_address() {
        let fixture = Fixture::new();
        let late = fixture.open("late", 1, 2, T0);
        let early = fixture.open("early", 1, 1, T0 + 50);
        let (page, _) = fixture.origins(10, None);
        assert_eq!(page.len(), 1);
        assert_eq!(page[0].1.object, early);
        assert_ne!(early, late);
        let key = rkey(1);
        assert_eq!(
            object_at(
                &knot_git::Repo::open(fixture.path()).unwrap(),
                &ticket_type(),
                key.as_str()
            )
            .unwrap(),
            Some(early)
        );
    }

    #[test]
    fn pages_resume_after_the_cursor() {
        let fixture = Fixture::new();
        (1..=5).for_each(|i| {
            fixture.open("amy", i, i as u32, T0 + i as i64);
        });
        let expected: Vec<String> = (1..=5).map(|i| rkey(i).as_str().to_owned()).collect();

        let (first, more) = fixture.origins(2, None);
        assert!(more);
        assert_eq!(rkeys(&first), expected[..2]);
        let (second, more) = fixture.origins(2, Some(&first[1].0));
        assert!(more);
        assert_eq!(rkeys(&second), expected[2..4]);
        let (last, more) = fixture.origins(2, Some(&second[1].0));
        assert!(!more);
        assert_eq!(rkeys(&last), expected[4..]);
        let (exact, more) = fixture.origins(5, None);
        assert!(!more);
        assert_eq!(exact.len(), 5);
    }

    #[test]
    fn agrees_with_the_first_listed_version() {
        let fixture = Fixture::new();
        let first = fixture.open("amy", 1, 1, T0 + 1);
        fixture.open("bob", 2, 2, T0 + 2);
        fixture.open("late", 2, 3, T0 + 3);
        fixture.edit(first, "maintainer", "amy", 1);

        let repo = knot_git::Repo::open(fixture.path()).unwrap();
        let (page, _) = fixture.origins(10, None);
        assert_eq!(page.len(), 2);
        for (rkey, root) in &page {
            let object = object_at(&repo, &ticket_type(), rkey).unwrap().unwrap();
            let versions = CobStore::new(&repo)
                .changes_of(&ticket_type(), object, HistoryModel::Convergent, None)
                .unwrap()
                .changes;
            let version = &versions[0];
            let payload = knot_cobs::decode_social(version.payload()).unwrap();
            let emission = payload.emission();
            assert_eq!(object, root.object);
            assert_eq!(
                version.id.to_smolstr(),
                ChangeId::new(root.object.oid()).to_smolstr()
            );
            assert_eq!(emission.author(), &root.creation.author);
            assert_eq!(emission.at(), root.creation.created_at);
        }
    }

    #[test]
    fn unknown_collection_is_invalid() {
        assert!(matches!(
            versioned_type("app.bsky.feed.post"),
            Err(XrpcError::InvalidRequest(_))
        ));
    }

    #[test]
    fn unmirrored_repo_is_not_found() {
        let fixture = Fixture::new();
        let missing = fixture.path().with_file_name("absent");
        assert!(matches!(
            origins_page(&missing, &ticket_type(), 10, None),
            Err(XrpcError::RepoNotFound { .. })
        ));
    }
}
