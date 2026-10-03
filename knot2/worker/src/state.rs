// the one durable object behind a knot: repo registry, the legacy event log
// with its websocket subscribers, replay protection, and cached artifacts tokens

use serde::{Deserialize, Serialize};
use worker::{
    DurableObject, Env, Request, Response, Result, SqlStorage, SqlStorageValue, State, WebSocket,
    WebSocketIncomingMessage, WebSocketPair, durable_object,
};

use crate::clock::now_millis;

const REPLAY_BATCH: usize = 100;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Hosted {
    pub did: String,
    pub owner: String,
    pub rkey: String,
    pub name: String,
    // the artifacts repo name and its smart-http remote
    pub artifacts: String,
    pub remote: String,
    pub created_at: i64,
    pub default_branch: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Appended {
    pub nsid: String,
    pub event: serde_json::Value,
    // a push seen both through the proxy and on the artifacts queue lands once
    #[serde(default)]
    pub dedup: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Admit {
    pub issuer: String,
    pub jti: String,
    pub expires_micros: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CachedToken {
    pub artifacts: String,
    pub token: String,
    pub expires_millis: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PendingPlc {
    pub did: String,
    pub operation: serde_json::Value,
    pub attempts: i64,
    pub next_at_millis: i64,
}

// a legacy /events frame, field order as the go knot's eventstream.Event
#[derive(Serialize)]
struct Frame<'a> {
    rkey: &'a str,
    nsid: &'a str,
    event: &'a serde_json::value::RawValue,
    created: i64,
}

#[derive(Deserialize)]
struct EventRow {
    created: i64,
    rkey: String,
    nsid: String,
    event: String,
}

#[durable_object]
pub struct KnotState {
    state: State,
    #[allow(dead_code)]
    env: Env,
}

fn sql(state: &State) -> SqlStorage {
    state.storage().sql()
}

fn migrate(sql: &SqlStorage) -> Result<()> {
    for statement in [
        "create table if not exists repos (did text primary key, owner text not null, rkey text not null, name text not null, artifacts text not null, remote text not null, created_at integer not null, default_branch text)",
        "create unique index if not exists repos_owner_rkey on repos (owner, rkey)",
        "create table if not exists events (created integer primary key, rkey text not null, nsid text not null, event text not null)",
        "create table if not exists jti (issuer text not null, jti text not null, expires integer not null, primary key (issuer, jti))",
        "create table if not exists tokens (artifacts text primary key, token text not null, expires integer not null)",
        "create table if not exists plc (did text primary key, operation text not null, attempts integer not null, next_at integer not null)",
        "create table if not exists seen (key text primary key, created integer not null)",
    ] {
        sql.exec(statement, None)?;
    }
    Ok(())
}

fn tid_of(micros: i64) -> String {
    // a TID: 53 bits of microseconds and a zero clock id, base32-sortable
    const ALPHABET: &[u8] = b"234567abcdefghijklmnopqrstuvwxyz";
    let value = ((micros as u64) & ((1 << 53) - 1)) << 10;
    (0..13)
        .rev()
        .map(|index| ALPHABET[((value >> (index * 5)) & 31) as usize] as char)
        .collect()
}

fn frame_of(row: &EventRow) -> Option<String> {
    let event = serde_json::value::RawValue::from_string(row.event.clone()).ok()?;
    serde_json::to_string(&Frame {
        rkey: &row.rkey,
        nsid: &row.nsid,
        event: &event,
        created: row.created,
    })
    .ok()
}

fn query<'a>(req: &'a Request, key: &str) -> Option<String> {
    req.url()
        .ok()?
        .query_pairs()
        .find(|(name, _)| name == key)
        .map(|(_, value)| value.into_owned())
}

fn conflict(message: &str) -> Result<Response> {
    Response::error(message, 409)
}

impl KnotState {
    fn sql(&self) -> SqlStorage {
        sql(&self.state)
    }

    fn hosted(&self, clause: &str, bindings: Vec<SqlStorageValue>) -> Result<Vec<Hosted>> {
        self.sql()
            .exec(
                &format!(
                    "select did, owner, rkey, name, artifacts, remote, created_at, default_branch from repos {clause}"
                ),
                Some(bindings),
            )?
            .to_array::<Hosted>()
    }

    fn put_repo(&self, hosted: Hosted) -> Result<Response> {
        if !self.hosted("where did = ?", vec![hosted.did.clone().into()])?.is_empty() {
            return conflict("did taken");
        }
        if !self
            .hosted(
                "where owner = ? and rkey = ?",
                vec![hosted.owner.clone().into(), hosted.rkey.clone().into()],
            )?
            .is_empty()
        {
            return conflict("rkey taken");
        }
        self.sql().exec(
            "insert into repos (did, owner, rkey, name, artifacts, remote, created_at, default_branch) values (?, ?, ?, ?, ?, ?, ?, ?)",
            Some(vec![
                hosted.did.into(),
                hosted.owner.into(),
                hosted.rkey.into(),
                hosted.name.into(),
                hosted.artifacts.into(),
                hosted.remote.into(),
                hosted.created_at.into(),
                hosted
                    .default_branch
                    .map(SqlStorageValue::from)
                    .unwrap_or(SqlStorageValue::Null),
            ]),
        )?;
        Response::ok("")
    }

    fn append(&self, appended: Appended) -> Result<Response> {
        if let Some(key) = &appended.dedup {
            let seen = self
                .sql()
                .exec("select key from seen where key = ?", Some(vec![key.clone().into()]))?
                .to_array::<serde_json::Value>()?;
            if !seen.is_empty() {
                return Response::from_json(&serde_json::json!({ "created": 0 }));
            }
        }
        let last: Option<i64> = self
            .sql()
            .exec("select max(created) as created from events", None)?
            .to_array::<serde_json::Value>()?
            .first()
            .and_then(|row| row.get("created")?.as_i64());
        let now_nanos = (now_millis() * 1_000_000.0) as i64;
        let created = now_nanos.max(last.unwrap_or(0) + 1);
        let row = EventRow {
            created,
            rkey: tid_of(created / 1000),
            nsid: appended.nsid,
            event: appended.event.to_string(),
        };
        self.sql().exec(
            "insert into events (created, rkey, nsid, event) values (?, ?, ?, ?)",
            Some(vec![
                row.created.into(),
                row.rkey.clone().into(),
                row.nsid.clone().into(),
                row.event.clone().into(),
            ]),
        )?;
        if let Some(key) = &appended.dedup {
            self.sql().exec(
                "insert or ignore into seen (key, created) values (?, ?)",
                Some(vec![key.clone().into(), created.into()]),
            )?;
        }
        if let Some(frame) = frame_of(&row) {
            self.state.get_websockets().iter().for_each(|socket| {
                let _ = socket.send_with_str(&frame);
            });
        }
        Response::from_json(&serde_json::json!({ "created": created }))
    }

    fn replay(&self, socket: &WebSocket, cursor: i64) -> Result<()> {
        let mut after = cursor;
        loop {
            let rows = self
                .sql()
                .exec(
                    "select created, rkey, nsid, event from events where created > ? order by created asc limit ?",
                    Some(vec![after.into(), (REPLAY_BATCH as i64).into()]),
                )?
                .to_array::<EventRow>()?;
            let Some(last) = rows.last() else {
                return Ok(());
            };
            after = last.created;
            rows.iter()
                .filter_map(frame_of)
                .try_for_each(|frame| socket.send_with_str(frame))?;
            if rows.len() < REPLAY_BATCH {
                return Ok(());
            }
        }
    }

    fn admit(&self, admit: Admit) -> Result<Response> {
        let now_micros = (now_millis() * 1000.0) as i64;
        self.sql().exec(
            "delete from jti where expires < ?",
            Some(vec![now_micros.into()]),
        )?;
        let seen = self
            .sql()
            .exec(
                "select issuer from jti where issuer = ? and jti = ?",
                Some(vec![admit.issuer.clone().into(), admit.jti.clone().into()]),
            )?
            .to_array::<serde_json::Value>()?;
        if !seen.is_empty() {
            return conflict("replayed");
        }
        self.sql().exec(
            "insert into jti (issuer, jti, expires) values (?, ?, ?)",
            Some(vec![
                admit.issuer.into(),
                admit.jti.into(),
                admit.expires_micros.into(),
            ]),
        )?;
        Response::ok("")
    }
}

impl DurableObject for KnotState {
    fn new(state: State, env: Env) -> Self {
        let _ = migrate(&sql(&state));
        Self { state, env }
    }

    async fn fetch(&self, mut req: Request) -> Result<Response> {
        let path = req.path();
        match (req.method(), path.as_str()) {
            (worker::Method::Get, "/repos/get") => {
                let did = query(&req, "did").unwrap_or_default();
                Response::from_json(&self.hosted("where did = ?", vec![did.into()])?.pop())
            }
            (worker::Method::Get, "/repos/resolve") => {
                let owner = query(&req, "owner").unwrap_or_default();
                let rkey = query(&req, "rkey").unwrap_or_default();
                Response::from_json(
                    &self
                        .hosted("where owner = ? and rkey = ?", vec![owner.into(), rkey.into()])?
                        .pop(),
                )
            }
            (worker::Method::Get, "/repos/by-name") => {
                let owner = query(&req, "owner").unwrap_or_default();
                let name = query(&req, "name").unwrap_or_default();
                // an rkey match first, then the oldest repo carrying that name
                let by_rkey = self.hosted(
                    "where owner = ? and rkey = ?",
                    vec![owner.clone().into(), name.clone().into()],
                )?;
                let found = match by_rkey.into_iter().next() {
                    Some(found) => Some(found),
                    None => self
                        .hosted(
                            "where owner = ? and name = ? order by created_at asc limit 1",
                            vec![owner.into(), name.into()],
                        )?
                        .pop(),
                };
                Response::from_json(&found)
            }
            (worker::Method::Get, "/repos/by-artifacts") => {
                let artifacts = query(&req, "artifacts").unwrap_or_default();
                Response::from_json(&self.hosted("where artifacts = ?", vec![artifacts.into()])?.pop())
            }
            (worker::Method::Get, "/repos/list") => {
                let dids: Vec<String> = self
                    .hosted("order by did asc", Vec::new())?
                    .into_iter()
                    .map(|hosted| hosted.did)
                    .collect();
                Response::from_json(&dids)
            }
            (worker::Method::Post, "/repos/put") => self.put_repo(req.json().await?),
            (worker::Method::Post, "/repos/delete") => {
                let did: String = req.json().await?;
                self.sql()
                    .exec("delete from repos where did = ?", Some(vec![did.into()]))?;
                Response::ok("")
            }
            (worker::Method::Post, "/repos/default-branch") => {
                let (did, branch): (String, String) = req.json().await?;
                self.sql().exec(
                    "update repos set default_branch = ? where did = ?",
                    Some(vec![branch.into(), did.into()]),
                )?;
                Response::ok("")
            }
            (worker::Method::Post, "/events/append") => self.append(req.json().await?),
            (worker::Method::Get, "/events") => {
                let cursor = query(&req, "cursor")
                    .and_then(|raw| raw.parse::<i64>().ok())
                    .unwrap_or(0);
                let pair = WebSocketPair::new()?;
                self.state.accept_web_socket(&pair.server);
                self.replay(&pair.server, cursor)?;
                Response::from_websocket(pair.client)
            }
            (worker::Method::Post, "/jti/admit") => self.admit(req.json().await?),
            (worker::Method::Get, "/tokens/get") => {
                let artifacts = query(&req, "artifacts").unwrap_or_default();
                let now = now_millis() as i64;
                let cached = self
                    .sql()
                    .exec(
                        "select artifacts, token, expires as expires_millis from tokens where artifacts = ? and expires > ?",
                        Some(vec![artifacts.into(), (now + 60_000).into()]),
                    )?
                    .to_array::<CachedToken>()?
                    .pop();
                Response::from_json(&cached)
            }
            (worker::Method::Post, "/tokens/put") => {
                let cached: CachedToken = req.json().await?;
                self.sql().exec(
                    "insert or replace into tokens (artifacts, token, expires) values (?, ?, ?)",
                    Some(vec![
                        cached.artifacts.into(),
                        cached.token.into(),
                        cached.expires_millis.into(),
                    ]),
                )?;
                Response::ok("")
            }
            (worker::Method::Post, "/plc/put") => {
                let pending: PendingPlc = req.json().await?;
                self.sql().exec(
                    "insert or replace into plc (did, operation, attempts, next_at) values (?, ?, ?, ?)",
                    Some(vec![
                        pending.did.into(),
                        pending.operation.to_string().into(),
                        pending.attempts.into(),
                        pending.next_at_millis.into(),
                    ]),
                )?;
                Response::ok("")
            }
            (worker::Method::Get, "/plc/due") => {
                let now = now_millis() as i64;
                let due: Vec<serde_json::Value> = self
                    .sql()
                    .exec(
                        "select did, operation, attempts, next_at as next_at_millis from plc where next_at <= ?",
                        Some(vec![now.into()]),
                    )?
                    .to_array()?;
                Response::from_json(&due)
            }
            (worker::Method::Post, "/plc/done") => {
                let did: String = req.json().await?;
                self.sql()
                    .exec("delete from plc where did = ?", Some(vec![did.into()]))?;
                Response::ok("")
            }
            _ => Response::error("not found", 404),
        }
    }

    async fn websocket_message(&self, socket: WebSocket, message: WebSocketIncomingMessage) -> Result<()> {
        if let WebSocketIncomingMessage::String(text) = message
            && text == "ping"
        {
            socket.send_with_str("pong")?;
        }
        Ok(())
    }

    async fn websocket_close(&self, _socket: WebSocket, _code: usize, _reason: String, _clean: bool) -> Result<()> {
        Ok(())
    }

    async fn websocket_error(&self, _socket: WebSocket, _error: worker::Error) -> Result<()> {
        Ok(())
    }
}
