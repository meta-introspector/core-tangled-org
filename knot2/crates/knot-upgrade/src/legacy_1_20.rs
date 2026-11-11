use std::collections::BTreeMap;

use knot_git::{RefClass, RefUpdate, Repo, RepoRefs};
use knot_storage::RefStore;
use knot_types::{Oid, RefName};

use crate::Failure;

const KEEP_PREFIX: &str = "refs/tngl/keep/";

pub fn meta_refs(meta: &Repo) -> Result<usize, Failure> {
    Ok(knot_cob::migrate_legacy_refs(meta)?)
}

pub fn repo_refs(refs: &RepoRefs) -> Result<usize, Failure> {
    let mut swept = refs.with_repo(knot_cob::migrate_legacy_refs)?;
    swept += normalize_keep_refs(refs)?;
    swept += refs.with_repo(drop_hidden_refs)?;
    Ok(swept)
}

fn normalize_keep_refs(refs: &RepoRefs) -> Result<usize, Failure> {
    let current: BTreeMap<RefName, Oid> = refs
        .list()?
        .into_iter()
        .map(|record| (record.name, record.target))
        .collect();
    let (renamed, updates) = knot_git::rename_updates(&current, normalized_keep_name);
    if !updates.is_empty() {
        refs.update(&updates)?;
    }
    Ok(renamed)
}

fn drop_hidden_refs(git: &Repo) -> Result<usize, Failure> {
    let deletes: Vec<_> = git
        .references()?
        .into_iter()
        .filter(|record| RefClass::of(&record.name) == RefClass::Hidden)
        .map(|record| RefUpdate::Delete {
            name: record.name,
            old: record.target,
        })
        .collect();
    if !deletes.is_empty() {
        git.update_refs(&deletes)?;
    }
    Ok(deletes.len())
}

fn normalized_keep_name(name: &RefName) -> Option<RefName> {
    let rest = name.as_str().strip_prefix(KEEP_PREFIX)?;
    let components: Vec<_> = rest
        .split('/')
        .map(modernized_component)
        .collect::<Option<_>>()?;
    let joined = components.join("/");
    (joined != rest)
        .then(|| format!("{KEEP_PREFIX}{joined}"))
        .and_then(|modern| RefName::new(modern).ok())
}

fn modernized_component(component: &str) -> Option<String> {
    let decoded = percent_decode(component)?;
    let modern = match knot_types::TypeName::new(&decoded) {
        Ok(type_name) => knot_cob::modernized_type_of(&type_name)
            .map(|modern| modern.as_str().to_string())
            .unwrap_or_else(|| {
                decoded
                    .strip_prefix("sh.tangled.")
                    .map(|rest| format!("org.tangled.{rest}"))
                    .unwrap_or(decoded.clone())
            }),
        Err(_) => decoded,
    };
    Some(encode_ref_component(&modern))
}

fn encode_ref_component(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for c in raw.chars() {
        match c {
            '%' => out.push_str("%25"),
            ':' => out.push_str("%3a"),
            '~' => out.push_str("%7e"),
            other => out.push(other),
        }
    }
    out
}

fn percent_decode(raw: &str) -> Option<String> {
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        match bytes[at] {
            b'%' => {
                let pair = bytes.get(at + 1..at + 3)?;
                let high = (pair[0] as char).to_digit(16)?;
                let low = (pair[1] as char).to_digit(16)?;
                out.push((high * 16 + low) as u8);
                at += 3;
            }
            byte => {
                out.push(byte);
                at += 1;
            }
        }
    }
    String::from_utf8(out).ok()
}
