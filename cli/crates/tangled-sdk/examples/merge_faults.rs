//! Opens pull requests and merges them while a transport injects faults, to
//! test the retry and the recovery of a merge against a real stack.
//!
//! ```sh
//! TANGLED_HANDLE=alice.example.com TANGLED_PASSWORD=app-password \
//!     cargo run -p tangled-sdk --example merge_faults -- open OWNER NAME TARGET BASE HEAD SOURCE TITLE
//! TANGLED_HANDLE=alice.example.com TANGLED_PASSWORD=app-password \
//!     cargo run -p tangled-sdk --example merge_faults -- merge OWNER NAME ID STYLE FAULT
//! ```
//!
//! `FAULT` is one of `none`, `ticket-unsent:N`, `ticket-lost:N`, `ticket-down`,
//! `attest-down`, `merge-unsent:N`, `merge-lost` and `merge-race`. For
//! `merge-race`, the command in `RACE_COMMAND` runs before the merge request
//! leaves.

#![allow(clippy::print_stdout, clippy::print_stderr)]

mod common;

use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Fault {
    None,
    TicketUnsent(usize),
    TicketLost(usize),
    TicketDown,
    AttestDown,
    MergeUnsent(usize),
    MergeLost,
    MergeRace,
}

fn fault_of(raw: &str) -> Fault {
    let (name, count) = raw.split_once(':').unwrap_or((raw, "1"));
    let count = count.parse().expect("a fault count is a number");
    match name {
        "none" => Fault::None,
        "ticket-unsent" => Fault::TicketUnsent(count),
        "ticket-lost" => Fault::TicketLost(count),
        "ticket-down" => Fault::TicketDown,
        "attest-down" => Fault::AttestDown,
        "merge-unsent" => Fault::MergeUnsent(count),
        "merge-lost" => Fault::MergeLost,
        "merge-race" => Fault::MergeRace,
        other => panic!("unknown fault {other}"),
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    TicketPut,
    AttestPut,
    Merge,
    Other,
}

struct Faulty {
    inner: reqwest::Client,
    fault: Fault,
    hits: AtomicUsize,
    log: Mutex<Vec<String>>,
}

fn kind_of(request: &http::Request<Vec<u8>>) -> Kind {
    let path = request.uri().path();
    let body: serde_json::Value = serde_json::from_slice(request.body()).unwrap_or_default();
    if path.ends_with("/sh.tangled.git.mergeCommit") {
        return Kind::Merge;
    }
    if path.ends_with("/com.atproto.repo.putRecord") {
        return match body["collection"].as_str() {
            Some("org.tangled.track.ticket") => Kind::TicketPut,
            Some("org.tangled.graph.attestation") => Kind::AttestPut,
            _ => Kind::Other,
        };
    }
    Kind::Other
}

fn gateway() -> http::Response<Vec<u8>> {
    let mut response = http::Response::new(
        br#"{"error":"BadGateway","message":"injected by merge_faults"}"#.to_vec(),
    );
    *response.status_mut() = http::StatusCode::BAD_GATEWAY;
    response
}

impl Faulty {
    fn note(&self, line: String) {
        eprintln!("  http: {line}");
        self.log
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .push(line);
    }
}

impl tangled::transport::Transport for Faulty {
    fn send(
        &self,
        request: http::Request<Vec<u8>>,
    ) -> futures::future::BoxFuture<
        '_,
        Result<http::Response<Vec<u8>>, tangled::transport::TransportError>,
    > {
        Box::pin(async move {
            let kind = kind_of(&request);
            let line = format!(
                "{} {}{}",
                request.method(),
                request.uri().host().unwrap_or_default(),
                request.uri().path()
            );
            let hit = |kind_wanted: Kind| {
                (kind == kind_wanted).then(|| self.hits.fetch_add(1, Ordering::SeqCst) + 1)
            };
            let unsent = match self.fault {
                Fault::TicketUnsent(times) => hit(Kind::TicketPut).is_some_and(|n| n <= times),
                Fault::MergeUnsent(times) => hit(Kind::Merge).is_some_and(|n| n <= times),
                _ => false,
            };
            if unsent {
                self.note(format!("{line} -> injected: not sent"));
                return Err(tangled::transport::TransportError::unsent(
                    "injected by merge_faults",
                ));
            }
            match self.fault {
                Fault::TicketDown if kind == Kind::TicketPut => {
                    self.note(format!("{line} -> injected: 502, not sent"));
                    return Ok(gateway());
                }
                Fault::AttestDown if kind == Kind::AttestPut => {
                    self.note(format!("{line} -> injected: 502, not sent"));
                    return Ok(gateway());
                }
                Fault::MergeRace if kind == Kind::Merge => {
                    let command = std::env::var("RACE_COMMAND").expect("set RACE_COMMAND");
                    let status = std::process::Command::new("sh")
                        .args(["-c", &command])
                        .status()
                        .expect("RACE_COMMAND runs");
                    self.note(format!("{line} -> ran RACE_COMMAND first: {status}"));
                }
                _ => {}
            }
            let lost = match self.fault {
                Fault::TicketLost(times) => hit(Kind::TicketPut).is_some_and(|n| n <= times),
                Fault::MergeLost => hit(Kind::Merge).is_some_and(|n| n <= 1),
                _ => false,
            };
            let response = tangled::transport::Transport::send(&self.inner, request).await?;
            if lost {
                self.note(format!(
                    "{line} -> {} from the server, injected: response lost, 502 returned",
                    response.status()
                ));
                return Ok(gateway());
            }
            self.note(format!("{line} -> {}", response.status()));
            Ok(response)
        })
    }
}

struct Shared(std::sync::Arc<Faulty>);

impl tangled::transport::Transport for Shared {
    fn send(
        &self,
        request: http::Request<Vec<u8>>,
    ) -> futures::future::BoxFuture<
        '_,
        Result<http::Response<Vec<u8>>, tangled::transport::TransportError>,
    > {
        tangled::transport::Transport::send(self.0.as_ref(), request)
    }
}

async fn login(fault: Fault) -> tangled::Result<(tangled::Tangled, std::sync::Arc<Faulty>)> {
    let faulty = std::sync::Arc::new(Faulty {
        inner: reqwest::Client::builder()
            .user_agent("tangled-sdk-merge-faults")
            .build()
            .expect("a reqwest client"),
        fault,
        hits: AtomicUsize::new(0),
        log: Mutex::new(Vec::new()),
    });
    let mut builder = tangled::Tangled::builder().transport(Shared(std::sync::Arc::clone(&faulty)));
    if let Ok(appview) = std::env::var("TANGLED_APPVIEW") {
        builder = builder.appview(appview)?;
    }
    let tangled = builder
        .build()
        .login(
            common::var("TANGLED_HANDLE"),
            common::var("TANGLED_PASSWORD"),
        )
        .send()
        .await?
        .with_observer(|event: tangled::write::Event<'_>| eprintln!("  write: {event:?}"));
    Ok((tangled, faulty))
}

fn report(error: &tangled::Error) -> serde_json::Value {
    let cause = match error {
        tangled::Error::MergedNotMarked { cause, .. }
        | tangled::Error::MaybeWritten { cause }
        | tangled::Error::RolledBack { cause, .. } => Some(report(cause)),
        _ => None,
    };
    let variant = format!("{error:?}");
    serde_json::json!({
        "variant": variant.split([' ', '{', '(']).next(),
        "code": error.code(),
        "status": error.status().map(|status| status.as_u16()),
        "message": error.to_string(),
        "cause": cause,
    })
}

#[tokio::main]
async fn main() -> tangled::Result<()> {
    let command = common::arg(1, "COMMAND");
    let owner = common::arg(2, "OWNER");
    let name = common::arg(3, "NAME");
    match command.as_str() {
        "open" => {
            let (tangled, _) = login(Fault::None).await?;
            let repo = tangled.resolve_repo(&owner, &name).await?;
            let oid = |index: usize, name: &str| {
                tangled::ObjectId::from_hex(common::arg(index, name).as_bytes())
                    .expect("a hex object id")
            };
            let created = tangled
                .repo(repo)
                .pulls()
                .create()
                .title(common::arg(8, "TITLE"))
                .target_branch(common::arg(4, "TARGET"))
                .base(oid(5, "BASE"))
                .head(oid(6, "HEAD"))
                .source_branch(common::arg(7, "SOURCE"))
                .send()
                .await?;
            println!(
                "{}",
                serde_json::json!({
                    "id": created.ticket.rkey(),
                    "ticket": created.ticket.uri,
                    "patch": created.patch.uri,
                })
            );
        }
        "merge" => {
            let id = common::arg(4, "ID");
            let style: tangled::models::MergeStyle =
                common::arg(5, "STYLE").parse().expect("a merge style");
            let fault = fault_of(&common::arg(6, "FAULT"));
            let (tangled, faulty) = login(fault).await?;
            let repo = tangled.resolve_repo(&owner, &name).await?;
            let result = tangled
                .repo(repo)
                .pulls()
                .merge(id.as_str())
                .style(style)
                .send()
                .await;
            let outcome = match &result {
                Ok(merged) => serde_json::json!({
                    "ok": true,
                    "branch": merged.branch,
                    "target": merged.target.to_string(),
                    "head": merged.head.to_string(),
                    "version": merged.version,
                    "ticket_cid": merged.ticket.cid,
                    "attestation": format!("{:?}", merged.ticket.attestation).split([' ', '{', '(']).next(),
                }),
                Err(error) => serde_json::json!({ "ok": false, "error": report(error) }),
            };
            let log = faulty
                .log
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .clone();
            println!(
                "{}",
                serde_json::json!({ "id": id, "style": style, "fault": format!("{fault:?}"), "outcome": outcome, "requests": log })
            );
        }
        other => panic!("unknown command {other}"),
    }
    Ok(())
}
