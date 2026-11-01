mod common;

use common::{account, at, cob_ref, fixture, home, owner_of, signer, write_cob_commit};
use knot_cob::{
    Approved, ChangePayload, Checkpoint, CobError, CobStore, Materialized, Record, WriteContext,
};
use knot_cobs::{Creation, Editing, Erasure, SocialObject, SocialState, social_cob};
use knot_git::RefUpdate;
use knot_types::{
    AccountDid, Blocked, ContributionPermission, ContributionPolicy, RecordAddress, RecordBody,
    RecordCid, RecordCollection, RecordRkey, RepoDid, RepoRole, SubjectNumber, UnixSeconds,
};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct NoteBody {
    text: String,
}

fn note_stored(_: &RecordBody) -> Result<NoteBody, String> {
    Ok(NoteBody {
        text: String::new(),
    })
}

social_cob! {
    body = NoteBody,
    change = NoteChange,
    cob = NoteCob,
    collection = "org.tangled.test.note",
    opening = knot_cobs::Opening::Contribution,
    stored = note_stored,
}

fn squid() -> RepoDid {
    RepoDid::new("did:plc:squid").unwrap()
}

fn address() -> RecordAddress {
    RecordAddress::new(
        RecordCollection::new("org.tangled.test.note").unwrap(),
        RecordRkey::new("3lubrptx57d22").unwrap(),
    )
}

fn record(text: &str) -> (RecordBody, RecordCid) {
    let body = RecordBody::new(
        serde_ipld_dagcbor::to_vec(&std::collections::BTreeMap::from([("text", text)])).unwrap(),
    )
    .unwrap();
    let cid = body.cid();
    (body, cid)
}

fn opened(author: &AccountDid, text: &str, when: i64) -> Materialized<NoteChange> {
    let (body, produces) = record(text);
    Materialized {
        change: NoteChange::Open {
            creation: Creation {
                address: address(),
                author: author.clone(),
                number: SubjectNumber::FIRST,
                parent: None,
                created_at: at(when),
                produces,
            },
            body: NoteBody {
                text: text.to_owned(),
            },
        },
        record: Record::version(body),
    }
}

fn edited(author: &AccountDid, from: RecordCid, text: &str, when: i64) -> Materialized<NoteChange> {
    let (body, produces) = record(text);
    Materialized {
        change: NoteChange::Edit {
            editing: Editing {
                author: author.clone(),
                from,
                produces,
                edited_at: at(when),
            },
            body: NoteBody {
                text: text.to_owned(),
            },
        },
        record: Record::version(body),
    }
}

fn erased(author: &AccountDid, from: RecordCid, when: i64) -> Materialized<NoteChange> {
    Materialized {
        change: NoteChange::Erase {
            erasure: Erasure {
                author: author.clone(),
                from,
                erased_at: at(when),
            },
        },
        record: Record::Tombstone,
    }
}

fn context<'a>(actor: &'a AccountDid, repo: &'a RepoDid, role: RepoRole) -> WriteContext<'a> {
    WriteContext::new(
        actor,
        repo,
        ContributionPermission::new(Blocked::No, role, ContributionPolicy::Anyone),
    )
}

fn live(state: &SocialState) -> RecordCid {
    state
        .object()
        .and_then(SocialObject::version)
        .expect("Object has current version")
}

#[test]
fn a_social_object_opens_edits_and_erases_through_the_approved_doors_only() {
    let (_dir, repo) = fixture();
    let store = CobStore::new(&repo);
    let key = signer(31);
    let (nel, olaren, squid) = (account("nel"), account("olaren"), squid());
    let author = context(&nel, &squid, RepoRole::Stranger);

    let first = opened(&nel, "kelp", 1);
    let created = store
        .create_approved::<NoteCob>(
            &home(),
            &Approved::signed_by(&author, first).unwrap(),
            &key,
            at(1),
        )
        .unwrap();
    let state = store.get::<NoteCob>(created.object).unwrap();
    let opened_at = live(state.state());

    let edit = edited(&nel, opened_at, "kelp forest", 2);
    let knot_cob::Emits::Version(produced) = edit.change.emits() else {
        panic!("an edit emits a version")
    };
    store
        .append_approved::<NoteCob>(
            &home(),
            created.object,
            &Approved::signed_by(&author, edit).unwrap(),
            &key,
            at(2),
        )
        .unwrap();
    assert_eq!(
        live(store.get::<NoteCob>(created.object).unwrap().state()),
        produced,
        "Version edit named is version the replay ends on"
    );

    let stranger = context(&olaren, &squid, RepoRole::Stranger);
    let intruded = store.append_approved::<NoteCob>(
        &home(),
        created.object,
        &Approved::signed_by(&stranger, erased(&olaren, produced, 3)).unwrap(),
        &key,
        at(3),
    );
    assert!(
        matches!(intruded, Err(CobError::AppendRejected { .. })),
        "somebody else's text isn't stranger's to erase, and stranger doesn't moderate: {intruded:?}"
    );

    let stale = store.append_approved::<NoteCob>(
        &home(),
        created.object,
        &Approved::signed_by(&author, edited(&nel, opened_at, "from the past", 3)).unwrap(),
        &key,
        at(3),
    );
    let expected_uri = address().at_uri(&squid);
    assert!(
        matches!(&stale, Err(CobError::StaleRecord { uri, current, .. }) if *uri == expected_uri && *current == produced),
        "edit, from version that moved on, reads at-uri and current version: {stale:?}"
    );

    let retracted = store.append_approved::<NoteCob>(
        &home(),
        created.object,
        &Approved::signed_by(&author, erased(&nel, produced, 4)).unwrap(),
        &key,
        at(4),
    );
    assert!(
        matches!(retracted, Err(CobError::AppendRejected { .. })),
        "erasing is a collaborator's call, not the stranger author's: {retracted:?}"
    );

    let collaborator = context(&olaren, &squid, RepoRole::Collaborator);
    store
        .append_approved::<NoteCob>(
            &home(),
            created.object,
            &Approved::signed_by(&collaborator, erased(&olaren, produced, 4)).unwrap(),
            &key,
            at(4),
        )
        .unwrap();
    let records: Vec<Record> = store
        .changes_since::<NoteCob>(created.object, None)
        .unwrap()
        .changes
        .into_iter()
        .map(|change| change.record)
        .collect();
    assert!(
        matches!(
            records.as_slice(),
            [Record::Version(_), Record::Version(_), Record::Tombstone]
        ),
        "every change of social object has version or tombstone, got {records:?}"
    );
    assert!(
        store
            .get::<NoteCob>(created.object)
            .unwrap()
            .state()
            .object()
            .is_some_and(SocialObject::is_erased),
        "Erased object keeps its authorship and loses version"
    );
}

#[test]
fn a_social_object_past_the_snapshot_stride_writes_a_checkpoint_that_replays_to_the_same_state() {
    let (_dir, repo) = fixture();
    let store = CobStore::new(&repo);
    let key = signer(32);
    let (nel, squid) = (account("nel"), squid());
    let author = context(&nel, &squid, RepoRole::Stranger);
    let object = store
        .create_approved::<NoteCob>(
            &home(),
            &Approved::signed_by(&author, opened(&nel, "kelp", 1)).unwrap(),
            &key,
            at(1),
        )
        .unwrap()
        .object;

    (2..=NoteCob::SNAPSHOT_STRIDE.get() as i64 + 1).for_each(|step| {
        let from = live(store.get::<NoteCob>(object).unwrap().state());
        store
            .append_approved::<NoteCob>(
                &home(),
                object,
                &Approved::signed_by(&author, edited(&nel, from, &format!("step{step}"), step))
                    .unwrap(),
                &key,
                at(step),
            )
            .unwrap();
    });

    let checkpoints = repo
        .references()
        .unwrap()
        .into_iter()
        .filter(|reference| reference.name.as_str().starts_with("refs/cob-checkpoints/"))
        .count();
    assert_eq!(checkpoints, 1, "Stride wrote exactly one checkpoint");
    let (materialized, _) = store.materialize::<NoteCob>(object).unwrap();
    assert_eq!(
        serde_ipld_dagcbor::to_vec(&materialized).unwrap(),
        serde_ipld_dagcbor::to_vec(store.get::<NoteCob>(object).unwrap().state()).unwrap(),
        "Checkpointed replay and replay from root are byte-identical"
    );
}

#[test]
fn a_forked_social_history_written_outside_the_knot_replays_through_the_convergent_arm() {
    let (_dir, repo) = fixture();
    let nsid = NoteChange::type_name();
    let actor = owner_of(33);
    let nel = account("nel");
    let root_change = opened(&nel, "kelp", 1);
    let knot_cob::Emits::Version(opened_at) = root_change.change.emits() else {
        panic!("an opened note emits a version")
    };
    let enc = |change: &NoteChange| change.encode().unwrap();

    let root = write_cob_commit(&repo, &nsid, &enc(&root_change.change), &[], &actor, 1);
    let object = knot_types::CobId::new(root);
    let left = write_cob_commit(
        &repo,
        &nsid,
        &enc(&edited(&nel, opened_at, "left", 2).change),
        &[root],
        &actor,
        2,
    );
    let right_change = edited(&nel, opened_at, "right", 3);
    let right = write_cob_commit(&repo, &nsid, &enc(&right_change.change), &[root], &actor, 3);
    let merge = write_cob_commit(
        &repo,
        &nsid,
        &enc(&edited(&nel, opened_at, "merged", 4).change),
        &[left, right],
        &actor,
        4,
    );
    repo.update_ref(&RefUpdate::Create {
        name: cob_ref(&nsid, object),
        new: merge,
    })
    .unwrap();

    let replayed = CobStore::new(&repo).get::<NoteCob>(object).unwrap();
    let knot_cob::Emits::Version(left_version) = edited(&nel, opened_at, "left", 2).change.emits()
    else {
        panic!("an edit emits a version")
    };
    assert_eq!(
        live(replayed.state()),
        left_version,
        "First edit in causal order takes version, and two that named root's \
            version after it are stale"
    );
    assert_eq!(
        replayed.state().object().map(SocialObject::updated_at),
        Some(UnixSeconds::new(2))
    );
}
