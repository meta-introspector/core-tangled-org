use std::collections::HashMap;

use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse as _, Response};
use chrono::NaiveDate;
use jacquard_axum::{ExtractXrpc, XrpcResponse};
use jacquard_common::types::did::Did;
use jacquard_common::types::string::Datetime;
use knotmirror_db::{ACTIVITY_MONTHS, CommitGroup, MonthWindow, RecentCommit};
use knotmirror_types::now_us;
use lexicons::sh_tangled::git::temp2::get_commit_stats;

use crate::{AppState, error::XrpcError};

const DEFAULT_MONTHS: i64 = 7;
const RECENT_PER_GROUP: i64 = 5;
const GROUPS_PER_MONTH: i64 = 30;

pub(crate) async fn get_commit_stats(
    State(state): State<AppState>,
    ExtractXrpc(args): ExtractXrpc<get_commit_stats::GetCommitStatsRequest>,
) -> Result<XrpcResponse<get_commit_stats::GetCommitStatsRequest>, XrpcError> {
    let months = args.months.unwrap_or(DEFAULT_MONTHS);
    let Some(months) = u32::try_from(months)
        .ok()
        .filter(|months| (1..=ACTIVITY_MONTHS).contains(months))
    else {
        return Err(XrpcError::InvalidRequest(format!(
            "months must be between 1 and {ACTIVITY_MONTHS}"
        )));
    };
    let window = MonthWindow::ending_at(now_us(&*state.clock), months);
    let committers = state
        .committers
        .resolve(&state.http, &*state.clock, &args.actor)
        .await;
    let internal = |e: knotmirror_db::DbError| XrpcError::Internal(e.to_string());
    let (counts, groups, recent) = tokio::try_join!(
        state
            .db
            .commit_counts(&committers, window.since, window.before, i64::from(months)),
        state
            .db
            .commit_groups(&committers, window.since, window.before, GROUPS_PER_MONTH),
        state
            .db
            .recent_commits(&committers, window.since, window.before, RECENT_PER_GROUP),
    )
    .map_err(internal)?;
    let mut groups_by_month = month_groups(&groups, &recent);
    Ok(XrpcResponse(get_commit_stats::GetCommitStatsOutput {
        months: counts
            .into_iter()
            .map(|(month, commits)| get_commit_stats::Month {
                commits,
                start: Datetime::new(month.and_time(Default::default()).and_utc().fixed_offset()),
                groups: groups_by_month.remove(&month).unwrap_or_default(),
                extra_data: Default::default(),
            })
            .collect(),
        extra_data: Default::default(),
    }))
}

fn month_groups(
    groups: &[CommitGroup],
    recent: &[RecentCommit],
) -> HashMap<NaiveDate, Vec<get_commit_stats::CommitGroup>> {
    let mut recent_by_group = HashMap::<(NaiveDate, &[Did]), Vec<get_commit_stats::Commit>>::new();
    for commit in recent {
        recent_by_group
            .entry((commit.month, commit.repos.as_slice()))
            .or_default()
            .push(get_commit_stats::Commit {
                sha: commit
                    .oid
                    .iter()
                    .map(|byte| format!("{byte:02x}"))
                    .collect::<String>()
                    .into(),
                subject: commit.subject.as_str().into(),
                authored_at: Datetime::new(commit.authored_at.fixed_offset()),
                extra_data: Default::default(),
            });
    }
    let mut months = HashMap::<NaiveDate, Vec<get_commit_stats::CommitGroup>>::new();
    for group in groups {
        if group.repos.is_empty() {
            continue;
        }
        months
            .entry(group.month)
            .or_default()
            .push(get_commit_stats::CommitGroup {
                repos: group.repos.clone(),
                commits: group.commits,
                recent: recent_by_group
                    .remove(&(group.month, group.repos.as_slice()))
                    .unwrap_or_default(),
                extra_data: Default::default(),
            });
    }
    months
}

pub(crate) async fn did_document(State(state): State<AppState>) -> Response {
    let Some(signer) = &state.signer else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let mut document = signer.did_document();
    if let Some(service) = state
        .proxy
        .as_ref()
        .and_then(|proxy| proxy.indexer_service())
    {
        document["service"] = service;
    }
    Json(document).into_response()
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::{Duration, SystemTime, UNIX_EPOCH};

    use axum::extract::State;
    use axum::http::{HeaderMap, StatusCode};
    use axum::routing::post;
    use bobbin_runtime::{OsEntropy, ReqwestHttp, SystemClock};
    use chrono::{Months, Utc};
    use jacquard_axum::service_auth::ServiceAuthConfig;
    use jacquard_common::service_auth::{PublicKey, parse_jwt, verify_signature};
    use jacquard_common::types::did::Did;
    use jacquard_identity::JacquardResolver;
    use knotmirror_db::{ACTIVITY_MONTHS, CommitActivity, Db, DbError, MonthWindow};
    use serde_json::{Value, json};

    use crate::{AppState, Deliberi, KnotPolicy, ServiceSigner};

    const ACTOR: &str = "did:plc:profileactor";
    const MIRROR: &str = "did:web:mirror.example";
    const DELIBERI: &str = "did:web:deliberi.example";

    fn signer() -> ServiceSigner {
        let mut key = vec![0x81, 0x26];
        key.extend_from_slice(&[7; 32]);
        let encoded = format!("z{}", bs58::encode(key).into_string());
        ServiceSigner::new(Did::new_owned(MIRROR).unwrap(), &encoded, &OsEntropy).unwrap()
    }

    async fn test_db() -> Option<Db> {
        let Ok(url) = std::env::var("KNOTMIRROR_TEST_DATABASE_URL") else {
            return None;
        };
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let name = format!(
            "commit_stats_{}_{}",
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_micros(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        );
        let admin = connect_with_retry(&url, 1).await;
        sqlx::query(sqlx::AssertSqlSafe(format!("create database {name}")))
            .execute(admin.pool())
            .await
            .unwrap();
        let mut url = reqwest::Url::parse(&url).unwrap();
        url.set_path(&name);
        let db = connect_with_retry(url.as_str(), 4).await;
        db.migrate().await.unwrap();
        Some(db)
    }

    async fn connect_with_retry(url: &str, max_connections: u32) -> Db {
        let mut backoff = Duration::from_millis(250);
        for _ in 0..5 {
            match Db::connect(url, max_connections).await {
                Ok(db) => return db,
                Err(DbError::Connection(err)) => {
                    tracing::warn!("connect to {url} timed out ({err}), retrying");
                    tokio::time::sleep(backoff).await;
                }
                Err(err) => panic!("connect to {url}: {err}"),
            }
            backoff *= 2;
        }
        Db::connect(url, max_connections).await.unwrap()
    }

    #[derive(Clone)]
    struct FakeDeliberi {
        public_key: String,
        calls: Arc<AtomicUsize>,
        status: StatusCode,
    }

    async fn resolve_committers(
        State(fake): State<FakeDeliberi>,
        headers: HeaderMap,
        body: axum::Json<Value>,
    ) -> (StatusCode, axum::Json<Value>) {
        fake.calls.fetch_add(1, Ordering::SeqCst);
        let token = headers["authorization"]
            .to_str()
            .unwrap()
            .strip_prefix("Bearer ")
            .unwrap();
        let jwt = parse_jwt(token).unwrap();
        let multikey = bs58::decode(fake.public_key.strip_prefix('z').unwrap())
            .into_vec()
            .unwrap();
        let key =
            PublicKey::from_k256_bytes(multikey.strip_prefix(&[0xe7, 0x01]).unwrap()).unwrap();
        verify_signature(&jwt, &key).unwrap();
        let claims = jwt.claims();
        assert_eq!(claims.iss.as_str(), MIRROR);
        assert_eq!(claims.aud.as_str(), DELIBERI);
        assert_eq!(
            claims.lxm.as_ref().map(|lxm| lxm.as_str()),
            Some("sh.tangled.identity.resolveCommitters")
        );
        assert_eq!(body["actor"], ACTOR);
        let committers = json!({"committers": [
            ACTOR,
            "Person@Example.com",
            "person@example.com",
            "not-an-email",
            "did:plc:someoneelse",
        ]});
        (fake.status, axum::Json(committers))
    }

    async fn serve(router: axum::Router) -> String {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, router).await });
        url
    }

    struct Mirror {
        url: String,
        deliberi_calls: Arc<AtomicUsize>,
        _repos: tempfile::TempDir,
    }

    async fn mirror(db: Db, deliberi_status: StatusCode) -> Mirror {
        let signer = signer();
        let fake = FakeDeliberi {
            public_key: signer.did_document()["verificationMethod"][0]["publicKeyMultibase"]
                .as_str()
                .unwrap()
                .to_owned(),
            calls: Arc::default(),
            status: deliberi_status,
        };
        let deliberi_calls = fake.calls.clone();
        let deliberi = serve(
            axum::Router::new()
                .route(
                    "/xrpc/sh.tangled.identity.resolveCommitters",
                    post(resolve_committers),
                )
                .with_state(fake),
        )
        .await;

        let repos = tempfile::tempdir().unwrap();
        let http = reqwest::Client::new();
        let directory = Arc::new(JacquardResolver::new(
            ReqwestHttp::new(http.clone()),
            Default::default(),
        ));
        let state = AppState::new(
            db,
            Arc::new(repos.path().to_owned()),
            http,
            ServiceAuthConfig::new(Did::raw(MIRROR.into()), directory),
            KnotPolicy {
                allow_private: false,
                require_https: true,
            },
            Arc::new(SystemClock::new()),
            None,
            1 << 20,
            1 << 20,
        )
        .with_signer(
            signer,
            Some(Deliberi {
                url: knotmirror_types::OpsEndpoint::parse(&deliberi).unwrap(),
                did: Did::new_owned(DELIBERI).unwrap(),
            }),
        );
        Mirror {
            url: serve(crate::router(state)).await,
            deliberi_calls,
            _repos: repos,
        }
    }

    impl Mirror {
        async fn stats(&self, params: &[(&str, &str)]) -> (StatusCode, Value) {
            let url = reqwest::Url::parse_with_params(
                &format!("{}/xrpc/sh.tangled.git.temp2.getCommitStats", self.url),
                params,
            )
            .unwrap();
            let response = reqwest::get(url).await.unwrap();
            let status = response.status();
            (status, response.json().await.unwrap_or(Value::Null))
        }
    }

    async fn seed(db: &Db) -> [String; 2] {
        let window = MonthWindow::ending_at(Utc::now().timestamp_micros(), ACTIVITY_MONTHS);
        let current = window.before - Months::new(1);
        let commit = |oid: u8, author: &str, months_back| CommitActivity {
            oid: vec![oid; 20],
            repo: Did::new_static("did:plc:repo").unwrap(),
            author: author.to_owned(),
            authored_at: (current - Months::new(months_back))
                .and_hms_opt(0, 0, oid.into())
                .unwrap()
                .and_utc(),
            month: current - Months::new(months_back),
            subject: format!("commit {oid}"),
        };
        db.save_commit_activity(&[
            commit(1, ACTOR, 0),
            commit(2, "person@example.com", 0),
            commit(3, "person@example.com", 1),
            commit(4, "person@example.com", 3),
            commit(5, "someone@else.example", 0),
        ])
        .await
        .unwrap();
        let start =
            |months_back| format!("{}T00:00:00.000000Z", current - Months::new(months_back));
        [start(0), start(1)]
    }

    fn group(start: &str, oids: &[u8]) -> Value {
        json!({
            "repos": ["did:plc:repo"],
            "commits": oids.len(),
            "recent": oids
                .iter()
                .map(|oid| json!({
                    "sha": format!("{oid:02x}").repeat(20),
                    "subject": format!("commit {oid}"),
                    "authoredAt": start.replace("T00:00:00.", &format!("T00:00:{oid:02}.")),
                }))
                .collect::<Vec<_>>(),
        })
    }

    #[tokio::test]
    async fn stats_count_the_did_and_verified_emails() {
        let Some(db) = test_db().await else { return };
        let [this_month, last_month] = seed(&db).await;
        let mirror = mirror(db, StatusCode::OK).await;

        let (status, body) = mirror.stats(&[("actor", ACTOR), ("months", "2")]).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(
            body,
            json!({"months": [
                {"start": this_month, "commits": 2, "groups": [group(&this_month, &[2, 1])]},
                {"start": last_month, "commits": 1, "groups": [group(&last_month, &[3])]},
            ]})
        );

        let (status, body) = mirror.stats(&[("actor", ACTOR)]).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["months"].as_array().unwrap().len(), 3);
        assert_eq!(mirror.deliberi_calls.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn stats_fall_back_to_the_did_when_deliberi_fails() {
        let Some(db) = test_db().await else { return };
        let [this_month, _] = seed(&db).await;
        let mirror = mirror(db, StatusCode::INTERNAL_SERVER_ERROR).await;
        let (status, body) = mirror.stats(&[("actor", ACTOR), ("months", "2")]).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(
            body,
            json!({"months": [
                {"start": this_month, "commits": 1, "groups": [group(&this_month, &[1])]},
            ]})
        );
    }

    #[tokio::test]
    async fn stats_reject_bad_parameters() {
        let Some(db) = test_db().await else { return };
        let mirror = mirror(db, StatusCode::OK).await;
        for params in [
            [("actor", ACTOR), ("months", "0")],
            [("actor", ACTOR), ("months", "25")],
            [("actor", "not-a-did"), ("months", "7")],
        ] {
            let (status, body) = mirror.stats(&params).await;
            assert_eq!(status, StatusCode::BAD_REQUEST, "{params:?}: {body}");
        }
    }

    #[tokio::test]
    async fn the_did_document_publishes_the_signing_key() {
        let Some(db) = test_db().await else { return };
        let mirror = mirror(db, StatusCode::OK).await;
        let body: Value = reqwest::get(format!("{}/.well-known/did.json", mirror.url))
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(body, signer().did_document());
        assert_eq!(body["id"], MIRROR);
    }
}
