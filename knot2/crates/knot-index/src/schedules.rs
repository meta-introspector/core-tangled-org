use std::cell::RefCell;
use std::collections::VecDeque;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread;
use std::time::Duration;

use knot_types::{AccountDid, RepoDid, ServiceDid};

use crate::common::{Entry, World, repo_did};
use crate::{Index, Resolved};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Point {
    BeforeListRead,
    BeforeListPublish,
    ListPublished,
}

const WAIT: Duration = Duration::from_secs(15);

struct Probe {
    point: Point,
    reached: Sender<()>,
    release: Receiver<()>,
}

struct Pause {
    point: Point,
    reached: Receiver<()>,
    release: Sender<()>,
}

impl Pause {
    fn at(point: Point) -> (Self, Probe) {
        let (reached, arrival) = mpsc::channel();
        let (release, proceed) = mpsc::channel();
        (
            Self {
                point,
                reached: arrival,
                release,
            },
            Probe {
                point,
                reached,
                release: proceed,
            },
        )
    }

    fn wait(&self) {
        self.reached
            .recv_timeout(WAIT)
            .unwrap_or_else(|error| panic!("worker did not reach {:?}: {error}", self.point));
    }

    fn resume(self) {
        self.release.send(()).unwrap();
    }
}

thread_local! {
    static PROBES: RefCell<VecDeque<Probe>> = const { RefCell::new(VecDeque::new()) };
}

fn arm(probes: impl IntoIterator<Item = Probe>) {
    PROBES.with(|armed| armed.borrow_mut().extend(probes));
}

pub(crate) fn checkpoint(point: Point) {
    let probe = PROBES.with(|armed| {
        let mut armed = armed.borrow_mut();
        if armed.front()?.point == point {
            armed.pop_front()
        } else {
            None
        }
    });
    if let Some(probe) = probe
        && probe.reached.send(()).is_ok()
    {
        assert_ne!(
            probe.release.recv_timeout(WAIT),
            Err(RecvTimeoutError::Timeout),
            "reader or other writer did not complete while the worker was paused at {point:?}",
        );
    }
}

const FIRST: &str = "did:web:first.example";
const SECOND: &str = "did:web:second.example";
const METHODS: &[&str] = &["com.atproto.repo.describeRepo"];

fn account(did: &str) -> AccountDid {
    AccountDid::new(did).unwrap()
}

fn assert_lists(index: &Index, repo: &RepoDid, entries: &[&str], blocked: &[&str]) {
    let Resolved::Ready(entries_seen) = index.indexer_entries(repo) else {
        panic!("a loaded list became warming during refresh");
    };
    let Resolved::Ready(blocked_seen) = index.blocked_indexers(repo) else {
        panic!("a loaded block list became warming during refresh");
    };
    assert_eq!(
        entries_seen
            .iter()
            .map(|entry| entry.did().as_str())
            .collect::<Vec<_>>(),
        entries,
        "allow snapshot",
    );
    assert_eq!(
        blocked_seen
            .iter()
            .map(ServiceDid::as_str)
            .collect::<Vec<_>>(),
        blocked,
        "block snapshot",
    );
}

#[test]
fn list_readers_can_finish_on_both_sides_of_publication() {
    let world = World::new();
    let repo = repo_did("anemone");
    world.seed_registry(&repo);
    let (blocks, from) = world.list_indexers(&repo, "nel", &[(FIRST, METHODS)], 2);
    let index = world.index();
    index.rebuild().unwrap();
    index.refresh_indexers(&repo).unwrap();
    assert_lists(&index, &repo, &[FIRST], &[]);
    let first = account(FIRST);
    let second = account(SECOND);

    world.allow_indexer(
        &repo,
        "nel",
        Entry {
            did: SECOND,
            lxm: METHODS,
            ttl: None,
        },
        2,
        3,
    );
    world.reblock_indexers(&repo, blocks, "nel", from, &[FIRST], 4);

    let (before, before_probe) = Pause::at(Point::BeforeListPublish);
    let (after, after_probe) = Pause::at(Point::ListPublished);
    thread::scope(|scope| {
        let (index, repo) = (&index, &repo);
        let refresh = scope.spawn(move || {
            arm([before_probe, after_probe]);
            index.refresh_indexers(repo).unwrap();
        });
        before.wait();
        assert_lists(index, repo, &[FIRST], &[]);
        assert_eq!(
            index
                .indexer_entry(repo, &first)
                .map(|entry| entry.is_some()),
            Resolved::Ready(true),
        );
        assert!(index.repos_listing(&second).is_empty());
        before.resume();
        after.wait();
        assert_lists(index, repo, &[FIRST, SECOND], &[FIRST]);
        assert_eq!(index.indexer_entry(repo, &first), Resolved::Ready(None));
        let listed = index.repos_listing(&second);
        // `repos_listing` doesn't have to flip atomically with the per-repo list
        assert!(listed.is_empty() || listed.as_slice() == std::slice::from_ref(repo));
        after.resume();
        refresh.join().unwrap();
    });
    assert_lists(&index, &repo, &[FIRST, SECOND], &[FIRST]);
    assert_eq!(index.indexer_entry(&repo, &first), Resolved::Ready(None));
    assert_eq!(index.repos_listing(&second), vec![repo]);
}

#[test]
fn unreadable_retry_and_list_write_can_finish_in_either_order() {
    for retry_finishes_first in [false, true] {
        let world = World::new();
        let repo = repo_did("anemone");
        world.seed_registry(&repo);
        let index = world.index();
        index.rebuild().unwrap();
        assert!(index.refresh_collaborators(&repo).is_err());
        assert!(index.unreadable_repo(&repo));
        assert_eq!(index.indexer_entries(&repo), Resolved::Warming);
        world.layout.create(&repo).unwrap();

        let write = || {
            world.list_indexers(&repo, "nel", &[(FIRST, METHODS)], 2);
            index.refresh_indexers(&repo).unwrap();
        };
        let retry = || assert_eq!(index.retry_unreadable(), 0);
        let assert_written = || {
            assert_lists(&index, &repo, &[FIRST], &[]);
            assert_eq!(index.repos_listing(&account(FIRST)), vec![repo.clone()]);
        };

        let (before, probe) = Pause::at(Point::BeforeListRead);
        thread::scope(|scope| {
            let later = scope.spawn(move || {
                arm([probe]);
                if retry_finishes_first {
                    write();
                } else {
                    retry();
                }
            });
            before.wait();
            assert_eq!(index.indexer_entries(&repo), Resolved::Warming);
            if retry_finishes_first {
                retry();
                assert!(!index.unreadable_repo(&repo));
            } else {
                write();
            }
            assert_written();
            before.resume();
            later.join().unwrap();
        });
        assert_written();
        assert!(!index.unreadable_repo(&repo));
    }
}
