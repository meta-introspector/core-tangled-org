use super::*;

#[tokio::test]
async fn a_host_round_only_syncs_hosts_with_a_knot_service() {
    let endpoint = knotmirror_types::OpsEndpoint::parse("https://mirror.example").unwrap();
    let notify = Arc::new(NotifyClient::new(endpoint, &OsEntropy));
    let Some(world) = world_at_with_notify(Arc::new(SystemClock::new()), Some(notify)).await else {
        return;
    };
    let mut hosts = Vec::new();
    let reads = Arc::new(Mutex::new(Vec::new()));
    let slow = tokio::sync::watch::channel(false).0;
    for i in 0..12 {
        let reads = reads.clone();
        let slow = slow.clone();
        let pds = serve(
            Router::new().fallback(move |uri: axum::http::Uri, headers: HeaderMap| {
                let reads = reads.clone();
                let mut slow = slow.subscribe();
                async move {
                    reads.lock().unwrap().push((
                        i,
                        uri.path().to_owned(),
                        headers.contains_key(header::AUTHORIZATION),
                        tokio::time::Instant::now(),
                    ));
                    if i < 8 {
                        slow.wait_for(|ready| *ready).await.unwrap();
                    }
                    StatusCode::NOT_FOUND
                }
            }),
        )
        .await;
        hosts.push(Url::parse(&pds).unwrap().authority().to_owned());
    }
    hosts.push(world.knot.host());
    *world.hosts.lock().unwrap() = hosts;

    let shared = world.worker.shared.clone();
    let round = tokio::spawn(async move { shared.sync_hosts().await });
    let mut listings = world.knot.state.listings.subscribe();
    let reached = tokio::time::timeout(Duration::from_secs(1), listings.wait_for(|n| *n > 0)).await;
    slow.send_replace(true);
    round.await.unwrap();

    let reads = reads.lock().unwrap();
    let mut counts = [0; 12];
    for (host, path, auth, _) in reads.iter() {
        assert_eq!(
            path, "/.well-known/did.json",
            "non-knot received an xrpc request"
        );
        assert!(!auth, "non-knot received credentials");
        counts[*host] += 1;
    }
    assert_eq!(counts, [1; 12]);
    assert!(reads.last().unwrap().3 - reads[0].3 >= Duration::from_millis(400));
    reached.expect("the knot waited for hung PDSes").unwrap();
    let methods: Vec<_> = world.knot.heard().into_iter().map(|req| req.path).collect();
    assert_eq!(methods, ["registerNotify", "listSpaces"]);
}

#[tokio::test]
async fn a_negative_is_rechecked_later_without_delaying_new_hosts() {
    let clock = Arc::new(recovery::TestClock::default());
    let Some(world) = world_at(clock.clone()).await else {
        return;
    };
    let previous = &world.other_knot;
    let valid = std::mem::take(&mut *previous.state.document.lock().unwrap());
    let shared = &world.worker.shared;
    shared.sync_hosts().await;
    assert_eq!(previous.state.did_reads.load(Ordering::SeqCst), 1);
    assert_eq!(previous.listings(), 0);

    *previous.state.document.lock().unwrap() = valid;
    let new = TestKnot::start(&world.mirror, &world.rig.signer).await;
    world.hosts.lock().unwrap().push(new.host());
    clock.set(60);
    shared.sync_hosts().await;
    assert_eq!(previous.state.did_reads.load(Ordering::SeqCst), 1);
    assert_eq!(new.state.did_reads.load(Ordering::SeqCst), 1);
    assert_eq!(new.listings(), 1);

    clock.set(24 * 60 * 60);
    shared.sync_hosts().await;
    assert_eq!(previous.state.did_reads.load(Ordering::SeqCst), 2);
    assert_eq!(previous.listings(), 1);
}

#[tokio::test]
async fn registration_stops_when_the_knot_document_no_longer_names_its_origin() {
    let endpoint = knotmirror_types::OpsEndpoint::parse("https://mirror.example").unwrap();
    let notify = Arc::new(NotifyClient::new(endpoint, &OsEntropy));
    let Some(world) = world_at_with_notify(Arc::new(SystemClock::new()), Some(notify)).await else {
        return;
    };
    let shared = &world.worker.shared;
    shared.sync_hosts().await;
    assert_eq!(world.knot.heard().len(), 2);
    assert_eq!(world.knot.state.descriptions.load(Ordering::SeqCst), 1);

    world.knot.state.document.lock().unwrap()["service"][0]["serviceEndpoint"] =
        json!(world.other_knot.url);
    world.knot.state.registration.send_replace(None);
    shared.sync_hosts().await;
    assert!(world.knot.heard().is_empty());
    assert!(world.knot.state.registration.borrow().is_none());
    assert_eq!(world.knot.state.descriptions.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn an_advertisement_must_name_the_knot_service_on_its_own_did() {
    let (mirror, signer) = signer("mirror", 1);
    let knot = TestKnot::start(&mirror, &signer).await;
    let host = KnotHost::parse(&knot.url).unwrap();
    let http = reqwest::Client::new();
    let policy = KnotPolicy {
        allow_private: true,
        require_https: false,
    };
    let read = || KnotAdvertisement::read(&http, policy, &host);
    let valid = knot.state.document.lock().unwrap().clone();
    for (field, bad) in [
        ("id", json!("#other")),
        ("id", json!("did:web:elsewhere.example#tangled_knot")),
        ("type", json!("AtprotoPersonalDataServer")),
        ("serviceEndpoint", json!(format!("{}/other", knot.url))),
    ] {
        let mut doc = valid.clone();
        doc["service"][0][field] = bad;
        *knot.state.document.lock().unwrap() = doc;
        assert!(read().await.is_err(), "accepted a mismatched {field}");
    }
    let mut qualified = valid;
    qualified["service"][0]["id"] = json!(format!("{}#tangled_knot", knot.state.did));
    *knot.state.document.lock().unwrap() = qualified;
    assert!(read().await.is_ok());
}

#[tokio::test]
async fn a_probe_closes_its_connection_once_it_has_an_answer() {
    use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let host =
        knotmirror_types::KnotHost::parse(&format!("http://{}", listener.local_addr().unwrap()))
            .unwrap();
    let server = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        let mut buf = [0; 4096];
        assert!(socket.read(&mut buf).await.unwrap() > 0);
        socket
            .write_all(b"HTTP/1.1 404 Not Found\r\ncontent-length: 0\r\n\r\n")
            .await
            .unwrap();
        tokio::time::timeout(Duration::from_secs(2), socket.read(&mut buf)).await
    });
    let probe = crate::probe_client(reqwest::Client::builder()).unwrap();
    let policy = knotmirror_types::KnotPolicy {
        allow_private: true,
        require_https: false,
    };
    assert!(
        KnotAdvertisement::read(&probe, policy, &host)
            .await
            .is_err()
    );
    let closed = server.await.unwrap();
    assert!(
        matches!(closed, Ok(Ok(0))),
        "the probe kept its connection open"
    );
    drop(probe);
}

#[tokio::test]
async fn a_failed_probe_backs_off_up_to_six_hours_then_resets_after_success() {
    let clock = Arc::new(recovery::TestClock::default());
    let Some(world) = world_at(clock.clone()).await else {
        return;
    };
    let state = &world.knot.state;
    let shared = &world.worker.shared;
    for (sec, fail, calls) in [
        (0, true, 1),
        (599, true, 1),
        (600, true, 2),
        (1200, true, 2),
        (1800, true, 3),
        (4200, true, 4),
        (9000, true, 5),
        (18_600, true, 6),
        (37_800, true, 7),
        (59_399, false, 7),
        (59_400, false, 8),
        (59_401, true, 9),
        (60_000, true, 9),
        (60_001, true, 10),
    ] {
        clock.set(sec);
        state.did_outage.set(fail);
        shared.sync_hosts().await;
        assert_eq!(state.did_reads.load(Ordering::SeqCst), calls, "at {sec}s");
    }
}

#[tokio::test]
async fn a_known_knot_never_waits_more_than_ten_minutes_after_a_failed_probe() {
    let clock = Arc::new(recovery::TestClock::default());
    let Some(world) = world_at(clock.clone()).await else {
        return;
    };
    let state = &world.knot.state;
    let valid = state.document.lock().unwrap().clone();
    let shared = &world.worker.shared;
    shared.sync_hosts().await;
    assert_eq!(world.knot.listings(), 1);
    for sec in [60, 660] {
        clock.set(sec);
        state.did_outage.set(true);
        shared.sync_hosts().await;
    }
    clock.set(1260);
    state.did_outage.set(false);
    *state.document.lock().unwrap() = json!({});
    shared.sync_hosts().await;
    assert_eq!(state.did_reads.load(Ordering::SeqCst), 4);
    *state.document.lock().unwrap() = valid;
    clock.set(1859);
    shared.sync_hosts().await;
    assert_eq!(state.did_reads.load(Ordering::SeqCst), 4);
    clock.set(1860);
    shared.sync_hosts().await;
    assert_eq!(state.did_reads.load(Ordering::SeqCst), 5);
    assert_eq!(world.knot.listings(), 2);
}

#[tokio::test]
async fn firehose_recovery_only_shortens_a_transient_retry() {
    let clock = Arc::new(recovery::TestClock::default());
    let Some(world) = world_at(clock.clone()).await else {
        return;
    };
    let state = &world.knot.state;
    state.did_outage.set(true);
    let other = &world.other_knot.state;
    *other.document.lock().unwrap() = json!({});
    let statuses = |status| {
        *world.host_statuses.lock().unwrap() = HashMap::from([
            (world.knot.host(), status),
            (world.other_knot.host(), status),
        ]);
    };
    let shared = &world.worker.shared;
    for (sec, status, transient_reads) in [
        (0, "offline", 1),
        (60, "idle", 1),
        (120, "throttled", 2),
        (180, "active", 2),
        (240, "offline", 2),
        (300, "active", 3),
    ] {
        clock.set(sec);
        statuses(status);
        shared.sync_hosts().await;
        assert_eq!(state.did_reads.load(Ordering::SeqCst), transient_reads);
        assert_eq!(other.did_reads.load(Ordering::SeqCst), 1);
    }
    state.did_outage.set(false);
    clock.set(900);
    shared.sync_hosts().await;
    assert_eq!(world.knot.listings(), 1);
}

#[tokio::test]
async fn a_verified_host_hint_can_retry_a_previous_negative() {
    let clock = Arc::new(recovery::TestClock::default());
    let Some(world) = world_at(clock.clone()).await else {
        return;
    };
    let state = &world.knot.state;
    let valid = std::mem::replace(&mut *state.document.lock().unwrap(), json!({}));
    let shared = &world.worker.shared;
    shared.sync_hosts().await;
    assert_eq!(state.did_reads.load(Ordering::SeqCst), 1);
    assert_eq!(world.knot.listings(), 0);
    *state.document.lock().unwrap() = valid;

    clock.set(60);
    shared.sync_hosts().await;
    assert_eq!(state.did_reads.load(Ordering::SeqCst), 1);
    world
        .rig
        .host_hints
        .note(KnotHost::parse(&world.knot.url).unwrap());
    clock.set(120);
    shared.sync_hosts().await;
    assert_eq!(state.did_reads.load(Ordering::SeqCst), 2);
    assert_eq!(world.knot.listings(), 1);
}
