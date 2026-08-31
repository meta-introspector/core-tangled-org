use super::*;

impl Store {
    pub fn record_body(&self, sh_uri: &AtUri) -> anyhow::Result<Option<(String, String)>> {
        Ok(self
            .conn
            .prepare_cached("SELECT state, sh_record FROM records WHERE sh_uri = ?1")?
            .query_row((sh_uri.as_str(),), |row| Ok((row.get(0)?, row.get(1)?)))
            .optional()?)
    }

    pub fn write(&mut self, batch: Vec<Op>) -> anyhow::Result<Written> {
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let mut written = Written::default();
        for op in batch {
            match op {
                Op::Put(Ingested {
                    record,
                    depends_on,
                    repo_dids,
                    repo,
                    state,
                }) => {
                    // a record arriving again is new work, whatever became of the last attempt
                    tx.prepare_cached(
                        "INSERT INTO records(seq, sh_did, sh_nsid, sh_rkey, sh_cid, sh_record, created_at, state, retry_count, retry_after, note)
                         VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 0, 0, ?9)
                         ON CONFLICT(sh_did, sh_nsid, sh_rkey) DO UPDATE SET
                           seq         = excluded.seq,
                           sh_cid      = excluded.sh_cid,
                           sh_record   = excluded.sh_record,
                           created_at  = excluded.created_at,
                           state       = excluded.state,
                           retry_count = 0,
                           retry_after = 0,
                           note        = excluded.note",
                    )?
                    .execute((
                        record.seq,
                        record.sh_did.as_str(),
                        record.sh_nsid.as_str(),
                        record.sh_rkey.as_str(),
                        record.sh_cid.as_ref().map(Cid::as_str),
                        &record.sh_record,
                        record.created_at.as_str(),
                        state.as_str(),
                        &record.note,
                    ))?;
                    let sh_uri = record.sh_uri();
                    tx.prepare_cached("DELETE FROM depends_on WHERE source_sh_uri = ?1")?
                        .execute((sh_uri.as_str(),))?;
                    for target in depends_on {
                        tx.prepare_cached(
                            "INSERT INTO depends_on(source_sh_uri, target_sh_uri) VALUES(?1, ?2)",
                        )?
                        .execute((sh_uri.as_str(), target.as_str()))?;
                    }
                    if let Some(repo) = repo {
                        tx.prepare_cached(
                            "INSERT INTO repo_aliases(sh_did, sh_rkey, repo_did) VALUES(?1, ?2, ?3)
                             ON CONFLICT(sh_did, sh_rkey) DO UPDATE SET
                               repo_did = excluded.repo_did",
                        )?
                        .execute((
                            repo.sh_did.as_str(),
                            repo.sh_rkey.as_str(),
                            repo.repo_did.as_str(),
                        ))?;
                    }
                    for did in repo_dids {
                        // DO NOTHING, not an upsert: a repo named again must keep the
                        // ticket numbers it has already handed out
                        tx.prepare_cached(
                            "INSERT INTO repos(did) VALUES(?1) ON CONFLICT(did) DO NOTHING",
                        )?
                        .execute((did.as_str(),))?;
                    }
                    written.puts += 1;
                }
                Op::Delete { sh_uri } => {
                    // a tombstone, not a removal: phase 3 must not seed it
                    written.deletes += tx
                        .prepare_cached(
                            "UPDATE records SET state = ?2, retry_after = 0 WHERE sh_uri = ?1",
                        )?
                        .execute((sh_uri.as_str(), State::Deleted.as_str()))?
                        as u64;
                }
                Op::Cursor(cursor) => written.cursor = Some(cursor),
            }
        }
        if let Some(cursor) = written.cursor {
            tx.prepare_cached(
                "INSERT INTO meta(key, value) VALUES('cursor', ?1)
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            )?
            .execute((cursor.to_string(),))?;
        }
        tx.commit()?;
        Ok(written)
    }

    pub fn pending(&self) -> anyhow::Result<Vec<(String, i64, String, i64)>> {
        Ok(self
            .conn
            .prepare(
                "SELECT sh_uri, seq, created_at, retry_after FROM records WHERE state = 'pending'",
            )?
            .query_map((), |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
            })?
            .collect::<rusqlite::Result<_>>()?)
    }

    pub fn terminal(&self) -> anyhow::Result<Vec<String>> {
        Ok(self
            .conn
            .prepare("SELECT sh_uri FROM records WHERE state NOT IN ('pending', 'failed')")?
            .query_map((), |row| row.get(0))?
            .collect::<rusqlite::Result<_>>()?)
    }

    pub fn edges(&self) -> anyhow::Result<Vec<(String, String)>> {
        Ok(self
            .conn
            .prepare("SELECT source_sh_uri, target_sh_uri FROM depends_on")?
            .query_map((), |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect::<rusqlite::Result<_>>()?)
    }

    /// `None` when re-ingested or settled since the scheduler handed it out
    pub fn load(&self, sh_uri: &str, seq: i64) -> anyhow::Result<Option<Record>> {
        let row = self
            .conn
            .prepare_cached(
                "SELECT sh_did, sh_nsid, sh_rkey, sh_cid, sh_record, created_at, note, org_uri FROM records
                 WHERE sh_uri = ?1 AND seq = ?2 AND state = 'pending'",
            )?
            .query_row((sh_uri, seq), |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, Option<String>>(3)?,
                    row.get::<_, String>(4)?,
                    row.get::<_, String>(5)?,
                    row.get::<_, Option<String>>(6)?,
                    row.get::<_, Option<String>>(7)?,
                ))
            })
            .optional()?;
        let Some((sh_did, sh_nsid, sh_rkey, sh_cid, sh_record, created_at, note, org_uri)) = row
        else {
            return Ok(None);
        };
        Ok(Some(Record {
            seq,
            sh_did: Did::new_owned(sh_did)?,
            sh_nsid: Nsid::new_owned(sh_nsid)?,
            sh_rkey: Rkey::new_owned(sh_rkey)?,
            sh_cid: sh_cid.map(|c| c.parse()).transpose()?,
            sh_record,
            created_at: created_at.parse()?,
            note,
            org_uri: org_uri.map(AtUri::new_owned).transpose()?,
        }))
    }

    /// Edge targets no record answers to.
    pub fn missing(&self, limit: usize) -> anyhow::Result<Vec<AtUri>> {
        self.conn
            .prepare_cached(
                "SELECT DISTINCT d.target_sh_uri FROM depends_on d
                 LEFT JOIN records r ON r.sh_uri = d.target_sh_uri
                 WHERE r.sh_uri IS NULL LIMIT ?1",
            )?
            .query_map((limit as i64,), |row| row.get::<_, String>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?
            .into_iter()
            .map(|uri| AtUri::new_owned(uri).map_err(Into::into))
            .collect()
    }

    /// DO NOTHING: a record phase 1 ingested a moment ago wins over the guess.
    pub fn tombstone(
        &self,
        did: &Did,
        nsid: &Nsid,
        rkey: &Rkey,
        created_at: &Datetime,
        note: &str,
    ) -> anyhow::Result<bool> {
        let written = self
            .conn
            .prepare_cached(
                "INSERT INTO records(seq, sh_did, sh_nsid, sh_rkey, sh_cid, sh_record, created_at, state, retry_count, retry_after, note)
                 VALUES(0, ?1, ?2, ?3, NULL, '', ?4, 'deleted', 0, 0, ?5)
                 ON CONFLICT(sh_did, sh_nsid, sh_rkey) DO NOTHING",
            )?
            .execute((
                did.as_str(),
                nsid.as_str(),
                rkey.as_str(),
                created_at.as_str(),
                note,
            ))?;
        Ok(written > 0)
    }

    pub fn migrated(&self, sh_uri: &AtUri) -> anyhow::Result<MigrateState> {
        let sh_nsid = sh_uri.collection().expect("sh_uri has collection");
        let sh_rkey = sh_uri.rkey().expect("sh_uri has rkey");
        let row = self
            .conn
            .prepare_cached(
                "SELECT r.state, m.org_uri, m.org_cid, m.org_record FROM records r
                 LEFT JOIN migrated m
                   ON m.id = (SELECT max(id) FROM migrated WHERE org_uri = r.org_uri)
                 WHERE r.sh_did = ?1 AND r.sh_nsid = ?2 AND r.sh_rkey = ?3",
            )?
            .query_row(
                (
                    sh_uri.authority().as_str(),
                    sh_nsid.as_str(),
                    sh_rkey.as_str(),
                ),
                |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, Option<String>>(1)?,
                        row.get::<_, Option<String>>(2)?,
                        row.get::<_, Option<String>>(3)?,
                    ))
                },
            )
            .optional()?;
        let Some((state, org_uri, org_cid, org_record)) = row else {
            return Ok(MigrateState::Missing);
        };

        match state.as_str() {
            "deleted" | "malformed" | "skipped" => return Ok(MigrateState::Deleted),
            "noop" | "blocklisted" | "unauthorized" => return Ok(MigrateState::Ignored),
            _ => {}
        }

        let (Some(org_uri), Some(org_cid), Some(org_record)) = (org_uri, org_cid, org_record) else {
            return Ok(MigrateState::Pending);
        };

        Ok(MigrateState::Ready(Migrated {
            org_uri: AtUri::new_owned(org_uri)?,
            org_cid: org_cid.parse()?,
            org_record,
        }))
    }

    pub fn latest(&self, org_uri: &AtUri) -> anyhow::Result<Option<Migrated>> {
        let row = self
            .conn
            .prepare_cached(
                "SELECT org_cid, org_record FROM migrated WHERE org_uri = ?1
                 ORDER BY id DESC LIMIT 1",
            )?
            .query_row((org_uri.as_str(),), |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })
            .optional()?;
        row.map(|(org_cid, org_record)| {
            Ok(Migrated {
                org_uri: org_uri.clone(),
                org_cid: org_cid.parse()?,
                org_record,
            })
        })
        .transpose()
    }

    /// Whether this action, or one on the same ticket made after it, already made a version of
    /// `org_uri`.
    pub fn applied_since(&self, org_uri: &AtUri, record: &Record) -> anyhow::Result<bool> {
        Ok(self
            .conn
            .prepare_cached(
                "SELECT EXISTS(
                   SELECT 1 FROM migrated m JOIN records r ON r.sh_uri = m.sh_uri
                   WHERE m.org_uri = ?1
                     AND r.sh_nsid IN ('sh.tangled.repo.issue.state', 'sh.tangled.repo.pull.status',
                                       'sh.tangled.label.op')
                     AND (r.created_at, r.sh_uri) >= (?2, ?3)
                 )",
            )?
            .query_row(
                (
                    org_uri.as_str(),
                    record.created_at.as_str(),
                    record.sh_uri().as_str(),
                ),
                |row| row.get(0),
            )?)
    }

    /// `labels` of the current `sh.tangled.repo` record of `repo_did`, or of every record
    /// claiming it when the current one is unknown
    pub fn repo_labels(&self, repo_did: &Did) -> anyhow::Result<Vec<String>> {
        let current = crate::facts::current_repo(repo_did);
        let bodies = self
            .conn
            .prepare_cached(
                "SELECT r.sh_uri, r.sh_record FROM repo_aliases a
                 JOIN records r ON r.sh_uri = a.sh_uri
                 WHERE a.repo_did = ?1",
            )?
            .query_map((repo_did.as_str(),), |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(bodies
            .iter()
            .filter(|(sh_uri, _)| {
                current
                    .as_ref()
                    .is_none_or(|current| current.as_str() == sh_uri)
            })
            .filter_map(|(_, body)| serde_json::from_str::<serde_json::Value>(body).ok())
            .filter_map(|body| body.get("labels").and_then(|l| l.as_array()).cloned())
            .flatten()
            .filter_map(|label| label.as_str().map(str::to_owned))
            .collect())
    }

    /// Never lowers a counter.
    pub fn raise_ticket_ids(&mut self, ids: &[(String, i64)]) -> anyhow::Result<usize> {
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let mut raised = 0;
        for (did, next) in ids {
            raised += tx
                .prepare_cached(
                    "UPDATE repos SET next_ticket_id = ?2 WHERE did = ?1 AND next_ticket_id < ?2",
                )?
                .execute((did, next))?;
        }
        tx.commit()?;
        Ok(raised)
    }

    pub fn next_ticket_id(&self, repo: &Did) -> anyhow::Result<Option<i64>> {
        Ok(self
            .conn
            .prepare_cached(
                "UPDATE repos SET next_ticket_id = next_ticket_id + 1 WHERE did = ?1
                 RETURNING next_ticket_id - 1",
            )?
            .query_row((repo.as_str(),), |row| row.get(0))
            .optional()?)
    }

    /// Whether `author` holds a live `sh.tangled.repo.collaborator` record for `repo_did`
    /// written by `owner`.
    pub fn is_collaborator(&self, author: &Did, repo_did: &Did, owner: &Did) -> anyhow::Result<bool> {
        Ok(self
            .conn
            .prepare_cached(
                "SELECT EXISTS(
                   SELECT 1 FROM records
                   WHERE sh_did = ?3 AND sh_nsid = 'sh.tangled.repo.collaborator'
                     AND state NOT IN ('deleted', 'malformed')
                     AND json_extract(sh_record, '$.subject') = ?1
                     AND (json_extract(sh_record, '$.repoDid') = ?2
                       OR json_extract(sh_record, '$.repo') = ?2
                       OR json_extract(sh_record, '$.repo') IN
                            (SELECT sh_uri FROM repo_aliases WHERE repo_did = ?2)))",
            )?
            .query_row((author.as_str(), repo_did.as_str(), owner.as_str()), |row| row.get(0))?)
    }

    pub fn repo_did(&self, sh_uri: &AtUri) -> anyhow::Result<Option<Did>> {
        let did = self
            .conn
            .prepare_cached("SELECT repo_did FROM repo_aliases WHERE sh_uri = ?1")?
            .query_row((sh_uri.as_str(),), |row| row.get::<_, String>(0))
            .optional()?;
        Ok(did.map(Did::new_owned).transpose()?)
    }

    /// repo DIDs of `owner`'s live repo records named `lowercase_name`, oldest first
    pub fn name_claims(&self, owner: &Did, lowercase_name: &str) -> anyhow::Result<Vec<Did>> {
        self.conn
            .prepare_cached(
                "SELECT a.repo_did
                 FROM records r
                 JOIN repo_aliases a ON a.sh_did = r.sh_did AND a.sh_rkey = r.sh_rkey
                 WHERE r.sh_did = ?1 AND r.sh_nsid = 'sh.tangled.repo'
                   AND r.state NOT IN ('deleted', 'malformed', 'skipped')
                   AND lower(coalesce(json_extract(r.sh_record, '$.name'), r.sh_rkey)) = ?2
                 ORDER BY r.created_at, a.repo_did",
            )?
            .query_map((owner.as_str(), lowercase_name), |row| {
                row.get::<_, String>(0)
            })?
            .map(|did| Ok(Did::new_owned(did?)?))
            .collect()
    }

    /// `migrated`, or `noop` when it produced nothing. False when the seq guard missed:
    /// phase 1 re-ingested the record meanwhile.
    pub fn finish(&mut self, record: &Record, out: Migration) -> anyhow::Result<bool> {
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let claimed = tx
            .prepare_cached(
                "UPDATE records SET state = ?5, org_uri = ?6, note = ?7
                 WHERE sh_did = ?1 AND sh_nsid = ?2 AND sh_rkey = ?3 AND seq = ?4",
            )?
            .execute((
                record.sh_did.as_str(),
                record.sh_nsid.as_str(),
                record.sh_rkey.as_str(),
                record.seq,
                if out.org_uri.is_some() {
                    State::Migrated
                } else {
                    State::Noop
                }
                .as_str(),
                out.org_uri.as_ref().map(AtUri::as_str),
                &out.noop,
            ))?;
        if claimed == 0 {
            return Ok(false);
        }
        let sh_uri = record.sh_uri();
        for m in &out.org_records {
            let params = (
                sh_uri.as_str(),
                m.org_uri.as_str(),
                m.org_cid.as_str(),
                &m.org_record,
            );
            let versioned = m
                .org_uri
                .collection()
                .is_some_and(|nsid| nsid.as_str() == <org_tangled::track::ticket::Ticket>::NSID);
            if versioned {
                // a version identical to the latest one adds nothing
                tx.prepare_cached(
                    "INSERT INTO migrated(sh_uri, org_uri, org_cid, org_record)
                     SELECT ?1, ?2, ?3, ?4
                     WHERE ?3 IS NOT (SELECT org_cid FROM migrated WHERE org_uri = ?2
                                      ORDER BY id DESC LIMIT 1)",
                )?
                .execute(params)?;
                continue;
            }
            // a changed body has to be seeded again
            let updated = tx
                .prepare_cached(
                    "UPDATE migrated SET
                       sh_uri     = ?1,
                       org_cid    = ?3,
                       org_record = ?4,
                       seeded     = seeded AND org_cid = ?3
                     WHERE org_uri = ?2",
                )?
                .execute(params)?;
            if updated == 0 {
                tx.prepare_cached(
                    "INSERT INTO migrated(sh_uri, org_uri, org_cid, org_record)
                     VALUES(?1, ?2, ?3, ?4)",
                )?
                .execute(params)?;
            }
        }
        for copy in &out.blobs {
            tx.prepare_cached(
                "INSERT INTO blobs(did, cid, mime_type, size, source, bytes)
                 VALUES(?1, ?2, ?3, ?4, ?5, ?6)
                 ON CONFLICT(did, cid) DO NOTHING",
            )?
            .execute((
                copy.did.as_str(),
                copy.blob.cid().as_str(),
                copy.blob.mime_type.as_str(),
                copy.blob.size as i64,
                copy.source.as_ref().map(Did::as_str),
                copy.bytes.as_deref(),
            ))?;
        }
        tx.commit()?;
        Ok(true)
    }

    /// `None` when the seq guard missed, else the next attempt's time, or `None` once it went
    /// to `failed`.
    pub fn defer(&self, record: &Record, note: &str) -> anyhow::Result<Option<Option<i64>>> {
        Ok(self
            .conn
            .prepare_cached(
                "UPDATE records SET
                   retry_count = retry_count + 1,
                   retry_after = ?5 + ?6 * (1 << retry_count),
                   state       = CASE WHEN retry_count + 1 > ?7 THEN ?9 ELSE 'pending' END,
                   note        = ?8
                 WHERE sh_did = ?1 AND sh_nsid = ?2 AND sh_rkey = ?3 AND seq = ?4
                 RETURNING CASE WHEN state = 'pending' THEN retry_after END",
            )?
            .query_row(
                (
                    record.sh_did.as_str(),
                    record.sh_nsid.as_str(),
                    record.sh_rkey.as_str(),
                    record.seq,
                    now(),
                    RETRY_BASE,
                    MAX_RETRIES,
                    note,
                    State::Failed.as_str(),
                ),
                |row| row.get(0),
            )
            .optional()?)
    }

    /// False when the seq guard missed.
    pub fn mark(&self, record: &Record, state: State, note: &str) -> anyhow::Result<bool> {
        let marked = self
            .conn
            .prepare_cached(
                "UPDATE records SET state = ?5, note = ?6
                 WHERE sh_did = ?1 AND sh_nsid = ?2 AND sh_rkey = ?3 AND seq = ?4",
            )?
            .execute((
                record.sh_did.as_str(),
                record.sh_nsid.as_str(),
                record.sh_rkey.as_str(),
                record.seq,
                state.as_str(),
                note,
            ))?;
        Ok(marked > 0)
    }
}
