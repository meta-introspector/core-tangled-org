use std::collections::BTreeMap;

use super::*;
use jacquard_common::types::recordkey::Rkey;

const GET_REPO: &str = "org.tangled.repo.getRepoByRepoDid";
const LIST_ISSUES: &str = "org.tangled.repo.listIssues";
const COUNT_ISSUES: &str = "org.tangled.repo.countIssues";
const SEARCH: &str = "org.tangled.search.query";
const TICKET: &str = "org.tangled.track.ticket";
const COLLABORATOR: &str = "org.tangled.graph.collaborator";
const ELSEWHERE: &str = "https://elsewhere.example";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Viewer {
    Anonymous,
    Owner,
    Collaborator,
    Stranger,
}

impl Viewer {
    const ALL: [Self; 4] = [
        Self::Anonymous,
        Self::Owner,
        Self::Collaborator,
        Self::Stranger,
    ];

    fn signer(self, w: &World) -> Option<&ServiceSigner> {
        match self {
            Self::Anonymous => None,
            Self::Owner => Some(&w.owner),
            Self::Collaborator => Some(&w.helper),
            Self::Stranger => Some(&w.stranger),
        }
    }

    fn may_read_private(self, collaboration: bool) -> bool {
        self == Self::Owner || (self == Self::Collaborator && collaboration)
    }
}

fn read_status(visible: bool) -> StatusCode {
    if visible {
        StatusCode::OK
    } else {
        StatusCode::NOT_FOUND
    }
}

#[tokio::test]
async fn session_transitions_change_only_the_session_of_the_allowed_origin() {
    use Viewer::{Anonymous, Owner, Stranger};

    let w = world().await;
    let mut cookies = BTreeMap::new();
    let mut sessions = [Anonymous; 2];
    let mint = |viewer: Viewer| {
        viewer
            .signer(&w)
            .map(|who| viewer_token(who, BOBBIN, CREATE_SESSION))
    };
    let query = format!("repoDid={PRIVATE}");
    for (origin, starts) in [
        (Some(WEB), Stranger),
        (Some(DEV), Owner),
        (Some(WEB), Owner),
        (Some(ELSEWHERE), Owner),
        (Some(ELSEWHERE), Anonymous),
        (None, Owner),
        (None, Anonymous),
        (Some(WEB), Anonymous),
        (Some(DEV), Anonymous),
    ] {
        let proof = mint(starts);
        let method = if proof.is_some() {
            CREATE_SESSION
        } else {
            DELETE_SESSION
        };
        let response = w.session(method, origin, proof.as_deref()).await;
        let scope = match origin {
            Some(WEB) => Some(0),
            Some(DEV) => Some(1),
            _ => None,
        };
        if let Some(scope) = scope {
            assert_eq!(response.status(), StatusCode::OK, "{method} {origin:?}");
            assert_eq!(response.headers()["cache-control"], "no-store");
            sessions[scope] = starts;
            let set = set_cookie(&response).expect("session response sets a cookie");
            let (pair, attrs) = set.split_once("; ").unwrap();
            let (name, value) = pair.split_once('=').unwrap();
            let path = attrs
                .split("; ")
                .find_map(|s| s.strip_prefix("Path="))
                .unwrap();
            let key = (name.to_owned(), path.to_owned());
            if attrs.split("; ").any(|s| s == "Max-Age=0") {
                cookies.remove(&key);
            } else {
                let who = starts.signer(&w).expect("a new session names a viewer");
                assert_eq!(claims(value)["sub"].as_str(), Some(who.did().as_str()));
                cookies.insert(key, pair.to_owned());
            }
        } else {
            assert_eq!(
                response.status(),
                StatusCode::BAD_REQUEST,
                "{method} {origin:?}"
            );
            assert!(set_cookie(&response).is_none(), "{method} {origin:?}");
        }
        let cookie = cookies.values().cloned().collect::<Vec<_>>().join("; ");
        for (page, viewer) in
            [WEB, DEV, ELSEWHERE]
                .into_iter()
                .zip([sessions[0], sessions[1], Anonymous])
        {
            let response = w
                .viewing(GET_REPO, &query, &[("origin", page), ("cookie", &cookie)])
                .await;
            let may_read = viewer.may_read_private(true);
            assert_eq!(
                response.status(),
                read_status(may_read),
                "{method} {origin:?}, read from {page} as {viewer:?}"
            );
            if may_read {
                assert_eq!(response.headers()["cache-control"], "no-store");
            }
        }
    }
    assert!(cookies.is_empty(), "both sessions signed out");
}

#[tokio::test]
async fn mirror_requests_carry_only_the_capability_the_viewer_is_owed() {
    let w = world().await;
    let mut next = 0;
    for viewer in Viewer::ALL {
        for (route, param) in [(BRANCHES, "repo"), (MERGE_BASE, "repos")] {
            for repo in [PUBLIC, PRIVATE, UNKNOWN] {
                let scoped = repo == PRIVATE && viewer.may_read_private(true);
                let available = scoped || repo == PUBLIC;
                let query = if param == "repos" {
                    format!("repos={repo}&repos={repo}&base=a&head=b")
                } else {
                    format!("repo={repo}")
                };
                let response = w.get(route, &query, viewer.signer(&w)).await;
                let label = format!("{route} {repo} {viewer:?}");
                assert_eq!(
                    response.status(),
                    read_status(available),
                    "mirror response: {label}"
                );
                let requests = w.asked().await;
                assert_eq!(requests.len(), next + 1, "mirror request count: {label}");
                let sent = &requests[next];
                next += 1;
                assert_eq!(sent.url.path(), format!("/xrpc/{route}"), "{label}");
                assert_eq!(
                    sent.url
                        .query_pairs()
                        .filter(|(k, _)| k == param)
                        .map(|(_, v)| v.into_owned())
                        .collect::<Vec<_>>(),
                    vec![repo; if param == "repos" { 2 } else { 1 }],
                    "{label}"
                );
                let token = mirror_token(sent);
                assert_eq!(token.is_some(), scoped, "mirror capability: {label}");
                if let Some(token) = token {
                    let claims = claims(&token);
                    assert_eq!(claims["iss"], BOBBIN, "{label}");
                    assert_eq!(claims["aud"], MIRROR, "{label}");
                    assert_eq!(claims["lxm"], route, "{label}");
                    assert_eq!(claims["repos"], json!([repo]), "{label}");
                    assert!(claims.get("repo").is_none(), "{label}");
                    assert!(claims["exp"].as_u64().unwrap() <= now() + 61, "{label}");
                    assert_eq!(response.headers()["cache-control"], "no-store", "{label}");
                }
            }
        }
    }
}

fn sorted_uris(rows: &Value) -> Vec<&str> {
    let mut uris: Vec<_> = rows
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["uri"].as_str().unwrap())
        .collect();
    uris.sort_unstable();
    uris
}

#[tokio::test]
async fn repository_membership_agrees_across_reads_lists_counts_and_search() {
    let w = world().await;
    publicly_kin(&w, &[PUBLIC]).await;
    let public_manifest = format!("at://{PUBLIC}/org.tangled.repo.manifest/self");
    let private_manifest = format!("at://{PRIVATE}/org.tangled.repo.manifest/self");
    let issues = [("i1", "open"), ("i2", "closed"), ("i3", "closed")];
    for (key, state) in issues.into_iter().skip(1) {
        let mut issue = common::ticket(false);
        issue["state"] = json!(state);
        put_private(&w.private, PRIVATE, TICKET, key, issue);
    }
    let subject = format!("subject={OWNER}");
    let public_total = json!(1);
    for collaboration in [true, false] {
        if !collaboration {
            w.private.delete_record(
                &Did::new_owned(PRIVATE).unwrap(),
                &Nsid::new_owned(COLLABORATOR).unwrap(),
                &Rkey::new_owned(HELPER).unwrap(),
            );
        }
        for viewer in Viewer::ALL {
            let auth = viewer.signer(&w);
            let visible = viewer.may_read_private(collaboration);
            let label = format!("{viewer:?}, collaboration={collaboration}");
            let direct = w.get(GET_REPO, &format!("repoDid={PRIVATE}"), auth).await;
            if visible {
                assert_eq!(direct.status(), StatusCode::OK, "read: {label}");
                assert_eq!(
                    direct.headers()["cache-control"],
                    "no-store",
                    "read: {label}"
                );
            } else {
                let missing = w.get(GET_REPO, &format!("repoDid={UNKNOWN}"), auth).await;
                assert_eq!(
                    missing.status(),
                    StatusCode::NOT_FOUND,
                    "read control: {label}"
                );
                assert_eq!(
                    snapshot(direct, PRIVATE).await,
                    snapshot(missing, UNKNOWN).await,
                    "read: {label}"
                );
            }
            let listed = json_ok(w.get(LIST_REPOS, &subject, auth).await, LIST_REPOS, &label).await;
            let mut manifests = vec![public_manifest.as_str()];
            if visible {
                manifests.push(&private_manifest);
            }
            manifests.sort_unstable();
            assert_eq!(
                sorted_uris(&listed["items"]),
                manifests,
                "manifest list: {label}"
            );
            assert_eq!(
                listed.get("total"),
                (!visible).then_some(&public_total),
                "manifest total: {label}"
            );
            if !visible {
                let repos = json_ok(
                    w.get(COUNT_REPOS, &subject, auth).await,
                    COUNT_REPOS,
                    &label,
                )
                .await;
                assert_eq!(repos["count"], 1, "public repo count: {label}");
            }
            check_issue_views(&w, auth, visible, &issues, &label).await;
        }
    }
}

async fn check_issue_views(
    w: &World,
    auth: Option<&ServiceSigner>,
    visible: bool,
    issues: &[(&str, &str)],
    label: &str,
) {
    let visible_in = |state| {
        issues
            .iter()
            .filter(move |(_, status)| visible && *status == state)
    };
    let state_counts = json!({
        "open": visible_in("open").count(),
        "closed": visible_in("closed").count(),
        "completed": 0,
    });
    for state in ["open", "closed"] {
        let expected: Vec<_> = visible_in(state)
            .map(|(key, _)| format!("at://{PRIVATE}/{TICKET}/{key}"))
            .collect();
        for (route, query, field) in [
            (
                LIST_ISSUES,
                format!("subject={PRIVATE}&state={state}"),
                "items",
            ),
            (
                COUNT_ISSUES,
                format!("subject={PRIVATE}&state={state}"),
                "count",
            ),
            (
                SEARCH,
                format!("repo={PRIVATE}&nsid={TICKET}&kind=issue&q=tide%20is%3A{state}"),
                "hits",
            ),
        ] {
            let response = w.get(route, &query, auth).await;
            let label = format!("{label}, {route}, {state}");
            let body = if visible {
                json_ok(response, route, &label).await
            } else {
                let missing = w.get(route, &query.replace(PRIVATE, UNKNOWN), auth).await;
                let missing = snapshot(missing, UNKNOWN).await;
                let refused = snapshot(response, PRIVATE).await;
                assert_eq!(refused, missing, "missing control: {label}");
                assert_eq!(refused.0, StatusCode::OK, "missing status: {label}");
                serde_json::from_str(&refused.2).unwrap()
            };
            assert_issue_page(&body, route, field, &expected, &state_counts, &label);
        }
    }
}

fn assert_issue_page(
    body: &Value,
    route: &str,
    field: &str,
    expected: &[String],
    state_counts: &Value,
    label: &str,
) {
    if route == COUNT_ISSUES {
        assert_eq!(body[field], expected.len(), "{label}");
        assert_eq!(
            body["distinctAuthors"],
            usize::from(!expected.is_empty()),
            "{label}"
        );
    } else {
        assert_eq!(sorted_uris(&body[field]), expected, "{label}");
        assert_eq!(body["total"], expected.len(), "total: {label}");
    }
    if route == SEARCH {
        assert_eq!(&body["stateCounts"], state_counts, "state counts: {label}");
    }
}

async fn json_ok(response: Response<Body>, route: &str, label: &str) -> Value {
    let status = response.status();
    let body = to_bytes(response.into_body(), 1 << 20).await.unwrap();
    assert_eq!(status, StatusCode::OK, "{route}: {label}: {body:?}");
    serde_json::from_slice(&body).unwrap()
}

#[tokio::test]
async fn a_refused_hydration_keeps_the_edge_but_a_gone_record_does_not() {
    let w = world().await;
    Mock::given(method("GET"))
        .and(wiremock::matchers::path("/xrpc/com.atproto.repo.getRecord"))
        .respond_with(ResponseTemplate::new(404).set_body_json(json!({"error": "RecordNotFound"})))
        .mount(&w.slingshot)
        .await;
    let repos = [(PUBLIC, false, "kelp"), (PUBLIC_TOO, true, "driftwood")];
    for (repo, becomes_private, slug) in repos {
        common::claim_in(&w.claims, repo, OWNER, slug);
        let source = AtUri::new_owned(format!("at://{repo}/{TICKET}/i1")).unwrap();
        let record = Record::from_json_value(
            &Nsid::<DefaultStr>::new_owned(TICKET).unwrap(),
            common::ticket(false),
        )
        .unwrap();
        upsert_record_indexes(
            &w.edges,
            &w.claims,
            &source,
            record.extract_edges(&source).unwrap(),
            &record,
        );
        let query = format!("subject={repo}");
        let count = || async {
            json_ok(w.get(COUNT_ISSUES, &query, None).await, COUNT_ISSUES, repo).await["count"]
                .as_u64()
                .unwrap()
        };
        assert_eq!(count().await, 1, "seeded issue edge for {repo}");
        let response = w.get(LIST_ISSUES, &query, None).await;
        let did = Did::new_owned(repo).unwrap();
        // the list already picked the edge but hydrates it as the body streams, so going private here lands in between
        if becomes_private {
            w.private
                .note_space(Url::parse("https://knot.oyster.cafe").unwrap(), &did, None);
        }
        let body = json_ok(response, LIST_ISSUES, repo).await;
        assert_eq!(
            body["items"],
            json!([]),
            "the record stays out of the list: {repo}"
        );
        if becomes_private {
            w.private.drop_space(&did);
        }
        assert_eq!(
            count().await,
            u64::from(becomes_private),
            "only a genuine miss forgets the indexed issue: {repo}"
        );
    }
    let requests = w.slingshot.received_requests().await.unwrap();
    assert_eq!(requests.len(), 1);
    for (repo, becomes_private, _) in repos {
        assert_eq!(
            requests
                .iter()
                .filter(|r| r.url.query_pairs().any(|(k, v)| k == "repo" && v == repo))
                .count(),
            usize::from(!becomes_private),
            "hydration request for {repo}"
        );
    }
}

#[tokio::test]
async fn a_private_write_is_not_forwarded_without_a_configured_mirror() {
    for enabled in [true, false] {
        let w = world_with(|state| {
            if enabled {
                state
            } else {
                state.with_mirror(None)
            }
        })
        .await;
        let token = push(&w.owner, PUSH, now());
        let response = w.post(DELETE, "", &delete_of(PRIVATE), Some(&token)).await;
        let expected = if enabled {
            StatusCode::OK
        } else {
            StatusCode::BAD_GATEWAY
        };
        assert_eq!(response.status(), expected, "configured mirror: {enabled}");
        assert_eq!(
            w.asked().await.len(),
            usize::from(enabled),
            "forwarded write: {enabled}"
        );
    }
}
