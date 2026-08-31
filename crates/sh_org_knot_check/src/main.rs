#![allow(clippy::print_stdout)]

mod drafts;

use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::str::FromStr;

use base64::Engine as _;
use cid::Cid;
use ipld_core::ipld::Ipld;
use jacquard_common::types::tid::Ticker;
use knot_cob::{Approved, CobHome, CobStore, Materialized, Record, WriteContext};
use knot_cobs::{Creation, Editing, Erasure, SocialBody, SocialChange, SocialCob};
use knot_record::chain::{self, RecordOp};
use knot_runtime::K256Signer;
use knot_types::{
    AccountDid, Blocked, ContributionPermission, ContributionPolicy, RecordAddress, RecordBody,
    RecordCollection, RecordRkey, RepoDid, RepoRole, SubjectNumber, UnixSeconds,
};
use rusqlite::{Connection, OpenFlags};
use serde::Deserialize;

const SKIPPED: [&str; 2] = ["org.tangled.repo.manifest", "org.tangled.graph.collaborator"];

#[derive(Deserialize)]
struct ManifestHead {
    declaration: Declaration,
    #[serde(rename = "createdAt")]
    created_at: String,
}

#[derive(Deserialize)]
struct Declaration {
    owner: String,
}

#[derive(Deserialize)]
struct SeedRecord {
    collection: RecordCollection,
    rkey: RecordRkey,
    author: AccountDid,
    #[serde(rename = "createdAt")]
    created_at: UnixSeconds,
}

struct Row {
    org_uri: String,
    org_cid: String,
    org_record: String,
    author: Option<String>,
    created_at: Option<String>,
    seeded: bool,
}

struct Failure {
    collection: String,
    reason: &'static str,
    detail: String,
}

fn fail(collection: &str, reason: &'static str, detail: impl ToString) -> Failure {
    Failure {
        collection: collection.to_owned(),
        reason,
        detail: detail.to_string(),
    }
}

const BASE64_STANDARD_INDIFFERENT: base64::engine::GeneralPurpose =
    base64::engine::GeneralPurpose::new(
        &base64::alphabet::STANDARD,
        base64::engine::GeneralPurposeConfig::new()
            .with_decode_padding_mode(base64::engine::DecodePaddingMode::Indifferent),
    );

// copied from knot-xrpc foster.rs, private there
fn json_to_ipld(value: &serde_json::Value) -> Ipld {
    use serde_json::Value;
    match value {
        Value::Null => Ipld::Null,
        Value::Bool(b) => Ipld::Bool(*b),
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                Ipld::Integer(i128::from(i))
            } else if let Some(f) = n.as_f64() {
                Ipld::Float(f)
            } else {
                Ipld::Null
            }
        }
        Value::String(s) => Ipld::String(s.clone()),
        Value::Array(arr) => Ipld::List(arr.iter().map(json_to_ipld).collect()),
        Value::Object(obj) => {
            if let Some(Value::String(link)) = obj.get("$link")
                && obj.len() == 1
                && let Ok(cid) = Cid::from_str(link)
            {
                return Ipld::Link(cid);
            }
            if let Some(Value::String(b64)) = obj.get("$bytes")
                && obj.len() == 1
                && let Ok(bytes) = BASE64_STANDARD_INDIFFERENT.decode(b64)
            {
                return Ipld::Bytes(bytes);
            }
            Ipld::Map(obj.iter().map(|(k, v)| (k.clone(), json_to_ipld(v))).collect())
        }
    }
}

fn contains_nul(value: &serde_json::Value) -> bool {
    match value {
        serde_json::Value::String(text) => text.contains('\0'),
        serde_json::Value::Array(items) => items.iter().any(contains_nul),
        serde_json::Value::Object(fields) => fields.values().any(contains_nul),
        _ => false,
    }
}

fn manifest(conn: &Connection, did: &str) -> anyhow::Result<Option<String>> {
    use rusqlite::OptionalExtension;
    Ok(conn
        .prepare_cached(
            "SELECT m.org_record FROM migrated m
             JOIN migrated o ON o.id = (SELECT min(id) FROM migrated WHERE org_uri = m.org_uri)
             JOIN records r ON r.sh_uri = o.sh_uri
             WHERE m.org_uri = 'at://' || ?1 || '/org.tangled.repo.manifest/self'
               AND r.state <> 'deleted'
             ORDER BY m.id DESC LIMIT 1",
        )?
        .query_row((did,), |row| row.get(0))
        .optional()?)
}

// the `seedable` view and `unseeded_authored()`, without `seeded = 0`
fn rows(conn: &Connection, did: &str) -> anyhow::Result<Vec<Row>> {
    Ok(conn
        .prepare_cached(
            "SELECT m.org_uri, m.org_cid, m.org_record, r.sh_did, r.created_at, m.seeded
             FROM migrated m
             JOIN migrated o ON o.id = (SELECT min(id) FROM migrated WHERE org_uri = m.org_uri)
             JOIN records ro ON ro.sh_uri = o.sh_uri
             LEFT JOIN records r ON r.sh_uri = m.sh_uri
             WHERE m.org_uri >= 'at://' || ?1 || '/' AND m.org_uri < 'at://' || ?1 || '0'
               AND ro.state <> 'deleted'
             ORDER BY m.org_uri, m.id",
        )?
        .query_map((did,), |row| {
            Ok(Row {
                org_uri: row.get(0)?,
                org_cid: row.get(1)?,
                org_record: row.get(2)?,
                author: row.get(3)?,
                created_at: row.get(4)?,
                seeded: row.get::<_, i64>(5)? != 0,
            })
        })?
        .collect::<rusqlite::Result<_>>()?)
}

struct Checker {
    signer: K256Signer,
    scratch: PathBuf,
    now: UnixSeconds,
    serial: u64,
    reencoded: BTreeMap<String, usize>,
    current: Option<(RepoDid, knot_git::Repo, PathBuf, usize)>,
}

const RECORDS_PER_SCRATCH: usize = 64;

impl Checker {
    fn check(
        &mut self,
        repo: &RepoDid,
        head: &ManifestHead,
        labels: &BTreeSet<String>,
        versions: &[Row],
    ) -> Result<(), Failure> {
        let tip = versions.last().expect("a record has a version");
        let mut parts = tip.org_uri.trim_start_matches("at://").splitn(3, '/');
        let (_, collection, rkey) = (parts.next(), parts.next().unwrap_or(""), parts.next().unwrap_or(""));
        let mut seeds: Vec<(serde_json::Value, SeedRecord, RecordBody)> = Vec::new();
        for row in versions {
            let seeded = self.seeded(head, collection, rkey, row)?;
            // knot-xrpc foster.rs seed_one skips a seed already standing
            if seeds.last().is_none_or(|(_, _, last)| last.cid() != seeded.2.cid()) {
                seeds.push(seeded);
            }
        }
        let (_, first, first_body) = &seeds[0];
        let (record, seed, body) = seeds.last().expect("a record has a seed");
        let address = RecordAddress::new(seed.collection.clone(), seed.rkey.clone());
        let produces = body.cid();
        let edits: Vec<(Editing, RecordBody)> = seeds
            .windows(2)
            .map(|pair| {
                let (_, seed, body) = &pair[1];
                let editing = Editing {
                    author: seed.author.clone(),
                    from: pair[0].2.cid(),
                    produces: body.cid(),
                    edited_at: seed.created_at,
                };
                (editing, body.clone())
            })
            .collect();

        let drafted = drafts::reencode(collection, rkey, repo, record, seed.created_at, &seed.author, labels);
        let native = drafted.as_ref().ok().cloned().flatten();
        if let Some(native) = native.as_ref().filter(|native| native.cid() != produces) {
            *self.reencoded.entry(collection.to_owned()).or_default() += 1;
            if std::env::var_os("KNOTCHECK_DUMP").is_some() {
                let native: ipld_core::ipld::Ipld = serde_ipld_dagcbor::from_slice(native.as_bytes()).expect("native cbor");
                let ours: ipld_core::ipld::Ipld = serde_ipld_dagcbor::from_slice(body.as_bytes()).expect("our cbor");
                eprintln!("REENCODE {}\n  ours   {ours:?}\n  native {native:?}", tip.org_uri);
            }
        }

        let creation = Creation {
            address,
            author: first.author.clone(),
            number: SubjectNumber::FIRST,
            parent: None,
            created_at: first.created_at,
            produces: first_body.cid(),
        };
        self.rotate(repo).map_err(|(reason, detail)| fail(collection, reason, detail))?;
        let dir = &self.current.as_ref().expect("rotated").1;
        let outcome = match collection {
            knot_record::ticket::TICKET_COLLECTION => self.lifecycle::<knot_cobs::Ticket>(&dir, repo, creation, first_body.clone(), edits, body.clone(), native),
            knot_record::comment::COMMENT_COLLECTION => self.lifecycle::<knot_cobs::Comment>(&dir, repo, creation, first_body.clone(), edits, body.clone(), native),
            knot_record::reaction::REACTION_COLLECTION => self.lifecycle::<knot_cobs::Reaction>(&dir, repo, creation, first_body.clone(), edits, body.clone(), native),
            knot_record::label::LABEL_DEF_COLLECTION => self.lifecycle::<knot_cobs::LabelDef>(&dir, repo, creation, first_body.clone(), edits, body.clone(), native),
            knot_record::pull::PATCH_COLLECTION => self.lifecycle::<knot_cobs::Patch>(&dir, repo, creation, first_body.clone(), edits, body.clone(), native),
            knot_record::artifact::ARTIFACT_COLLECTION => self.lifecycle::<knot_cobs::Artifact>(&dir, repo, creation, first_body.clone(), edits, body.clone(), native),
            _ => Err(("no lifecycle for collection", String::new())),
        };
        outcome.and(drafted.map(|_| ())).map_err(|(reason, detail)| fail(collection, reason, detail))
    }

    fn seeded(
        &self,
        head: &ManifestHead,
        collection: &str,
        rkey: &str,
        row: &Row,
    ) -> Result<(serde_json::Value, SeedRecord, RecordBody), Failure> {
        let record: serde_json::Value = serde_json::from_str(&row.org_record)
            .map_err(|error| fail(collection, "org_record isn't json", error))?;

        let own = (collection == "org.tangled.label.definition")
            .then(|| record.get("createdAt").and_then(|at| at.as_str()))
            .flatten();
        let created_at = own.or(row.created_at.as_deref()).unwrap_or(&head.created_at);
        let stamp = chrono::DateTime::parse_from_rfc3339(created_at)
            .map_err(|error| fail(collection, "sh_org: createdAt isn't rfc3339", error))?
            .timestamp();
        let payload = serde_json::json!({
            "collection": collection,
            "rkey": rkey,
            "author": row.author.as_deref().unwrap_or(&head.declaration.owner),
            "createdAt": stamp,
        });
        let seed: SeedRecord = serde_json::from_value(payload)
            .map_err(|error| fail(collection, "seedRepo: payload doesn't decode", error))?;

        // knot-xrpc foster.rs CheckedRecord::new
        if seed.created_at < UnixSeconds::new(0) || seed.created_at > self.now.saturating_add_secs(86_400) {
            return Err(fail(collection, "seedRepo: createdAt out of range", stamp));
        }
        if record["$type"].as_str() != Some(collection) {
            return Err(fail(collection, "seedRepo: $type mismatch", &record["$type"]));
        }
        if contains_nul(&record) {
            return Err(fail(collection, "seedRepo: NUL in a string", ""));
        }
        let title = &record["title"];
        let blank = title["text"].as_str().is_some_and(|text| text.trim().is_empty());
        if collection == knot_record::ticket::TICKET_COLLECTION && blank {
            return Err(if title["$type"].as_str() == Some(knot_record::ticket::INLINE_MARKUP) {
                fail(collection, "seedRepo: blank title", "")
            } else {
                fail(collection, "blank title (passes seedRepo only because title has no $type)", "")
            });
        }
        let body = RecordBody::from_cbor(&json_to_ipld(&record))
            .map_err(|error| fail(collection, "seedRepo: RecordBody", error))?;
        match knot_cobs::validate_stored(&seed.collection, &body) {
            None => return Err(fail(collection, "seedRepo: unsettleable collection", "")),
            Some(Err(why)) => return Err(fail(collection, "seedRepo: validate_stored", why)),
            Some(Ok(())) => {}
        }
        if body.cid().to_string() != row.org_cid {
            return Err(fail(collection, "cid: knot2 computes a different cid", format!("ours {} knot {}", row.org_cid, body.cid())));
        }
        Ok((record, seed, body))
    }

    // handover's convert_seeded + reconcile, then putRecord's edit and deleteRecord's erase,
    // each as the cob change plus the chain op the knot writes for it
    fn rotate(&mut self, repo: &RepoDid) -> Result<(), (&'static str, String)> {
        let stale = self
            .current
            .as_ref()
            .is_none_or(|(did, _, _, used)| did != repo || *used >= RECORDS_PER_SCRATCH);
        if stale {
            if let Some((_, _, dir, _)) = self.current.take() {
                let _ = std::fs::remove_dir_all(dir);
            }
            let dir = self.scratch.join(format!("r{}", self.serial));
            self.serial += 1;
            let git = knot_git::Repo::create(&dir).map_err(|e| ("scratch repo", e.to_string()))?;
            futures::executor::block_on(chain::initialize(&git, repo, &self.signer, &mut Ticker::new(), self.now))
                .map_err(|e| ("scratch chain", e.to_string()))?;
            self.current = Some((repo.clone(), git, dir, 0));
        }
        if let Some((_, _, _, used)) = self.current.as_mut() {
            *used += 1;
        }
        Ok(())
    }

    fn lifecycle<B: SocialBody>(
        &self,
        git: &knot_git::Repo,
        repo: &RepoDid,
        creation: Creation,
        body: RecordBody,
        edits: Vec<(Editing, RecordBody)>,
        tip: RecordBody,
        native: Option<RecordBody>,
    ) -> Result<(), (&'static str, String)> {
        let store = CobStore::new(git);
        let before: BTreeSet<_> = store.list::<SocialCob<B>>().map_err(|e| ("list", e.to_string()))?.into_iter().collect();
        let home = CobHome::from(repo);
        let address = creation.address.clone();
        let author = creation.author.clone();
        let mut from = tip.cid();
        knot_cobs::settle_stored(&store, &home, repo, &self.signer, address.collection(), creation, body, edits)
            .map_err(|e| ("handover: settle_stored", e.to_string()))?
            .ok_or(("handover: settle_stored: unknown collection", String::new()))?;
        self.apply(git, repo, &address, RecordOp::Create { record: tip })
            .map_err(|e| ("handover: chain create", e))?;
        let settled: Vec<_> = store
            .list::<SocialCob<B>>()
            .map_err(|e| ("list", e.to_string()))?
            .into_iter()
            .filter(|object| !before.contains(object))
            .collect();
        let object = match settled.as_slice() {
            [object] => *object,
            other => return Err(("handover: settled objects", other.len().to_string())),
        };
        let permission = ContributionPermission::new(Blocked::No, RepoRole::Owner, ContributionPolicy::Anyone);
        let cx = WriteContext::new(&author, repo, permission);

        if let Some(native) = native.filter(|native| native.cid() != from) {
            let produces = native.cid();
            let edited = B::from_stored(&native).map_err(|e| ("edit: from_stored", e))?;
            let change = SocialChange::<B>::Edit {
                editing: Editing { author: author.clone(), from, produces, edited_at: self.now },
                body: edited,
            };
            let approved = Approved::signed_by(&cx, Materialized { change, record: Record::version(native.clone()) })
                .map_err(|e| ("edit: signed_by", e.to_string()))?;
            store
                .append_approved::<SocialCob<B>>(&home, object, &approved, &self.signer, self.now)
                .map_err(|e| ("edit: append_approved", e.to_string()))?;
            self.apply(git, repo, &address, RecordOp::Update { record: native, from })
                .map_err(|e| ("edit: chain update", e))?;
            from = produces;
        }

        let change = SocialChange::<B>::Erase {
            erasure: Erasure { author: author.clone(), from, erased_at: self.now },
        };
        let approved = Approved::signed_by(&cx, Materialized { change, record: Record::Tombstone })
            .map_err(|e| ("delete: signed_by", e.to_string()))?;
        store
            .append_approved::<SocialCob<B>>(&home, object, &approved, &self.signer, self.now)
            .map_err(|e| ("delete: append_approved", e.to_string()))?;
        self.apply(git, repo, &address, RecordOp::Delete { from })
            .map_err(|e| ("delete: chain delete", e))
    }

    fn apply(&self, git: &knot_git::Repo, repo: &RepoDid, address: &RecordAddress, op: RecordOp) -> Result<(), String> {
        futures::executor::block_on(chain::apply(git, repo, &[(address.clone(), op)], &self.signer, &mut Ticker::new(), self.now))
            .map(|_| ())
            .map_err(|e| e.to_string())
    }
}

const WORKERS: usize = 14;

fn open(db: &Path) -> anyhow::Result<Connection> {
    Ok(Connection::open_with_flags(
        format!("file:{}?mode=ro", db.display()),
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_URI | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?)
}

#[derive(Default)]
struct Tally {
    checked: BTreeMap<(String, bool), usize>,
    failures: Vec<(String, bool, Failure)>,
    no_manifest: usize,
}

fn work(db: &Path, dids: &[String], checker: &mut Checker) -> anyhow::Result<Tally> {
    let conn = open(db)?;
    let mut tally = Tally::default();
    for did in dids {
        let Ok(repo) = RepoDid::new(did.as_str()) else {
            tally.failures.push((did.clone(), false, fail("<account>", "repo did doesn't parse", did)));
            continue;
        };
        let head = match manifest(&conn, did)?.map(|raw| serde_json::from_str::<ManifestHead>(&raw)) {
            Some(Ok(head)) => head,
            _ => {
                tally.no_manifest += 1;
                continue;
            }
        };
        let rows = rows(&conn, did)?;
        let labels: BTreeSet<String> = rows
            .iter()
            .filter_map(|row| row.org_uri.split_once("/org.tangled.label.definition/").map(|(_, rkey)| rkey.to_owned()))
            .collect();
        for versions in rows.chunk_by(|a, b| a.org_uri == b.org_uri) {
            let row = versions.last().expect("a chunk is never empty");
            let collection = row.org_uri.splitn(5, '/').nth(3).unwrap_or("").to_owned();
            if SKIPPED.contains(&collection.as_str())
                || std::env::var("KNOTCHECK_ONLY").is_ok_and(|only| only != collection)
            {
                continue;
            }
            *tally.checked.entry((collection, row.seeded)).or_default() += 1;
            if let Err(failure) = checker.check(&repo, &head, &labels, versions) {
                tally.failures.push((row.org_uri.clone(), row.seeded, failure));
            }
        }
    }
    Ok(tally)
}

fn run(db: &Path, out: &Path, scratch: &Path) -> anyhow::Result<()> {
    let dids: Vec<String> = open(db)?
        .prepare(
            "SELECT DISTINCT a.repo_did FROM repo_aliases a
             WHERE EXISTS (SELECT 1 FROM seedable s
                           WHERE s.org_uri >= 'at://' || a.repo_did || '/'
                             AND s.org_uri < 'at://' || a.repo_did || '0')
             ORDER BY 1",
        )?
        .query_map((), |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    let now = UnixSeconds::new(chrono::Utc::now().timestamp());
    let limit: usize = std::env::var("KNOTCHECK_LIMIT").ok().and_then(|v| v.parse().ok()).unwrap_or(usize::MAX);
    let shares: Vec<Vec<String>> = (0..WORKERS)
        .map(|n| dids.iter().skip(n).step_by(WORKERS).take(limit).cloned().collect())
        .collect();
    let results: Vec<anyhow::Result<(Tally, BTreeMap<String, usize>)>> = std::thread::scope(|scope| {
        let handles: Vec<_> = shares
            .iter()
            .enumerate()
            .map(|(n, dids)| {
                scope.spawn(move || {
                    let mut checker = Checker {
                        signer: K256Signer::from_slice(&[7; 32]).map_err(|_| anyhow::anyhow!("signer"))?,
                        scratch: scratch.join(format!("repos{n}")),
                        now,
                        serial: 0,
                        reencoded: BTreeMap::new(),
                        current: None,
                    };
                    let tally = work(db, dids, &mut checker)?;
                    if let Some((_, _, dir, _)) = checker.current.take() {
                        let _ = std::fs::remove_dir_all(dir);
                    }
                    eprintln!("{} worker {n} done", db.display());
                    Ok((tally, checker.reencoded))
                })
            })
            .collect();
        handles.into_iter().map(|handle| handle.join().expect("worker panicked")).collect()
    });

    let mut checked: BTreeMap<(String, bool), usize> = BTreeMap::new();
    let mut failed: BTreeMap<(String, &'static str), (usize, Vec<String>)> = BTreeMap::new();
    let mut reencoded: BTreeMap<String, usize> = BTreeMap::new();
    let mut no_manifest = 0;
    let mut tsv = std::io::BufWriter::new(std::fs::File::create(out)?);
    writeln!(tsv, "org_uri\tseeded\tcollection\treason\tdetail")?;
    for result in results {
        let (tally, counts) = result?;
        no_manifest += tally.no_manifest;
        for (key, count) in tally.checked {
            *checked.entry(key).or_default() += count;
        }
        for (key, count) in counts {
            *reencoded.entry(key).or_default() += count;
        }
        for (uri, seeded, failure) in tally.failures {
            writeln!(tsv, "{uri}\t{seeded}\t{}\t{}\t{}", failure.collection, failure.reason, failure.detail.replace(['\t', '\n'], " "))?;
            let slot = failed.entry((failure.collection, failure.reason)).or_default();
            slot.0 += 1;
            if slot.1.len() < 3 {
                slot.1.push(format!("{uri} [{}]", failure.detail.chars().take(160).collect::<String>()));
            }
        }
    }
    tsv.flush()?;

    println!("## {}", db.display());
    println!("repo accounts: {} (without a readable manifest, skipped: {no_manifest})", dids.len());
    println!("checked (collection, seeded): count");
    for ((collection, seeded), count) in &checked {
        println!("  {collection} seeded={seeded}: {count}");
    }
    println!("failing (collection, reason): count");
    for ((collection, reason), (count, examples)) in &failed {
        println!("  {collection} | {reason}: {count}");
        for example in examples {
            println!("      {example}");
        }
    }
    println!("info: putRecord of the unchanged record would store a different cid (knot2 re-encodes):");
    for (collection, count) in &reencoded {
        println!("  {collection}: {count}");
    }
    println!("details: {}", out.display());
    Ok(())
}

fn main() -> anyhow::Result<()> {
    let mut args = std::env::args().skip(1);
    let scratch = PathBuf::from(args.next().ok_or_else(|| anyhow::anyhow!("usage: sh_org_knot_check <scratch dir> <db>..."))?);
    std::fs::create_dir_all(&scratch)?;
    for db in args {
        let db = PathBuf::from(db);
        let stem = db.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        run(&db, &scratch.join(format!("{stem}-failures.tsv")), &scratch)?;
    }
    Ok(())
}
