use std::sync::Arc;

use axum::Router;
use axum::body::{Body, Bytes};
use axum::extract::Request;
use axum::http::{HeaderMap, StatusCode, header};
use axum::middleware::{Next, from_fn};
use axum::response::Response;
use knot_acl::{ReadGrant, Viewer};
use knot_edge::EarlyData;
use knot_git::Layout;
use knot_pack::{
    DeclarationResolver, EdgeConfig, PackError, ReadAuthenticator, RepoLookup, RepoResolver,
    RepoTarget, SocketPeer,
};
use knot_types::{AccountDid, ClonePath, OwnerRef, RepoDid, UnixSeconds};
use tower::ServiceExt;

mod common;
use common::{commit, git, must, pkt, spawn};

const MEMBER: &str = "did:plc:member";
const STRANGER: &str = "did:plc:stranger";

fn did(value: &str) -> RepoDid {
    RepoDid::new(value).unwrap()
}

// the bearer is just the account did and nothing gets verified
struct Tokens;

impl ReadAuthenticator for Tokens {
    fn authenticate<'a>(
        &'a self,
        _target: &'a RepoTarget,
        _kind: knot_pack::ReadKind,
        _peer: SocketPeer,
        headers: &'a HeaderMap,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<Viewer, PackError>> + Send + 'a>>
    {
        Box::pin(async move {
            let token = headers
                .get(header::AUTHORIZATION)
                .and_then(|value| value.to_str().ok())
                .and_then(|value| value.strip_prefix("Bearer "));
            match token {
                Some(MEMBER) | Some(STRANGER) => Ok(Viewer::ssh_identified(
                    AccountDid::new(token.unwrap()).unwrap(),
                    UnixSeconds::new(0),
                )),
                _ => Err(PackError::Unauthorized),
            }
        })
    }
}

struct Declarations;

impl DeclarationResolver for Declarations {
    fn resolve(
        &self,
        owner: OwnerRef,
        path: ClonePath,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Option<RepoDid>> + Send + '_>> {
        let found = match owner {
            OwnerRef::Did(owner) if owner.as_str() == "did:plc:nel" => {
                match path
                    .rkeys()
                    .next()
                    .map(|rkey| rkey.as_str().to_owned())
                    .as_deref()
                {
                    Some("hidden") => Some(did("did:plc:hidden")),
                    Some("open") => Some(did("did:plc:open")),
                    _ => None,
                }
            }
            _ => None,
        };
        Box::pin(std::future::ready(found))
    }
}

struct Stand {
    router: Router,
    _scan: tempfile::TempDir,
    work: tempfile::TempDir,
    head: String,
}

// hidden is private and open is public. ghost is never created
async fn stand() -> Stand {
    let scan = tempfile::tempdir().unwrap();
    let layout = Layout::new(scan.path());
    let work = tempfile::tempdir().unwrap();
    let mut head = String::new();
    for repo in ["did:plc:hidden", "did:plc:open"] {
        layout.create(&did(repo)).unwrap();
        let dir = work.path().join(repo.replace(':', "-"));
        std::fs::create_dir_all(&dir).unwrap();
        must(&dir, &["init", "-q", "-b", "main"]);
        commit(&dir, "README.md", repo, "initial");
        let bare = layout.repo_path(&did(repo)).unwrap();
        must(&dir, &["push", "-q", bare.to_str().unwrap(), "main"]);
        must(&bare, &["symbolic-ref", "HEAD", "refs/heads/main"]);
        if repo == "did:plc:hidden" {
            head = must(&dir, &["rev-parse", "HEAD"]).trim().to_string();
        }
    }
    let resolver: Arc<dyn RepoResolver> =
        Arc::new(|target: &RepoTarget, viewer: &Viewer| -> RepoLookup {
            let RepoTarget::Did(repo) = target;
            let (repo, public) = (repo.clone(), repo.as_str() == "did:plc:open");
            let exists = matches!(repo.as_str(), "did:plc:hidden" | "did:plc:open");
            let readable = public
                || viewer
                    .account()
                    .is_some_and(|account| account.as_str() == MEMBER);
            match exists && readable {
                true => RepoLookup::Hosted(ReadGrant::internal(repo)),
                false => RepoLookup::Unhosted,
            }
        });
    let (write_routes, advertisement) = knot_pack::edge_routes(EdgeConfig {
        authenticator: Some(Arc::new(Tokens)),
        declaration_resolver: Some(Arc::new(Declarations)),
        ..EdgeConfig::serving(
            knot_acl::Repos::new(layout),
            resolver,
            Arc::new(knot_runtime::SystemClock),
        )
    });
    Stand {
        router: write_routes.merge(advertisement.into_router()),
        _scan: scan,
        work,
        head,
    }
}

type Answer = (StatusCode, Vec<(String, String)>, Bytes);

async fn send(router: &Router, request: Request<Body>) -> Answer {
    let response: Response = router.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let mut headers: Vec<(String, String)> = response
        .headers()
        .iter()
        .map(|(name, value)| (name.to_string(), value.to_str().unwrap().to_string()))
        .collect();
    headers.sort();
    let body = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .unwrap();
    (status, headers, body)
}

fn request(
    method: &str,
    uri: &str,
    token: Option<&str>,
    early: EarlyData,
    body: Vec<u8>,
) -> Request<Body> {
    let mut builder = Request::builder().method(method).uri(uri);
    if let Some(token) = token {
        builder = builder.header(header::AUTHORIZATION, format!("Bearer {token}"));
    }
    let mut request = builder.body(Body::from(body)).unwrap();
    request.extensions_mut().insert(early);
    request
}

const PATHS: [(&str, &str); 2] = [
    ("/did:plc:hidden", "/did:plc:ghost"),
    ("/did:plc:nel/hidden", "/did:plc:nel/ghost"),
];

fn want_request(oid: &str) -> Vec<u8> {
    let mut body = pkt(b"command=fetch\n");
    body.extend_from_slice(b"0001");
    body.extend(pkt(format!("want {oid}\n").as_bytes()));
    body.extend(pkt(b"done\n"));
    body.extend_from_slice(b"0000");
    body
}

#[tokio::test(flavor = "multi_thread")]
async fn a_private_repo_answers_everyone_not_allowed_like_a_missing_one() {
    let stand = stand().await;
    let routes = [
        ("GET", "/info/refs?service=git-upload-pack"),
        ("POST", "/git-upload-pack"),
        ("POST", "/git-upload-archive"),
    ];
    let callers = [
        (None, StatusCode::UNAUTHORIZED, true),
        (Some(STRANGER), StatusCode::NOT_FOUND, false),
    ];
    for (hidden, ghost) in PATHS {
        for (method, route) in routes {
            for (token, status, challenges) in callers {
                let ask = |base: &str| {
                    request(
                        method,
                        &format!("{base}{route}"),
                        token,
                        EarlyData::No,
                        Vec::new(),
                    )
                };
                let private = send(&stand.router, ask(hidden)).await;
                let missing = send(&stand.router, ask(ghost)).await;
                assert_eq!(private.0, status, "{hidden}{route}");
                if challenges {
                    assert!(
                        private
                            .1
                            .contains(&("www-authenticate".into(), "Basic realm=\"knot\"".into())),
                        "{hidden}{route} must ask git for a login"
                    );
                } else {
                    assert!(!private.1.iter().any(|(name, _)| name == "www-authenticate"));
                }
                assert_eq!(private, missing, "{hidden}{route} vs a missing repo");
            }
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_bad_credential_is_challenged_even_on_a_public_repo() {
    let stand = stand().await;
    let bad = request(
        "GET",
        "/did:plc:open/info/refs?service=git-upload-pack",
        Some("forged"),
        EarlyData::No,
        Vec::new(),
    );
    assert_eq!(send(&stand.router, bad).await.0, StatusCode::UNAUTHORIZED);
}

#[tokio::test(flavor = "multi_thread")]
async fn early_data_with_credentials_or_for_a_private_repo_waits_for_the_handshake() {
    let stand = stand().await;
    let status = |uri: &str, token: Option<&str>| {
        let request = request("GET", uri, token, EarlyData::Yes, Vec::new());
        let router = stand.router.clone();
        async move { send(&router, request).await.0 }
    };
    let upload = "info/refs?service=git-upload-pack";
    assert_eq!(
        status(&format!("/did:plc:open/{upload}"), None).await,
        StatusCode::OK,
        "anonymous public stays 0-RTT safe"
    );
    for token in [Some(MEMBER), Some(STRANGER), Some("forged")] {
        assert_eq!(
            status(&format!("/did:plc:hidden/{upload}"), token).await,
            StatusCode::TOO_EARLY,
            "credentials in early data are replayable"
        );
        assert_eq!(
            status(&format!("/did:plc:open/{upload}"), token).await,
            StatusCode::TOO_EARLY
        );
    }
    for repo in ["hidden", "ghost"] {
        assert_eq!(
            status(&format!("/did:plc:{repo}/{upload}"), None).await,
            StatusCode::TOO_EARLY,
            "a repo that needs a login can't answer in early data, and hides which one it is"
        );
    }
    assert_eq!(
        status("/did:plc:open/info/refs?service=git-receive-pack", None).await,
        StatusCode::TOO_EARLY
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_cached_pack_never_answers_a_request_nobody_checked() {
    let stand = stand().await;
    let wants = want_request(&stand.head);
    let post = |token: Option<&str>| {
        request(
            "POST",
            "/did:plc:hidden/git-upload-pack",
            token,
            EarlyData::No,
            wants.clone(),
        )
    };
    for _ in 0..2 {
        let member = send(&stand.router, post(Some(MEMBER))).await;
        assert_eq!(member.0, StatusCode::OK);
        assert!(!member.2.is_empty());
    }
    assert_eq!(
        send(&stand.router, post(None)).await.0,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        send(&stand.router, post(Some(STRANGER))).await.0,
        StatusCode::NOT_FOUND
    );
}

async fn serve_tagged(router: Router) -> std::net::SocketAddr {
    async fn tag(mut request: Request, next: Next) -> Response {
        request.extensions_mut().insert(EarlyData::No);
        next.run(request).await
    }
    spawn(router.layer(from_fn(tag)), "127.0.0.1:0").await
}

#[tokio::test(flavor = "multi_thread")]
async fn git_clones_a_private_repo_with_one_token_and_is_refused_without_it() {
    let stand = stand().await;
    let addr = serve_tagged(stand.router.clone()).await;
    let scratch = stand.work.path();
    let clone = |label: &str, url: &str, token: Option<&str>| {
        let dest = scratch.join(label);
        let header = token.map(|token| format!("http.extraHeader=Authorization: Bearer {token}"));
        let mut args = Vec::new();
        if let Some(header) = &header {
            args.extend(["-c", header.as_str()]);
        }
        args.extend(["clone", "-q", url, dest.to_str().unwrap()]);
        let (ok, output) = git(scratch, &args);
        (ok, output, dest)
    };
    for base in ["did:plc:hidden", "did:plc:nel/hidden"] {
        let url = format!("http://{addr}/{base}");
        let (ok, output, dest) = clone(&format!("member-{}", base.len()), &url, Some(MEMBER));
        assert!(
            ok,
            "a member clones with one token for info/refs and upload-pack:\n{output}"
        );
        assert!(dest.join("README.md").exists());
        assert!(!clone("anon", &url, None).0, "anonymous git is turned away");
        assert!(
            !clone("stranger", &url, Some(STRANGER)).0,
            "a stranger is turned away"
        );
    }
    let (ok, output, _) = clone("public", &format!("http://{addr}/did:plc:open"), None);
    assert!(ok, "anonymous public clone is unchanged:\n{output}");
}
