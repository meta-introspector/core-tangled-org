//! Phase 2: converts `sh.tangled.*` records into `org.tangled.*` records, oldest first by
//! `created_at`, while phase 1 keeps running.

use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::Context;
use ipld_core::ipld::Ipld;
use jacquard_common::deps::codegen::unicode_segmentation::UnicodeSegmentation;
use jacquard_common::types::blob::{Blob, BlobRef, MimeType};
use jacquard_common::types::cid::CidLink;
use jacquard_common::types::collection::Collection;
use jacquard_common::types::did::Did;
use jacquard_common::types::string::{
    AtStrError, AtUri, Cid, Nsid, RecordKey, Rkey, Tid,
};
use jacquard_common::types::uri::UriValue;
use jacquard_common::DefaultStr;
use lexicons::com_atproto::repo::strong_ref::StrongRef;
use lexicons::org_tangled;
use lexicons::sh_tangled;
use serde::Serialize;
use tracing::{error, info, warn};

use crate::legacy::sh_tangled as legacy;
use crate::schedule::{Outcome, Scheduler};
use crate::store::{BlobCopy, Migrated, Migration, Record, State, Store};

macro_rules! info_extra {
    ($row:expr, $extra:expr) => {{
        let mut extra = $extra;
        if let Some(fields) = &mut extra {
            fields.remove("$type");
        }
        let extra = extra.filter(|fields| !fields.is_empty());
        if let Some(fields) = &extra {
            info!(uri = %$row.sh_uri(), field = stringify!($extra), keys = ?fields.keys().collect::<Vec<_>>(), "extra data");
        }
        extra
    }};
}

/// repo-owned records go to knot2, which keeps no unknown fields
macro_rules! user_extra {
    ($repo_owned:expr, $row:expr, $extra:expr) => {
        match $repo_owned {
            Some(_) => None,
            None => info_extra!($row, $extra),
        }
    };
}

const IDLE: Duration = Duration::from_millis(100);

pub fn spawn(db: &Path, workers: usize, scheduler: &Arc<Mutex<Scheduler>>) -> anyhow::Result<()> {
    for _ in 0..workers {
        let (store, scheduler) = (Store::open(db)?, scheduler.clone());
        std::thread::spawn(move || worker(store, scheduler));
    }
    Ok(())
}

fn worker(mut store: Store, scheduler: Arc<Mutex<Scheduler>>) {
    loop {
        let Some((sh_uri, seq)) = scheduler.lock().expect("scheduler").pop() else {
            std::thread::sleep(IDLE);
            continue;
        };
        let row = match store.load(&sh_uri, seq) {
            Ok(Some(row)) => row,
            Ok(None) => {
                scheduler
                    .lock()
                    .expect("scheduler")
                    .done(&sh_uri, seq, Outcome::Stale);
                continue;
            }
            Err(error) => {
                error!(uri = %sh_uri, %error, "loading a record failed, giving up");
                std::process::exit(1);
            }
        };

        let result = migrate(&store, &row);
        match verdict(&mut store, &row, result) {
            Ok(outcome) => scheduler
                .lock()
                .expect("scheduler")
                .done(&sh_uri, seq, outcome),
            Err(error) => {
                // the same row would come straight back and spin the loop
                error!(uri = %sh_uri, %error, "recording the verdict failed, giving up");
                std::process::exit(1);
            }
        }
    }
}

fn verdict(
    store: &mut Store,
    row: &Record,
    result: anyhow::Result<Migration>,
) -> anyhow::Result<Outcome> {
    let won = |won: bool| if won { Outcome::Finished } else { Outcome::Stale };
    let error = match result {
        Ok(out) => return store.finish(row, out).map(won),
        Err(error) => error,
    };
    let note = format!("{error:#}");
    let state = match error.downcast_ref::<Mark>() {
        Some(Blocked) => return Ok(Outcome::Blocked),
        Some(Malformed) => State::Malformed,
        Some(Skipped) => State::Skipped,
        Some(Unauthorized) => State::Unauthorized,
        None => {
            warn!(uri = %row.sh_uri(), %error, "migration failed");
            return Ok(match store.defer(row, &error.to_string())? {
                None => Outcome::Stale,
                Some(None) => Outcome::Failed,
                Some(Some(retry_after)) => Outcome::Deferred(retry_after),
            });
        }
    };
    store.mark(row, state, &note).map(won)
}

pub fn migrate(store: &Store, row: &Record) -> anyhow::Result<Migration> {
    match row.sh_nsid.as_str() {
        "sh.tangled.actor.profile" => actor_profile(store, row),
        "sh.tangled.feed.comment" => feed_comment(store, row),
        "sh.tangled.feed.reaction" => feed_reaction(store, row),
        "sh.tangled.feed.star" => feed_star(store, row),
        "sh.tangled.graph.follow" => graph_follow(store, row),
        "sh.tangled.graph.vouch" => graph_vouch(store, row),
        "sh.tangled.label.definition" => label_definition(store, row),
        "sh.tangled.label.op" => label_op(store, row),
        "sh.tangled.publicKey" => public_key(store, row),
        "sh.tangled.repo" => repo(store, row),
        "sh.tangled.repo.artifact" => repo_artifact(store, row),
        "sh.tangled.repo.collaborator" => repo_collaborator(store, row),
        "sh.tangled.repo.issue" => repo_issue(store, row),
        "sh.tangled.repo.issue.state" => repo_issue_state(store, row),
        "sh.tangled.repo.pull" => repo_pull(store, row),
        "sh.tangled.repo.pull.status" => repo_pull_status(store, row),
        "sh.tangled.string" => string_(store, row),

        "sh.tangled.knot"
        | "sh.tangled.knot.member"
        | "sh.tangled.knot.memberAcceptance"
        | "sh.tangled.repo.issue.comment"
        | "sh.tangled.repo.pull.comment"
        | "sh.tangled.spindle"
        | "sh.tangled.spindle.member" => Ok(Migration::noop("collection not migrated")),
        _ => Ok(Migration::noop("unknown collection")),
    }
    // TODO: add `x-tngl-legacy: "at://..."` for each records
}

fn actor_profile(store: &Store, row: &Record) -> anyhow::Result<Migration> {
    let profile: legacy::ActorProfile = serde_json::from_str(&row.sh_record).context(Malformed)?;

    let pinned_repositories = profile
        .pinned_repositories
        .map(|pins| {
            pins.iter()
                .filter_map(|pin| {
                    if pin.starts_with("did:") {
                        return Some(Did::new_owned(pin).map_err(Into::into));
                    }
                    AtUri::new_owned(pin)
                        .with_context(|| format!("invalid pinned repository: {pin:?}"))
                        .and_then(|uri| resolve_repo(store, &uri, Omit))
                        .transpose()
                })
                .collect::<anyhow::Result<Vec<_>>>()
        })
        .transpose()?;

    let mut links = profile.links.unwrap_or_default();
    if profile.bluesky && links.len() < 5 {
        let bluesky_link = UriValue::new_owned(format!("https://bsky.app/profile/{}", row.sh_did))?;
        if !links.contains(&bluesky_link) {
            links.insert(0, bluesky_link);
        }
    }

    let avatar = match profile.avatar {
        Some(avatar) => Some(avatar),
        None => bsky_avatar(&row.sh_did)?,
    };

    Ok(basic(
        row,
        org_tangled::actor::profile::Profile {
            avatar,
            description: profile.description,
            is_organization: profile.is_organization,
            labels: None,
            links: (!links.is_empty()).then_some(links),
            location: profile.location,
            pinned_repositories,
            preferred_handle: profile.preferred_handle,
            pronouns: profile.pronouns,
            stats: profile.stats,
            created_at: Some(row.created_at.clone()),
            extra_data: info_extra!(row, profile.extra_data),
        },
    )?
    .into())
}

/// bsky-avatars.csv, else fetched: an error defers the profile, a missing avatar is none
fn bsky_avatar(did: &Did) -> anyhow::Result<Option<BlobRef>> {
    if let Some(avatar) = crate::facts::bsky_avatar(did) {
        return Ok(avatar);
    }
    #[derive(serde::Deserialize)]
    struct BskyProfile {
        avatar: Option<BlobRef>,
    }
    let body = crate::ping::get_record(
        did,
        &Nsid::new_static("app.bsky.actor.profile")?,
        &Rkey::new_static("self")?,
    )
    .context("fetching bsky profile")?;
    Ok(body
        .and_then(|body| serde_json::from_str::<BskyProfile>(body.get()).ok())
        .and_then(|profile| profile.avatar))
}

// CID of null data
const NULL_CID: Cid = Cid::Str(DefaultStr::new_static(
    "bafyreifqwkmiw256ojf2zws6tzjeonw6bpd5vza4i22ccpcq4hjv2ts7cm",
));

fn feed_comment(store: &Store, row: &Record) -> anyhow::Result<Migration> {
    let comment: legacy::FeedComment = serde_json::from_str(&row.sh_record).context(Malformed)?;

    let Some(subject) = resolve(store, &comment.subject.uri, Skip)? else {
        unreachable!("skip never omits")
    };
    let repo_owned = derive_owner(&subject);
    let owner = repo_owned.clone().unwrap_or_else(|| row.sh_did.clone());

    let reply_to = match comment.reply_to.as_ref() {
        Some(reply_to) => Some({
            match resolve(store, &reply_to.uri, Omit)? {
                Some(to) => to.strong_ref(),
                None => StrongRef {
                    // reply to deleted comment. guess the target strongRef
                    uri: AtUri::from_parts_owned(
                        &owner,
                        <org_tangled::feed::comment::Comment>::NSID,
                        reply_to.uri.rkey().expect("reply_to.uri has rkey"),
                    )
                    .expect("valid aturi"),
                    cid: NULL_CID,
                    extra_data: None,
                },
            }
        }),
        None => None,
    };
    let embed = comment
        .embed
        .map(|embed| org_tangled::embed::commit::Commit {
            repo: embed.repo,
            commit: org_tangled::git::oid::Oid {
                oid: embed.commit.oid,
                extra_data: None,
            },
            extra_data: user_extra!(repo_owned, row, embed.extra_data),
        });

    let blobs = moved(
        &row.sh_did,
        &owner,
        comment.body.blobs.as_deref().unwrap_or_default(),
    );

    let uri = AtUri::from_parts_owned(
        &owner,
        <org_tangled::feed::comment::Comment>::NSID,
        &row.sh_rkey,
    )?;
    let comment = org_tangled::feed::comment::Comment {
        subject: subject.strong_ref(),
        reply_to,
        body: org_tangled::markup::markdown::Markdown {
            text: markdown_text(row, rewrite_blob_links(&comment.body.text, &owner)),
            blobs: comment.body.blobs.map(markdown_blobs),
            extra_data: user_extra!(repo_owned, row, comment.body.extra_data),
        },
        embed,
        created_at: row.created_at.clone(),
        extra_data: user_extra!(repo_owned, row, comment.extra_data),
    };
    let record = match repo_owned {
        Some(_) => with_editor(uri, comment, &row.sh_did)?,
        None => with_cid(uri, comment)?,
    };
    Ok(Migration {
        org_uri: Some(record.org_uri.clone()),
        org_records: vec![record],
        blobs,
        noop: None,
    })
}

fn feed_reaction(store: &Store, row: &Record) -> anyhow::Result<Migration> {
    let reaction: legacy::FeedReaction = serde_json::from_str(&row.sh_record).context(Malformed)?;

    let Some(subject) = resolve(store, &reaction.subject, Skip)? else {
        unreachable!("skip never omits")
    };

    let repo_owned = derive_owner(&subject);
    let owner = repo_owned.clone().unwrap_or_else(|| row.sh_did.clone());

    let uri = AtUri::from_parts_owned(
        &owner,
        <org_tangled::feed::reaction::Reaction>::NSID,
        // TODO: hmmm can we keep same TID?
        &row.sh_rkey,
    )?;
    let reaction = org_tangled::feed::reaction::Reaction {
        created_at: row.created_at.clone(),
        reaction: reaction.reaction,
        subject: subject.strong_ref(),
        extra_data: user_extra!(repo_owned, row, reaction.extra_data),
    };
    Ok(match repo_owned {
        Some(_) => with_editor(uri, reaction, &row.sh_did)?,
        None => with_cid(uri, reaction)?,
    }
    .into())
}

fn feed_star(store: &Store, row: &Record) -> anyhow::Result<Migration> {
    use legacy::feed_star::{StarSubject, Subject};
    use org_tangled::feed::star as org_star;

    let star: legacy::FeedStar = serde_json::from_str(&row.sh_record).context(Malformed)?;

    let subject = match star.subject {
        Subject::Union(StarSubject::Repo(repo)) => {
            org_star::StarSubject::Repo(Box::new(org_star::Repo {
                identity: repo.did,
                extra_data: info_extra!(row, repo.extra_data),
            }))
        }
        Subject::Union(StarSubject::String(string)) => {
            let Some(record) = resolve(store, &string.uri, Skip)? else {
                unreachable!("skip never omits")
            };
            org_star::StarSubject::Record(Box::new(org_star::Record {
                record: record.strong_ref(),
                extra_data: info_extra!(row, string.extra_data),
            }))
        }
        Subject::Uri(uri)
            if uri
                .collection()
                .is_some_and(|n| n.as_str() == <sh_tangled::repo::Repo>::NSID) =>
        {
            let Some(did) = resolve_repo(store, &uri, Skip)? else {
                unreachable!("skip never omits")
            };
            org_star::StarSubject::Repo(Box::new(org_star::Repo {
                identity: star.subject_did.unwrap_or(did),
                extra_data: None,
            }))
        }
        Subject::Uri(uri) => {
            let Some(record) = resolve(store, &uri, Skip)? else {
                unreachable!("skip never omits")
            };
            org_star::StarSubject::Record(Box::new(org_star::Record {
                record: record.strong_ref(),
                extra_data: None,
            }))
        }
    };

    Ok(basic(
        row,
        org_star::Star {
            created_at: row.created_at.clone(),
            subject,
            extra_data: info_extra!(row, star.extra_data),
        },
    )?
    .into())
}

fn graph_follow(_store: &Store, row: &Record) -> anyhow::Result<Migration> {
    let follow: legacy::GraphFollow = serde_json::from_str(&row.sh_record).context(Malformed)?;

    Ok(with_cid(
        AtUri::from_parts_owned(
            &row.sh_did,
            <org_tangled::graph::follow::Follow>::NSID,
            follow.subject.as_str(),
        )?,
        org_tangled::graph::follow::Follow {
            created_at: row.created_at.clone(),
            extra_data: info_extra!(row, follow.extra_data),
        },
    )?
    .into())
}

fn graph_vouch(store: &Store, row: &Record) -> anyhow::Result<Migration> {
    let vouch: legacy::GraphVouch = serde_json::from_str(&row.sh_record).context(Malformed)?;

    // legacy keyed the record by the vouchee's did; the org record carries it as a field
    let subject: Did = Did::new_owned(row.sh_rkey.to_string())
        .with_context(|| format!("vouch rkey {} is not a did", row.sh_rkey))
        .context(Malformed)?;
    let evidences = vouch
        .evidences
        .as_deref()
        .map(|evidences| {
            evidences
                .iter()
                .filter_map(|uri| resolve(store, uri, Omit).transpose())
                .map(|to| to.map(|to| to.strong_ref()))
                .collect::<anyhow::Result<Vec<_>>>()
        })
        .transpose()?;

    Ok(with_cid(
        AtUri::from_parts_owned(
            &row.sh_did,
            <org_tangled::graph::vouch::Vouch>::NSID,
            subject.as_str(),
        )?,
        org_tangled::graph::vouch::Vouch {
            kind: vouch.kind,
            evidences,
            reason: vouch.reason,
            created_at: row.created_at.clone(),
            extra_data: info_extra!(row, vouch.extra_data),
        },
    )?
    .into())
}

/// `sh.tangled.publicKey` -> `org.tangled.key.sshKey`
fn public_key(_store: &Store, row: &Record) -> anyhow::Result<Migration> {
    let key: legacy::PublicKey = serde_json::from_str(&row.sh_record).context(Malformed)?;

    Ok(basic(
        row,
        org_tangled::key::ssh_key::SshKey {
            name: key.name,
            public_key: key.key,
            usages: Some(vec!["auth".into(), "sign".into()]),
            created_at: row.created_at.clone(),
            extra_data: info_extra!(row, key.extra_data),
        },
    )?
    .into())
}

/// `sh.tangled.repo` -> `org.tangled.repo.declaration` + `org.tangled.repo.manifest` +
/// `org.tangled.label.definition[]`
fn repo(store: &Store, record: &Record) -> anyhow::Result<Migration> {
    let repo: legacy::Repo = serde_json::from_str(&record.sh_record).context(Malformed)?;

    // repos predating repo DIDs carry none in the body
    let repo_did = match repo.repo_did {
        Some(did) => did,
        None => store
            .repo_did(&record.sh_uri())?
            .context("repo carries no repoDid")?,
    };

    let name = match repo.name {
        Some(name) => Rkey::new_owned(name).context(Malformed)?,
        None => record.sh_rkey.clone(),
    };

    let declaration_org_uri = AtUri::from_parts_owned(
        &record.sh_did,
        <org_tangled::repo::declaration::Declaration>::NSID,
        &name.clone().to_ascii_lowercase(),
    )?;

    if let Some(holder) = name_holder(store, &record.sh_did, &name.as_str().to_ascii_lowercase())?
        && holder != repo_did
    {
        return Ok(Migration::noop(format!("name held by {holder}")));
    }

    let declaration = with_cid(
        declaration_org_uri.clone(),
        org_tangled::repo::declaration::Declaration {
            repo: repo_did.clone(),
            created_at: record.created_at.clone(),
            extra_data: None,
        },
    )?;
    // renames and moves leave several records claiming one repo DID; only the current one
    // gets the manifest, the others keep their declaration
    let current = crate::facts::current_repo(&repo_did)
        .with_context(|| format!("neither appview nor knot-current.csv knows {repo_did}"))
        .context(Blocked)?;
    if current != record.sh_uri() {
        return Ok(Migration {
            org_uri: Some(declaration_org_uri),
            org_records: vec![declaration],
            ..Migration::default()
        });
    }

    let manifest = with_editor(
        AtUri::from_parts_owned(
            &repo_did,
            <org_tangled::repo::manifest::Manifest>::NSID,
            "self",
        )?,
        org_tangled::repo::manifest::Manifest {
            created_at: record.created_at.clone(),
            declaration: org_tangled::repo::manifest::Declaration {
                owner: record.sh_did.clone(),
                name: name.into(),
                extra_data: None,
            },
            description: repo.description.map(|text| {
                match text.grapheme_indices(true).nth(140) {
                    Some((end, _)) => {
                        warn!(uri = %record.sh_uri(), "description truncated");
                        DefaultStr::new(&text[..end])
                    }
                    None => text,
                }
            }),
            spindle: Some(
                repo.spindle
                    .as_deref()
                    .map(did_from_hostname)
                    .transpose()?
                    .filter(|did| did.as_str() != "did:web:spindle.tangled.sh")
                    .unwrap_or(Did::raw("did:web:spindle.tangled.network".into())),
            ),
            topics: repo.topics,
            source: repo
                .source
                .map(|source| upstream_from_uri(store, source))
                .transpose()?
                .flatten(),
            website: repo.website.and_then(|uri| {
                if url::Url::parse(uri.as_str()).is_ok() {
                    return Some(uri);
                }
                let https = format!("https://{}", uri.as_str());
                match url::Url::parse(&https) {
                    Ok(_) => UriValue::new_owned(https).ok(),
                    Err(error) => {
                        warn!(uri = %record.sh_uri(), website = uri.as_str(), %error, "website dropped");
                        None
                    }
                }
            }),
            contribution_policy: Some(
                org_tangled::repo::manifest::ManifestContributionPolicy::Anyone,
            ),
            extra_data: None,
        },
        &record.sh_did,
    )?;

    let mut org_records = vec![declaration, manifest];
    let mut keys = std::collections::HashSet::new();
    for sh_uri in repo.labels.unwrap_or_default() {
        let Some(definition) = subscribed_label(store, &sh_uri)? else {
            continue;
        };
        for (key, name) in label_keys(&sh_uri, &definition)? {
            if !keys.insert(key.clone()) {
                continue;
            }
            org_records.push(with_editor(
                AtUri::from_parts_owned(
                    &repo_did,
                    <org_tangled::label::definition::Definition>::NSID,
                    &key,
                )?,
                org_tangled::label::definition::Definition {
                    color: definition.color.clone(),
                    created_at: definition
                        .created_at
                        .clone()
                        .unwrap_or_else(|| record.created_at.clone()),
                    name,
                    extra_data: None,
                },
                &record.sh_did,
            )?);
        }
    }

    Ok(Migration {
        org_uri: Some(declaration_org_uri.clone()),
        org_records,
        ..Migration::default()
    })
}

/// The repo DID that keeps `(owner, lowercase_name)`, `None` when only one claims it.
fn name_holder(store: &Store, owner: &Did, lowercase_name: &str) -> anyhow::Result<Option<Did>> {
    let claims = store.name_claims(owner, lowercase_name)?;
    let mut dids = claims.iter().collect::<Vec<_>>();
    dids.sort();
    dids.dedup();
    if dids.len() < 2 {
        return Ok(None);
    }
    crate::facts::name_holder(owner, lowercase_name, &dids)
        .with_context(|| format!("neither name-holders.csv nor appview says which repo {owner}/{lowercase_name} is"))
        .context(Blocked)
        .map(Some)
}

/// Copied into every subscribing repo instead; checked here so a malformed one ends up
/// `malformed` rather than `noop`.
fn label_definition(_store: &Store, row: &Record) -> anyhow::Result<Migration> {
    let _: legacy::LabelDefinition = serde_json::from_str(&row.sh_record).context(Malformed)?;
    Ok(Migration::noop("copied into subscribing repos"))
}

fn subscribed_label(
    store: &Store,
    sh_uri: &AtUri,
) -> anyhow::Result<Option<legacy::LabelDefinition>> {
    match store.record_body(sh_uri)? {
        Some((state, body)) if state == State::Noop.as_str() => Ok(Some(serde_json::from_str(&body)?)),
        Some((state, _)) if state == State::Pending.as_str() => {
            Err(anyhow::anyhow!("{sh_uri} is not migrated yet")).context(Blocked)
        }
        _ => Ok(None),
    }
}

/// `sh.tangled.label.op` -> a new version of its subject's ticket, plus
/// the definitions its free-form values need. Applied the way appview does: deletes before
/// adds, operands outside their definition's scope skipped, and an add to a single-valued
/// definition replacing the value it had.
fn label_op(store: &Store, row: &Record) -> anyhow::Result<Migration> {
    use org_tangled::label::definition::Definition;

    let op: legacy::LabelOp = serde_json::from_str(&row.sh_record).context(Malformed)?;
    let Some(ticket) = resolve(store, &op.subject, Skip)? else {
        unreachable!("skip never omits")
    };
    authorize(store, row, &ticket, false)?;
    if store.applied_since(&ticket.org_uri, row)? {
        return Ok(Migration::noop("superseded by a later action"));
    }
    let repo = Did::raw(ticket.org_uri.authority().as_str().into());
    let subject = op
        .subject
        .collection()
        .context("label op subject has no collection")?;
    let subscribed = store.repo_labels(&repo)?;

    let mut record = read_ticket(&ticket.org_record)?;
    let mut labels: Vec<DefaultStr> = record
        .tangled_labels
        .take()
        .unwrap_or_default()
        .into_iter()
        .map(|token| DefaultStr::new(token.key.0.as_str()))
        .collect();
    let mut assignees = record.assignees.take().unwrap_or_default();
    let mut definitions: Vec<Migrated> = Vec::new();

    let operands = (op.delete.iter().map(|operand| (false, operand)))
        .chain(op.add.iter().map(|operand| (true, operand)));
    for (add, operand) in operands {
        let Some(definition) = subscribed_label(store, &operand.key)? else {
            continue;
        };
        if let Some(scope) = &definition.scope
            && !scope.is_empty()
            && !scope.iter().any(|nsid| nsid.as_str() == subject.as_str())
        {
            continue;
        }
        let value_type = &definition.value_type;
        let multiple = definition.multiple.unwrap_or(false);

        if value_type.format.as_deref() == Some("did") {
            if !definition.name.eq_ignore_ascii_case("assignee") {
                continue;
            }
            let Ok(did) = Did::new_owned(operand.value.as_str()) else {
                continue;
            };
            if !add {
                assignees.retain(|assignee| *assignee != did);
                continue;
            }
            if !multiple {
                assignees.clear();
            }
            if !assignees.contains(&did) {
                assignees.push(did);
            }
            continue;
        }

        let rkey = operand
            .key
            .rkey()
            .context("label definition uri has no rkey")?;
        let base = label_base_key(&Rkey::new_owned(rkey.as_str())?, &definition);
        let valued = value_type.r#type != "null";
        let (key, name) = if valued {
            label_value_key(&base, &definition.name, &operand.value)
        } else {
            (base.as_str().into(), definition.name.clone())
        };
        if !add {
            labels.retain(|label| *label != key);
            continue;
        }
        if valued && !multiple {
            let prefix = format!("{base}:");
            labels.retain(|label| !label.starts_with(&prefix));
        }
        if !labels.contains(&key) {
            labels.push(key.clone());
        }

        let free_form = valued && value_type.r#enum.as_ref().is_none_or(Vec::is_empty);
        if free_form && subscribed.iter().any(|uri| uri == operand.key.as_str()) {
            let uri = AtUri::from_parts_owned(&repo, <Definition>::NSID, &key)?;
            if store.latest(&uri)?.is_none() && !definitions.iter().any(|made| made.org_uri == uri)
            {
                definitions.push(with_editor(
                    uri,
                    Definition {
                        color: definition.color.clone(),
                        created_at: row.created_at.clone(),
                        name,
                        extra_data: None,
                    },
                    &row.sh_did,
                )?);
            }
        }
    }

    record.tangled_labels = (!labels.is_empty())
        .then(|| {
            labels
                .into_iter()
                .map(|key| {
                    Ok(org_tangled::label::LabelToken {
                        key: RecordKey(Rkey::new_owned(key)?),
                        extra_data: None,
                    })
                })
                .collect::<anyhow::Result<_>>()
        })
        .transpose()?;
    record.assignees = (!assignees.is_empty()).then_some(assignees);
    let ticket = with_editor(ticket.org_uri, record, &row.sh_did)?;
    Ok(Migration {
        org_uri: Some(ticket.org_uri.clone()),
        org_records: std::iter::once(ticket).chain(definitions).collect(),
        ..Migration::default()
    })
}

/// the legacy rkey, or `name` when the rkey is a tid and `name` makes a record key
fn label_base_key(rkey: &Rkey, definition: &legacy::LabelDefinition) -> Rkey {
    if Tid::new(rkey.as_str()).is_err() {
        return rkey.clone();
    }
    Rkey::new_owned(definition.name.as_str()).unwrap_or_else(|_| rkey.clone())
}

/// `(rkey, name)` of each `org.tangled.label.definition` a subscription expands to: the bare
/// definition when it carries no value, one per enum value otherwise. Free-form values only
/// come from the ops using them, and did-valued labels are not labels any more.
fn label_keys(
    sh_uri: &AtUri,
    definition: &legacy::LabelDefinition,
) -> anyhow::Result<Vec<(DefaultStr, DefaultStr)>> {
    let rkey = sh_uri.rkey().context("label definition uri has no rkey")?;
    let key = label_base_key(&Rkey::new_owned(rkey.as_str())?, definition);
    let value_type = &definition.value_type;
    if value_type.r#type == "null" {
        return Ok(vec![(key.as_str().into(), definition.name.clone())]);
    }
    if value_type.format.as_deref() == Some("did") {
        return Ok(Vec::new());
    }
    Ok(value_type
        .r#enum
        .iter()
        .flatten()
        .map(|value| label_value_key(&key, &definition.name, value))
        .collect())
}

/// `(rkey, name)` of a valued label flattened to `key:value`, the rkey slugged where the value
/// has characters a record key can't
fn label_value_key(key: &Rkey, name: &str, value: &str) -> (DefaultStr, DefaultStr) {
    let mut rkey = format!("{key}:");
    let mut gap = false;
    for c in value.chars() {
        if c.is_ascii_alphanumeric() || "._:~-".contains(c) {
            rkey.push(c);
            gap = false;
        } else if !gap {
            rkey.push('-');
            gap = true;
        }
    }
    rkey.truncate(512);
    (rkey.into(), format!("{name}:{value}").into())
}

fn did_from_hostname(hostname: &str) -> Result<Did, AtStrError> {
    let authority = hostname.to_ascii_lowercase().replace(':', "%3A");
    Did::new_owned(format!("did:web:{authority}"))
}

fn upstream_from_uri(
    store: &Store,
    uri: UriValue,
) -> anyhow::Result<Option<org_tangled::repo::manifest::ManifestSource>> {
    use org_tangled::repo::manifest::ManifestSource;
    use org_tangled::repo::{SourceExternal, SourceTangled};

    let tangled = match &uri {
        UriValue::Did(did) => did.clone(),
        UriValue::At(sh_uri) => match resolve_repo(store, sh_uri, Omit)? {
            Some(did) => did,
            None => return Ok(None),
        },
        _ => {
            return Ok(Some(ManifestSource::SourceExternal(Box::new(
                SourceExternal {
                    uri,
                    extra_data: None,
                },
            ))));
        }
    };

    Ok(Some(ManifestSource::SourceTangled(Box::new(
        SourceTangled {
            did: tangled,
            extra_data: None,
        },
    ))))
}

const ARTIFACT_MAX_SIZE: usize = 50 << 20;

fn repo_artifact(store: &Store, row: &Record) -> anyhow::Result<Migration> {
    let artifact: legacy::RepoArtifact = serde_json::from_str(&row.sh_record).context(Malformed)?;

    let repo = match (&artifact.repo_did, &artifact.repo) {
        (Some(did), _) => Some(did.clone()),
        (None, Some(UriValue::Did(did))) => Some(did.clone()),
        (None, Some(UriValue::At(uri))) => resolve_repo(store, uri, Skip)?,
        _ => None,
    }
    .with_context(|| {
        let repo = artifact.repo.as_ref().map_or("", UriValue::as_str);
        format!("repo {repo:?} has no did")
    })?;

    let size = artifact.artifact.blob().size;
    if size > ARTIFACT_MAX_SIZE {
        warn!(uri = %row.sh_uri(), size, "artifact over the size limit dropped");
        return Ok(Migration::noop("artifact over 50 MiB"));
    }
    let oid: String = artifact
        .tag
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    let blobs = moved(&row.sh_did, &repo, std::slice::from_ref(&artifact.artifact));

    let record = with_editor(
        AtUri::from_parts_owned(
            &repo,
            <org_tangled::repo::artifact::Artifact>::NSID,
            row.sh_rkey.clone(),
        )?,
        org_tangled::repo::artifact::Artifact {
            artifact: artifact.artifact,
            created_at: row.created_at.clone(),
            extra_data: None,
            name: artifact.name,
            subject: org_tangled::git::oid::Oid {
                oid: DefaultStr::new(&oid),
                extra_data: None,
            },
        },
        &row.sh_did,
    )?;
    Ok(Migration {
        org_uri: Some(record.org_uri.clone()),
        org_records: vec![record],
        blobs,
        noop: None,
    })
}

fn moved(sh_owner: &Did, org_owner: &Did, blobs: &[BlobRef]) -> Vec<BlobCopy> {
    if *org_owner == *sh_owner {
        return Vec::new();
    }
    blobs
        .iter()
        .map(|blob| BlobCopy {
            did: org_owner.clone(),
            blob: blob.blob().clone(),
            source: Some(sh_owner.clone()),
            bytes: None,
        })
        .collect()
}

/// `sh.tangled.repo.collaborator` -> `org.tangled.graph.collaborator` owned by the repo +
/// `org.tangled.graph.attestation` owned by the collaborator
fn repo_collaborator(store: &Store, row: &Record) -> anyhow::Result<Migration> {
    let collaborator: legacy::RepoCollaborator =
        serde_json::from_str(&row.sh_record).context(Malformed)?;

    let repo = match (&collaborator.repo_did, &collaborator.repo) {
        (Some(did), _) => Some(did.clone()),
        (None, Some(UriValue::Did(did))) => Some(did.clone()),
        (None, Some(UriValue::At(uri))) => resolve_repo(store, uri, Skip)?,
        _ => None,
    }
    .with_context(|| {
        let repo = collaborator.repo.as_ref().map_or("", UriValue::as_str);
        format!("repo {repo:?} has no did")
    })?;
    if appview_owner(&repo)? != row.sh_did {
        return Err(anyhow::anyhow!("{} does not own {repo}", row.sh_did)).context(Unauthorized);
    }

    let record = with_editor(
        AtUri::from_parts_owned(
            &repo,
            <org_tangled::graph::collaborator::Collaborator>::NSID,
            collaborator.subject.as_str(),
        )?,
        org_tangled::graph::collaborator::Collaborator::<DefaultStr> {
            created_at: row.created_at.clone(),
            extra_data: None,
        },
        &row.sh_did,
    )?;
    let attestation = with_cid(
        AtUri::from_parts_owned(
            &collaborator.subject,
            <org_tangled::graph::attestation::Attestation>::NSID,
            &row.sh_rkey,
        )?,
        org_tangled::graph::attestation::Attestation {
            subject: record.strong_ref(),
            change: None,
            created_at: row.created_at.clone(),
            extra_data: None,
        },
    )?;

    Ok(Migration {
        org_uri: Some(record.org_uri.clone()),
        org_records: vec![record, attestation],
        ..Migration::default()
    })
}

/// `sh.tangled.repo.issue` -> `org.tangled.track.ticket` owned by the repo +
/// `org.tangled.cob.attestation` owned by the issue's author
fn repo_issue(store: &Store, row: &Record) -> anyhow::Result<Migration> {
    let issue: legacy::RepoIssue = serde_json::from_str(&row.sh_record).context(Malformed)?;

    let repo = match (&issue.repo_did, &issue.repo) {
        (Some(did), _) => Some(did.clone()),
        (None, Some(UriValue::Did(did))) => Some(did.clone()),
        (None, Some(UriValue::At(uri))) => resolve_repo(store, uri, Skip)?,
        _ => None,
    }
    .with_context(|| {
        let repo = issue.repo.as_ref().map_or("", UriValue::as_str);
        format!("repo {repo:?} has no did")
    })?;


    let blobs = moved(&row.sh_did, &repo, issue.blobs.as_deref().unwrap_or_default());

    let uri = ticket_uri(store, row, &repo)?;
    let (state, tangled_labels, assignees) = carried(store, &uri)?;
    let ticket = with_editor(
        uri,
        org_tangled::track::ticket::Ticket {
            body: issue
                .body
                .map(|text| org_tangled::markup::markdown::Markdown {
                    text: markdown_text(row, rewrite_blob_links(&text, &repo)),
                    blobs: issue.blobs.map(markdown_blobs),
                    extra_data: None,
                }),
            created_at: row.created_at.clone(),
            labels: None,
            state,
            tangled_labels,
            target_branch: None,
            title: markdown_inline(row, issue.title),
            assignees,
            extra_data: None,
        },
        &row.sh_did,
    )?;
    let attestation = with_cid(
        AtUri::from_parts_owned(
            &row.sh_did,
            <org_tangled::graph::attestation::Attestation>::NSID,
            &row.sh_rkey,
        )?,
        org_tangled::graph::attestation::Attestation {
            subject: ticket.strong_ref(),
            change: None, // TODO: fill this
            created_at: row.created_at.clone(),
            extra_data: None,
        },
    )?;

    Ok(Migration {
        org_uri: Some(ticket.org_uri.clone()),
        org_records: vec![ticket, attestation],
        blobs,
        noop: None,
    })
}

/// The one the record already got, appview's issue number, or the repo's next ticket number:
/// everything pointing at the first ticket would otherwise be left behind.
fn ticket_uri(store: &Store, row: &Record, repo: &Did) -> anyhow::Result<AtUri> {
    if let Some(uri) = &row.org_uri {
        return Ok(uri.clone());
    }
    let number = match crate::facts::issue_id(row.sh_uri().as_str(), Some(repo)) {
        Some(number) => number,
        None => store
            .next_ticket_id(repo)?
            .with_context(|| format!("repo {repo} has no ticket counter"))?,
    };
    Ok(AtUri::from_parts_owned(
        repo,
        <org_tangled::track::ticket::Ticket>::NSID,
        number.to_string(),
    )?)
}

const TRUNCATED: &str = "\n\n[truncated during 1.0 migration]";

/// cut to knot2's 262144 bytes and 65536 graphemes, the cut marked
fn markdown_text(row: &Record, text: String) -> DefaultStr {
    const MAX_BYTES: usize = 262144;
    const MAX_GRAPHEMES: usize = 65536;
    let graphemes = text.graphemes(true).count();
    if text.len() <= MAX_BYTES && graphemes <= MAX_GRAPHEMES {
        return text.into();
    }
    warn!(uri = %row.sh_uri(), bytes = text.len(), graphemes, "markdown text truncated");
    let end = text
        .grapheme_indices(true)
        .take(MAX_GRAPHEMES - TRUNCATED.graphemes(true).count())
        .map(|(at, grapheme)| at + grapheme.len())
        .take_while(|end| *end <= MAX_BYTES - TRUNCATED.len())
        .last()
        .unwrap_or(0);
    format!("{}{TRUNCATED}", &text[..end]).into()
}

fn markdown_inline(row: &Record, text: DefaultStr) -> org_tangled::markup::markdown::Inline {
    let graphemes = text.graphemes(true).count();
    let text = if text.len() <= 1024 && graphemes <= 256 {
        text
    } else {
        warn!(uri = %row.sh_uri(), bytes = text.len(), graphemes, "inline text truncated");
        let end = text
            .grapheme_indices(true)
            .take(256)
            .map(|(at, grapheme)| at + grapheme.len())
            .take_while(|end| *end <= 1024)
            .last()
            .unwrap_or(0);
        DefaultStr::new(&text[..end])
    };
    let text = if text.trim().is_empty() {
        DefaultStr::new_static("Untitled")
    } else {
        text
    };
    org_tangled::markup::markdown::Inline {
        text,
        extra_data: None,
    }
}

/// `blob+at://<did>/<cid>` -> `https://tangled.org/blob/<owner>/<cid>`, where `moved()`
/// copies the blob to, whether or not it is in `blobs`. Anything that is not a valid did
/// and cid stays as it is.
fn rewrite_blob_links(text: &str, owner: &Did) -> String {
    static BLOB_AT: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r"blob\+at://(did:[a-z]+:[a-zA-Z0-9._:%-]*[a-zA-Z0-9._-])/(b[a-z2-7]+)\b")
            .unwrap()
    });
    BLOB_AT
        .replace_all(text, |caps: &regex::Captures| {
            let (did, cid) = (&caps[1], &caps[2]);
            if Did::new(did).is_ok() && cid::Cid::try_from(cid).is_ok() {
                format!("https://tangled.org/blob/{owner}/{cid}")
            } else {
                caps[0].to_owned()
            }
        })
        .into_owned()
}

fn markdown_blobs(blobs: Vec<BlobRef>) -> Vec<org_tangled::markup::markdown::MarkdownBlobsItem> {
    blobs
        .into_iter()
        .map(|blob| org_tangled::markup::embed::image::Image {
            image: blob,
            extra_data: None,
        })
        .map(|image| org_tangled::markup::markdown::MarkdownBlobsItem::Image(Box::new(image)))
        .collect()
}

/// `sh.tangled.repo.issue.state` -> a new version of the issue's ticket
fn repo_issue_state(store: &Store, row: &Record) -> anyhow::Result<Migration> {
    let state: legacy::RepoIssueState = serde_json::from_str(&row.sh_record).context(Malformed)?;
    let value = match state.state.as_str().rsplit('.').next() {
        Some("open") => "open",
        Some("closed") => "closed",
        _ => return Err(anyhow::anyhow!("unknown issue state {}", state.state)).context(Malformed),
    };
    update_ticket_state(store, row, &state.issue, value)
}

/// `sh.tangled.repo.pull` -> `org.tangled.track.ticket` owned by the repo +
/// `org.tangled.graph.attestation` owned by the pull's author + `org.tangled.review.patch`
/// owned by the repo, for the pulls merge-base.csv has.
fn repo_pull(store: &Store, row: &Record) -> anyhow::Result<Migration> {
    let pull: legacy::RepoPull = serde_json::from_str(&row.sh_record).context(Malformed)?;
    let target = pull.target.unwrap_or_default();

    let spellings: Vec<UriValue> = [pull.target_repo, target.repo, target.repo_did]
        .into_iter()
        .flatten()
        .filter(|value| !value.as_str().is_empty())
        .collect();
    let did = spellings.iter().find_map(|value| match value {
        UriValue::Did(did) => Some(did.clone()),
        _ => None,
    });
    let repo = match (did, spellings.first()) {
        (Some(did), _) => Some(did),
        (None, Some(UriValue::At(uri))) => resolve_repo(store, uri, Skip)?,
        _ => None,
    }
    .with_context(|| {
        let repo = spellings.first().map_or("", UriValue::as_str);
        format!("pull target repo {repo:?} has no did")
    })?;

    let source = pull.source.unwrap_or_default();
    let source_branch = source
        .branch
        .or(pull.source_branch)
        .filter(|branch| !branch.is_empty());
    let source_repo = match [source.repo_did, source.repo]
        .into_iter()
        .flatten()
        .find(|value| !value.as_str().is_empty())
    {
        None => Some(repo.clone()),
        Some(UriValue::Did(did)) => Some(did),
        Some(UriValue::At(uri)) => resolve_repo(store, &uri, Omit).ok().flatten(),
        Some(_) => None,
    };

    let target_branch = target
        .branch
        .or(pull.target_branch)
        .map(|branch| DefaultStr::new(branch.strip_prefix("refs/heads/").unwrap_or(&branch)))
        .filter(|branch| !branch.is_empty())
        .context("pull has no target branch")
        .context(Malformed)?;


    let blobs = moved(&row.sh_did, &repo, pull.blobs.as_deref().unwrap_or_default());

    let uri = ticket_uri(store, row, &repo)?;
    let (state, tangled_labels, assignees) = carried(store, &uri)?;
    let ticket = with_editor(
        uri,
        org_tangled::track::ticket::Ticket {
            body: pull
                .body
                .map(|text| org_tangled::markup::markdown::Markdown {
                    text: markdown_text(row, rewrite_blob_links(&text, &repo)),
                    blobs: pull.blobs.map(markdown_blobs),
                    extra_data: None,
                }),
            created_at: row.created_at.clone(),
            labels: None,
            state,
            tangled_labels,
            target_branch: Some(target_branch),
            title: markdown_inline(row, pull.title),
            assignees,
            extra_data: None,
        },
        &row.sh_did,
    )?;

    let attestation = with_cid(
        AtUri::from_parts_owned(
            &row.sh_did,
            <org_tangled::graph::attestation::Attestation>::NSID,
            &row.sh_rkey,
        )?,
        org_tangled::graph::attestation::Attestation {
            subject: ticket.strong_ref(),
            change: None, // TODO: fill this
            created_at: row.created_at.clone(),
            extra_data: None,
        },
    )?;

    let mut org_records = vec![ticket, attestation];
    if let Some((tip, base)) = crate::facts::merge_base(&row.sh_uri()) {
        let oid = |oid: &str| org_tangled::git::oid::Oid {
            oid: DefaultStr::new(oid),
            extra_data: None,
        };
        let patch = org_tangled::review::patch::Patch {
            ticket: RecordKey(Rkey::new_owned(
                org_records[0]
                    .org_uri
                    .rkey()
                    .context("ticket uri has no rkey")?
                    .as_str(),
            )?),
            base: oid(base),
            head: oid(tip),
            source: source_repo
                .zip(source_branch)
                .map(|(repo, branch)| org_tangled::review::patch::Source {
                    repo,
                    branch,
                    extra_data: None,
                }),
            created_at: row.created_at.clone(),
            extra_data: None,
        };
        let mut patch = with_editor(org_records[0].org_uri.clone(), patch, &row.sh_did)?;
        patch.org_uri = AtUri::from_parts_owned(
            &repo,
            <org_tangled::review::patch::Patch>::NSID,
            patch.org_cid.as_str(),
        )?;
        org_records.push(patch);
    }

    Ok(Migration {
        org_uri: Some(org_records[0].org_uri.clone()),
        org_records,
        blobs,
        noop: None,
    })
}

/// `sh.tangled.repo.pull.status` -> a new version of the pull's ticket
fn repo_pull_status(store: &Store, row: &Record) -> anyhow::Result<Migration> {
    let status: legacy::RepoPullStatus = serde_json::from_str(&row.sh_record).context(Malformed)?;
    let value = match status.status.as_str().rsplit('.').next() {
        Some("open") => "open",
        Some("closed") => "closed",
        Some("merged") => "completed",
        _ => {
            return Err(anyhow::anyhow!("unknown pull status {}", status.status))
                .context(Malformed);
        }
    };
    update_ticket_state(store, row, &status.pull, value)
}

fn update_ticket_state(
    store: &Store,
    row: &Record,
    subject: &AtUri,
    state: &str,
) -> anyhow::Result<Migration> {
    let Some(ticket) = resolve(store, subject, Skip)? else {
        unreachable!("skip never omits")
    };
    authorize(store, row, &ticket, subject.authority().as_str() == row.sh_did.as_str())?;
    if store.applied_since(&ticket.org_uri, row)? {
        return Ok(Migration::noop("superseded by a later action"));
    }
    let mut record = read_ticket(&ticket.org_record)?;
    record.state = state.into();
    Ok(with_editor(ticket.org_uri, record, &row.sh_did)?.into())
}

const TANGLED_DID: &str = "did:plc:wshs7t2adsemcrrd4snkeqli";

/// appview's check for state and label actions: the subject's author when `by_author` counts,
/// tangled, the repo's owner, or one of their collaborators.
fn authorize(store: &Store, row: &Record, ticket: &Migrated, by_author: bool) -> anyhow::Result<()> {
    let repo = Did::raw(ticket.org_uri.authority().as_str().into());
    let owner = appview_owner(&repo)?;
    if by_author
        || row.sh_did.as_str() == TANGLED_DID
        || row.sh_did == owner
        || crate::facts::is_collaborator(&repo, &row.sh_did)
        || store.is_collaborator(&row.sh_did, &repo, &owner)?
    {
        return Ok(());
    }
    Err(anyhow::anyhow!("{} may not act on {repo}", row.sh_did)).context(Unauthorized)
}

fn appview_owner(repo: &Did) -> anyhow::Result<Did> {
    crate::facts::owner(repo)
        .with_context(|| format!("neither appview nor knot-current.csv knows the owner of {repo}"))
        .context(Blocked)
}

/// state, labels and assignees of the latest version
fn carried(store: &Store, ticket: &AtUri) -> anyhow::Result<Carried> {
    Ok(match store.latest(ticket)? {
        Some(latest) => {
            let latest: org_tangled::track::ticket::Ticket =
                serde_json::from_str(&latest.org_record)?;
            (latest.state, latest.tangled_labels, latest.assignees)
        }
        None => ("open".into(), None, None),
    })
}

type Carried = (
    DefaultStr,
    Option<Vec<org_tangled::label::LabelToken>>,
    Option<Vec<Did>>,
);

fn string_(_store: &Store, row: &Record) -> anyhow::Result<Migration> {
    let string_: legacy::String = serde_json::from_str(&row.sh_record)?;

    let bytes = string_.contents.as_bytes().to_vec();
    let content = Blob {
        r#ref: CidLink(Cid::Str(DefaultStr::new(&raw_cid(&bytes)?))),
        mime_type: MimeType::new("text/plain".into()),
        size: bytes.len(),
    };

    let record = basic(
        row,
        org_tangled::snippet::string::SnippetString {
            created_at: row.created_at.clone(),
            description: string_.description,
            snippet: org_tangled::snippet::string::TextFile {
                content: BlobRef::Blob(content.clone()),
                name: string_.filename,
                extra_data: None,
            },
            extra_data: info_extra!(row, string_.extra_data),
        },
    )?;
    Ok(Migration {
        org_uri: Some(record.org_uri.clone()),
        org_records: vec![record],
        blobs: vec![BlobCopy {
            did: row.sh_did.clone(),
            blob: content,
            source: None,
            bytes: Some(bytes),
        }],
        noop: None,
    })
}

/// the cid a PDS gives these bytes on upload
fn raw_cid(bytes: &[u8]) -> anyhow::Result<String> {
    use sha2::Digest;
    let hash = cid::multihash::Multihash::<64>::wrap(0x12, &sha2::Sha256::digest(bytes))?;
    Ok(cid::Cid::new_v1(0x55, hash).to_string())
}

/// The repo, when the subject is a ticket or a comment on one.
fn derive_owner(subject: &Migrated) -> Option<Did> {
    let follows = match subject.org_uri.collection()?.as_str() {
        <org_tangled::track::ticket::Ticket>::NSID => true,
        <org_tangled::feed::comment::Comment>::NSID => {
            let comment: org_tangled::feed::comment::Comment =
                serde_json::from_str(&subject.org_record).expect("our own org comment");
            comment
                .subject
                .uri
                .collection()
                .is_some_and(|nsid| nsid.as_str() == <org_tangled::track::ticket::Ticket>::NSID)
        }
        _ => false,
    };
    follows.then(|| Did::raw(subject.org_uri.authority().as_str().into()))
}

/// What to do with a reference whose target is gone: deleted, malformed, skipped, noop,
/// blocklisted or unauthorized.
#[derive(Clone, Copy)]
enum Action {
    /// mark the record `skipped`
    Skip,
    /// drop the reference: remove it from its list or field, or fill a strongRef with
    /// `NULL_CID`, whichever the field allows
    Omit,
}

use Action::*;

fn resolve(store: &Store, sh_uri: &AtUri, action: Action) -> anyhow::Result<Option<Migrated>> {
    use crate::store::MigrateState;
    match store.migrated(sh_uri)? {
        MigrateState::Ready(migrated) => Ok(Some(migrated)),
        MigrateState::Deleted | MigrateState::Ignored => gone(sh_uri, action),
        MigrateState::Pending | MigrateState::Missing => {
            Err(anyhow::anyhow!("{sh_uri} is not migrated yet")).context(Blocked)
        }
    }
}

/// Only deleted, malformed or skipped repo records are gone here: an ignored one still names
/// its repo DID.
fn resolve_repo(store: &Store, sh_uri: &AtUri, action: Action) -> anyhow::Result<Option<Did>> {
    if let crate::store::MigrateState::Deleted = store.migrated(sh_uri)? {
        return gone(sh_uri, action);
    }
    store
        .repo_did(sh_uri)?
        .with_context(|| format!("failed to lookup repo: {sh_uri}"))
        .map(Some)
}

fn gone<T>(sh_uri: &AtUri, action: Action) -> anyhow::Result<Option<T>> {
    match action {
        Omit => Ok(None),
        Skip => Err(anyhow::anyhow!("{sh_uri} is gone")).context(Skipped),
    }
}

/// Errors `migrate()` tags with the state they leave the record in. Untagged errors are retried.
#[derive(Debug)]
enum Mark {
    Malformed,
    Skipped,
    /// retries untouched
    Blocked,
    Unauthorized,
}
use Mark::*;

impl std::fmt::Display for Mark {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str(match self {
            Malformed => "malformed record body",
            Skipped => "skipped",
            Blocked => "blocked",
            Unauthorized => "unauthorized",
        })
    }
}

/// `$type` and `x-tngl-editor` come back in the flattened `extra_data`
fn read_ticket(json: &str) -> anyhow::Result<org_tangled::track::ticket::Ticket> {
    let mut ticket: org_tangled::track::ticket::Ticket = serde_json::from_str(json)?;
    ticket.extra_data = None;
    Ok(ticket)
}

/// `with_cid` for a record the repo owns, naming `editor` as the one who wrote this version
fn with_editor<T: Serialize>(uri: AtUri, record: T, editor: &Did) -> anyhow::Result<Migrated> {
    let mut value = serde_json::to_value(record)?;
    value
        .as_object_mut()
        .context("a record serialises to an object")?
        .insert("x-tngl-editor".into(), editor.as_str().into());
    knot2_shape(&uri, &mut value)?;
    with_cid(uri, value)
}

/// what knot2 stores when it re-encodes the record: `$type` on nested markup and embeds,
/// uppercase label colors, a ticket's empty `blobs` dropped, `createdAt` in whole UTC seconds
fn knot2_shape(uri: &AtUri, value: &mut serde_json::Value) -> anyhow::Result<()> {
    use serde_json::Value;
    let tag = |value: &mut Value, field: &str, kind: &str| {
        if let Some(object) = value.get_mut(field).and_then(Value::as_object_mut) {
            object.insert("$type".into(), kind.into());
        }
    };
    let collection = uri.collection();
    match collection.as_ref().map(|nsid| nsid.as_str()) {
        Some(<org_tangled::track::ticket::Ticket>::NSID) => {
            tag(value, "title", "org.tangled.markup.markdown#inline");
            tag(value, "body", "org.tangled.markup.markdown");
            if let Some(body) = value.get_mut("body").and_then(Value::as_object_mut)
                && body.get("blobs").and_then(Value::as_array).is_some_and(Vec::is_empty)
            {
                body.remove("blobs");
            }
        }
        Some(<org_tangled::feed::comment::Comment>::NSID) => {
            tag(value, "body", "org.tangled.markup.markdown");
            tag(value, "embed", "org.tangled.embed.commit");
        }
        Some(<org_tangled::label::definition::Definition>::NSID) => {
            if let Some(Value::String(color)) = value.get_mut("color") {
                color.make_ascii_uppercase();
            }
        }
        _ => return Ok(()),
    }
    if let Some(Value::String(created_at)) = value.get_mut("createdAt") {
        let at = chrono::DateTime::parse_from_rfc3339(created_at)
            .with_context(|| format!("createdAt {created_at:?}"))?;
        *created_at = chrono::DateTime::from_timestamp(at.timestamp(), 0)
            .with_context(|| format!("createdAt {created_at:?}"))?
            .to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
    }
    Ok(())
}

fn with_cid<T: Serialize>(uri: AtUri, record: T) -> anyhow::Result<Migrated> {
    // hashed from the json, as the PDS does: a `Cid::Str` link serialises to cbor as a
    // string, not a tag-42 link
    let ipld = json_to_ipld(serde_json::to_value(&record)?)?;
    let cid: Cid = jacquard_repo::mst::util::compute_cid(&serde_ipld_dagcbor::to_vec(&ipld)?)
        .map_err(|error| anyhow::anyhow!("{error}"))?
        .into();
    Ok(Migrated {
        org_uri: uri,
        // the string form: a parsed cid serialises to json as a byte array, which would not
        // match the same strongRef read back out of `migrated`
        org_cid: Cid::Str(cid.as_str().into()),
        org_record: serde_json::to_string(&record)?,
    })
}

fn json_to_ipld(value: serde_json::Value) -> anyhow::Result<Ipld> {
    use serde_json::Value;
    Ok(match value {
        Value::Null => Ipld::Null,
        Value::Bool(b) => Ipld::Bool(b),
        Value::Number(n) => Ipld::Integer(
            n.as_i64()
                .ok_or_else(|| anyhow::anyhow!("{n} is not an integer"))?
                .into(),
        ),
        Value::String(s) => Ipld::String(s),
        Value::Array(items) => Ipld::List(
            items
                .into_iter()
                .map(json_to_ipld)
                .collect::<Result<_, _>>()?,
        ),
        Value::Object(map) => match map.get("$link") {
            Some(Value::String(link)) if map.len() == 1 => {
                Ipld::Link(ipld_core::cid::Cid::try_from(link.as_str())?)
            }
            _ => Ipld::Map(
                map.into_iter()
                    .map(|(k, v)| Ok((k, json_to_ipld(v)?)))
                    .collect::<anyhow::Result<_>>()?,
            ),
        },
    })
}

/// same authority, same rkey
fn basic<T: Collection + Serialize>(row: &Record, org_record: T) -> anyhow::Result<Migrated> {
    with_cid(
        AtUri::from_parts_owned(&row.sh_did, T::NSID, &row.sh_rkey)?,
        org_record,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blob_links_rewrites_valid_only() {
        let cid = "bafkreidmoz4fmari4cr7rspnpknyo446glefcibud63mles54nmtkiidue";
        let repo = Did::new_owned("did:plc:repo").unwrap();
        assert_eq!(
            rewrite_blob_links(
                &format!(
                    "![a](blob+at://did:plc:4d3footpr6lgq6hy5m74xdmm/{cid}) <img src=\"blob+at://did:web:a.b-c/{cid}\"> (<blob+at://did:plc:x/{cid}>) `blob+at://did:plc:user/aaabbbccc` blob+at://did/cid"
                ),
                &repo
            ),
            format!(
                "![a](https://tangled.org/blob/did:plc:repo/{cid}) <img src=\"https://tangled.org/blob/did:plc:repo/{cid}\"> (<https://tangled.org/blob/did:plc:repo/{cid}>) `blob+at://did:plc:user/aaabbbccc` blob+at://did/cid"
            )
        );
    }

    #[test]
    fn blob_link_cid_ignores_cid_repr() {
        let blob = |cid| -> Blob {
            Blob {
                r#ref: CidLink(cid),
                mime_type: MimeType::new("text/plain".into()),
                size: 0,
            }
        };
        let uri = AtUri::new_owned("at://did:plc:x/a.b.c/r").unwrap();
        let str_ = with_cid(uri.clone(), blob(NULL_CID)).unwrap();
        let ipld = with_cid(uri, blob(Cid::ipld(NULL_CID.to_ipld().unwrap()))).unwrap();
        assert_eq!(str_.org_cid, ipld.org_cid);
    }

    #[test]
    fn legacy_type_does_not_leak() {
        let store = Store::open(Path::new(":memory:")).unwrap();
        let row = |nsid: &str, json: &str| Record {
            seq: 0,
            sh_did: Did::new_owned("did:plc:alice").unwrap(),
            sh_nsid: Nsid::new_owned(nsid).unwrap(),
            sh_rkey: Rkey::new_owned("3labc").unwrap(),
            sh_cid: None,
            sh_record: json.into(),
            created_at: jacquard_common::types::string::Datetime::now(),
            note: None,
            org_uri: None,
        };
        for (nsid, json) in [
            (
                "sh.tangled.feed.star",
                r#"{"$type":"sh.tangled.feed.star","subject":{"$type":"sh.tangled.feed.star#repo","did":"did:plc:repo"},"createdAt":"2026-01-01T00:00:00Z"}"#,
            ),
            (
                "sh.tangled.graph.follow",
                r#"{"$type":"sh.tangled.graph.follow","subject":"did:plc:bob","createdAt":"2026-01-01T00:00:00Z"}"#,
            ),
        ] {
            let migration = migrate(&store, &row(nsid, json)).unwrap();
            let record = &migration.org_records[0].org_record;
            assert!(!record.contains("sh.tangled"), "{record}");
        }
    }
}
