mod common;
use common::{feed, git_ok as git, seeded};

use std::collections::{BTreeMap, BTreeSet};
use std::iter::once;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use knot_fixtures::{AUTHOR_EMAIL, AUTHOR_NAME};
use knot_git::{Layout, Repo};
use knot_reads::Reads;
use knot_storage::{ByteSource, ObjectStore, ObjectType, ReadLimit, StorageError};
use knot_types::{Oid, RepoDid, RepoPath};

const FILE: &str = "100644";
const EXECUTABLE: &str = "100755";
const GONE: &str = "";
const ALL_PATHS: [&str; 13] = [
    "a", "b", "c", "d", "e", "f", "g", "h", "dir/1", "dir/2", "dir/3", "dir/4", "dir/5",
];
const SEEDED_PATHS: usize = 10;
const DAG_STEPS: usize = 24;
const BASE: i64 = 1_700_000_000;
const STATES: [&str; 4] = [
    "no commit-graph",
    "commit-graph",
    "commit-graph with changed paths",
    "mixed changed-paths versions whose chain is split",
];

type Files = BTreeMap<String, (&'static str, String)>;

struct Row {
    path: String,
    mode: String,
    content: String,
}

struct Step {
    subject: String,
    parents: Vec<usize>,
    rows: Vec<Row>,
    stamp: i64,
}

fn step(subject: &str, parents: &[usize], rows: &[(&str, &str, &str)], stamp: i64) -> Step {
    Step {
        subject: subject.to_string(),
        parents: parents.to_vec(),
        rows: rows
            .iter()
            .map(|(path, mode, content)| Row {
                path: (*path).to_string(),
                mode: (*mode).to_string(),
                content: (*content).to_string(),
            })
            .collect(),
        stamp,
    }
}

fn linear_steps() -> Vec<Step> {
    vec![
        step("add a", &[], &[("a", FILE, "1\n")], BASE),
        step("add b", &[0], &[("b", FILE, "1\n")], BASE + 1),
        step("add dir/x", &[1], &[("dir/x", FILE, "1\n")], BASE + 2),
        step("edit dir/x", &[2], &[("dir/x", FILE, "2\n")], BASE + 3),
        step("edit a", &[3], &[("a", FILE, "2\n")], BASE + 4),
        step("edit b", &[4], &[("b", FILE, "2\n")], BASE + 5),
        step("add dir/y", &[5], &[("dir/y", FILE, "1\n")], BASE + 6),
    ]
}

fn scenarios() -> Vec<(&'static str, Vec<Step>)> {
    vec![
        ("linear history", linear_steps()),
        (
            "merge shouldn't care about side edits",
            vec![
                step("add dir/f", &[], &[("dir/f", FILE, "1\n")], BASE),
                step("main adds b", &[0], &[("b", FILE, "1\n")], BASE + 1),
                step(
                    "side edits dir/f",
                    &[0],
                    &[("dir/f", FILE, "2\n")],
                    BASE + 2,
                ),
                step("merge hate side edit reprise", &[1, 2], &[], BASE + 3),
            ],
        ),
        (
            "merge does in fact keep a deletion",
            vec![
                step(
                    "a + b",
                    &[],
                    &[("a", FILE, "1\n"), ("b", FILE, "1\n")],
                    BASE,
                ),
                step("side edits a", &[0], &[("a", FILE, "2\n")], BASE + 1),
                step("main deletes b", &[0], &[("b", GONE, "")], BASE + 2),
                step(
                    "merge puts an edit on top of deletion",
                    &[2, 1],
                    &[("a", FILE, "2\n")],
                    BASE + 3,
                ),
            ],
        ),
        (
            "octopus merge",
            vec![
                step("add a", &[], &[("a", FILE, "1\n")], BASE),
                step("1st adds b", &[0], &[("b", FILE, "1\n")], BASE + 1),
                step("2nd adds c", &[0], &[("c", FILE, "1\n")], BASE + 2),
                step("3rd guy adds d", &[0], &[("d", FILE, "1\n")], BASE + 3),
                step(
                    "octopus",
                    &[1, 2, 3],
                    &[("c", FILE, "1\n"), ("d", FILE, "1\n")],
                    BASE + 4,
                ),
            ],
        ),
        (
            "side before base",
            vec![
                step("base", &[], &[("a", FILE, "1\n"), ("b", FILE, "1\n")], BASE),
                step("main edits a", &[0], &[("a", FILE, "2\n")], BASE + 1),
                step("side no change", &[0], &[], BASE - 50),
                step(
                    "aaand merge discards edit",
                    &[1, 2],
                    &[("a", FILE, "1\n")],
                    BASE + 50,
                ),
            ],
        ),
    ]
}

fn fast_import(bare: &Path, steps: &[Step]) -> Vec<Oid> {
    let stream = steps
        .iter()
        .enumerate()
        .flat_map(|(index, step)| {
            let head = once(format!(
                "commit refs/heads/s{index}\nmark :{}\ncommitter {AUTHOR_NAME} <{AUTHOR_EMAIL}> {} +0000\ndata {}\n{}\n",
                index + 1,
                step.stamp,
                step.subject.len(),
                step.subject
            ));
            let links = step
                .parents
                .iter()
                .enumerate()
                .map(|(position, parent)| {
                    format!(
                        "{} :{}\n",
                        if position == 0 { "from" } else { "merge" },
                        parent + 1
                    )
                });
            let rows = step.rows.iter().map(|row| {
                if row.mode == GONE {
                    format!("D {}\n", row.path)
                } else {
                    format!(
                        "M {} inline {}\ndata {}\n{}\n",
                        row.mode,
                        row.path,
                        row.content.len(),
                        row.content
                    )
                }
            });
            head.chain(links).chain(rows)
        })
        .collect::<Vec<_>>()
        .concat();
    let (ok, said) = feed(
        bare,
        &["fast-import", "--quiet", "--export-marks=marks", "--force"],
        stream.as_bytes(),
    );
    assert!(ok, "fast-import refused the scripted history:\n{said}");
    std::fs::read_to_string(bare.join("marks"))
        .expect("fast-import exports marks")
        .lines()
        .filter_map(|line| {
            line.split_once(' ')
                .and_then(|(_, hex)| Oid::from_hex(hex).ok())
        })
        .collect()
}

struct Lcg(u64);

impl Lcg {
    fn below(&mut self, bound: usize) -> usize {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        ((self.0 >> 33) % bound as u64) as usize
    }

    fn chance(&mut self, percent: usize) -> bool {
        self.below(100) < percent
    }
}

fn fresh(rng: &mut Lcg) -> String {
    rng.below(1_000_000_000).to_string()
}

fn flip(mode: &str) -> &'static str {
    if mode == FILE { EXECUTABLE } else { FILE }
}

fn tip_of(rng: &mut Lcg, tips: &[usize]) -> usize {
    tips[rng.below(tips.len())]
}

fn parents_of(rng: &mut Lcg, tips: &[usize], index: usize) -> Vec<usize> {
    match (index, rng.below(16), tips.len()) {
        (0, _, _) | (_, 0, _) => Vec::new(),
        (_, 1..=10, _) | (_, _, 1) => vec![if rng.chance(25) {
            rng.below(index)
        } else {
            tip_of(rng, tips)
        }],
        _ => {
            let first = tip_of(rng, tips);
            let others = tips
                .iter()
                .copied()
                .filter(|tip| *tip != first)
                .collect::<Vec<_>>();
            vec![first, others[rng.below(others.len())]]
        }
    }
}

fn merged(rng: &mut Lcg, left: &Files, right: &Files) -> Files {
    ALL_PATHS
        .iter()
        .filter_map(|path| {
            let taken = match (rng.below(6), left.get(*path), right.get(*path)) {
                (0..=2, entry, _) => entry,
                (3, _, entry) => entry,
                (4, this, that) => this.or(that),
                _ => None,
            };
            taken.cloned().map(|entry| ((*path).to_string(), entry))
        })
        .collect()
}

fn mutate(rng: &mut Lcg, files: &mut Files) {
    ALL_PATHS.iter().for_each(|path| {
        if !rng.chance(8) {
            return;
        }
        match (rng.below(4), files.get_mut(*path)) {
            (0, Some((_, content))) => *content = fresh(rng),
            (1, Some((mode, _))) => *mode = flip(mode),
            (2, Some(_)) => {
                files.remove(*path);
            }
            (_, None) => {
                files.insert((*path).to_string(), (FILE, fresh(rng)));
            }
            (_, Some((mode, content))) => {
                *mode = flip(mode);
                *content = fresh(rng);
            }
        }
    });
}

fn rows(base: Option<&Files>, files: &Files) -> Vec<Row> {
    base.into_iter()
        .flat_map(|base| base.keys())
        .filter(|path| !files.contains_key(*path))
        .map(|path| Row {
            path: (*path).to_string(),
            mode: GONE.to_string(),
            content: String::new(),
        })
        .chain(
            files
                .iter()
                .filter(|(path, entry)| base.and_then(|base| base.get(*path)) != Some(*entry))
                .map(|(path, (mode, content))| Row {
                    path: (*path).to_string(),
                    mode: (*mode).to_string(),
                    content: content.clone(),
                }),
        )
        .collect()
}

fn random_steps(seed: u64) -> (Vec<Step>, Vec<usize>) {
    let mut rng = Lcg(seed);
    let mut states: Vec<Files> = Vec::new();
    let mut stamps: Vec<i64> = Vec::new();
    let mut tips: Vec<usize> = Vec::new();
    let steps = (0..DAG_STEPS)
        .map(|index| {
            let parents = parents_of(&mut rng, &tips, index);
            let mut files = match parents.as_slice() {
                [] => Files::new(),
                [only] => states[*only].clone(),
                _ => merged(&mut rng, &states[parents[0]], &states[parents[1]]),
            };
            if index == 0 {
                ALL_PATHS.iter().enumerate().for_each(|(position, path)| {
                    if position < SEEDED_PATHS {
                        files.insert((*path).to_string(), (FILE, String::from("seeded")));
                    }
                });
            } else {
                mutate(&mut rng, &mut files);
            }
            let stamp = match (parents.first(), rng.chance(20)) {
                (Some(first), true) => {
                    let taken = stamps.iter().copied().collect::<BTreeSet<i64>>();
                    (1..)
                        .map(|back| stamps[*first] - back)
                        .find(|stamp| !taken.contains(stamp))
                        .unwrap_or(BASE + index as i64)
                }
                _ => BASE + index as i64,
            };
            let step = Step {
                subject: format!("step {index}"),
                rows: rows(parents.first().map(|parent| &states[*parent]), &files),
                stamp,
                parents,
            };
            states.push(files);
            stamps.push(stamp);
            tips.retain(|tip| !step.parents.contains(tip));
            tips.push(index);
            step
        })
        .collect();
    (steps, tips)
}

fn checked(layout: &Layout, did: &RepoDid, scenario: &str, tips: &[Oid], oids: &[Oid]) {
    let bare = layout.repo_path(did).unwrap();
    let info = bare.join("objects").join("info");
    let graph = info.join("commit-graph");
    let mut mismatches = Vec::new();
    STATES.iter().enumerate().for_each(|(state, graph_state)| {
        match state {
            0 => {}
            1 | 2 => {
                let args = ["commit-graph", "write", "--stdin-commits"]
                    .into_iter()
                    .chain((state == 2).then_some("--changed-paths"))
                    .collect::<Vec<_>>();
                let stdin = oids
                    .iter()
                    .map(|oid| format!("{oid}\n"))
                    .collect::<Vec<_>>()
                    .concat();
                let (ok, said) = feed(&bare, &args, stdin.as_bytes());
                assert!(ok, "git didn't want that graph write:\n{said}");
            }
            _ => {
                std::fs::remove_file(&graph).ok();
                let half = oids.len() / 2;
                [("1", &oids[..half]), ("2", &oids[half..])]
                    .iter()
                    .for_each(|(version, range)| {
                        let stdin = range
                            .iter()
                            .map(|oid| format!("{oid}\n"))
                            .collect::<Vec<_>>()
                            .concat();
                        let (ok, said) = feed(
                            &bare,
                            &[
                                "-c",
                                &format!("commitGraph.changedPathsVersion={version}"),
                                "commit-graph",
                                "write",
                                "--stdin-commits",
                                "--split=no-merge",
                                "--changed-paths",
                            ],
                            stdin.as_bytes(),
                        );
                        assert!(ok, "git didn't want this split write:\n{said}");
                    });
                let chain =
                    std::fs::read_to_string(info.join("commit-graphs").join("commit-graph-chain"))
                        .unwrap();
                assert_eq!(
                    chain.lines().filter(|line| !line.is_empty()).count(),
                    2,
                    "{scenario}: git didn't make a split chain. what do we do about the layered case?"
                );
                let kind = layout.open(did).unwrap().object_format().kind();
                assert!(
                    gix_commitgraph::at(&info, kind, None)
                        .unwrap()
                        .bloom_filter_settings()
                        .is_some(),
                    "{scenario}: git didn't do any changed-path filters, what to do about the skip then?"
                );
            }
        }
        assert!(
            state == 0 || graph.exists() || info.join("commit-graphs").is_dir(),
            "{scenario}: commit-graph files don't match {graph_state}"
        );
        let repo = layout.open(did).unwrap();
        let label = format!("{scenario} under {graph_state}");
        tips.iter().for_each(|tip| {
            [None, Some("dir")]
                .iter()
                .for_each(|dir| mismatches.extend(listing(&bare, &repo, &label, *tip, *dir)))
        });
    });
    assert!(mismatches.is_empty(), "{}", mismatches.join("\n"));
}

fn listing(bare: &Path, repo: &Repo, label: &str, tip: Oid, dir: Option<&str>) -> Vec<String> {
    let reads = repo.reads();
    let start = reads.peel_to_commit(tip).unwrap();
    let inside = dir.map(RepoPath::new).transpose().unwrap();
    let Some(entries) = reads.tree_entries_at(start, inside.as_ref()).unwrap() else {
        return Vec::new();
    };
    let names = entries
        .iter()
        .map(|entry| entry.name.clone())
        .collect::<Vec<_>>();
    let got = reads
        .last_commits(start, inside.as_ref(), &names, None)
        .unwrap();
    entries
        .iter()
        .filter_map(|entry| {
            let path =
                dir.map_or_else(|| entry.name.clone(), |dir| format!("{dir}/{}", entry.name));
            let git_says = Oid::from_hex(&git(
                bare,
                &["log", "-1", "--format=%H", &tip.to_hex(), "--", &path],
            ))
            .unwrap_or_else(|_| panic!("{path} in {label}: git log isn't printing any commit"));
            let Some(knot_says) = got.get(&entry.name) else {
                return Some(format!("{path} in {label}: knot didn't return a commit"));
            };
            (knot_says.id.oid() != git_says).then(|| {
                let subject = git(bare, &["log", "-1", "--format=%s", &git_says.to_hex()]);
                format!(
                    "{path} in {label}: knot says \"{}\", git says \"{subject}\"",
                    knot_says.subject
                )
            })
        })
        .collect()
}

struct Counted {
    inner: Arc<dyn ObjectStore>,
    reads: Arc<AtomicUsize>,
}

impl ObjectStore for Counted {
    fn header(&self, oid: &Oid) -> Result<Option<(ObjectType, u64)>, StorageError> {
        self.reads.fetch_add(1, Ordering::Relaxed);
        self.inner.header(oid)
    }

    fn read(&self, oid: &Oid, limit: ReadLimit) -> Result<Option<Vec<u8>>, StorageError> {
        self.reads.fetch_add(1, Ordering::Relaxed);
        self.inner.read(oid, limit)
    }

    fn find_into(
        &self,
        oid: &Oid,
        buffer: &mut Vec<u8>,
    ) -> Result<Option<ObjectType>, StorageError> {
        self.reads.fetch_add(1, Ordering::Relaxed);
        self.inner.find_into(oid, buffer)
    }

    fn reader(&self, oid: &Oid) -> Result<Option<ByteSource>, StorageError> {
        self.reads.fetch_add(1, Ordering::Relaxed);
        self.inner.reader(oid)
    }

    fn put(&self, kind: ObjectType, bytes: &[u8]) -> Result<Oid, StorageError> {
        self.inner.put(kind, bytes)
    }
}

fn counting_reads(repo: &Repo) -> (Reads, Arc<AtomicUsize>) {
    let reads = Arc::new(AtomicUsize::new(0));
    let store = Arc::new(Counted {
        inner: Arc::new(repo.object_store()),
        reads: Arc::clone(&reads),
    });
    let info = repo.objects_dir().join("info");
    let kind = repo.object_format().kind();
    let loader =
        Arc::new(move || gix_commitgraph::at(&info, kind, None).ok()) as knot_reads::GraphLoader;
    (Reads::new(store).with_graph_loader(Some(loader)), reads)
}

#[test]
fn scripted_histories_gotta_be_same_as_git() {
    scenarios().into_iter().for_each(|(scenario, steps)| {
        let (_scan, _work, layout, did) = seeded();
        let bare = layout.repo_path(&did).unwrap();
        let oids = fast_import(&bare, &steps);
        let tip = oids[oids.len() - 1];
        checked(&layout, &did, scenario, &[tip], &oids);
    });
}

#[test]
fn random_histories_gotta_be_same_as_git() {
    [20_261_124u64, 424_242, 8_675_309].iter().for_each(|seed| {
        let (_scan, _work, layout, did) = seeded();
        let bare = layout.repo_path(&did).unwrap();
        let (steps, tips) = random_steps(*seed);
        let oids = fast_import(&bare, &steps);
        let tips = tips.iter().map(|index| oids[*index]).collect::<Vec<_>>();
        checked(&layout, &did, &format!("seed {seed}"), &tips, &oids);
    });
}

#[test]
fn path_filters_work() {
    let (_scan, _work, layout, did) = seeded();
    let bare = layout.repo_path(&did).unwrap();
    let oids = fast_import(&bare, &linear_steps());
    let head = oids[oids.len() - 1];
    let entries = ["x", "y"].map(String::from);
    let dir = RepoPath::new("dir").unwrap();
    let stdin = oids
        .iter()
        .map(|oid| format!("{oid}\n"))
        .collect::<Vec<_>>()
        .concat();
    let counted = |changed: bool| {
        let args = ["commit-graph", "write", "--stdin-commits"]
            .into_iter()
            .chain(changed.then_some("--changed-paths"))
            .collect::<Vec<_>>();
        let (ok, said) = feed(&bare, &args, stdin.as_bytes());
        assert!(ok, "git no likey writing graph:\n{said}");
        let repo = layout.open(&did).unwrap();
        let (reads, count) = counting_reads(&repo);
        let start = reads.peel_to_commit(head).unwrap();
        reads
            .last_commits(start, Some(&dir), &entries, None)
            .unwrap();
        count.load(Ordering::Relaxed)
    };
    let plain = counted(false);
    let filtered = counted(true);
    assert!(
        filtered < plain,
        "w filtering read {filtered} objects, wo filtering read {plain}"
    );
}
