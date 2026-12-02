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
    for i in 0..40 {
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
    let mut counts = [0; 40];
    for (host, path, auth) in reads.iter() {
        assert_eq!(
            path, "/.well-known/did.json",
            "non-knot received an xrpc request"
        );
        assert!(!auth, "non-knot received credentials");
        counts[*host] += 1;
    }
    assert_eq!(counts, [1; 40]);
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
