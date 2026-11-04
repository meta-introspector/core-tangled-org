use std::collections::BTreeMap;
use std::hint::black_box;
use std::path::Path;
use std::process::Command;
use std::time::{Duration, Instant};

use jacquard_common::types::datetime::Datetime;
use jacquard_common::types::did::Did;
use jacquard_common::types::integer::LimitedU32;
use jacquard_common::types::nsid::Nsid;
use jacquard_common::types::recordkey::Rkey;
use jacquard_common::types::value::{Data, Object};
use knot_cob::{Approved, CobHome, CobStore, HistoryModel, Materialized, Record, WriteContext};
use knot_cob2::index::{MstIndex, OriginIndex};
use knot_cob2::{ATPROTO_REF, Address, Committed, Store};
use knot_cobs::{AnySocialChange, Creation, Editing, Social, Ticket, TicketChange, TicketCob};
use knot_record::ticket::{TicketRecord, TicketState, TicketTitle, ticket_collection};
use knot_record::{CommitSigner, Prose};
use knot_runtime::{K256Signer, SeededEntropy};
use knot_types::{
    AccountDid, Blocked, CobId, ContributionPermission, ContributionPolicy, RecordAddress,
    RecordBody, RecordCid, RecordRkey, RepoDid, RepoRole, SubjectNumber, Tid, TypeName,
    UnixSeconds,
};

const T0: i64 = 1_700_000_000;
const OWNER: &str = "did:plc:owner";

fn at(seconds: i64) -> Datetime {
    Datetime::new(
        chrono::DateTime::from_timestamp(seconds, 0)
            .unwrap()
            .fixed_offset(),
    )
}

fn splitmix(seed: u64) -> u64 {
    let z = seed.wrapping_add(0x9e37_79b9_7f4a_7c15);
    let z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    let z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

#[derive(Clone, Copy)]
enum Op {
    Create(u32),
    Edit(u32),
}

struct Plan {
    ops: Vec<Op>,
    early: u32,
    late: u32,
}

fn plan(len: u32) -> Plan {
    let early_edits: Vec<u32> = (1..8).map(|k| k * len / 8).collect();
    let late_at = len * 99 / 100;
    let late_edit = late_at + (len / 200).max(1);
    let (mut ops, mut created, mut late, mut seed) = (vec![Op::Create(0)], Vec::new(), 0, 7u64);
    let mut next = 1;
    for i in 1..len {
        seed = splitmix(seed);
        let op = if early_edits.contains(&i) {
            Op::Edit(0)
        } else if i == late_at {
            late = next;
            next += 1;
            Op::Create(late)
        } else if i == late_edit {
            Op::Edit(late)
        } else if seed % 10 < 3 && !created.is_empty() {
            Op::Edit(created[(splitmix(seed) % created.len() as u64) as usize])
        } else {
            created.push(next);
            next += 1;
            Op::Create(next - 1)
        };
        ops.push(op);
    }
    Plan {
        ops,
        early: 0,
        late,
    }
}

fn tid(record: u32) -> Tid {
    Tid::from_time(1_700_000_000_000_000 + u64::from(record), 0)
}

fn owner() -> AccountDid {
    AccountDid::new(OWNER).unwrap()
}

fn ticket_body(record: u32, rev: u32) -> RecordBody {
    let title = TicketTitle::new(format!("record {record} revision {rev}")).unwrap();
    TicketRecord::new(
        Prose::new(title, None),
        TicketState::Open,
        None,
        None,
        None,
        None,
        None,
        UnixSeconds::new(T0),
        owner(),
    )
    .unwrap()
    .body()
    .unwrap()
}

struct Old {
    dir: tempfile::TempDir,
    repo: knot_git::Repo,
    objects: Vec<CobId>,
}

fn build_old(plan: &Plan) -> Old {
    let dir = tempfile::tempdir().unwrap();
    let repo = knot_git::Repo::create(dir.path().join("repo.git")).unwrap();
    let signer = K256Signer::generate(&SeededEntropy::new(11));
    let (owner, repo_did) = (owner(), RepoDid::new("did:plc:repo000000000000").unwrap());
    let permission = ContributionPermission::new(
        Blocked::No,
        RepoRole::Owner,
        ContributionPolicy::Collaborators,
    );
    let cx = WriteContext::new(&owner, &repo_did, permission);
    let home = CobHome::from(&repo_did);
    let store = CobStore::new(&repo);
    let ticket = || Ticket {
        state: TicketState::Open,
        tangled_labels: None,
        assignees: None,
    };
    let (mut objects, mut current) = (Vec::new(), Vec::<(RecordCid, u32)>::new());
    for (i, op) in plan.ops.iter().enumerate() {
        let at = UnixSeconds::new(T0 + i as i64);
        match *op {
            Op::Create(record) => {
                let body = ticket_body(record, 0);
                let produces = body.cid();
                let creation = Creation {
                    address: RecordAddress::new(
                        ticket_collection(),
                        RecordRkey::minted(tid(record)),
                    ),
                    author: owner.clone(),
                    number: SubjectNumber::new(record + 1).unwrap(),
                    parent: None,
                    created_at: at,
                    produces,
                };
                let change = TicketChange::Open {
                    creation,
                    body: ticket(),
                };
                let approved = Approved::signed_by(
                    &cx,
                    Materialized {
                        change,
                        record: Record::Version(body),
                    },
                )
                .unwrap();
                objects.push(
                    store
                        .create_approved::<TicketCob>(&home, &approved, &signer, at)
                        .unwrap()
                        .object,
                );
                current.push((produces, 0));
            }
            Op::Edit(record) => {
                let (from, rev) = current[record as usize];
                let body = ticket_body(record, rev + 1);
                let produces = body.cid();
                let editing = Editing {
                    author: owner.clone(),
                    from,
                    produces,
                    edited_at: at,
                };
                let change = TicketChange::Edit {
                    editing,
                    body: ticket(),
                };
                let approved = Approved::signed_by(
                    &cx,
                    Materialized {
                        change,
                        record: Record::Version(body),
                    },
                )
                .unwrap();
                store
                    .append_approved::<TicketCob>(
                        &home,
                        objects[record as usize],
                        &approved,
                        &signer,
                        at,
                    )
                    .unwrap();
                current[record as usize] = (produces, rev + 1);
            }
        }
    }
    Old { dir, repo, objects }
}

fn old_history(repo: &knot_git::Repo, type_name: &TypeName, object: CobId) -> usize {
    let delta = CobStore::new(repo)
        .changes_of(type_name, object, HistoryModel::Convergent, None)
        .unwrap();
    delta
        .changes
        .iter()
        .map(|change| {
            let payload = knot_cobs::decode_social(change.payload()).unwrap();
            let emission = payload.emission();
            black_box((
                emission.produces(),
                emission.author().clone(),
                emission.at(),
            ));
        })
        .count()
}

fn old_origin(git: &gix::Repository, object: CobId) -> Creation {
    let commit = git
        .find_object(object.oid().object_id())
        .unwrap()
        .try_into_commit()
        .unwrap();
    let blob = commit
        .tree()
        .unwrap()
        .find_entry("payload")
        .unwrap()
        .object()
        .unwrap();
    match knot_cobs::decode_social(&blob.data).unwrap() {
        AnySocialChange::Open { creation, .. } => creation,
        _ => panic!("root change isn't an open"),
    }
}

fn record(collection: &Nsid, record: u32, rev: u32) -> Object {
    Object(
        [
            ("$type".into(), Data::from(collection.as_str())),
            (
                "title".into(),
                Data::from(format!("record {record} revision {rev}")),
            ),
            ("createdAt".into(), Data::from("2023-11-14T22:13:20Z")),
            ("x-tngl-editor".into(), Data::from(OWNER)),
        ]
        .into(),
    )
}

fn rev_at(time: &Datetime) -> jacquard_common::types::tid::Tid {
    jacquard_common::types::tid::Tid::from_datetime(LimitedU32::MIN, time.as_ref().to_utc())
}

/// `record` of `None` deletes the path.
fn write(
    runtime: &tokio::runtime::Runtime,
    store: &Store,
    mst: &mut MstIndex,
    address: Address,
    record: Option<Object>,
    time: &Datetime,
) -> Committed {
    let signer = K256Signer::generate(&SeededEntropy::new(11));
    runtime.block_on(async {
        let mut tx = store.begin(mst).await.unwrap();
        let at = tx.cid_after_this_write(&address).unwrap();
        match record {
            Some(record) => tx.put(address, at, record).unwrap(),
            None => tx.delete(address, at).unwrap(),
        }
        let rev = rev_at(time);
        tx.commit(
            &Did::new_static("did:plc:repo000000000000").unwrap(),
            &CommitSigner::new(&signer),
            |_| rev,
            time,
        )
        .await
        .unwrap()
    })
}

fn build_new(runtime: &tokio::runtime::Runtime, plan: &Plan, path: &Path) -> (Store, MstIndex) {
    let store = Store::open(gix::init_bare(path).unwrap());
    let collection = Nsid::new_owned(ticket_collection()).unwrap();
    let mut mst = MstIndex::default();
    let mut revs = BTreeMap::<u32, u32>::new();
    for (i, op) in plan.ops.iter().enumerate() {
        let (Op::Create(id) | Op::Edit(id)) = *op;
        let rev = revs.entry(id).and_modify(|r| *r += 1).or_insert(0);
        let address = Address::new(
            collection.clone(),
            Rkey::new_owned(tid(id).as_str()).unwrap(),
        );
        write(
            runtime,
            &store,
            &mut mst,
            address,
            Some(record(&collection, id, *rev)),
            &at(T0 + i as i64),
        );
    }
    (store, mst)
}

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap()
}

fn pack(dir: &Path) {
    git(dir, &["pack-refs", "--all"]);
    git(dir, &["repack", "-adq"]);
}

fn du(dir: &Path) -> String {
    let out = Command::new("du").arg("-sh").arg(dir).output().unwrap();
    String::from_utf8(out.stdout)
        .unwrap()
        .split_whitespace()
        .next()
        .unwrap()
        .to_owned()
}

fn timed<T>(f: impl FnOnce() -> T) -> (T, Duration) {
    let start = Instant::now();
    (f(), start.elapsed())
}

fn median<T>(mut f: impl FnMut() -> T) -> Duration {
    black_box(f());
    let (start, mut samples) = (Instant::now(), Vec::new());
    while samples.len() < 3 || (start.elapsed() < Duration::from_secs(1) && samples.len() < 1001) {
        let (out, took) = timed(&mut f);
        black_box(out);
        samples.push(took);
    }
    samples.sort();
    samples[samples.len() / 2]
}

fn row(name: &str, early: Duration, late: Duration) {
    println!("| {name:<44} | {early:>12.2?} | {late:>12.2?} |");
}

fn run(len: u32, old_max: u32) {
    let plan = plan(len);
    let rkey = |record: u32| Rkey::new_owned(tid(record).as_str()).unwrap();
    let collection = Nsid::new_owned(ticket_collection()).unwrap();
    let address = |record: u32| Address::new(collection.clone(), rkey(record));
    let type_name = TypeName::new(collection.as_str()).unwrap();
    println!(
        "\n## L = {len} (early target: 8 versions at root, late target: 2 versions near tip)\n"
    );

    let new_tmp = tempfile::tempdir().unwrap();
    let new_dir = new_tmp.path().join("repo.git");
    let runtime = tokio::runtime::Builder::new_multi_thread().build().unwrap();
    let ((store, mut mst), new_build) = timed(|| build_new(&runtime, &plan, &new_dir));
    let ((), new_pack) = timed(|| pack(&new_dir));
    let (early, late) = (address(plan.early), address(plan.late));
    let history = store.list_record_versions(&early).unwrap();
    assert_eq!(history.len(), 8);
    assert_eq!(store.list_record_versions(&late).unwrap().len(), 2);

    println!("| query                                        |  early (8 v) |   late (2 v) |");
    println!("|----------------------------------------------|-------------:|-------------:|");
    let old_note = if len <= old_max {
        let (old, old_build) = timed(|| build_old(&plan));
        let old_dir = old.dir.path().join("repo.git");
        let ((), old_pack) = timed(|| pack(&old_dir));
        let (early_obj, late_obj) = (
            old.objects[plan.early as usize],
            old.objects[plan.late as usize],
        );
        assert_eq!(old_history(&old.repo, &type_name, early_obj), 8);
        assert_eq!(old_history(&old.repo, &type_name, late_obj), 2);
        assert_eq!(
            old_origin(old.repo.git(), early_obj)
                .address
                .rkey()
                .as_str(),
            rkey(plan.early).as_str()
        );
        let old_hist = |object| median(|| old_history(&old.repo, &type_name, object));
        row(
            "OLD history (changes_of + decode)",
            old_hist(early_obj),
            old_hist(late_obj),
        );
        let old_orig = |object| median(|| old_origin(old.repo.git(), object));
        row(
            "OLD origin (root change read + decode)",
            old_orig(early_obj),
            old_orig(late_obj),
        );
        format!(
            "OLD build {old_build:.2?} + pack {old_pack:.2?}, size {}",
            du(&old_dir)
        )
    } else {
        format!("OLD skipped (L > COB2_OLD_MAX={old_max})")
    };

    let new_hist =
        |store: &Store, address: &Address| median(|| store.list_record_versions(address).unwrap());
    let new_orig =
        |store: &Store, address: &Address| median(|| store.first_record_version(address).unwrap());
    let early_path = early.path().to_string();
    let log =
        |dir: &Path| median(|| git(dir, &["log", "--format=%H", ATPROTO_REF, "--", &early_path]));
    row(
        "NEW history, no graph",
        new_hist(&store, &early),
        new_hist(&store, &late),
    );
    row(
        "NEW origin without index, no graph",
        new_orig(&store, &early),
        new_orig(&store, &late),
    );
    let log_plain = log(&new_dir);

    let ((), graph_write) = timed(|| {
        git(
            &new_dir,
            &[
                "-c",
                "commitGraph.changedPathsVersion=2",
                "commit-graph",
                "write",
                "--reachable",
                "--changed-paths",
            ],
        );
    });
    assert_eq!(store.list_record_versions(&early).unwrap(), history);
    row(
        "NEW history, Bloom graph",
        new_hist(&store, &early),
        new_hist(&store, &late),
    );
    row(
        "NEW origin without index, Bloom graph",
        new_orig(&store, &early),
        new_orig(&store, &late),
    );

    let file = new_tmp.path().join("origins.cbor");
    let (origins, refresh) = timed(|| {
        let mut origins = OriginIndex::default();
        origins.catch_up_to_tip(&store).unwrap();
        origins
    });
    origins.save(&file).unwrap();
    assert_eq!(origins.get(&early).unwrap().commit, history[7].commit);
    let warm = |address: &Address| median(|| origins.get(address).cloned());
    row(
        "NEW origin, OriginIndex warm get",
        warm(&early),
        warm(&late),
    );
    let cold = |address: &Address| median(|| OriginIndex::load(&file).get(address).cloned());
    row(
        "NEW origin, OriginIndex cold load + get",
        cold(&early),
        cold(&late),
    );
    let log_graph = log(&new_dir);
    assert_eq!(
        git(
            &new_dir,
            &["log", "--format=%H", ATPROTO_REF, "--", &early_path]
        )
        .lines()
        .count(),
        8
    );

    let (rebuilt, rebuild) = timed(|| {
        let mut rebuilt = MstIndex::default();
        runtime.block_on(rebuilt.catch_up_to_tip(&store)).unwrap();
        rebuilt
    });
    let snapshot = runtime
        .block_on(store.verified_tip_snapshot(&mut mst))
        .unwrap()
        .unwrap();
    assert_eq!(
        runtime.block_on(rebuilt.tree().root()).unwrap(),
        snapshot.data
    );
    let all = |after: Option<&Rkey>, limit| {
        runtime
            .block_on(snapshot.list_collection(&collection, after, limit, false))
            .unwrap()
    };
    let listed = all(None, usize::MAX);
    let list = median(|| all(None, usize::MAX));
    let middle = &listed[listed.len() / 2].0;
    let page = median(|| all(Some(middle), 50));
    let leaves = median(|| runtime.block_on(snapshot.records_mst().leaves()).unwrap());
    let absent = Nsid::new_static("sh.tangled.absent").unwrap();
    let list_absent = median(|| {
        runtime
            .block_on(snapshot.list_collection(&absent, None, usize::MAX, false))
            .unwrap()
    });

    let new_size = du(&new_dir);
    let mut time = at(T0 + len as i64);
    let mut n = 0;
    let mut edit = |address: &Address| {
        n += 1;
        time = Datetime::new(*time.as_ref() + chrono::Duration::seconds(1));
        write(
            &runtime,
            &store,
            &mut mst,
            address.clone(),
            Some(record(&collection, 0, 1000 + n)),
            &time,
        )
    };
    let (write_early, write_late) = (median(|| edit(&early)), median(|| edit(&late)));
    row("NEW write begin → commit (edit)", write_early, write_late);
    let (e, l) = (edit(&early), edit(&late));
    let proof =
        |committed: &Committed| median(|| runtime.block_on(committed.firehose_blocks()).unwrap());
    row("NEW frame blocks incl. proofs (edit)", proof(&e), proof(&l));
    let mut delete = |address: &Address| {
        time = Datetime::new(*time.as_ref() + chrono::Duration::seconds(1));
        write(&runtime, &store, &mut mst, address.clone(), None, &time)
    };
    let (e, l) = (delete(&early), delete(&late));
    row(
        "NEW frame blocks incl. proofs (delete)",
        proof(&e),
        proof(&l),
    );

    println!();
    println!("- {old_note}");
    println!(
        "- NEW build {new_build:.2?} + pack {new_pack:.2?} + commit-graph {graph_write:.2?}, size {new_size}"
    );
    println!(
        "- OriginIndex::refresh from empty (with graph): {refresh:.2?}; index file {} bytes",
        std::fs::metadata(&file).unwrap().len()
    );
    println!("- git log -- <early path>: no graph {log_plain:.2?}, Bloom graph {log_graph:.2?}");
    println!("- MstIndex rebuild from empty: {rebuild:.2?}");
    println!(
        "- list_collection: all {} records {list:.2?} (leaves() {leaves:.2?}), 50 from the middle {page:.2?}, absent collection {list_absent:.2?}",
        listed.len()
    );
}

fn main() {
    let lengths = std::env::var("COB2_LENGTHS").unwrap_or_else(|_| "1000,10000,100000".into());
    let old_max = std::env::var("COB2_OLD_MAX").map_or(10_000, |max| max.parse().unwrap());
    lengths
        .split(',')
        .for_each(|len| run(len.trim().parse().unwrap(), old_max));
}
