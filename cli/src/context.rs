use std::collections::{BTreeSet, HashMap};
use std::io::Write as _;
use std::sync::Arc;

use anyhow::{Context as _, anyhow, bail};
use tangled::models::tickets::ticket_uri;
use tangled_remote::{parse_remote_url, select};

use crate::cli::Global;
use crate::detect;
use crate::store::{DiskCache, resolve_policy};
use crate::transport::Http;
use crate::ui::{Hint as _, Ui};

const INVALID_HANDLE: &str = "handle.invalid";

pub struct Context {
    pub ui: Arc<Ui>,
    pub client: tangled::Tangled,
    pub http: Http,
    pub web: String,
    repo_arg: Option<String>,
}

pub struct Target {
    pub did: tangled::RepoDid,
    pub repo: tangled::models::Repo,
    pub owner: String,
}

impl Target {
    pub fn url(&self, web: &str) -> String {
        format!("{web}/{}/{}", self.owner, self.repo.name)
    }

    pub fn slug(&self) -> String {
        format!("{}/{}", self.owner, self.repo.name)
    }
}

pub struct RecordTarget {
    pub target: Target,
    pub rkey: String,
}

pub struct CommentTarget {
    pub target: Target,
    pub rkey: String,
}

enum CommentRef {
    Rkey(String),
    Url {
        owner: String,
        name: String,
        rkey: String,
    },
    Uri {
        repo: String,
        rkey: String,
    },
}

enum TicketRef {
    Rkey(String),
    Url {
        owner: String,
        name: String,
        rkey: String,
    },
    Uri(String),
}

impl Context {
    pub fn new(global: &Global, ui: Arc<Ui>) -> anyhow::Result<Self> {
        let http = Http::new()?;
        let appview = &global.settings.config.api.appview;
        let resolver = tangled::resolve::NameResolver::new(
            tangled::transport::Http::new(http.inner().clone()),
            appview,
        )?
        .cache(DiskCache::load())
        .policy(resolve_policy());
        Ok(Self {
            ui,
            client: tangled::Tangled::builder()
                .transport(http.inner().clone())
                .appview(appview)?
                .resolver(resolver)
                .build(),
            http,
            web: tangled::base_url(&global.settings.config.web.url)?,
            repo_arg: global.repo.clone(),
        })
    }

    pub async fn target(&self) -> anyhow::Result<Target> {
        let path = match &self.repo_arg {
            Some(arg) => path_from_arg(arg)?,
            None => self.path_from_remotes()?,
        };
        self.load(path).await
    }

    fn path_from_remotes(&self) -> anyhow::Result<tangled_remote::RepoPath> {
        match select(detect::find_candidates(&self.web)) {
            tangled_remote::Selection::None => bail!(
                "no tangled remote found in this checkout; pass --repo OWNER/NAME or add a tangled remote"
            ),
            tangled_remote::Selection::One(candidate) => Ok(candidate.url.path),
            tangled_remote::Selection::Ambiguous { chosen, others } => {
                let names: Vec<&str> = others.iter().map(|other| other.remote.as_str()).collect();
                writeln!(
                    self.ui.warning(),
                    "using remote `{}`; {} point at other repositories",
                    chosen.remote,
                    names.join(", ")
                )?;
                writeln!(
                    self.ui.hint(),
                    "run `tangled repo set-default <remote>` to choose"
                )?;
                Ok(chosen.url.path)
            }
        }
    }

    pub async fn load(&self, path: tangled_remote::RepoPath) -> anyhow::Result<Target> {
        let did = match path {
            tangled_remote::RepoPath::Named { owner, name } => {
                self.client.resolve_repo(&owner, &name).await?
            }
            tangled_remote::RepoPath::Did(did) => did.parse()?,
        };
        let repo = self.client.resolver().lookup_repo(&did).await?;
        let owner = match &repo.owner {
            Some(owner) => self
                .handles([owner.to_string()])
                .await
                .remove(owner.as_str())
                .unwrap_or_else(|| owner.to_string()),
            None => repo.did.to_string(),
        };
        Ok(Target { did, repo, owner })
    }

    pub async fn ticket(&self, id: &str) -> anyhow::Result<(tangled::AtUri, Option<Target>)> {
        match parse_ticket_ref(id)? {
            TicketRef::Rkey(rkey) => {
                let target = self.target().await?;
                let uri = ticket_uri(&target.repo.did, &rkey)?;
                Ok((uri, Some(target)))
            }
            TicketRef::Url { owner, name, rkey } => {
                let target = self
                    .load(tangled_remote::RepoPath::Named { owner, name })
                    .await?;
                let uri = ticket_uri(&target.repo.did, &rkey)?;
                Ok((uri, Some(target)))
            }
            TicketRef::Uri(raw) => {
                let uri = tangled::AtUri::new_owned(&raw)
                    .map_err(|_| anyhow!("`{raw}` is not a valid at-uri"))?;
                let authority = authority_of(&raw).unwrap_or_default();
                let target = self
                    .load(tangled_remote::RepoPath::Did(authority))
                    .await
                    .ok();
                Ok((uri, target))
            }
        }
    }

    pub async fn comment(&self, id: &str) -> anyhow::Result<CommentTarget> {
        let (target, rkey) = match parse_comment_ref(id)? {
            CommentRef::Rkey(rkey) => (self.target().await?, rkey),
            CommentRef::Url { owner, name, rkey } => {
                let path = tangled_remote::RepoPath::Named { owner, name };
                (self.load(path).await?, rkey)
            }
            CommentRef::Uri { repo, rkey } => {
                let path = tangled_remote::RepoPath::Did(repo);
                (self.load(path).await?, rkey)
            }
        };
        Ok(CommentTarget { target, rkey })
    }

    pub async fn reaction(&self, id: &str) -> anyhow::Result<RecordTarget> {
        let id = id.trim();
        if id.starts_with("at://") {
            let uri =
                tangled::AtUri::new(id).map_err(|_| anyhow!("`{id}` is not a valid at-uri"))?;
            let collection = uri.collection().map(|nsid| nsid.as_str().to_owned());
            let (Some(tangled::models::reactions::REACTION_COLLECTION), Some(rkey)) =
                (collection.as_deref(), uri.rkey())
            else {
                bail!("`{id}` is not a reaction");
            };
            let rkey = rkey.as_str().to_owned();
            let path = tangled_remote::RepoPath::Did(uri.authority().as_str().to_owned());
            return Ok(RecordTarget {
                target: self.load(path).await?,
                rkey,
            });
        }
        if !is_rkey(id) {
            bail!("`{id}` is not a reaction id");
        }
        Ok(RecordTarget {
            target: self.target().await?,
            rkey: id.to_owned(),
        })
    }

    pub fn ticket_url(
        &self,
        target: Option<&Target>,
        kind: tangled_render::Kind,
        uri: &str,
    ) -> Option<String> {
        let target = target?;
        let rkey = rkey_of(uri)?;
        Some(format!("{}/{}/{rkey}", target.url(&self.web), kind.path()))
    }

    pub async fn handles(&self, dids: impl IntoIterator<Item = String>) -> HashMap<String, String> {
        let unique: Vec<tangled::Did> = dids
            .into_iter()
            .collect::<BTreeSet<String>>()
            .into_iter()
            .filter_map(|did| tangled::Did::new_owned(did).ok())
            .collect();
        let found = self.client.resolver().lookup_users(&unique).await;
        unique
            .into_iter()
            .zip(found)
            .filter_map(|(did, identity)| {
                let identity = identity.ok()?;
                (identity.handle != INVALID_HANDLE).then(|| (did.to_string(), identity.handle))
            })
            .collect()
    }

    pub async fn repo_labels(
        &self,
        dids: impl IntoIterator<Item = String>,
    ) -> HashMap<String, String> {
        let unique: BTreeSet<String> = dids.into_iter().collect();
        let lookups = unique.iter().map(|did| async move {
            let repo = self
                .client
                .resolver()
                .lookup_repo(&did.parse().ok()?)
                .await
                .ok()?;
            Some((did.clone(), repo))
        });
        let repos: Vec<_> = futures::future::join_all(lookups)
            .await
            .into_iter()
            .flatten()
            .collect();
        let handles = self
            .handles(
                repos
                    .iter()
                    .filter_map(|(_, repo)| repo.owner.as_ref().map(ToString::to_string)),
            )
            .await;
        repos
            .into_iter()
            .map(|(did, repo)| {
                let owner = repo
                    .owner
                    .as_ref()
                    .map(|owner| {
                        handles
                            .get(owner.as_str())
                            .cloned()
                            .unwrap_or_else(|| owner.to_string())
                    })
                    .unwrap_or_else(|| repo.did.to_string());
                (did, format!("{owner}/{}", repo.name))
            })
            .collect()
    }
}

pub fn rkey_of(uri: &str) -> Option<String> {
    let parsed = tangled::AtUri::new(uri).ok()?;
    parsed.rkey().map(|rkey| rkey.as_str().to_owned())
}

fn authority_of(uri: &str) -> Option<String> {
    tangled::AtUri::new(uri)
        .ok()
        .map(|parsed| parsed.authority().as_str().to_owned())
}

fn path_from_arg(arg: &str) -> anyhow::Result<tangled_remote::RepoPath> {
    let arg = arg.trim();
    if arg.starts_with("did:") {
        return Ok(tangled_remote::RepoPath::Did(arg.to_owned()));
    }
    if arg.contains("://") || arg.contains('@') && arg.contains(':') {
        return parse_remote_url(arg)
            .map(|url| url.path)
            .with_context(|| format!("reading repository `{arg}`"));
    }
    match arg.split_once('/') {
        Some((owner, name)) if !owner.is_empty() && !name.is_empty() && !name.contains('/') => {
            Ok(tangled_remote::RepoPath::Named {
                owner: owner.trim_start_matches('@').to_owned(),
                name: name.to_owned(),
            })
        }
        _ => bail!("`{arg}` is not a repository; use OWNER/NAME, a tangled url, or a repo did"),
    }
}

pub fn is_rkey(raw: &str) -> bool {
    jacquard_common::types::recordkey::Rkey::new(raw).is_ok()
}

fn decoded(segment: &str) -> String {
    percent_encoding::percent_decode_str(segment)
        .decode_utf8_lossy()
        .into_owned()
}

fn parse_comment_ref(id: &str) -> anyhow::Result<CommentRef> {
    let id = id.trim();
    if id.starts_with("at://") {
        let uri = tangled::AtUri::new(id).map_err(|_| anyhow!("`{id}` is not a valid at-uri"))?;
        let collection = uri.collection().map(|nsid| nsid.as_str().to_owned());
        let rkey = uri.rkey().map(|rkey| rkey.as_str().to_owned());
        return match (collection.as_deref(), rkey) {
            (Some(tangled::models::comments::COMMENT_COLLECTION), Some(rkey)) => {
                Ok(CommentRef::Uri {
                    repo: uri.authority().as_str().to_owned(),
                    rkey,
                })
            }
            _ => bail!("`{id}` is not a comment"),
        };
    }
    if id.contains("://") {
        let url = url::Url::parse(id).with_context(|| format!("`{id}` is not a valid link"))?;
        let segments: Vec<&str> = url
            .path_segments()
            .map(|segments| segments.filter(|s| !s.is_empty()).collect())
            .unwrap_or_default();
        let rkey = url
            .fragment()
            .map(decoded)
            .and_then(|fragment| fragment.strip_prefix("comment-").map(str::to_owned))
            .filter(|rkey| is_rkey(rkey));
        if let ([owner, name, "issues" | "pulls", _, ..], Some(rkey)) = (segments.as_slice(), rkey)
        {
            return Ok(CommentRef::Url {
                owner: owner.trim_start_matches('@').to_owned(),
                name: (*name).to_owned(),
                rkey,
            });
        }
        return Err(anyhow!("`{id}` is not a link to a comment")
            .hint("copy the link of the comment, which ends in #comment-RKEY"));
    }
    if !is_rkey(id) {
        bail!("`{id}` is not a comment id");
    }
    Ok(CommentRef::Rkey(id.to_owned()))
}

fn parse_ticket_ref(id: &str) -> anyhow::Result<TicketRef> {
    let id = id.trim();
    if id.starts_with("at://") {
        return Ok(TicketRef::Uri(id.to_owned()));
    }
    if id.contains("://") {
        let url = url::Url::parse(id).with_context(|| format!("`{id}` is not a valid link"))?;
        let segments: Vec<&str> = url
            .path_segments()
            .map(|segments| segments.filter(|s| !s.is_empty()).collect())
            .unwrap_or_default();
        if let [owner, name, "issues" | "pulls", rkey, ..] = segments.as_slice() {
            let rkey = decoded(rkey);
            if !is_rkey(&rkey) {
                bail!("`{id}` links to `{rkey}`, which is not an issue or pull request id");
            }
            return Ok(TicketRef::Url {
                owner: owner.trim_start_matches('@').to_owned(),
                name: (*name).to_owned(),
                rkey,
            });
        }
        bail!("`{id}` is not a link to an issue or pull request");
    }
    let rkey = id.trim_start_matches('#');
    if !is_rkey(rkey) {
        bail!("`{id}` is not an issue or pull request id");
    }
    Ok(TicketRef::Rkey(rkey.to_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ticket_refs() {
        assert!(matches!(parse_ticket_ref("#42").unwrap(), TicketRef::Rkey(rkey) if rkey == "42"));
        assert!(matches!(parse_ticket_ref("42").unwrap(), TicketRef::Rkey(rkey) if rkey == "42"));
        assert!(matches!(
            parse_ticket_ref("https://tangled.org/tangled.org/core/issues/7/latest").unwrap(),
            TicketRef::Url { owner, name, rkey } if owner == "tangled.org" && name == "core" && rkey == "7"
        ));
        assert!(matches!(
            parse_ticket_ref("at://did:plc:repo/org.tangled.track.ticket/9").unwrap(),
            TicketRef::Uri(_)
        ));
        for rkey in ["3mzakfuhe2222", "self", "a-b_c.d:e~f", "did:plc:repo"] {
            assert!(
                matches!(parse_ticket_ref(rkey).unwrap(), TicketRef::Rkey(found) if found == rkey)
            );
            assert!(
                matches!(parse_ticket_ref(&format!("#{rkey}")).unwrap(), TicketRef::Rkey(found) if found == rkey)
            );
        }
        assert!(matches!(
            parse_ticket_ref("https://tangled.org/tangled.org/core/pulls/a-b_c.d%3Ae~f").unwrap(),
            TicketRef::Url { rkey, .. } if rkey == "a-b_c.d:e~f"
        ));
        assert!(parse_ticket_ref("https://tangled.org/tangled.org/core").is_err());
        assert!(parse_ticket_ref("https://tangled.org/tangled.org/core/issues/a%2Fb").is_err());
        for bad in [
            "a/b",
            "",
            "#",
            ".",
            "..",
            "a b",
            "é",
            "a@b",
            &"a".repeat(513),
        ] {
            assert!(parse_ticket_ref(bad).is_err(), "{bad}");
        }
        assert!(parse_ticket_ref(&"a".repeat(512)).is_ok());
    }

    #[test]
    fn comment_refs() {
        assert!(matches!(
            parse_comment_ref("3mzakfuhe2222").unwrap(),
            CommentRef::Rkey(rkey) if rkey == "3mzakfuhe2222"
        ));
        assert!(matches!(
            parse_comment_ref("https://tangled.org/tangled.org/core/issues/3mzbaaaaaaa22#comment-3mzakfuhe2222").unwrap(),
            CommentRef::Url { owner, name, rkey } if owner == "tangled.org" && name == "core" && rkey == "3mzakfuhe2222"
        ));
        assert!(matches!(
            parse_comment_ref("at://did:plc:repo/org.tangled.feed.comment/3mzakfuhe2222").unwrap(),
            CommentRef::Uri { repo, rkey } if repo == "did:plc:repo" && rkey == "3mzakfuhe2222"
        ));
        assert!(parse_comment_ref("at://did:plc:repo/org.tangled.track.ticket/42").is_err());
        assert!(parse_comment_ref("https://tangled.org/tangled.org/core/issues/42").is_err());
        assert!(matches!(
            parse_comment_ref("https://tangled.org/tangled.org/core/pulls/a-b_c.d:e~f#comment-x%3Ay").unwrap(),
            CommentRef::Url { rkey, .. } if rkey == "x:y"
        ));
        assert!(parse_comment_ref("a/b").is_err());
        assert!(parse_comment_ref("..").is_err());
    }

    #[test]
    fn repo_args() {
        assert_eq!(
            path_from_arg("tangled.org/core").unwrap(),
            tangled_remote::RepoPath::Named {
                owner: "tangled.org".into(),
                name: "core".into()
            }
        );
        assert_eq!(
            path_from_arg("git@tangled.org:oppi.li/jacquard").unwrap(),
            tangled_remote::RepoPath::Named {
                owner: "oppi.li".into(),
                name: "jacquard".into()
            }
        );
        assert_eq!(
            path_from_arg("did:plc:repo").unwrap(),
            tangled_remote::RepoPath::Did("did:plc:repo".into())
        );
        assert!(path_from_arg("core").is_err());
    }
}
