use std::collections::{BTreeSet, HashMap};
use std::io::Write as _;
use std::sync::Arc;

use anyhow::{Context as _, anyhow, bail};
use tangled::models::artifacts::ARTIFACT_COLLECTION;
use tangled::models::comments::COMMENT_COLLECTION;
use tangled::models::reactions::REACTION_COLLECTION;
use tangled::models::tickets::TICKET_COLLECTION;
use tangled_remote::{parse_remote_url, select};

use crate::cli::Global;
use crate::detect;
use crate::store::{DiskCache, resolve_policy};
use crate::transport::Http;
use crate::ui::{Hint as _, Ui};

const INVALID_HANDLE: &str = "handle.invalid";

#[derive(Clone)]
pub struct Context {
    pub ui: Arc<Ui>,
    pub client: tangled::Tangled,
    pub http: Http,
    pub web: String,
    repo_arg: Option<String>,
    repo: Option<Arc<Target>>,
    collection: Option<Collection>,
    rkey: Option<String>,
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

    pub fn ticket_url(&self, web: &str, kind: tangled_render::Kind, rkey: &str) -> String {
        format!("{}/{}/{rkey}", self.url(web), kind.path())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Collection {
    Issues,
    Pulls,
    Tickets,
    Comments,
    Reactions,
    Artifacts,
}

impl Collection {
    pub fn nsid(self) -> &'static str {
        match self {
            Self::Issues | Self::Pulls | Self::Tickets => TICKET_COLLECTION,
            Self::Comments => COMMENT_COLLECTION,
            Self::Reactions => REACTION_COLLECTION,
            Self::Artifacts => ARTIFACT_COLLECTION,
        }
    }

    pub fn kind(self) -> Option<tangled_render::Kind> {
        match self {
            Self::Issues => Some(tangled_render::Kind::Issue),
            Self::Pulls => Some(tangled_render::Kind::Pull),
            _ => None,
        }
    }

    fn noun(self) -> &'static str {
        match self {
            Self::Issues => "an issue",
            Self::Pulls => "a pull request",
            Self::Tickets => "an issue or a pull request",
            Self::Comments => "a comment",
            Self::Reactions => "a reaction",
            Self::Artifacts => "an artifact",
        }
    }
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
            repo: None,
            collection: None,
            rkey: None,
        })
    }

    pub fn with_collection(mut self, collection: Collection) -> Self {
        self.collection = Some(collection);
        self.rkey = None;
        self
    }

    pub async fn with_repo(mut self) -> anyhow::Result<Self> {
        if self.repo.is_none() {
            let path = self.repo_path()?;
            self.repo = Some(Arc::new(self.load(path).await?));
        }
        Ok(self)
    }

    pub async fn repo_did(&self) -> anyhow::Result<(tangled::RepoDid, String)> {
        match self.repo_path()? {
            tangled_remote::RepoPath::Did(did) => Ok((did.parse()?, did)),
            tangled_remote::RepoPath::Named { owner, name } => {
                let did = self.client.resolve_repo(&owner, &name).await?;
                Ok((did, format!("{owner}/{name}")))
            }
        }
    }

    fn repo_path(&self) -> anyhow::Result<tangled_remote::RepoPath> {
        match &self.repo_arg {
            Some(arg) => path_from_arg(arg),
            None => self.path_from_remotes(),
        }
    }

    pub async fn at(mut self, id: &str) -> anyhow::Result<Self> {
        let collection = self.collection()?;
        let (path, rkey) = parse_id(collection, id)?;
        let mut context = match path {
            Some(path) => {
                self.repo = Some(Arc::new(self.load(path).await?));
                self
            }
            None => self.with_repo().await?,
        };
        context.rkey = Some(rkey);
        Ok(context)
    }

    pub fn repo(&self) -> anyhow::Result<&Target> {
        self.repo
            .as_deref()
            .ok_or_else(|| anyhow!("this command has no repository"))
    }

    pub fn collection(&self) -> anyhow::Result<Collection> {
        self.collection
            .ok_or_else(|| anyhow!("this command has no collection"))
    }

    pub fn kind(&self) -> anyhow::Result<tangled_render::Kind> {
        self.collection()?
            .kind()
            .ok_or_else(|| anyhow!("this command is not on issues or pull requests"))
    }

    pub fn rkey(&self) -> anyhow::Result<&str> {
        self.rkey
            .as_deref()
            .ok_or_else(|| anyhow!("this command has no record"))
    }

    pub fn uri(&self) -> anyhow::Result<tangled::AtUri> {
        let (repo, nsid, rkey) = (self.repo()?, self.collection()?.nsid(), self.rkey()?);
        tangled::AtUri::from_parts_owned(repo.did.as_str(), nsid, rkey)
            .map_err(|_| anyhow!("`{rkey}` is not a record key"))
    }

    pub fn web_url(&self, kind: tangled_render::Kind) -> anyhow::Result<String> {
        Ok(self.repo()?.ticket_url(&self.web, kind, self.rkey()?))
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

    async fn load(&self, path: tangled_remote::RepoPath) -> anyhow::Result<Target> {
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
        _ => bail!("`{arg}` is not a repository; use OWNER/NAME, its Tangled URL, or its DID"),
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

fn parse_id(
    collection: Collection,
    id: &str,
) -> anyhow::Result<(Option<tangled_remote::RepoPath>, String)> {
    let id = id.trim();
    let noun = collection.noun();
    if id.starts_with("at://") {
        let uri = tangled::AtUri::new(id).map_err(|_| anyhow!("`{id}` is not a valid AT URI"))?;
        return match (uri.collection(), uri.rkey()) {
            (Some(nsid), Some(rkey)) if nsid.as_str() == collection.nsid() => Ok((
                Some(tangled_remote::RepoPath::Did(
                    uri.authority().as_str().to_owned(),
                )),
                rkey.as_str().to_owned(),
            )),
            _ => bail!("`{id}` is not the AT URI of {noun}"),
        };
    }
    if id.contains("://") {
        let url = url::Url::parse(id).with_context(|| format!("`{id}` is not a valid link"))?;
        let segments: Vec<&str> = url
            .path_segments()
            .map(|segments| segments.filter(|s| !s.is_empty()).collect())
            .unwrap_or_default();
        let [owner, name, "issues" | "pulls", ticket, ..] = segments.as_slice() else {
            bail!("`{id}` is not a link to {noun}");
        };
        let rkey = match collection {
            Collection::Comments => match url.fragment().map(decoded) {
                Some(fragment) if fragment.starts_with("comment-") => {
                    fragment["comment-".len()..].to_owned()
                }
                _ => {
                    return Err(anyhow!("`{id}` is not a link to a comment")
                        .hint("copy the link of the comment, which ends in #comment-RKEY"));
                }
            },
            Collection::Reactions | Collection::Artifacts => {
                bail!("`{id}` is not {noun}; give its record key")
            }
            _ => decoded(ticket),
        };
        if !is_rkey(&rkey) {
            bail!("`{id}` links to `{rkey}`, which is not the id of {noun}");
        }
        let path = tangled_remote::RepoPath::Named {
            owner: owner.trim_start_matches('@').to_owned(),
            name: (*name).to_owned(),
        };
        return Ok((Some(path), rkey));
    }
    let rkey = match collection {
        Collection::Comments | Collection::Reactions | Collection::Artifacts => id,
        _ => id.trim_start_matches('#'),
    };
    if !is_rkey(rkey) {
        bail!("`{id}` is not the id of {noun}");
    }
    Ok((None, rkey.to_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(collection: Collection, id: &str) -> String {
        let (path, rkey) = parse_id(collection, id).unwrap();
        assert!(path.is_none(), "{id}");
        rkey
    }

    fn linked(collection: Collection, id: &str) -> (tangled_remote::RepoPath, String) {
        let (path, rkey) = parse_id(collection, id).unwrap();
        (path.unwrap(), rkey)
    }

    fn core() -> tangled_remote::RepoPath {
        tangled_remote::RepoPath::Named {
            owner: "tangled.org".into(),
            name: "core".into(),
        }
    }

    #[test]
    fn ticket_ids() {
        assert_eq!(key(Collection::Issues, "#42"), "42");
        assert_eq!(key(Collection::Issues, "42"), "42");
        assert_eq!(
            linked(
                Collection::Issues,
                "https://tangled.org/tangled.org/core/issues/7/latest"
            ),
            (core(), "7".into())
        );
        assert_eq!(
            linked(
                Collection::Tickets,
                "at://did:plc:repo/org.tangled.track.ticket/9"
            ),
            (
                tangled_remote::RepoPath::Did("did:plc:repo".into()),
                "9".into()
            )
        );
        for rkey in ["3mzakfuhe2222", "self", "a-b_c.d:e~f", "did:plc:repo"] {
            assert_eq!(key(Collection::Pulls, rkey), rkey);
            assert_eq!(key(Collection::Pulls, &format!("#{rkey}")), rkey);
        }
        assert_eq!(
            linked(
                Collection::Pulls,
                "https://tangled.org/tangled.org/core/pulls/a-b_c.d%3Ae~f"
            )
            .1,
            "a-b_c.d:e~f"
        );
        for bad in [
            "https://tangled.org/tangled.org/core",
            "https://tangled.org/tangled.org/core/issues/a%2Fb",
            "at://did:plc:repo/org.tangled.feed.comment/9",
        ] {
            assert!(parse_id(Collection::Tickets, bad).is_err(), "{bad}");
        }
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
            assert!(parse_id(Collection::Issues, bad).is_err(), "{bad}");
        }
        assert!(parse_id(Collection::Issues, &"a".repeat(512)).is_ok());
    }

    #[test]
    fn comment_ids() {
        assert_eq!(key(Collection::Comments, "3mzakfuhe2222"), "3mzakfuhe2222");
        assert_eq!(
            linked(
                Collection::Comments,
                "https://tangled.org/tangled.org/core/issues/3mzbaaaaaaa22#comment-3mzakfuhe2222"
            ),
            (core(), "3mzakfuhe2222".into())
        );
        assert_eq!(
            linked(
                Collection::Comments,
                "at://did:plc:repo/org.tangled.feed.comment/3mzakfuhe2222"
            ),
            (
                tangled_remote::RepoPath::Did("did:plc:repo".into()),
                "3mzakfuhe2222".into()
            )
        );
        assert_eq!(
            linked(
                Collection::Comments,
                "https://tangled.org/tangled.org/core/pulls/a-b_c.d:e~f#comment-x%3Ay"
            )
            .1,
            "x:y"
        );
        for bad in [
            "at://did:plc:repo/org.tangled.track.ticket/42",
            "https://tangled.org/tangled.org/core/issues/42",
            "#3mzakfuhe2222",
            "a/b",
            "..",
        ] {
            assert!(parse_id(Collection::Comments, bad).is_err(), "{bad}");
        }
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
