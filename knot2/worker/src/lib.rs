// knot2 as a cloudflare worker, its repos stored in cloudflare artifacts

mod artifacts;
mod auth;
mod clock;
mod error;
mod events;
mod git;
mod identity;
mod knot;
mod odb;
mod pack;
mod plc;
mod proxy;
mod reads;
mod remote;
mod repos;
mod respond;
mod source;
mod state;
mod transport;

pub use state::KnotState;

use serde::Deserialize;
use worker::{
    Context, Env, MessageBatch, MessageExt, Method, Request, Response, Result, ScheduleContext,
    ScheduledEvent, event,
};

use crate::knot::Knot;
use crate::reads::Limits;
use crate::respond::respond;

fn limits(env: &Env) -> Limits {
    let number = |name: &str, default: u64| {
        env.var(name)
            .ok()
            .and_then(|var| var.to_string().parse::<u64>().ok())
            .unwrap_or(default)
    };
    Limits {
        response: number("KNOT_XRPC_MAX_RESPONSE_BYTES", 5_242_880) as usize,
        tree_last_commit_ms: number("KNOT_TREE_LAST_COMMIT_BUDGET_MS", 10_000),
        blob_last_commit_ms: number("KNOT_BLOB_LAST_COMMIT_BUDGET_MS", 10_000),
        languages_ms: number("KNOT_LANGUAGES_BUDGET_MS", 20_000),
    }
}

fn with_cors(response: Result<Response>) -> Result<Response> {
    let response = response?;
    let headers = response.headers().clone();
    headers.set("Access-Control-Allow-Origin", "*")?;
    Ok(response.with_headers(headers))
}

fn dev_routes(env: &Env) -> bool {
    env.var("KNOT_DEV_ROUTES")
        .map(|var| var.to_string() == "true")
        .unwrap_or(false)
}

fn not_found() -> Result<Response> {
    Response::error("", 404)
}

fn method_not_allowed() -> Result<Response> {
    Response::error("", 405)
}

#[event(fetch)]
async fn fetch(mut req: Request, env: Env, ctx: Context) -> Result<Response> {
    let knot = Knot::new(env);
    let path = req.path();
    let query = req.url()?.query().unwrap_or_default().to_string();
    let limits = limits(&knot.env);
    let method = req.method();

    if let Some(git) = proxy::parse(&path) {
        return with_cors(proxy::serve(&knot, &ctx, git, req).await);
    }

    let read = |result| respond(result);
    let response = match path.as_str() {
        "/" => identity::homepage().into_response(),
        "/.well-known/did.json" => respond(identity::did_document(&knot)),
        "/xrpc/_health" => respond(identity::health()),
        "/xrpc/sh.tangled.owner" => respond(identity::owner(&knot)),
        "/xrpc/org.tangled.knot.describeKnot" => respond(identity::describe_knot(&knot)),
        "/xrpc/com.atproto.server.describeServer" => respond(identity::describe_server(&knot)),
        "/events" => {
            let cursor = req
                .url()?
                .query_pairs()
                .find(|(name, _)| name == "cursor")
                .map(|(_, value)| value.into_owned());
            return match knot.events_socket(cursor.as_deref()).await {
                Ok(response) => Ok(response),
                Err(error) => respond(Err(error)),
            };
        }
        // registers a repo against any smart-http remote, so a local run can read
        // a native knot's repo over git exactly as it would read artifacts
        "/_dev/register" if dev_routes(&knot.env) && method == Method::Post => {
            let hosted: state::Hosted = req.json().await?;
            respond(knot.register(&hosted).await.map(|()| respond::empty_json()))
        }
        _ if path.starts_with("/xrpc/") && method == Method::Post => {
            let authorization = req.headers().get("Authorization")?;
            let body = req.bytes().await?;
            match path.as_str() {
                "/xrpc/sh.tangled.repo.create" => {
                    let result = repos::create(&knot, authorization.as_deref(), &body).await;
                    if result.is_ok() {
                        let env = knot.env.clone();
                        ctx.wait_until(async move {
                            let _ = plc::sweep(&Knot::new(env)).await;
                        });
                    }
                    respond(result)
                }
                "/xrpc/sh.tangled.repo.delete" => {
                    respond(repos::delete(&knot, authorization.as_deref(), &body).await)
                }
                "/xrpc/sh.tangled.repo.setDefaultBranch" => respond(
                    repos::set_default_branch(&knot, authorization.as_deref(), &body).await,
                ),
                _ => not_found(),
            }
        }
        _ if path.starts_with("/xrpc/") && method != Method::Get => method_not_allowed(),
        "/xrpc/sh.tangled.repo.tree" => read(reads::tree(&knot, &query, &limits).await),
        "/xrpc/sh.tangled.repo.log" => read(reads::log(&knot, &query, &limits).await),
        "/xrpc/sh.tangled.repo.branches" => read(reads::branches(&knot, &query, &limits).await),
        "/xrpc/sh.tangled.repo.branch" => read(reads::branch(&knot, &query, &limits).await),
        "/xrpc/sh.tangled.repo.tags" => read(reads::tags(&knot, &query, &limits).await),
        "/xrpc/sh.tangled.repo.tag" => read(reads::tag(&knot, &query, &limits).await),
        "/xrpc/sh.tangled.repo.blob" => {
            let if_none_match: Vec<String> = req.headers().get("If-None-Match")?.into_iter().collect();
            read(reads::blob(&knot, &query, &if_none_match, &limits).await)
        }
        "/xrpc/sh.tangled.repo.blame" => read(reads::blame(&knot, &query, &limits).await),
        "/xrpc/sh.tangled.repo.diff" => read(reads::diff(&knot, &query, &limits).await),
        "/xrpc/sh.tangled.repo.compare" => read(reads::compare(&knot, &query, &limits).await),
        "/xrpc/sh.tangled.repo.archive" => read(reads::archive(&knot, &query, &req, &limits).await),
        "/xrpc/sh.tangled.repo.languages" => read(reads::languages(&knot, &query, &limits).await),
        "/xrpc/sh.tangled.repo.getDefaultBranch" => {
            read(reads::get_default_branch(&knot, &query, &limits).await)
        }
        "/xrpc/sh.tangled.repo.describeRepo" => read(reads::describe_repo(&knot, &query, &limits).await),
        "/xrpc/sh.tangled.git.listRefs" => read(reads::list_refs(&knot, &query, &limits).await),
        "/xrpc/sh.tangled.sync.listRepos" => read(reads::list_repos(&knot, &query, &limits).await),
        _ => not_found(),
    };
    with_cors(response)
}

// artifacts event subscriptions deliver cf.artifacts.repo.pushed here, which
// covers pushes that went straight to the artifacts remote instead of the knot
#[derive(Deserialize)]
struct ArtifactsEvent {
    #[serde(rename = "type")]
    kind: String,
    source: ArtifactsSource,
    payload: Option<PushedPayload>,
}

#[derive(Deserialize)]
struct ArtifactsSource {
    #[serde(rename = "repoName")]
    repo_name: Option<String>,
}

#[derive(Deserialize)]
struct PushedPayload {
    #[serde(rename = "ref")]
    ref_name: String,
    before: String,
    after: String,
}

#[event(queue)]
async fn queue(batch: MessageBatch<serde_json::Value>, env: Env, _ctx: Context) -> Result<()> {
    let knot = Knot::new(env);
    for message in batch.messages()? {
        let Ok(event) = serde_json::from_value::<ArtifactsEvent>(message.body().clone()) else {
            message.ack();
            continue;
        };
        if !event.kind.ends_with("repo.pushed") {
            message.ack();
            continue;
        }
        let (Some(repo_name), Some(payload)) = (event.source.repo_name, event.payload) else {
            message.ack();
            continue;
        };
        match knot.hosted_by_artifacts(&repo_name).await {
            Ok(Some(hosted)) => {
                source::forget(&hosted.did);
                let change = events::RefChange {
                    name: payload.ref_name,
                    old: payload.before,
                    new: payload.after,
                };
                match events::emit_ref_updates(&knot, &hosted, None, &[change]).await {
                    Ok(()) => message.ack(),
                    Err(_) => message.retry(),
                }
            }
            Ok(None) => message.ack(),
            Err(_) => message.retry(),
        }
    }
    Ok(())
}

#[event(scheduled)]
async fn scheduled(_event: ScheduledEvent, env: Env, _ctx: ScheduleContext) {
    let _ = plc::sweep(&Knot::new(env)).await;
}
