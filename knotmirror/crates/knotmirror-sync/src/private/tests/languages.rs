//! a private repo's languages, from a landed fetch to the gate's answer and gone with the repo

use std::time::{SystemTime, UNIX_EPOCH};

use axum::body::Body;
use jacquard_axum::service_auth::ServiceAuthConfig;
use jacquard_common::types::nsid::Nsid;
use k256::ecdsa::SigningKey;
use knotmirror_git::layout::Layout;
use knotmirror_index::{IndexConfig, IndexRuntime};
use knotmirror_types::ProxiedService;
use tower::ServiceExt as _;

use super::*;

const LIST_LANGUAGES: &str = "sh.tangled.git.temp.listLanguages";
const BOBBIN_SEED: u8 = 2;

impl World {
    /// leased with a rust file, so the index has a language to find
    fn leased_code(&self, name: &str) -> (Did, PathBuf, String) {
        let (repo, dir, _) = self.leased(name);
        std::fs::write(dir.join("lib.rs"), "pub fn tide() -> u32 {\n    1\n}\n").unwrap();
        git(&dir, &["add", "."]);
        let tip = commit(&dir);
        (repo, dir, tip)
    }

    /// one run of the index worker, until every repo has its tip's languages
    async fn indexed(&self, repos: &[(&Did, &str)]) {
        let public = tempfile::tempdir().unwrap();
        let cancel = CancellationToken::new();
        let worker = tokio::spawn(knotmirror_index::run(
            IndexConfig {
                concurrency: 2,
                poll_interval: Duration::from_millis(10),
                langs_timeout: Duration::from_secs(10),
            },
            IndexRuntime {
                db: self.db.clone(),
                clock: self.rig.clock.clone(),
                cancel: cancel.clone(),
                layout: Layout::new(public.path().to_owned()),
                private: Some(self.layout.clone()),
                notify: Arc::default(),
            },
        ));
        let done = async {
            for (repo, tip) in repos {
                while self
                    .db
                    .private_indexed_languages(repo, tip)
                    .await
                    .unwrap()
                    .is_none()
                {
                    tokio::time::sleep(Duration::from_millis(10)).await;
                }
            }
        };
        tokio::time::timeout(Duration::from_secs(30), done)
            .await
            .expect("the index never caught up");
        cancel.cancel();
        worker.await.unwrap();
    }

    fn gate(&self) -> Router {
        self.docs.lock().unwrap().insert(
            plc("bobbin"),
            signer("bobbin", BOBBIN_SEED).1.did_document(),
        );
        let rig = &self.rig;
        let state = knotmirror_xrpc::AppState::new(
            rig.db.clone(),
            Arc::new(self.sources.path().join("public")),
            rig.http.clone(),
            ServiceAuthConfig::new(
                Did::new_owned(self.mirror.as_str()).unwrap(),
                rig.directory.clone(),
            )
            .disable_replay_protection(),
            rig.policy,
            rig.clock.clone(),
            None,
            1 << 20,
            8 << 20,
        )
        .with_signer(rig.signer.clone(), None)
        .with_proxy(
            vec![ProxiedService {
                did: Did::new_owned(plc("bobbin")).unwrap(),
                lxm: vec![Nsid::new_owned(LIST_LANGUAGES).unwrap()],
            }],
            None,
            None,
        )
        .unwrap()
        .with_private(self.layout.clone());
        knotmirror_xrpc::router(state)
    }

    async fn languages_rows(&self, repo: &Did) -> i64 {
        sqlx::query_scalar("select count(*) from private_repo_languages where did = $1")
            .bind(repo.as_str())
            .fetch_one(self.db.pool())
            .await
            .unwrap()
    }
}

/// asks as bobbin for what the index holds, never for a computed answer
async fn indexed_only(gate: &Router, mirror: &str, repo: &Did) -> (StatusCode, String) {
    static JTI: AtomicUsize = AtomicUsize::new(1);
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs();
    let claims = json!({
        "iss": plc("bobbin"),
        "aud": mirror,
        "lxm": LIST_LANGUAGES,
        "iat": now,
        "exp": now + 60,
        "jti": format!("{:x}", JTI.fetch_add(1, Ordering::SeqCst)),
        "repos": [repo.as_str()],
    });
    let token = service_jwt::sign(
        &SigningKey::from_slice(&[BOBBIN_SEED; 32]).unwrap(),
        "JWT",
        &claims,
    );
    let request = axum::http::Request::get(format!(
        "/xrpc/{LIST_LANGUAGES}?repo={repo}&indexedOnly=true"
    ))
    .header(header::AUTHORIZATION, format!("Bearer {token}"))
    .body(Body::empty())
    .unwrap();
    let response = gate.clone().oneshot(request).await.unwrap();
    let status = response.status();
    assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");
    let body = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .unwrap();
    (status, String::from_utf8(body.to_vec()).unwrap())
}

#[tokio::test]
async fn a_landed_fetch_is_indexed_and_the_next_listing_reads_the_index() {
    let Some(mut world) = world().await else {
        return;
    };
    let (reef, ..) = world.leased_code("reef");
    world.notify(changed("reef")).await;
    world.synced().await;
    let gate = world.gate();

    let (status, body) = indexed_only(&gate, &world.mirror, &reef).await;
    assert!(body.contains("NotIndexed"), "{status}: {body}");

    let tip = world.tip(&reef, "refs/heads/main");
    world.indexed(&[(&reef, &tip)]).await;
    let (status, body) = indexed_only(&gate, &world.mirror, &reef).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(body.contains("\"Rust\""), "{body}");
}

#[tokio::test]
async fn a_private_repos_languages_go_when_it_lapses_goes_public_or_moves() {
    let Some(mut world) = world().await else {
        return;
    };
    let (reef, _, reef_tip) = world.leased_code("reef");
    let (kelp, _, kelp_tip) = world.leased_code("kelp");
    let (tide, _, tide_tip) = world.leased_code("tide");
    for name in ["reef", "kelp", "tide"] {
        world.notify(changed(name)).await;
    }
    world.synced().await;
    world
        .indexed(&[(&reef, &reef_tip), (&kelp, &kelp_tip), (&tide, &tide_tip)])
        .await;
    for repo in [&reef, &kelp, &tide] {
        assert_eq!(world.languages_rows(repo).await, 1, "{repo}");
    }

    world.notify(gone("reef")).await;
    assert_eq!(world.languages_rows(&reef).await, 0);

    world
        .db
        .upsert_refs(RefsUpsert {
            did: &kelp,
            refs_cid: "bafyrefs",
            refs: &GitRefs {
                default_branch: "main".into(),
                refs: Default::default(),
            },
        })
        .await
        .unwrap();
    world.worker.shared.tick().await;
    assert_eq!(world.languages_rows(&kelp).await, 0);

    world.move_to("tide", &world.other_knot);
    world.db.queue_private_repo(&tide).await.unwrap();
    world.synced().await;
    assert_eq!(world.languages_rows(&tide).await, 0);
    assert!(world.db.private_repos().await.unwrap().is_empty());
}
