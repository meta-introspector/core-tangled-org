use std::collections::HashMap;

use tangled_template::{Object, Value};

use crate::model::{Comment, Kind, LabelDef, Profile, Ticket};

pub fn state_label(state: &str) -> &str {
    match state {
        "completed" | "merged" => "closed",
        _ => state,
    }
}

pub fn timestamp(text: &str) -> Value {
    Value::Timestamp(
        text.parse::<jiff::Timestamp>()
            .unwrap_or(jiff::Timestamp::UNIX_EPOCH),
    )
}

pub fn account(did: &str, known: Option<&str>) -> Object {
    let known = known.filter(|handle| !handle.is_empty() && *handle != "handle.invalid");
    Object::new("Account", known.unwrap_or(did))
        .with("name", known.unwrap_or(did))
        .with("handle", known.unwrap_or_default())
        .with("did", did)
}

fn profile(profile: &Profile) -> Object {
    account(&profile.did, profile.handle.as_deref())
}

fn rkey_in(uri: &str) -> &str {
    uri.rsplit('/').next().unwrap_or_default()
}

fn comment_object(comment: &Comment) -> Object {
    let body = comment
        .body
        .as_ref()
        .map(|b| b.text.trim().to_owned())
        .unwrap_or_default();
    let ticket = comment
        .subject
        .as_ref()
        .map(|subject| rkey_in(&subject.uri))
        .unwrap_or_default();
    Object::new("Comment", body.clone())
        .with("id", rkey_in(&comment.uri))
        .with("at_uri", comment.uri.as_str())
        .with("ticket", Object::new("Id", ticket).with("key", ticket))
        .with("author", profile(&comment.author))
        .with("body", body)
        .with("created", timestamp(&comment.created_at))
        .with(
            "reply_to",
            comment
                .reply_to
                .as_ref()
                .map(|parent| rkey_in(&parent.uri))
                .unwrap_or_default(),
        )
        .with(
            "commit",
            comment
                .embed
                .as_ref()
                .map(|pin| pin.commit.as_str())
                .unwrap_or_default(),
        )
}

pub fn comment(comment: &Comment) -> Value {
    Value::from(comment_object(comment))
}

#[derive(Debug, Clone, Copy, Default)]
pub struct CommentExtras<'a> {
    pub kind: Option<Kind>,
    pub ticket_title: &'a str,
    pub url: Option<&'a str>,
}

pub fn comment_view(comment: &Comment, extras: CommentExtras<'_>) -> Value {
    let mut object = comment_object(comment);
    object.set("kind", extras.kind.map(Kind::noun).unwrap_or_default());
    object.set("ticket_title", extras.ticket_title);
    object.set("url", extras.url.unwrap_or_default());
    Value::from(object)
}

fn parent_of<'a>(comment: &'a Comment, comments: &[Comment]) -> Option<&'a str> {
    comment
        .reply_to
        .as_ref()
        .map(|parent| parent.uri.as_str())
        .filter(|uri| comments.iter().any(|other| other.uri == *uri))
}

fn threaded(comments: &[Comment]) -> Vec<&Comment> {
    let mut ordered = Vec::with_capacity(comments.len());
    for top in comments
        .iter()
        .filter(|comment| parent_of(comment, comments).is_none())
    {
        ordered.push(top);
        ordered.extend(
            comments
                .iter()
                .filter(|comment| parent_of(comment, comments) == Some(top.uri.as_str())),
        );
    }
    ordered
}

#[derive(Debug, Clone, Copy, Default)]
pub struct Extras<'a> {
    pub url: Option<&'a str>,
    pub repo: &'a str,
    pub labels: &'a [LabelDef],
    pub comments: Option<&'a [Comment]>,
    pub handles: Option<&'a HashMap<String, String>>,
    pub source_branch: &'a str,
}

pub fn ticket(kind: Kind, ticket: &Ticket, extras: Extras<'_>) -> Value {
    let state = state_label(&ticket.state);
    let labels = ticket.tangled_labels.iter().map(|token| {
        let definition = extras.labels.iter().find(|label| label.key == token.key);
        let name = definition.map_or(token.key.as_str(), |label| label.name.as_str());
        let color = definition
            .and_then(|label| label.color)
            .map(|(r, g, b)| format!("#{r:02x}{g:02x}{b:02x}"))
            .unwrap_or_default();
        Value::from(
            Object::new("Label", name)
                .with("name", name)
                .with("key", token.key.as_str())
                .with("color", color),
        )
    });
    let assignees = ticket.assignees.iter().map(|did| {
        let known = extras.handles.and_then(|handles| handles.get(did));
        Value::from(account(did, known.map(String::as_str)))
    });
    let mut object = Object::new("Ticket", ticket.title.text.clone())
        .with(
            "id",
            Object::new("Id", ticket.rkey()).with("key", ticket.rkey()),
        )
        .with("title", ticket.title.text.clone())
        .with(
            "body",
            ticket
                .body
                .as_ref()
                .map(|b| b.text.trim().to_owned())
                .unwrap_or_default(),
        )
        .with(
            "state",
            Object::new("State", state)
                .with("name", state)
                .with("is_open", state == "open")
                .with("is_closed", state == "closed"),
        )
        .with("author", profile(&ticket.author))
        .with("labels", Value::list(labels))
        .with("assignees", Value::list(assignees))
        .with("created", timestamp(&ticket.created_at))
        .with("url", extras.url.unwrap_or_default())
        .with("kind", kind.noun())
        .with("is_pull", kind == Kind::Pull)
        .with(
            "target_branch",
            ticket.target_branch.clone().unwrap_or_default(),
        )
        .with("source_branch", extras.source_branch)
        .with("repo", extras.repo)
        .with("at_uri", ticket.uri.clone());
    if let Some(comments) = extras.comments {
        object.set(
            "comments",
            Value::list(threaded(comments).into_iter().map(comment)),
        );
    }
    Value::from(object)
}

#[derive(Debug, Clone, Default)]
pub struct RepoFields {
    pub slug: String,
    pub name: String,
    pub owner_did: String,
    pub owner_handle: Option<String>,
    pub did: String,
    pub knot: String,
    pub description: String,
    pub website: String,
    pub spindle: String,
    pub topics: Vec<String>,
    pub default_branch: String,
    pub object_format: String,
    pub source: String,
    pub contribution_policy: String,
    pub url: String,
    pub uri: String,
}

pub fn repo(fields: RepoFields) -> Value {
    Value::from(
        Object::new("Repo", fields.slug.clone())
            .with("slug", fields.slug)
            .with("name", fields.name)
            .with(
                "owner",
                account(&fields.owner_did, fields.owner_handle.as_deref()),
            )
            .with("did", fields.did)
            .with("knot", fields.knot)
            .with("description", fields.description)
            .with("website", fields.website)
            .with("spindle", fields.spindle)
            .with(
                "topics",
                Value::list(fields.topics.into_iter().map(Value::from)),
            )
            .with("default_branch", fields.default_branch)
            .with("object_format", fields.object_format)
            .with("source", fields.source)
            .with("contribution_policy", fields.contribution_policy)
            .with("url", fields.url)
            .with("at_uri", fields.uri),
    )
}

pub fn collaborator(did: &str, known: Option<&str>, since: &str) -> Value {
    let name = known
        .filter(|handle| !handle.is_empty() && *handle != "handle.invalid")
        .unwrap_or(did);
    Value::from(
        Object::new("Collaborator", name)
            .with("user", account(did, known))
            .with("since", timestamp(since)),
    )
}

pub fn listing(kind: &str, count: usize) -> Value {
    Value::from(
        Object::new("Listing", kind)
            .with("kind", kind)
            .with("count", i64::try_from(count).unwrap_or(i64::MAX)),
    )
}
