use super::*;

impl Store {
    /// New accounts, and `done` ones phase 2 has given more work. Runs on a timer.
    pub fn discover(&mut self) -> anyhow::Result<()> {
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        tx.prepare_cached(
            "INSERT INTO accounts(did, kind, state)
             SELECT did,
                    CASE WHEN EXISTS (SELECT 1 FROM repo_aliases WHERE repo_did = did)
                         THEN 'repo' ELSE 'user' END,
                    'pending'
             FROM (
               SELECT DISTINCT substr(org_uri, 6, instr(substr(org_uri, 6), '/') - 1) AS did
               -- no slash means the uri names no record, so it names no author either
               FROM seedable WHERE instr(substr(org_uri, 6), '/') > 0
             ) WHERE true
             ON CONFLICT(did) DO NOTHING",
        )?
        .execute(())?;
        // not `failed`: that waits for a restart
        tx.prepare_cached(
            "UPDATE accounts SET state = 'pending', retry_after = 0
             WHERE state = 'done' AND (EXISTS (
               SELECT 1 FROM seedable s
                 WHERE s.org_uri >= 'at://' || accounts.did || '/'
                   AND s.org_uri <  'at://' || accounts.did || '0'
             ) OR EXISTS (
               SELECT 1 FROM blobs b
                 WHERE b.did = accounts.did AND b.seeded = 0 AND b.bytes IS NOT NULL
             ))",
        )?
        .execute(())?;
        tx.commit()?;
        Ok(())
    }

    /// Read, then compare-and-swap each row, so the scan never holds the write lock.
    pub fn claim_accounts(&self, kind: &str, limit: usize) -> anyhow::Result<Vec<Did>> {
        loop {
            let dids = self
                .conn
                .prepare_cached(
                    "SELECT did FROM accounts
                     WHERE kind = ?3 AND state = 'pending' AND retry_after <= ?1
                     ORDER BY retry_after LIMIT ?2",
                )?
                .query_map((now(), limit as i64, kind), |row| row.get::<_, String>(0))?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            if dids.is_empty() {
                return Ok(Vec::new());
            }

            let mut won = Vec::with_capacity(dids.len());
            for did in dids {
                let claimed = self
                    .conn
                    .prepare_cached(
                        "UPDATE accounts SET state = 'seeding' WHERE did = ?1 AND state = 'pending'",
                    )?
                    .execute((&did,))?;
                if claimed > 0 {
                    won.push(Did::new_owned(did)?);
                }
            }
            if !won.is_empty() {
                return Ok(won);
            }
        }
    }

    /// The did is a prefix range over `org_uri` so the index is used; `'0'` follows `'/'`.
    pub fn unseeded(&self, did: &Did, limit: usize) -> anyhow::Result<Vec<(i64, Migrated)>> {
        self.conn
            .prepare_cached(
                "SELECT id, org_uri, org_cid, org_record FROM seedable
                 WHERE org_uri >= 'at://' || ?1 || '/' AND org_uri < 'at://' || ?1 || '0'
                 ORDER BY org_uri, id LIMIT ?2",
            )?
            .query_map((did.as_str(), limit as i64), |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                ))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?
            .into_iter()
            .map(|(id, org_uri, org_cid, org_record)| {
                Ok((
                    id,
                    Migrated {
                        org_uri: AtUri::new_owned(org_uri)?,
                        org_cid: org_cid.parse()?,
                        org_record,
                    },
                ))
            })
            .collect()
    }

    /// `None` when the network deleted the repo
    pub fn manifest(&self, did: &Did) -> anyhow::Result<Option<String>> {
        Ok(self
            .conn
            .prepare_cached(
                "SELECT m.org_record FROM migrated m
                 JOIN migrated o ON o.id = (SELECT min(id) FROM migrated WHERE org_uri = m.org_uri)
                 JOIN records r ON r.sh_uri = o.sh_uri
                 WHERE m.org_uri = 'at://' || ?1 || '/org.tangled.repo.manifest/self'
                   AND r.state <> 'deleted'
                 ORDER BY m.id DESC LIMIT 1",
            )?
            .query_row((did.as_str(),), |row| row.get(0))
            .optional()?)
    }

    /// `unseeded()`, plus the sh record's author and `created_at`
    pub fn unseeded_authored(
        &self,
        did: &Did,
        limit: usize,
    ) -> anyhow::Result<Vec<(i64, Migrated, Option<String>, Option<String>)>> {
        self.conn
            .prepare_cached(
                "SELECT s.id, s.org_uri, s.org_cid, s.org_record, r.sh_did, r.created_at
                 FROM seedable s
                 JOIN migrated m ON m.id = s.id
                 LEFT JOIN records r ON r.sh_uri = m.sh_uri
                 WHERE s.org_uri >= 'at://' || ?1 || '/' AND s.org_uri < 'at://' || ?1 || '0'
                 ORDER BY s.org_uri, s.id LIMIT ?2",
            )?
            .query_map((did.as_str(), limit as i64), |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, Option<String>>(4)?,
                    row.get::<_, Option<String>>(5)?,
                ))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?
            .into_iter()
            .map(|(id, org_uri, org_cid, org_record, author, created_at)| {
                Ok((
                    id,
                    Migrated {
                        org_uri: AtUri::new_owned(org_uri)?,
                        org_cid: org_cid.parse()?,
                        org_record,
                    },
                    author,
                    created_at,
                ))
            })
            .collect()
    }

    /// cid, mime type, bytes, source
    pub fn unseeded_blob(
        &self,
        did: &Did,
    ) -> anyhow::Result<Option<(String, String, Option<Vec<u8>>, Option<String>)>> {
        Ok(self
            .conn
            .prepare_cached(
                "SELECT cid, mime_type, bytes, source FROM blobs
                 WHERE did = ?1 AND seeded = 0 LIMIT 1",
            )?
            .query_row((did.as_str(),), |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
            })
            .optional()?)
    }

    pub fn mark_blob_seeded(&self, did: &Did, cid: &str) -> anyhow::Result<()> {
        self.conn
            .prepare_cached("UPDATE blobs SET seeded = 1 WHERE did = ?1 AND cid = ?2")?
            .execute((did.as_str(), cid))?;
        Ok(())
    }

    /// Unguarded: `finish()` resets `seeded` when a body changes, so a rewritten row is
    /// seeded again.
    pub fn mark_seeded(&mut self, ids: &[i64]) -> anyhow::Result<()> {
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        for id in ids {
            tx.prepare_cached("UPDATE migrated SET seeded = 1 WHERE id = ?1")?
                .execute((id,))?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn finish_account(&self, did: &Did) -> anyhow::Result<()> {
        self.conn
            .prepare_cached(
                "UPDATE accounts SET state = 'done', retry_count = 0, retry_after = 0, note = NULL
                 WHERE did = ?1",
            )?
            .execute((did.as_str(),))?;
        Ok(())
    }

    pub fn defer_account(&self, did: &Did, note: &str) -> anyhow::Result<()> {
        self.conn
            .prepare_cached(
                "UPDATE accounts SET
                   retry_count = retry_count + 1,
                   retry_after = ?2 + ?3 * (1 << retry_count),
                   state       = CASE WHEN retry_count + 1 > ?4 THEN 'failed' ELSE 'pending' END,
                   note        = ?5
                 WHERE did = ?1",
            )?
            .execute((did.as_str(), now(), RETRY_BASE, MAX_RETRIES, note))?;
        Ok(())
    }
}
