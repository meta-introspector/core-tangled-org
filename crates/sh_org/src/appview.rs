//! Reads a snapshot of the appview DB: its repo table, ticket counters, and the records the
//! PDSes are missing or got wrong, which go to the phase 1 writer as `Msg::Appview`.

use std::collections::{HashMap, HashSet};
use std::path::Path;

use anyhow::Context;
use jacquard_common::types::string::{AtUri, Did, Nsid, Rkey, Tid};
use rusqlite::{Connection, OpenFlags, Row};
use serde_json::value::RawValue;
use tokio::sync::mpsc::UnboundedSender;
use tracing::{info, warn};

use crate::ingest::{Msg, RecordAction, RecordFrame, datetime};

trait Source {
    fn nsid(&self) -> &'static str;
    fn query(&self) -> &'static str;
    fn build(&self, row: &Row) -> anyhow::Result<RecordFrame>;
    /// body keys that must match for a PDS record to count as the same one
    fn keys(&self) -> &'static [&'static str];
}

/// appview's repo table, keyed the ways `ResolveRepo` looks a repo up
#[derive(Default)]
pub struct Repos {
    /// (owner, rkey) -> repo_did, `None` when appview has the repo but no DID for it
    by_rkey: HashMap<(String, String), Option<Did>>,
    /// (owner, old rkey) -> repo_did, only for DIDs `repos` still has
    renames: HashMap<(String, String), Did>,
    /// (owner, name) -> every repo_did under that name
    by_name: HashMap<(String, String), Vec<Option<Did>>>,
    /// repo_did -> (owner, rkey) of the one record appview holds for it now
    current: HashMap<String, (String, String)>,
    /// (repo_did, subject) of collaborators appview has with no record behind them
    collaborators: HashSet<(String, String)>,
    /// issue sh_uri -> (repo_did, issue_id)
    issues: HashMap<String, (String, i64)>,
}

pub fn repos(path: &Path) -> anyhow::Result<Repos> {
    let conn = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    let mut repos = Repos::default();
    let mut stmt = conn.prepare("SELECT did, rkey, name, NULLIF(repo_did, '') FROM repos")?;
    let mut rows = stmt.query(())?;
    while let Some(row) = rows.next()? {
        let (owner, rkey, name): (String, String, String) = (row.get(0)?, row.get(1)?, row.get(2)?);
        let did = row
            .get::<_, Option<String>>(3)?
            .and_then(|did| Did::new_owned(did).ok());
        if let Some(did) = &did {
            repos
                .current
                .insert(did.to_string(), (owner.clone(), rkey.clone()));
        }
        repos.by_rkey.insert((owner.clone(), rkey), did.clone());
        repos.by_name.entry((owner, name)).or_default().push(did);
    }
    let mut stmt = conn.prepare(
        "SELECT rr.owner_did, rr.old_rkey, rr.repo_did FROM repo_renames rr
         JOIN repos r ON r.repo_did = rr.repo_did",
    )?;
    let mut rows = stmt.query(())?;
    while let Some(row) = rows.next()? {
        if let Ok(did) = Did::new_owned(row.get::<_, String>(2)?) {
            repos.renames.insert((row.get(0)?, row.get(1)?), did);
        }
    }
    let mut stmt = conn.prepare("SELECT repo_did, subject_did FROM collaborators WHERE did = ''")?;
    let mut rows = stmt.query(())?;
    while let Some(row) = rows.next()? {
        repos.collaborators.insert((row.get(0)?, row.get(1)?));
    }
    let mut stmt = conn.prepare("SELECT at_uri, repo_did, issue_id FROM issues")?;
    let mut rows = stmt.query(())?;
    while let Some(row) = rows.next()? {
        repos.issues.insert(row.get(0)?, (row.get(1)?, row.get(2)?));
    }
    Ok(repos)
}

impl Repos {
    pub fn len(&self) -> usize {
        self.by_rkey.len()
    }

    /// appview's number for the issue, `repo` or not
    pub fn issue_id(&self, sh_uri: &str, repo: Option<&Did>) -> Option<i64> {
        let (repo_did, id) = self.issues.get(sh_uri)?;
        repo.is_none_or(|repo| repo.as_str() == repo_did).then_some(*id)
    }

    /// The repo DID appview resolves a `sh.tangled.repo` record to, the way `ResolveRepo` does:
    /// owner+rkey, then a rename hint, then a name unique to the owner.
    pub fn repo_did(&self, sh_uri: &AtUri, name: Option<&str>) -> Option<Did> {
        let owner = sh_uri.authority().as_str().to_owned();
        let rkey = sh_uri.rkey()?.as_str().to_owned();
        if let Some(did) = self.by_rkey.get(&(owner.clone(), rkey.clone())) {
            return did.clone();
        }
        if let Some(did) = self.renames.get(&(owner.clone(), rkey)) {
            return Some(did.clone());
        }
        match self.by_name.get(&(owner, name?.to_owned()))?.as_slice() {
            [did] => did.clone(),
            _ => None,
        }
    }

    /// The `sh.tangled.repo` record appview holds for `repo_did` now: its latest owner and name.
    pub fn current_repo(&self, repo_did: &Did) -> Option<AtUri> {
        let (owner, rkey) = self.current.get(repo_did.as_str())?;
        AtUri::new_owned(format!("at://{owner}/sh.tangled.repo/{rkey}")).ok()
    }

    /// Whether appview lists `subject` as a collaborator on `repo_did` with no record behind it.
    pub fn is_collaborator(&self, repo_did: &Did, subject: &Did) -> bool {
        self.collaborators
            .contains(&(repo_did.as_str().to_owned(), subject.as_str().to_owned()))
    }

    /// Which of `dids` appview serves `/owner/name` as, the way `resolveRepoForOwner` does:
    /// rkey, then a rename hint, then the only repo by that name.
    pub fn name_holder(&self, owner: &Did, lowercase_name: &str, dids: &[&Did]) -> Option<Did> {
        let key = (owner.as_str().to_owned(), lowercase_name.to_owned());
        let claimed = |did: &&Did| dids.contains(did);
        if let Some(did) = self
            .by_rkey
            .get(&key)
            .and_then(Option::as_ref)
            .filter(claimed)
        {
            return Some(did.clone());
        }
        if let Some(did) = self.renames.get(&key).filter(claimed) {
            return Some(did.clone());
        }
        let mut named = self
            .by_name
            .iter()
            .filter(|((o, name), _)| *o == key.0 && name.to_ascii_lowercase() == key.1)
            .flat_map(|(_, dids)| dids.iter().flatten())
            .filter(claimed)
            .collect::<Vec<_>>();
        named.sort();
        named.dedup();
        match named.as_slice() {
            [did] => Some((*did).clone()),
            _ => None,
        }
    }
}

/// repo_did -> appview's next issue or pull number + 10
pub fn ticket_ids(path: &Path) -> anyhow::Result<Vec<(String, i64)>> {
    let conn = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    Ok(conn
        .prepare(
            "SELECT repo_did, max(next_id) + 10 FROM (
               SELECT repo_did, next_issue_id AS next_id FROM repo_issue_seqs
               UNION ALL
               SELECT repo_did, next_pull_id FROM repo_pull_seqs
             ) GROUP BY repo_did",
        )?
        .query_map((), |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<Result<_, _>>()?)
}

const SOURCES: &[&dyn Source] = &[&Repo, &Pull];

pub fn load(path: &Path, ops: &UnboundedSender<Msg>) -> anyhow::Result<()> {
    let conn = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    for source in SOURCES {
        let loaded = load_source(&conn, *source, ops)
            .with_context(|| format!("could not load {} from appview DB", source.nsid()))?;
        info!(nsid = source.nsid(), loaded, "queued appview records");
    }
    Ok(())
}

fn load_source(
    conn: &Connection,
    source: &dyn Source,
    ops: &UnboundedSender<Msg>,
) -> anyhow::Result<usize> {
    let mut stmt = conn.prepare(source.query())?;
    let mut rows = stmt.query(())?;
    let mut loaded = 0;
    while let Some(row) = rows.next()? {
        match source.build(row) {
            Ok(frame) => {
                let _ = ops.send(Msg::Appview(frame, source.keys()));
                loaded += 1;
            }
            Err(error) => {
                warn!(nsid = source.nsid(), %error, "unreadable appview row, skipping it")
            }
        }
    }
    Ok(loaded)
}

fn frame(
    nsid: &'static str,
    did: String,
    rkey: String,
    created_micros: i64,
    body: serde_json::Value,
) -> anyhow::Result<RecordFrame> {
    Ok(RecordFrame {
        did: Did::new_owned(did)?,
        collection: Nsid::new_static(nsid)?,
        rkey: Rkey::new_owned(rkey)?,
        action: RecordAction::Create,
        rev: Tid::from_time(created_micros.max(0) as u64, 0),
        cid: None,
        record: Some(RawValue::from_string(body.to_string())?),
    })
}

fn created_at(micros: i64) -> anyhow::Result<String> {
    Ok(datetime(micros)
        .ok_or_else(|| anyhow::anyhow!("{micros} is not a datetime"))?
        .as_str()
        .to_owned())
}

struct Repo;

impl Source for Repo {
    fn nsid(&self) -> &'static str {
        "sh.tangled.repo"
    }

    fn query(&self) -> &'static str {
        "SELECT did, rkey, name, knot, created, NULLIF(description, ''), NULLIF(source, ''),
                NULLIF(spindle, ''), NULLIF(website, ''), NULLIF(topics, ''), repo_did
         FROM repos"
    }

    fn build(&self, row: &Row) -> anyhow::Result<RecordFrame> {
        let created_micros =
            chrono::DateTime::parse_from_rfc3339(&row.get::<_, String>(4)?)?.timestamp_micros();
        let mut body = serde_json::json!({
            "$type": self.nsid(),
            "name": row.get::<_, String>(2)?,
            "knot": row.get::<_, String>(3)?,
            "createdAt": created_at(created_micros)?,
        });
        for (field, column) in [
            ("description", 5),
            ("source", 6),
            ("spindle", 7),
            ("website", 8),
            ("repoDid", 10),
        ] {
            if let Some(value) = row.get::<_, Option<String>>(column)? {
                body[field] = value.into();
            }
        }
        if let Some(topics) = row.get::<_, Option<String>>(9)? {
            body["topics"] = topics.split_whitespace().collect::<Vec<_>>().into();
        }
        frame(self.nsid(), row.get(0)?, row.get(1)?, created_micros, body)
    }

    /// none: a PDS record always wins, so this only fills in missing or malformed ones
    fn keys(&self) -> &'static [&'static str] {
        &[]
    }
}

struct Pull;

impl Source for Pull {
    fn nsid(&self) -> &'static str {
        "sh.tangled.repo.pull"
    }

    fn query(&self) -> &'static str {
        "SELECT p.owner_did, p.rkey, p.repo_did, p.title, p.body, p.target_branch,
                p.source_branch, p.source_repo_did, p.dependent_on, p.created,
                (SELECT json_group_array(json(CASE WHEN s.patch_blob_ref IS NOT NULL
                   THEN json_object('createdAt', s.created, 'patchBlob', json_object(
                          '$type', 'blob',
                          'ref', json_object('$link', s.patch_blob_ref),
                          'mimeType', s.patch_blob_mime,
                          'size', s.patch_blob_size))
                   ELSE json_object('createdAt', s.created, 'patch', s.patch)
                 END) ORDER BY s.round_number)
                 FROM pull_submissions s WHERE s.pull_at = p.at_uri)
         FROM pulls p"
    }

    fn build(&self, row: &Row) -> anyhow::Result<RecordFrame> {
        let created_micros =
            chrono::DateTime::parse_from_rfc3339(&row.get::<_, String>(9)?)?.timestamp_micros();
        let mut body = serde_json::json!({
            "$type": self.nsid(),
            "title": row.get::<_, String>(3)?,
            "body": row.get::<_, String>(4)?,
            "target": {
                "repo": row.get::<_, String>(2)?,
                "branch": row.get::<_, String>(5)?,
            },
            "rounds": serde_json::from_str::<serde_json::Value>(&row.get::<_, String>(10)?)?,
            "createdAt": created_at(created_micros)?,
        });
        if let Some(branch) = row.get::<_, Option<String>>(6)? {
            body["source"] = serde_json::json!({ "branch": branch });
            if let Some(repo) = row.get::<_, Option<String>>(7)? {
                body["source"]["repo"] = repo.into();
            }
        }
        if let Some(dependent_on) = row.get::<_, Option<String>>(8)? {
            body["dependentOn"] = dependent_on.into();
        }
        frame(self.nsid(), row.get(0)?, row.get(1)?, created_micros, body)
    }

    fn keys(&self) -> &'static [&'static str] {
        &["target", "title"]
    }
}
