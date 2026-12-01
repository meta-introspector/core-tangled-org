#![allow(clippy::print_stderr)]

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use bobbin_edge_index::{AvatarIndex, ClaimIndex, CoverageWatch, EdgeStore, StreamHealth};
use bobbin_ingest::{
    IngestConfig, IngestRuntime, RepoIdResolver, TicketAuthorship, WarmingBuffer, run,
};
use bobbin_knot_proxy::{FillConfig, TicketAuthors};
use bobbin_languages::RepoHeads;
use bobbin_record_lru::{NoopRecordStore, RecordStore};
use bobbin_resolver::{HydrantClient, IdentityResolver};
use bobbin_runtime::{OsEntropy, ReqwestHttp, RuntimeHasher, SystemClock, TungsteniteWs, WsTls};
use bobbin_types::search::{SearchDoc, SearchSink};
use jacquard_common::DefaultStr;
use jacquard_common::types::did::Did;
use jacquard_common::types::recordkey::Rkey;
use jacquard_common::types::string::AtUri;
use tokio_util::sync::CancellationToken;
use url::Url;

#[derive(Default)]
struct Docs(Mutex<BTreeMap<String, String>>);

impl SearchSink for Docs {
    async fn upsert(&self, doc: SearchDoc) {
        self.0
            .lock()
            .unwrap()
            .insert(doc.uri.to_string(), format!("{doc:?}"));
    }

    async fn remove(&self, uri: &AtUri<DefaultStr>) {
        self.0.lock().unwrap().remove(uri.as_ref());
    }
}

#[derive(Default)]
struct Names {
    repo_names: BTreeSet<(String, String)>,
    tickets: BTreeSet<String>,
    dids: BTreeSet<String>,
}

async fn names(client: &HydrantClient) -> Names {
    let manifest = client.stream_manifest().await.unwrap().expect("chunks");
    let mut names = Names::default();
    for chunk in &manifest.chunks {
        let body = client.stream_chunk(chunk).await.unwrap();
        for frame in
            bobbin_ingest::chunk_frames(body, &manifest.stream, chunk.first, chunk.last).unwrap()
        {
            let frame = frame.unwrap().record.unwrap();
            let body: serde_json::Value = frame.record.map_or(serde_json::Value::Null, |r| {
                serde_json::from_str(r.get()).unwrap()
            });
            let (did, collection, rkey) = (
                frame.did.as_str(),
                frame.collection.as_str(),
                frame.rkey.as_ref(),
            );
            names.dids.insert(did.to_owned());
            match collection {
                "org.tangled.repo.manifest" => {
                    let decl = &body["declaration"];
                    if let (Some(owner), Some(name)) =
                        (decl["owner"].as_str(), decl["name"].as_str())
                    {
                        names
                            .repo_names
                            .insert((owner.to_owned(), name.to_lowercase()));
                    }
                }
                "sh.tangled.repo" => {
                    names.repo_names.insert((did.to_owned(), rkey.to_owned()));
                    if let Some(name) = body["name"].as_str() {
                        names.repo_names.insert((did.to_owned(), name.to_owned()));
                    }
                }
                "org.tangled.track.ticket" => {
                    names
                        .tickets
                        .insert(format!("at://{did}/{collection}/{rkey}"));
                }
                _ => {}
            }
        }
    }
    names
}

#[tokio::main(flavor = "multi_thread")]
async fn main() {
    tracing_subscriber::fmt()
        .with_env_filter("bobbin_ingest=info,warn")
        .try_init()
        .ok();
    let mut args = std::env::args().skip(1);
    let base = Url::parse(&args.next().expect("hydrant url")).unwrap();
    let chunks = match args.next().expect("off|chunks").as_str() {
        "off" => false,
        "chunks" => true,
        other => panic!("unknown mode {other}"),
    };
    let out = args.next().expect("output path");

    let http = ReqwestHttp::shared(reqwest::Client::new());
    let client = HydrantClient::new(base.clone(), http).unwrap();
    let head = client
        .stream_head()
        .await
        .unwrap()
        .expect("a hydrant with events");

    let hasher = RuntimeHasher::from_entropy(&OsEntropy);
    let clock = Arc::new(SystemClock::new());
    let store = Arc::new(EdgeStore::new(hasher.clone()));
    let claims = Arc::new(ClaimIndex::new());
    let coverage = Arc::new(CoverageWatch::new());
    let docs = Arc::new(Docs::default());
    let resolver = Arc::new(RepoIdResolver::detached(hasher.clone()));
    let authors = TicketAuthors::new(None, clock.clone(), hasher.clone(), FillConfig::default());
    let heads = Arc::new(RepoHeads::new());
    let avatars = Arc::new(AvatarIndex::new(&store));
    let cancel = CancellationToken::new();
    let runtime = IngestRuntime {
        store: store.clone(),
        claims: claims.clone(),
        coverage: coverage.clone(),
        search: docs.clone(),
        records: Arc::new(NoopRecordStore) as Arc<dyn RecordStore>,
        resolver: resolver.clone(),
        identity: Arc::new(IdentityResolver::detached(hasher.clone())),
        clock: clock.clone(),
        entropy: Arc::new(OsEntropy),
        stream_health: Arc::new(StreamHealth::new()),
        ws: TungsteniteWs::shared(WsTls::from_native_roots().unwrap()),
        hydrant: Some(client.clone()),
        cancel: cancel.clone(),
        disconnects: None,
        warming_shadow: None,
        warming_buffer: Some(Arc::new(WarmingBuffer::new(hasher.clone()))),
        settlements: None,
        on_repo_claimed: None,
        on_account_deleted: None,
        analytics: None,
        ticket_authorship: Some(TicketAuthorship::new(
            authors.clone(),
            store.clone(),
            clock,
            20_000,
        )),
        identity_wait: None,
        heads: Some(heads.clone()),
        avatars: Some(avatars.clone()),
        validation: Default::default(),
    };
    let mut cfg = IngestConfig::new(base);
    cfg.chunks = chunks;

    let started = Instant::now();
    let task = tokio::spawn(run(cfg, runtime));
    loop {
        tokio::time::sleep(Duration::from_millis(50)).await;
        let snap = coverage.snapshot();
        if snap.is_ready() && snap.last_cursor().raw() >= head {
            break;
        }
    }
    let ready = started.elapsed();
    // 3s is for the warming flush, which only runs once coverage is ready
    tokio::time::sleep(Duration::from_secs(3)).await;
    cancel.cancel();
    let _ = task.await;
    let snap = coverage.snapshot();
    eprintln!(
        "mode={chunks:?} ready_after={ready:?} events={} last_cursor={} head={head}",
        snap.events_processed(),
        snap.last_cursor().raw()
    );

    let names = names(&client).await;
    let mut lines = BTreeSet::new();
    for key in store.edge_keys() {
        let mut sources: Vec<String> = store
            .sources_for(&key)
            .iter()
            .map(|s| s.to_string())
            .collect();
        // ties break by first seen, which a sort before this line would lose
        lines.insert(format!(
            "order {} {:?} {}",
            key.kind,
            key.subject,
            sources.join(" ")
        ));
        sources.sort();
        for source in sources {
            lines.insert(format!("edge {} {:?} {source}", key.kind, key.subject));
        }
    }
    for (uri, doc) in docs.0.lock().unwrap().iter() {
        lines.insert(format!("doc {uri} {doc}"));
    }
    for (repo, head) in heads.take() {
        lines.insert(format!("head {repo} {head:?}"));
    }
    for did in &names.dids {
        let parsed = Did::new_owned(did).unwrap();
        if let Some(cid) = avatars.get(&parsed) {
            lines.insert(format!("avatar {did} {cid:?}"));
        }
        if let Some(claim) = claims.repo(&parsed) {
            lines.insert(format!("claim {did} {claim:?}"));
        }
    }
    for (owner, name) in &names.repo_names {
        let Ok(owner) = Did::new_owned(owner) else {
            continue;
        };
        if let Some(ident) = resolver.lookup_by_name(&owner, name).await {
            lines.insert(format!("name {owner} {name} -> {ident:?}"));
        }
        if let Ok(rkey) = Rkey::new_owned(name.as_str())
            && let Some(res) = resolver.cached_resolution(&owner, &rkey).await
        {
            lines.insert(format!("resolve {owner} {name} -> {res:?}"));
        }
    }
    for ticket in &names.tickets {
        if let Ok(uri) = AtUri::new_owned(ticket)
            && let Some(author) = authors.get(&uri)
        {
            lines.insert(format!("author {ticket} {author}"));
        }
    }
    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    for line in &lines {
        *counts.entry(line.split(' ').next().unwrap()).or_default() += 1;
    }
    eprintln!("facts {counts:?}");
    std::fs::write(&out, lines.into_iter().collect::<Vec<_>>().join("\n")).unwrap();
}
