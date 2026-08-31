//! Repo DIDs the knots themselves hold, for repos neither the record nor appview has one for.
//! A snapshot of knot2's `sh.tangled.sync.listRepos` + `sh.tangled.repo.describeRepo`
//! (`tmp/knot-dids.py`): `knot,repo_did,owner_did,rkey,error`.

use std::collections::HashMap;
use std::sync::LazyLock;

use jacquard_common::types::string::{AtUri, Did};

/// (knot, owner, rkey) -> repo_did
static REPO_DIDS: LazyLock<HashMap<(String, String, String), Did>> = LazyLock::new(|| {
    include_str!("knot-dids.csv")
        .lines()
        .skip(1)
        .filter_map(|line| {
            let mut fields = line.split(',').map(str::trim);
            let (knot, did, owner, rkey) = (
                fields.next()?,
                fields.next()?,
                fields.next()?,
                fields.next()?,
            );
            Some((
                (knot.to_owned(), owner.to_owned(), rkey.to_owned()),
                Did::new_owned(did).ok()?,
            ))
        })
        .collect()
});

/// The repo DID `knot` serves this record's repo under, by rkey and then by name: knot2
/// migrated legacy repos with no alias under their name.
pub fn repo_did(sh_uri: &AtUri, knot: &str, name: Option<&str>) -> Option<Did> {
    let owner = sh_uri.authority().as_str().to_owned();
    let get = |rkey: &str| REPO_DIDS.get(&(knot.to_owned(), owner.clone(), rkey.to_owned()));
    let rkey = sh_uri.rkey()?;
    get(rkey.as_str()).or_else(|| get(name?)).cloned()
}

/// (owner, name) -> the `sh.tangled.repo` record that is the repo, for repo DIDs only the
/// knots know: `knot-current.csv`, `owner_did,name,at_uri`, picked by hand.
static CURRENT: LazyLock<HashMap<(String, String), AtUri>> = LazyLock::new(|| {
    include_str!("knot-current.csv")
        .lines()
        .skip(1)
        .filter_map(|line| {
            let mut fields = line.split(',').map(str::trim);
            let (owner, name, uri) = (fields.next()?, fields.next()?, fields.next()?);
            Some(((owner.to_owned(), name.to_owned()), AtUri::new_owned(uri).ok()?))
        })
        .collect()
});

/// The `sh.tangled.repo` record that is `repo_did`'s repo, when appview does not know it.
pub fn current_repo(repo_did: &Did) -> Option<AtUri> {
    REPO_DIDS
        .iter()
        .filter(|(_, did)| *did == repo_did)
        .find_map(|((_, owner, rkey), _)| CURRENT.get(&(owner.clone(), rkey.clone())))
        .cloned()
}

/// (owner, lowercase name) -> the repo DID that keeps the name, for names several repo DIDs
/// claim and appview cannot tell apart: `name-holders.csv`, `owner_did,name,repo_did`, the
/// latest claim the knot still serves.
static NAME_HOLDERS: LazyLock<HashMap<(String, String), Did>> = LazyLock::new(|| {
    include_str!("name-holders.csv")
        .lines()
        .skip(1)
        .filter_map(|line| {
            let mut fields = line.split(',').map(str::trim);
            let (owner, name, did) = (fields.next()?, fields.next()?, fields.next()?);
            Some(((owner.to_owned(), name.to_ascii_lowercase()), Did::new_owned(did).ok()?))
        })
        .collect()
});

pub fn name_holder(owner: &Did, lowercase_name: &str) -> Option<Did> {
    NAME_HOLDERS
        .get(&(owner.as_str().to_owned(), lowercase_name.to_owned()))
        .cloned()
}
