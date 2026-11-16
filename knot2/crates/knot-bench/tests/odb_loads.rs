#![cfg(feature = "instrument")]

use knot_bench::{ChurnCount, CommitCount, HistorySpec, PathCount, build_history};
use knot_git::instrument::measure;
use knot_git::{Filter, Haves, PackBudget, Wants};
use knot_pack::upload_pack;
use knot_types::Oid;

fn odb_load_spec() -> HistorySpec {
    HistorySpec {
        commits: CommitCount::new(32),
        paths: PathCount::new(64),
        churn: ChurnCount::new(4),
    }
}

const SELECTION_ODB_READS: u64 = 128;
const SERVER_FETCH_ODB_READS: u64 = 0;

fn pkt(payload: &[u8]) -> Vec<u8> {
    let mut out = format!("{:04x}", payload.len() + 4).into_bytes();
    out.extend_from_slice(payload);
    out
}

fn fetch_request(want: Oid) -> Vec<u8> {
    let mut request = pkt(b"command=fetch\n");
    request.extend_from_slice(b"0001");
    request.extend(pkt(format!("want {}\n", want.to_hex()).as_bytes()));
    request.extend(pkt(b"done\n"));
    request.extend_from_slice(b"0000");
    request
}

#[test]
fn single_selection_scan_must_have_exact_odb_read_count() {
    let history = build_history(odb_load_spec());
    let tips = history.tips();
    let (_selection, reads) = measure(|| {
        history
            .repo()
            .select_pack_objects_filtered(
                Wants::new(&tips),
                Haves::new(&[]),
                Filter::None,
                PackBudget::unbounded(),
            )
            .unwrap()
    });
    assert_eq!(
        reads.get(),
        SELECTION_ODB_READS,
        "selection scan made {} object loads, using Repo::load_object. Must do exactly {SELECTION_ODB_READS}, thus if we've got less then we have a single-pass commit scan, but if we have more then that's a bug.",
        reads.get()
    );
}

#[test]
fn upload_pack_on_server_side_also_must_have_exact_odb_read_count() {
    let history = build_history(odb_load_spec());
    let tips = history.tips();
    let revs = history
        .repo()
        .rev_list(Wants::new(&tips), Haves::new(&[]))
        .unwrap();
    let hidden = revs
        .iter()
        .copied()
        .find(|commit| *commit != history.tip())
        .expect("multi-commit history has a wanted commit that's not the tip?");
    let request = fetch_request(hidden);
    let (_response, reads) = measure(|| upload_pack(history.repo(), &request).unwrap());
    assert_eq!(
        reads.get(),
        SERVER_FETCH_ODB_READS,
        "server side fetching has made {} calls to Repo::load_object, which ought to be exactly {SERVER_FETCH_ODB_READS}.",
        reads.get()
    );
}
