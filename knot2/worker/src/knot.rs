use knot_types::{ObjectFormat, OwnerDid, RepoDid, RepoRkey};
use knot_wire::query::RepoArg;
use knot_wire::reads as wire_reads;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use worker::{Env, Method, Request, RequestInit, Stub};

use crate::artifacts::Artifacts;
use crate::error::KnotError;
use crate::git::{RefSnapshot, Repo};
use crate::odb::Odb;
use crate::remote::Remote;
use crate::source::{PackSource, cached_objects};
use crate::state::{Hosted, PendingPlc};

pub type KnotRepo = Repo<PackSource>;

pub struct Config {
    pub hostname: String,
    pub service_url: String,
    pub admins: Vec<String>,
    pub plc_url: String,
    pub open_admission: bool,
    pub object_format: ObjectFormat,
}

impl Config {
    fn from_env(env: &Env) -> Self {
        let var = |name: &str| env.var(name).map(|var| var.to_string()).ok();
        let hostname = var("KNOT_HOSTNAME").unwrap_or_else(|| "localhost".to_string());
        let service_url = var("KNOT_SERVICE_URL")
            .unwrap_or_else(|| format!("https://{hostname}"))
            .trim_end_matches('/')
            .to_string();
        Self {
            hostname,
            service_url,
            admins: var("KNOT_ADMINS")
                .unwrap_or_default()
                .split(',')
                .map(str::trim)
                .filter(|did| !did.is_empty())
                .map(str::to_string)
                .collect(),
            plc_url: var("KNOT_PLC_URL").unwrap_or_else(|| "https://plc.directory".to_string()),
            open_admission: var("KNOT_OPEN_ADMISSION").as_deref() == Some("true"),
            object_format: match var("KNOT_OBJECT_FORMAT").as_deref() {
                Some("sha256") => ObjectFormat::SHA256,
                _ => ObjectFormat::SHA1,
            },
        }
    }

    pub fn knot_did(&self) -> String {
        format!("did:web:{}", self.hostname)
    }

    pub fn format_name(&self) -> &'static str {
        match self.object_format.kind() {
            gix_hash::Kind::Sha256 => "sha256",
            _ => "sha1",
        }
    }
}

pub struct Knot {
    pub env: Env,
    pub config: Config,
}

#[derive(Deserialize)]
struct Created {
    created: i64,
}

impl Knot {
    pub fn new(env: Env) -> Self {
        let config = Config::from_env(&env);
        Self { env, config }
    }

    fn state(&self) -> Result<Stub, KnotError> {
        Ok(self.env.durable_object("KNOT_STATE")?.get_by_name("knot")?)
    }

    async fn call<T: DeserializeOwned>(
        &self,
        method: Method,
        path: &str,
        body: Option<serde_json::Value>,
    ) -> Result<T, KnotError> {
        let mut init = RequestInit::new();
        init.with_method(method);
        if let Some(body) = body {
            init.with_body(Some(body.to_string().into()));
        }
        let request = Request::new_with_init(&format!("https://knot-state{path}"), &init)?;
        let mut response = self.state()?.fetch_with_request(request).await?;
        match response.status_code() {
            200..=299 => {
                let text = response.text().await?;
                match text.is_empty() {
                    true => Ok(serde_json::from_str("null")
                        .map_err(|error| KnotError::internal(error.to_string()))?),
                    false => serde_json::from_str(&text)
                        .map_err(|error| KnotError::internal(error.to_string())),
                }
            }
            409 => Err(KnotError::Wire(knot_wire::WireError::conflict(
                response.text().await.unwrap_or_default(),
            ))),
            status => Err(KnotError::internal(format!(
                "knot state answered HTTP {status}"
            ))),
        }
    }

    fn encode(value: &str) -> String {
        url::form_urlencoded::byte_serialize(value.as_bytes()).collect()
    }

    pub async fn registry_entry(&self, did: &RepoDid) -> Result<Option<RegistryEntry>, KnotError> {
        let hosted: Option<Hosted> = self
            .call(
                Method::Get,
                &format!("/repos/get?did={}", Self::encode(did.as_str())),
                None,
            )
            .await?;
        hosted.map(RegistryEntry::try_from).transpose()
    }

    pub async fn hosted(&self, did: &RepoDid) -> Result<Option<Hosted>, KnotError> {
        self.call(
            Method::Get,
            &format!("/repos/get?did={}", Self::encode(did.as_str())),
            None,
        )
        .await
    }

    pub async fn hosted_by_owner(&self, owner: &str, rkey: &str) -> Result<Option<Hosted>, KnotError> {
        self.call(
            Method::Get,
            &format!(
                "/repos/resolve?owner={}&rkey={}",
                Self::encode(owner),
                Self::encode(rkey)
            ),
            None,
        )
        .await
    }

    pub async fn hosted_by_name(&self, owner: &str, name: &str) -> Result<Option<Hosted>, KnotError> {
        self.call(
            Method::Get,
            &format!(
                "/repos/by-name?owner={}&name={}",
                Self::encode(owner),
                Self::encode(name)
            ),
            None,
        )
        .await
    }

    pub async fn hosted_repos(&self) -> Result<Vec<RepoDid>, KnotError> {
        let dids: Vec<String> = self.call(Method::Get, "/repos/list", None).await?;
        Ok(dids
            .into_iter()
            .filter_map(|did| RepoDid::new(did).ok())
            .collect())
    }

    pub async fn register(&self, hosted: &Hosted) -> Result<(), KnotError> {
        let _: serde_json::Value = self
            .call(
                Method::Post,
                "/repos/put",
                Some(serde_json::to_value(hosted).map_err(|error| KnotError::internal(error.to_string()))?),
            )
            .await?;
        Ok(())
    }

    pub async fn deregister(&self, did: &RepoDid) -> Result<(), KnotError> {
        let _: serde_json::Value = self
            .call(Method::Post, "/repos/delete", Some(serde_json::json!(did.as_str())))
            .await?;
        Ok(())
    }

    pub async fn set_default_branch(&self, did: &RepoDid, branch: &str) -> Result<(), KnotError> {
        let _: serde_json::Value = self
            .call(
                Method::Post,
                "/repos/default-branch",
                Some(serde_json::json!([did.as_str(), branch])),
            )
            .await?;
        Ok(())
    }

    pub async fn append_event(
        &self,
        nsid: &str,
        event: serde_json::Value,
        dedup: Option<String>,
    ) -> Result<i64, KnotError> {
        let created: Created = self
            .call(
                Method::Post,
                "/events/append",
                Some(serde_json::json!({ "nsid": nsid, "event": event, "dedup": dedup })),
            )
            .await?;
        Ok(created.created)
    }

    pub async fn hosted_by_artifacts(&self, artifacts: &str) -> Result<Option<Hosted>, KnotError> {
        self.call(
            Method::Get,
            &format!("/repos/by-artifacts?artifacts={}", Self::encode(artifacts)),
            None,
        )
        .await
    }

    pub async fn events_socket(&self, cursor: Option<&str>) -> Result<worker::Response, KnotError> {
        let url = match cursor {
            Some(cursor) => format!("https://knot-state/events?cursor={}", Self::encode(cursor)),
            None => "https://knot-state/events".to_string(),
        };
        let headers = worker::Headers::new();
        headers.set("Upgrade", "websocket")?;
        let mut init = RequestInit::new();
        init.with_headers(headers);
        let request = Request::new_with_init(&url, &init)?;
        Ok(self.state()?.fetch_with_request(request).await?)
    }

    pub async fn admit_jti(&self, issuer: &str, jti: &str, expires_micros: i64) -> Result<bool, KnotError> {
        match self
            .call::<serde_json::Value>(
                Method::Post,
                "/jti/admit",
                Some(serde_json::json!({ "issuer": issuer, "jti": jti, "expires_micros": expires_micros })),
            )
            .await
        {
            Ok(_) => Ok(true),
            Err(KnotError::Wire(error)) if error.status == http::StatusCode::CONFLICT => Ok(false),
            Err(error) => Err(error),
        }
    }

    pub async fn queue_plc(&self, pending: &PendingPlc) -> Result<(), KnotError> {
        let _: serde_json::Value = self
            .call(
                Method::Post,
                "/plc/put",
                Some(serde_json::to_value(pending).map_err(|error| KnotError::internal(error.to_string()))?),
            )
            .await?;
        Ok(())
    }

    pub async fn due_plc(&self) -> Result<Vec<PendingPlc>, KnotError> {
        let due: Vec<serde_json::Value> = self.call(Method::Get, "/plc/due", None).await?;
        Ok(due
            .into_iter()
            .filter_map(|row| {
                Some(PendingPlc {
                    did: row.get("did")?.as_str()?.to_string(),
                    operation: serde_json::from_str(row.get("operation")?.as_str()?).ok()?,
                    attempts: row.get("attempts")?.as_i64()?,
                    next_at_millis: row.get("next_at_millis")?.as_i64()?,
                })
            })
            .collect())
    }

    pub async fn plc_done(&self, did: &str) -> Result<(), KnotError> {
        let _: serde_json::Value = self
            .call(Method::Post, "/plc/done", Some(serde_json::json!(did)))
            .await?;
        Ok(())
    }

    // the hosted repo a request names, or the errors knot-xrpc gives for it
    pub async fn resolve(&self, arg: &RepoArg) -> Result<Hosted, KnotError> {
        let found = match arg {
            RepoArg::Did(did) => self.hosted(did).await?,
            RepoArg::OwnerRkey { owner, rkey } => {
                self.hosted_by_owner(owner.as_str(), rkey.as_str()).await?
            }
        };
        found.ok_or_else(|| wire_reads::repo_not_found().into())
    }

    pub fn artifacts(&self) -> Result<Artifacts, KnotError> {
        Artifacts::from_env(&self.env)
    }

    // a token the worker itself uses against the repo's remote
    pub async fn read_token(&self, hosted: &Hosted) -> Result<Option<String>, KnotError> {
        if !hosted.remote.contains(".artifacts.cloudflare.net") {
            return Ok(self.env.var("KNOT_REMOTE_TOKEN").ok().map(|var| var.to_string()));
        }
        let cached: Option<crate::state::CachedToken> = self
            .call(
                Method::Get,
                &format!("/tokens/get?artifacts={}", Self::encode(&hosted.artifacts)),
                None,
            )
            .await?;
        if let Some(cached) = cached {
            return Ok(Some(cached.token));
        }
        let minted = self
            .artifacts()?
            .create_token(&hosted.artifacts, "read", 3600)
            .await?;
        let _: serde_json::Value = self
            .call(
                Method::Post,
                "/tokens/put",
                Some(serde_json::json!({
                    "artifacts": hosted.artifacts,
                    "token": minted.plaintext,
                    "expires_millis": minted.expires_millis,
                })),
            )
            .await?;
        Ok(Some(minted.plaintext))
    }

    pub async fn remote(&self, hosted: &Hosted) -> Result<Remote, KnotError> {
        Ok(Remote {
            url: hosted.remote.clone(),
            token: self.read_token(hosted).await?,
            object_format: self.config.format_name(),
        })
    }

    pub async fn snapshot_of(&self, hosted: &Hosted) -> Result<RefSnapshot, KnotError> {
        let mut snapshot = self.remote(hosted).await?.ls_refs().await?;
        // artifacts can't move HEAD after creation; the knot keeps the choice
        if let Some(branch) = &hosted.default_branch {
            snapshot.head_symref = knot_types::RefName::new(format!("refs/heads/{branch}")).ok();
            snapshot.head_target = snapshot
                .head_symref
                .as_ref()
                .and_then(|name| snapshot.find(name.as_str()));
        }
        Ok(snapshot)
    }

    pub async fn ref_snapshot(&self, did: &RepoDid) -> Result<RefSnapshot, KnotError> {
        let hosted = self
            .hosted(did)
            .await?
            .ok_or_else(|| KnotError::from(wire_reads::repo_not_found()))?;
        self.snapshot_of(&hosted).await
    }

    pub async fn open_hosted(&self, hosted: &Hosted) -> Result<KnotRepo, KnotError> {
        let remote = self.remote(hosted).await?;
        let refs = remote.ls_refs().await?;
        let refs = match &hosted.default_branch {
            Some(branch) => {
                let mut refs = refs;
                refs.head_symref = knot_types::RefName::new(format!("refs/heads/{branch}")).ok();
                refs.head_target = refs
                    .head_symref
                    .as_ref()
                    .and_then(|name| refs.find(name.as_str()));
                refs
            }
            None => refs,
        };
        let hash = self.config.object_format.kind();
        let source = PackSource::new(hosted.did.clone(), remote, &refs, hash);
        Ok(Repo {
            odb: Odb::with_objects(source, cached_objects(&hosted.did)),
            refs,
            format: self.config.object_format,
        })
    }

    pub async fn open(&self, arg: &RepoArg) -> Result<KnotRepo, KnotError> {
        let hosted = self.resolve(arg).await?;
        self.open_hosted(&hosted).await
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct RegistryEntry {
    pub owner: OwnerDid,
    pub rkey: RepoRkey,
}

impl TryFrom<Hosted> for RegistryEntry {
    type Error = KnotError;

    fn try_from(hosted: Hosted) -> Result<Self, KnotError> {
        Ok(Self {
            owner: OwnerDid::new(hosted.owner).map_err(|error| KnotError::internal(error.to_string()))?,
            rkey: RepoRkey::new(hosted.rkey).map_err(|error| KnotError::internal(error.to_string()))?,
        })
    }
}
