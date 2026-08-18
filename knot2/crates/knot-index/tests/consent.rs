mod common;

use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use common::*;
use knot_cobs::{Invite, MembersChange};
use knot_index::{Acceptance, Acceptances, Read, Reading};
use knot_types::{AccountDid, UnixSeconds};
use tokio::task::JoinSet;

const WAVE: usize = 8;
const INFLIGHT: Duration = Duration::from_millis(100);

struct SlowPds {
    reads: AtomicUsize,
}

impl Acceptances for SlowPds {
    fn read<'a>(
        &'a self,
        _scope: Acceptance<'a>,
        _subject: &'a AccountDid,
    ) -> Pin<Box<dyn Future<Output = Read> + Send + 'a>> {
        Box::pin(async move {
            self.reads.fetch_add(1, Ordering::SeqCst);
            tokio::time::sleep(INFLIGHT).await;
            Read::taken(Reading::Present, UnixSeconds::new(20))
        })
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 8)]
async fn a_wave_of_gated_calls_shares_one_turn_and_one_request() {
    let world = World::new();
    let members = world.seed_members();
    let invite = MembersChange::Invite(Invite(grant("teq", "nel", 10)));
    world.on_meta(members, &invite, 10);
    let index = Arc::new(world.index());
    index.rebuild().unwrap();
    let pds = Arc::new(SlowPds {
        reads: AtomicUsize::new(0),
    });

    let mut wave = JoinSet::new();
    (0..WAVE).for_each(|_| {
        let (index, pds) = (Arc::clone(&index), Arc::clone(&pds));
        wave.spawn(async move {
            index
                .consents()
                .of_membership(pds.as_ref(), &acc("teq"), at(30))
                .await
                .granted()
        });
    });
    wave.join_all().await.into_iter().for_each(|granted| {
        assert!(
            granted,
            "the waiters must see the read the first caller settled"
        );
    });
    assert_eq!(
        pds.reads.load(Ordering::SeqCst),
        1,
        "the lease bounds the request rate only where the callers that miss it wait for the one \
         that went, and {WAVE} readings of a subject who published once is the amplifier a knot \
         aims at somebody else's pds"
    );
}
