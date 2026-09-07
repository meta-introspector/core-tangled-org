
use parking_lot::Mutex;

use chrono::format::SecondsFormat;
use chrono::{DateTime, Duration, Utc};
use worker::*;

pub const CLAIM_COOLDOWN_DAYS: i64 = 30;

pub fn utc_now_rfc3339() -> String {
    Utc::now().to_rfc3339_opts(SecondsFormat::Secs, true)
}

pub fn is_permanent_domain(domain: &str) -> bool {
    domain.ends_with(".tngl.sh")
}

pub fn validate_domain(domain: &str, allowed_tlds: &[&str]) -> bool {
    for tld in allowed_tlds {
                        let Some(label) = domain.strip_suffix(tld) else {
            continue;
        };
        let Some(label) = label.strip_suffix('.') else {
            continue;
        };
        if label.is_empty() || label.len() > 63 || label.contains('.') {
            continue;
        }
        let bytes = label.as_bytes();
        if bytes[0] == b'-' || bytes[bytes.len() - 1] == b'-' {
            continue;
        }
        if bytes
            .iter()
            .all(|&b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        {
            return true;
        }
    }
    false
}

#[derive(Clone, Debug, PartialEq)]
pub struct ClaimRow {
    pub did: String,
    pub domain: String,
        pub deleted: Option<String>,
}

#[derive(Debug, PartialEq, Clone)]
pub enum ClaimError {
    DomainTaken,
    DomainCooldown,
    AlreadyClaimed,
    InvalidSubdomain,
    DomainPermanent,
    Store(String),
}

impl std::fmt::Display for ClaimError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:?}", self)
    }
}

#[derive(Default)]
struct MemState {
    claims: Vec<MemClaim>,
}

#[derive(Clone)]
struct MemClaim {
    did: String,
    domain: String,
    deleted: Option<String>,
}

enum StoreInner {
    D1(D1Database),
    Mem(Mutex<MemState>),
}

pub struct SitesStore {
    inner: StoreInner,
}

impl SitesStore {
    pub fn d1(db: D1Database) -> Self {
        Self {
            inner: StoreInner::D1(db),
        }
    }

    pub fn mem() -> Self {
        Self {
            inner: StoreInner::Mem(Mutex::new(MemState::default())),
        }
    }

    pub fn d1_db(&self) -> Result<&D1Database, String> {
        match &self.inner {
            StoreInner::D1(db) => Ok(db),
            StoreInner::Mem(_) => Err("in-memory store has no D1 database".into()),
        }
    }

    pub async fn select_claim_by_domain(&self, domain: &str) -> Result<Option<ClaimRow>, String> {
        match &self.inner {
            StoreInner::D1(db) => {
                #[derive(serde::Deserialize)]
                struct Row {
                    did: String,
                    domain: String,
                    deleted: Option<String>,
                }
                let stmt = db
                    .prepare("SELECT did, domain, deleted FROM domain_claims WHERE domain = ?")
                    .bind_refs(&[D1Type::Text(domain)])
                    .map_err(|e| e.to_string())?;
                Ok(stmt
                    .first::<Row>(None)
                    .await
                    .map_err(|e| e.to_string())?
                    .map(|r| ClaimRow {
                        did: r.did,
                        domain: r.domain,
                        deleted: r.deleted,
                    }))
            }
            StoreInner::Mem(mem) => Ok(mem
                .lock()
                .claims
                .iter()
                .find(|c| c.domain == domain)
                .map(|c| ClaimRow {
                    did: c.did.clone(),
                    domain: c.domain.clone(),
                    deleted: c.deleted.clone(),
                })),
        }
    }

    pub async fn select_claim_by_did(&self, did: &str) -> Result<Option<ClaimRow>, String> {
        match &self.inner {
            StoreInner::D1(db) => {
                #[derive(serde::Deserialize)]
                struct Row {
                    did: String,
                    domain: String,
                    deleted: Option<String>,
                }
                let stmt = db
                    .prepare("SELECT did, domain, deleted FROM domain_claims WHERE did = ?")
                    .bind_refs(&[D1Type::Text(did)])
                    .map_err(|e| e.to_string())?;
                Ok(stmt
                    .first::<Row>(None)
                    .await
                    .map_err(|e| e.to_string())?
                    .map(|r| ClaimRow {
                        did: r.did,
                        domain: r.domain,
                        deleted: r.deleted,
                    }))
            }
            StoreInner::Mem(mem) => Ok(mem
                .lock()
                .claims
                .iter()
                .find(|c| c.did == did)
                .map(|c| ClaimRow {
                    did: c.did.clone(),
                    domain: c.domain.clone(),
                    deleted: c.deleted.clone(),
                })),
        }
    }

    pub async fn insert_claim(&self, did: &str, domain: &str) -> Result<(), String> {
        match &self.inner {
            StoreInner::D1(db) => {
                db.prepare("INSERT INTO domain_claims (did, domain) VALUES (?, ?)")
                    .bind_refs(&[D1Type::Text(did), D1Type::Text(domain)])
                    .map_err(|e| e.to_string())?
                    .run()
                    .await
                    .map_err(|e| e.to_string())?;
                Ok(())
            }
            StoreInner::Mem(mem) => {
                let mut mem = mem.lock();
                if mem
                    .claims
                    .iter()
                    .any(|c| c.did == did || c.domain == domain)
                {
                    return Err("UNIQUE constraint failed: domain_claims (did, domain)".to_string());
                }
                mem.claims.push(MemClaim {
                    did: did.into(),
                    domain: domain.into(),
                    deleted: None,
                });
                Ok(())
            }
        }
    }

    pub async fn undelete_claim(&self, did: &str, domain: &str) -> Result<(), String> {
        match &self.inner {
            StoreInner::D1(db) => {
                db.prepare(
                    "UPDATE domain_claims SET deleted = NULL WHERE did = ? AND domain = ?",
                )
                .bind_refs(&[D1Type::Text(did), D1Type::Text(domain)])
                .map_err(|e| e.to_string())?
                .run()
                .await
                .map_err(|e| e.to_string())?;
                Ok(())
            }
            StoreInner::Mem(mem) => {
                let mut mem = mem.lock();
                if let Some(c) = mem.claims.iter_mut().find(|c| c.did == did && c.domain == domain)
                {
                    c.deleted = None;
                }
                Ok(())
            }
        }
    }

    pub async fn delete_claim_by_domain(&self, domain: &str) -> Result<(), String> {
        match &self.inner {
            StoreInner::D1(db) => {
                db.prepare("DELETE FROM domain_claims WHERE domain = ?")
                    .bind_refs(&[D1Type::Text(domain)])
                    .map_err(|e| e.to_string())?
                    .run()
                    .await
                    .map_err(|e| e.to_string())?;
                Ok(())
            }
            StoreInner::Mem(mem) => {
                let mut mem = mem.lock();
                mem.claims.retain(|c| c.domain != domain);
                Ok(())
            }
        }
    }

    pub async fn switch_claim(&self, did: &str, domain: &str) -> Result<(), String> {
        match &self.inner {
            StoreInner::D1(db) => {
                db.prepare(
                    "UPDATE domain_claims SET domain = ?, deleted = NULL WHERE did = ?",
                )
                .bind_refs(&[D1Type::Text(domain), D1Type::Text(did)])
                .map_err(|e| e.to_string())?
                .run()
                .await
                .map_err(|e| e.to_string())?;
                Ok(())
            }
            StoreInner::Mem(mem) => {
                let mut mem = mem.lock();
                if let Some(c) = mem.claims.iter_mut().find(|c| c.did == did) {
                    c.domain = domain.into();
                    c.deleted = None;
                }
                Ok(())
            }
        }
    }

        pub async fn mark_domain_released(
        &self,
        did: &str,
        domain: &str,
        deleted: &str,
    ) -> Result<u64, String> {
        match &self.inner {
            StoreInner::D1(db) => {
                let result = db
                    .prepare(
                        "UPDATE domain_claims SET deleted = ? \
                         WHERE did = ? AND domain = ? AND deleted IS NULL",
                    )
                    .bind_refs(&[D1Type::Text(deleted), D1Type::Text(did), D1Type::Text(domain)])
                    .map_err(|e| e.to_string())?
                    .run()
                    .await
                    .map_err(|e| e.to_string())?;
                Ok(result
                    .meta()
                    .map_err(|e| e.to_string())?
                    .and_then(|m| m.changes)
                    .unwrap_or(0) as u64)
            }
            StoreInner::Mem(mem) => {
                let mut mem = mem.lock();
                let Some(c) = mem
                    .claims
                    .iter_mut()
                    .find(|c| c.did == did && c.domain == domain && c.deleted.is_none())
                else {
                    return Ok(0);
                };
                c.deleted = Some(deleted.into());
                Ok(1)
            }
        }
    }

        pub async fn active_domain_for_did(&self, did: &str) -> Result<Option<String>, String> {
        match &self.inner {
            StoreInner::D1(db) => {
                let stmt = db
                    .prepare("SELECT domain FROM domain_claims WHERE did = ? AND deleted IS NULL")
                    .bind_refs(&[D1Type::Text(did)])
                    .map_err(|e| e.to_string())?;
                Ok(stmt
                    .first::<String>(Some("domain"))
                    .await
                    .map_err(|e| e.to_string())?)
            }
            StoreInner::Mem(mem) => Ok(mem
                .lock()
                .claims
                .iter()
                .find(|c| c.did == did && c.deleted.is_none())
                .map(|c| c.domain.clone())),
        }
    }
}

fn parse_deleted(deleted: &str) -> Result<DateTime<Utc>, ClaimError> {
    DateTime::parse_from_rfc3339(deleted)
        .map(|dt| dt.with_timezone(&Utc))
        .map_err(|_| ClaimError::Store(format!("unparseable deleted timestamp {:?}", deleted)))
}

pub async fn claim(
    store: &SitesStore,
    now: DateTime<Utc>,
    did: &str,
    domain: &str,
    allowed_tlds: &[&str],
) -> Result<(), ClaimError> {
    if !validate_domain(domain, allowed_tlds) {
        return Err(ClaimError::InvalidSubdomain);
    }

    for _ in 0..2 {
        match claim_once(store, now, did, domain).await {
            Err(ClaimError::Store(_)) => continue,
            other => return other,
        }
    }

        if let Some(row) = store
        .select_claim_by_domain(domain)
        .await
        .map_err(ClaimError::Store)?
    {
        if row.did == did && row.deleted.is_none() {
            return Ok(());
        }
        if row.deleted.is_none() {
            return Err(ClaimError::DomainTaken);
        }
    }
    Err(ClaimError::Store(
        "claim could not be settled: concurrent changes".to_string(),
    ))
}

async fn claim_once(
    store: &SitesStore,
    now: DateTime<Utc>,
    did: &str,
    domain: &str,
) -> Result<(), ClaimError> {
    let cooldown = Duration::days(CLAIM_COOLDOWN_DAYS);

    if let Some(domain_row) = store
        .select_claim_by_domain(domain)
        .await
        .map_err(ClaimError::Store)?
    {
        if domain_row.did == did {
            match &domain_row.deleted {
                None => return Ok(()),
                Some(deleted) => {
                    if now.signed_duration_since(parse_deleted(deleted)?) < cooldown {
                        return Err(ClaimError::DomainCooldown);
                    }
                    store
                        .undelete_claim(did, domain)
                        .await
                        .map_err(ClaimError::Store)?;
                    return Ok(());
                }
            }
        }
        match &domain_row.deleted {
            None => return Err(ClaimError::DomainTaken),
            Some(deleted) => {
                if now.signed_duration_since(parse_deleted(deleted)?) < cooldown {
                    return Err(ClaimError::DomainCooldown);
                }
                store
                    .delete_claim_by_domain(domain)
                    .await
                    .map_err(ClaimError::Store)?;
            }
        }
    }

    if let Some(did_row) = store.select_claim_by_did(did).await.map_err(ClaimError::Store)? {
        if did_row.deleted.is_none() {
            return Err(ClaimError::AlreadyClaimed);
        }
        store
            .switch_claim(did, domain)
            .await
            .map_err(ClaimError::Store)?;
    } else {
        store.insert_claim(did, domain).await.map_err(ClaimError::Store)?;
    }
    Ok(())
}

pub async fn release(
    store: &SitesStore,
    now: DateTime<Utc>,
    did: &str,
    domain: &str,
) -> Result<bool, ClaimError> {
    if is_permanent_domain(domain) {
        return Err(ClaimError::DomainPermanent);
    }
    let deleted = now.to_rfc3339_opts(SecondsFormat::Secs, true);
    let changes = store
        .mark_domain_released(did, domain, &deleted)
        .await
        .map_err(ClaimError::Store)?;
    Ok(changes > 0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    const TLDS: &[&str] = &["tngl.io", "tngl.sh"];

    fn t(y: i32, mo: u32, d: u32) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(y, mo, d, 0, 0, 0).unwrap()
    }

    #[tokio::test]
    async fn claim_then_get_returns_the_domain() {
        let store = SitesStore::mem();
        claim(&store, t(2026, 1, 1), "did:alice", "alice.tngl.io", TLDS)
            .await
            .unwrap();
        let row = store.select_claim_by_did("did:alice").await.unwrap().unwrap();
        assert_eq!(row.domain, "alice.tngl.io");
        assert_eq!(row.deleted, None);
        assert_eq!(
            store.active_domain_for_did("did:alice").await.unwrap().as_deref(),
            Some("alice.tngl.io")
        );
    }

    #[tokio::test]
    async fn same_did_same_domain_reclaim_is_an_idempotent_noop() {
        let store = SitesStore::mem();
        claim(&store, t(2026, 1, 1), "did:alice", "alice.tngl.io", TLDS)
            .await
            .unwrap();
        claim(&store, t(2026, 1, 2), "did:alice", "alice.tngl.io", TLDS)
            .await
            .unwrap();
        let row = store.select_claim_by_did("did:alice").await.unwrap().unwrap();
        assert_eq!(row.domain, "alice.tngl.io");
        assert_eq!(row.deleted, None);
    }

    #[tokio::test]
    async fn same_did_different_domain_is_already_claimed() {
        let store = SitesStore::mem();
        claim(&store, t(2026, 1, 1), "did:alice", "alice.tngl.io", TLDS)
            .await
            .unwrap();
        let err = claim(&store, t(2026, 1, 2), "did:alice", "blog.tngl.io", TLDS)
            .await
            .unwrap_err();
        assert_eq!(err, ClaimError::AlreadyClaimed);
    }

    #[tokio::test]
    async fn other_did_claiming_taken_domain_is_domain_taken() {
        let store = SitesStore::mem();
        claim(&store, t(2026, 1, 1), "did:alice", "alice.tngl.io", TLDS)
            .await
            .unwrap();
        let err = claim(&store, t(2026, 1, 2), "did:bob", "alice.tngl.io", TLDS)
            .await
            .unwrap_err();
        assert_eq!(err, ClaimError::DomainTaken);
    }

    #[tokio::test]
    async fn release_then_reclaim_within_30_days_is_cooldown() {
        let store = SitesStore::mem();
        claim(&store, t(2026, 1, 1), "did:alice", "alice.tngl.io", TLDS)
            .await
            .unwrap();
        assert!(release(&store, t(2026, 1, 1), "did:alice", "alice.tngl.io")
            .await
            .unwrap());
                let err = claim(&store, t(2026, 1, 11), "did:alice", "alice.tngl.io", TLDS)
            .await
            .unwrap_err();
        assert_eq!(err, ClaimError::DomainCooldown);
    }

    #[tokio::test]
    async fn release_then_claim_a_different_domain_switches_the_did() {
        let store = SitesStore::mem();
        claim(&store, t(2026, 1, 1), "did:alice", "alice.tngl.io", TLDS)
            .await
            .unwrap();
        assert!(release(&store, t(2026, 1, 1), "did:alice", "alice.tngl.io")
            .await
            .unwrap());
        claim(&store, t(2026, 1, 3), "did:alice", "blog.tngl.io", TLDS)
            .await
            .unwrap();
        let row = store.select_claim_by_did("did:alice").await.unwrap().unwrap();
        assert_eq!(row.domain, "blog.tngl.io");
        assert_eq!(row.deleted, None);
    }

    #[tokio::test]
    async fn released_domain_can_be_reclaimed_after_cooldown() {
        let store = SitesStore::mem();
        claim(&store, t(2026, 1, 1), "did:alice", "alice.tngl.io", TLDS)
            .await
            .unwrap();
        assert!(release(&store, t(2026, 1, 1), "did:alice", "alice.tngl.io")
            .await
            .unwrap());
                claim(&store, t(2026, 2, 1), "did:bob", "alice.tngl.io", TLDS)
            .await
            .unwrap();
        let row = store.select_claim_by_domain("alice.tngl.io").await.unwrap().unwrap();
        assert_eq!(row.did, "did:bob");
        assert_eq!(row.deleted, None);
    }

    #[tokio::test]
    async fn tngl_sh_release_is_permanent() {
        let store = SitesStore::mem();
        claim(&store, t(2026, 1, 1), "did:alice", "alice.tngl.sh", TLDS)
            .await
            .unwrap();
        let err = release(&store, t(2026, 1, 1), "did:alice", "alice.tngl.sh")
            .await
            .unwrap_err();
        assert_eq!(err, ClaimError::DomainPermanent);
                let row = store.select_claim_by_did("did:alice").await.unwrap().unwrap();
        assert_eq!(row.deleted, None);
    }

    #[tokio::test]
    async fn invalid_tld_is_invalid_subdomain() {
        let store = SitesStore::mem();
        let err = claim(&store, t(2026, 1, 1), "did:alice", "alice.example.com", TLDS)
            .await
            .unwrap_err();
        assert_eq!(err, ClaimError::InvalidSubdomain);
    }

    #[tokio::test]
    async fn badly_formed_labels_are_invalid_subdomain() {
        let store = SitesStore::mem();
        for bad in [
            "-alice.tngl.io",
            "alice-.tngl.io",
            "ALICE.tngl.io",
            ".tngl.io",
            "a b.tngl.io",
        ] {
            let err = claim(&store, t(2026, 1, 1), "did:alice", bad, TLDS)
                .await
                .unwrap_err();
            assert_eq!(err, ClaimError::InvalidSubdomain, "domain {:?}", bad);
        }
    }

    #[tokio::test]
    async fn release_missing_claim_is_not_found() {
        let store = SitesStore::mem();
        assert!(
            !release(&store, t(2026, 1, 1), "did:alice", "nobody.tngl.io")
                .await
                .unwrap()
        );
    }
}