use std::sync::Arc;
use std::time::Duration;

use bobbin_runtime::{OsEntropy, SystemClock};
use bobbin_space_sync::{Notices, PrivateIndex, SpaceNotice, track_served};
use bobbin_testkit::did;
use bobbin_types::record::RecordBody;
use bytes::Bytes;
use jacquard_common::DefaultStr;
use jacquard_common::types::string::{AtUri, Cid};
use jacquard_common::types::tid::Tid;
use replicas::{HEALTH, MemoryTopic, Sealed};
use serde_json::json;
use tokio::sync::mpsc;
use tokio::time::sleep;
use tokio_util::sync::CancellationToken;
use url::Url;

const REEF: &str = "did:plc:reef";
const OWNER: &str = "did:plc:nel";
const CID: &str = "bafyreieqygohnz2zqyvtvktbjpvhutphobcmbsnt4q5lc36ri7vpcmoz4i";

fn index() -> PrivateIndex {
    let index = PrivateIndex::new();
    index.note_space(
        Url::parse("https://knot.oyster.cafe").unwrap(),
        &did(REEF),
        None,
    );
    let manifest = json!({
        "$type": "org.tangled.repo.manifest",
        "declaration": {"owner": OWNER, "name": "shell-cove"},
        "createdAt": "2026-11-10T00:00:00Z"
    });
    index
        .put_record(
            &did(REEF),
            RecordBody {
                uri: AtUri::<DefaultStr>::from_parts_owned(
                    REEF,
                    "org.tangled.repo.manifest",
                    "self",
                )
                .unwrap(),
                cid: Cid::<DefaultStr>::new_owned(CID.as_bytes()).unwrap(),
                value: Bytes::from(manifest.to_string()),
            },
        )
        .unwrap();
    index.claim(&did(REEF), did(OWNER), "shell-cove".into());
    index.set_watermark(&did(REEF), Tid::new("3zzzzzzzzzzz2").unwrap());
    index
}

fn reads(index: &PrivateIndex) -> bool {
    index.permits(&did(REEF), Some(&did(OWNER)))
}

fn pull_lands(index: &PrivateIndex) {
    index.caught_up(&did(REEF), index.noticed(&did(REEF)));
}

#[tokio::test(start_paused = true)]
async fn a_pull_loop_down_past_the_health_window_locks_every_space_until_it_pulls_again() {
    track_served(async {
        let topic = MemoryTopic::default();
        let index = Arc::new(index());
        let (inbox, mut heard) = mpsc::channel(8);
        let notices = Notices::new(inbox, Arc::clone(&index));
        let sealed = Sealed::new(
            Arc::new(topic.clone()),
            b"secret",
            Arc::new(SystemClock::new()),
            Arc::new(OsEntropy),
        );
        replicas::follow(sealed, Arc::new(notices), CancellationToken::new());
        pull_lands(&index);
        assert!(!reads(&index), "deaf until the first pull");

        sleep(Duration::from_secs(2)).await;
        assert_eq!(
            heard.try_recv().ok(),
            Some(SpaceNotice::Changed(vec![did(REEF)]))
        );
        assert!(
            !reads(&index),
            "every space waits on a pull after the topic is heard"
        );
        pull_lands(&index);
        assert!(reads(&index));

        topic.refuse_pull(true);
        sleep(HEALTH / 2).await;
        assert!(reads(&index), "inside the health window");
        sleep(HEALTH).await;
        pull_lands(&index);
        assert!(
            !reads(&index),
            "a pull doesn't open a space while notices may be lost"
        );

        topic.refuse_pull(false);
        sleep(Duration::from_secs(20)).await;
        assert_eq!(
            heard.try_recv().ok(),
            Some(SpaceNotice::Changed(vec![did(REEF)]))
        );
        assert!(!reads(&index), "what was missed is only known after a pull");
        pull_lands(&index);
        assert!(reads(&index));
    })
    .await;
}
