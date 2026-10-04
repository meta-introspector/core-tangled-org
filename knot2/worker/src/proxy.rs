// knot2's git smart-http routes. fetches redirect to the repo's artifacts
// remote with the knot's read token in the url, so git talks to artifacts
// directly. pushes carry the pusher's own artifacts token and are forwarded,
// their ref commands and report-status read on the way through so the knot
// can announce what moved.

use js_sys::Reflect;
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::JsFuture;
use worker::web_sys::{ReadableStream, ReadableStreamDefaultReader};
use worker::{Fetch, Headers, Method, Request, RequestInit, Response, ResponseBody};

use crate::error::KnotError;
use crate::events::RefChange;
use crate::knot::Knot;
use crate::pack::{Pkt, pkt_lines};
use crate::state::Hosted;

const NO_CACHE: [(&str, &str); 3] = [
    ("Expires", "Fri, 01 Jan 1980 00:00:00 GMT"),
    ("Pragma", "no-cache"),
    ("Cache-Control", "no-cache, max-age=0, must-revalidate"),
];

pub enum GitRoute {
    InfoRefs,
    UploadPack,
    ReceivePack,
}

pub struct GitPath {
    pub owner_or_repo: String,
    pub name: Option<String>,
    pub route: GitRoute,
}

pub fn parse(path: &str) -> Option<GitPath> {
    let segments: Vec<&str> = path.trim_start_matches('/').split('/').collect();
    let (prefix, route) = match segments.as_slice() {
        [prefix @ .., "info", "refs"] => (prefix, GitRoute::InfoRefs),
        [prefix @ .., "git-upload-pack"] => (prefix, GitRoute::UploadPack),
        [prefix @ .., "git-receive-pack"] => (prefix, GitRoute::ReceivePack),
        _ => return None,
    };
    match prefix {
        [did] => Some(GitPath {
            owner_or_repo: did.to_string(),
            name: None,
            route,
        }),
        [owner, name] => Some(GitPath {
            owner_or_repo: owner.to_string(),
            name: Some(name.to_string()),
            route,
        }),
        _ => None,
    }
}

fn plain(status: u16, body: &str) -> worker::Result<Response> {
    let headers = Headers::new();
    headers.set("Content-Type", "text/plain; charset=utf-8")?;
    Ok(Response::from_bytes(body.as_bytes().to_vec())?
        .with_status(status)
        .with_headers(headers))
}

async fn resolve(knot: &Knot, path: &GitPath) -> Result<Option<Hosted>, KnotError> {
    match &path.name {
        None => {
            let Ok(did) = knot_types::RepoDid::new(path.owner_or_repo.clone()) else {
                return Ok(None);
            };
            knot.hosted(&did).await
        }
        Some(name) => {
            if !path.owner_or_repo.starts_with("did:") {
                return Ok(None);
            }
            let bare = name.strip_suffix(".git").unwrap_or(name);
            match knot.hosted_by_name(&path.owner_or_repo, name).await? {
                Some(found) => Ok(Some(found)),
                None if bare != name => knot.hosted_by_name(&path.owner_or_repo, bare).await,
                None => Ok(None),
            }
        }
    }
}

// userinfo may not hold the token's '?', '=' and friends as-is
fn userinfo_escape(value: &str) -> String {
    value
        .bytes()
        .map(|byte| match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => (byte as char).to_string(),
            _ => format!("%{byte:02X}"),
        })
        .collect()
}

// 302 for info/refs, which git follows and rebases the fetch onto; 307 keeps a
// bare upload-pack post a post
async fn redirect(knot: &Knot, hosted: &Hosted, route: &GitRoute, service: Option<&str>) -> worker::Result<Response> {
    let token = match knot.read_token(hosted).await {
        Ok(token) => token,
        Err(error) => return plain(503, &error.to_string()),
    };
    let base = hosted.remote.trim_end_matches('/');
    let base = match (token, base.split_once("://")) {
        (Some(token), Some((scheme, rest))) => format!("{scheme}://x:{}@{rest}", userinfo_escape(&token)),
        _ => base.to_string(),
    };
    let (location, status) = match route {
        GitRoute::InfoRefs => (format!("{base}/info/refs?service={}", service.unwrap_or_default()), 302),
        _ => (format!("{base}/git-upload-pack"), 307),
    };
    let headers = Headers::new();
    headers.set("Location", &location)?;
    headers.set("Cache-Control", "no-store")?;
    Ok(Response::empty()?.with_status(status).with_headers(headers))
}

fn copy_header(from: &Headers, to: &Headers, name: &str) -> worker::Result<()> {
    if let Some(value) = from.get(name)? {
        to.set(name, &value)?;
    }
    Ok(())
}

// "<old> <new> <ref>\0caps" lines up to the first flush
fn push_commands(body: &[u8]) -> (Vec<RefChange>, bool) {
    let mut changes = Vec::new();
    let mut report = false;
    for pkt in pkt_lines(body) {
        match pkt {
            Ok(Pkt::Data(line)) => {
                let (command, caps) = match line.iter().position(|byte| *byte == 0) {
                    Some(at) => (&line[..at], Some(&line[at + 1..])),
                    None => (line, None),
                };
                if let Some(caps) = caps {
                    report = String::from_utf8_lossy(caps)
                        .split(' ')
                        .any(|cap| cap.trim() == "report-status" || cap.trim() == "report-status-v2");
                }
                let text = String::from_utf8_lossy(command);
                let mut parts = text.trim_end().splitn(3, ' ');
                if let (Some(old), Some(new), Some(name)) = (parts.next(), parts.next(), parts.next()) {
                    changes.push(RefChange {
                        name: name.to_string(),
                        old: old.to_string(),
                        new: new.to_string(),
                    });
                }
            }
            _ => break,
        }
    }
    (changes, report)
}

// refs report-status says landed, looking through a sideband if there is one
fn accepted_refs(body: &[u8]) -> Option<Vec<String>> {
    let mut inner = Vec::new();
    let mut plain_lines = Vec::new();
    for pkt in pkt_lines(body) {
        let Ok(Pkt::Data(line)) = pkt else { continue };
        match line.split_first() {
            Some((1, data)) => inner.extend_from_slice(data),
            Some((2 | 3, _)) => {}
            _ => plain_lines.push(line.to_vec()),
        }
    }
    let lines: Vec<Vec<u8>> = match inner.is_empty() {
        true => plain_lines,
        false => pkt_lines(&inner)
            .filter_map(|pkt| match pkt {
                Ok(Pkt::Data(line)) => Some(line.to_vec()),
                _ => None,
            })
            .collect(),
    };
    let text: Vec<String> = lines
        .iter()
        .map(|line| String::from_utf8_lossy(line).trim_end().to_string())
        .collect();
    if !text.iter().any(|line| line.starts_with("unpack ")) {
        return None;
    }
    Some(
        text.iter()
            .filter_map(|line| line.strip_prefix("ok ").map(str::to_string))
            .collect(),
    )
}

// a push's pkt-lines are in once a flush ends the commands; past a few MB they
// aren't commands
fn commands_read(buf: &[u8]) -> bool {
    let mut at = 0;
    while at + 4 <= buf.len() {
        match std::str::from_utf8(&buf[at..at + 4])
            .ok()
            .and_then(|hex| usize::from_str_radix(hex, 16).ok())
        {
            Some(len) if len >= 4 => at += len,
            _ => return true,
        }
    }
    buf.len() > 4 << 20
}

// a stream's chunks until enough says so or it ends; the rest is cancelled
async fn read_until(stream: &ReadableStream, enough: impl Fn(&[u8]) -> bool) -> worker::Result<Vec<u8>> {
    let reader: ReadableStreamDefaultReader = stream.get_reader().unchecked_into();
    let mut buf = Vec::new();
    while !enough(&buf) {
        let chunk = JsFuture::from(reader.read()).await?;
        if Reflect::get(&chunk, &"done".into())?.is_truthy() {
            break;
        }
        buf.extend(js_sys::Uint8Array::new(&Reflect::get(&chunk, &"value".into())?).to_vec());
    }
    let _ = reader.cancel();
    Ok(buf)
}

fn gunzip(body: &[u8]) -> Vec<u8> {
    use std::io::Read;
    let mut out = Vec::new();
    match flate2::read::GzDecoder::new(body).read_to_end(&mut out) {
        Ok(_) => out,
        Err(_) => body.to_vec(),
    }
}

pub async fn serve(
    knot: &Knot,
    ctx: &worker::Context,
    path: GitPath,
    mut req: Request,
) -> worker::Result<Response> {
    let hosted = match resolve(knot, &path).await {
        Ok(Some(hosted)) => hosted,
        Ok(None) => return plain(404, "repository not found"),
        Err(error) => return plain(503, &error.to_string()),
    };
    let url = req.url()?;
    let service = url
        .query_pairs()
        .find(|(name, _)| name == "service")
        .map(|(_, value)| value.into_owned());
    let receive = match path.route {
        GitRoute::ReceivePack => true,
        GitRoute::InfoRefs => service.as_deref() == Some("git-receive-pack"),
        GitRoute::UploadPack => false,
    };
    if let GitRoute::InfoRefs = path.route
        && !matches!(service.as_deref(), Some("git-upload-pack") | Some("git-receive-pack"))
    {
        return plain(400, "unsupported service");
    }
    if !receive {
        return redirect(knot, &hosted, &path.route, service.as_deref()).await;
    }

    let incoming = req.headers().clone();
    let outgoing = Headers::new();
    for name in ["Content-Type", "Content-Encoding", "Accept", "Git-Protocol", "User-Agent"] {
        copy_header(&incoming, &outgoing, name)?;
    }
    match incoming.get("Authorization")? {
        Some(value) => outgoing.set("Authorization", &value)?,
        None => {
            let headers = Headers::new();
            headers.set("WWW-Authenticate", "Basic realm=\"knot\"")?;
            headers.set("Content-Type", "text/plain; charset=utf-8")?;
            return Ok(Response::from_bytes(b"push needs an artifacts token".to_vec())?
                .with_status(401)
                .with_headers(headers));
        }
    }

    let base = hosted.remote.trim_end_matches('/');
    let mut init = RequestInit::new();
    init.with_headers(outgoing);
    let (target, commands) = match path.route {
        GitRoute::InfoRefs => {
            init.with_method(Method::Get);
            (format!("{base}/info/refs?service={}", service.unwrap_or_default()), None)
        }
        GitRoute::UploadPack => return plain(400, "unsupported service"),
        GitRoute::ReceivePack => {
            let gzip = incoming.get("Content-Encoding")?.as_deref() == Some("gzip");
            let (body, head): (JsValue, Vec<u8>) = match (gzip, req.inner().body()) {
                // a pack can be far bigger than a worker's memory: one branch goes
                // to artifacts as it arrives, the other is read up to the commands
                (false, Some(stream)) => {
                    let branches = stream.tee();
                    let peek: ReadableStream = branches.get(1).unchecked_into();
                    let head = read_until(&peek, commands_read).await?;
                    (branches.get(0), head)
                }
                _ => {
                    let bytes = req.bytes().await?;
                    let head = if gzip { gunzip(&bytes) } else { bytes.clone() };
                    (js_sys::Uint8Array::from(bytes.as_slice()).into(), head)
                }
            };
            init.with_method(Method::Post).with_body(Some(body));
            (format!("{base}/git-receive-pack"), Some(push_commands(&head)))
        }
    };

    let upstream = Fetch::Request(Request::new_with_init(&target, &init)?)
        .send()
        .await?;
    let status = upstream.status_code();
    let headers = Headers::new();
    copy_header(upstream.headers(), &headers, "Content-Type")?;
    copy_header(upstream.headers(), &headers, "WWW-Authenticate")?;
    for (name, value) in NO_CACHE {
        headers.set(name, value)?;
    }
    let mut stream = match upstream.body() {
        ResponseBody::Stream(stream) => Some(stream.clone()),
        _ => None,
    };

    if let Some((changes, report)) = commands
        && (200..300).contains(&status)
        && !changes.is_empty()
    {
        // git sees the response, progress included, as it comes; the knot reads
        // its own copy for report-status
        let copy = match stream.take() {
            Some(body) => {
                let branches = body.tee();
                stream = Some(branches.get(0).unchecked_into());
                Some(branches.get(1).unchecked_into::<ReadableStream>())
            }
            None => None,
        };
        let knot_env = knot.env.clone();
        ctx.wait_until(async move {
            let response_body = match copy {
                Some(copy) => match read_until(&copy, |_| false).await {
                    Ok(body) => body,
                    Err(_) => return,
                },
                None => Vec::new(),
            };
            // a push that asked for report-status and got none didn't land
            let landed: Vec<RefChange> = match (report, accepted_refs(&response_body)) {
                (true, Some(accepted)) => changes
                    .into_iter()
                    .filter(|change| accepted.contains(&change.name))
                    .collect(),
                (true, None) => return,
                (false, _) => changes,
            };
            crate::source::forget(&hosted.did);
            let knot = Knot::new(knot_env);
            let _ = crate::events::emit_ref_updates(&knot, &hosted, None, &landed).await;
        });
    }

    let response = Response::builder().with_status(status).with_headers(headers);
    Ok(match stream {
        Some(stream) => response.stream(stream),
        None => response.empty(),
    })
}
