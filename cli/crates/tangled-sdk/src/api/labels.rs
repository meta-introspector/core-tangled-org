//! The label API.
//!
//! A repository defines its labels as records on its knot. A ticket refers to
//! a label by the record key of its definition: the **label key**. The SDK
//! makes the key from the name, for example `good first issue` has the key
//! `good-first-issue`. The calls that take labels accept a label key or a label
//! name.
//!
//! This page shows all the calls on the label definitions of a repository. Get a
//! [`LabelHandler`] with
//! [`RepoHandler::labels`](crate::repos::RepoHandler#method.labels).
//!
//! # Create
//!
//! Define a new label for the repository. The name is required. The color is a
//! hex color.
//!
//! ```no_run
//! use tangled::repos::RepoHandler;
//!
//! # async fn run(repo: RepoHandler) -> tangled::Result<()> {
//! let written = repo
//!     .labels()
//!     .create()
//!     .name("good first issue")
//!     .color("#2da44e")
//!     .send()
//!     .await?;
//! println!("defined {}", written.rkey());
//! # Ok(())
//! # }
//! ```
//!
//! # Read
//!
//! Read one definition by its key or its name.
//!
//! ```no_run
//! use tangled::repos::RepoHandler;
//!
//! # async fn run(repo: RepoHandler) -> tangled::Result<()> {
//! let bug = repo
//!     .labels()
//!     .read("bug")
//!     .send()
//!     .await?;
//! println!("{} has the color {:?}", bug.name, bug.color);
//! # Ok(())
//! # }
//! ```
//!
//! # List
//!
//! List all the definitions of the repository.
//!
//! ```no_run
//! use tangled::repos::RepoHandler;
//!
//! # async fn run(repo: RepoHandler) -> tangled::Result<()> {
//! let definitions = repo
//!     .labels()
//!     .list()
//!     .per_page(100)
//!     .send()
//!     .await?;
//! for label in &definitions {
//!     println!("{} ({})", label.name, label.key);
//! }
//! # Ok(())
//! # }
//! ```
//!
//! # Update
//!
//! Change the name or the color of a label. The key stays the same, so the
//! tickets keep the label.
//!
//! ```no_run
//! use tangled::repos::RepoHandler;
//!
//! # async fn run(repo: RepoHandler) -> tangled::Result<()> {
//! let written = repo
//!     .labels()
//!     .update("bug")
//!     .name("defect")
//!     .color("#d73a4a")
//!     .send()
//!     .await?;
//! println!("changed {}", written.uri);
//! # Ok(())
//! # }
//! ```
//!
//! # Delete
//!
//! Remove a definition from the knot.
//!
//! ```no_run
//! use tangled::repos::RepoHandler;
//!
//! # async fn run(repo: RepoHandler) -> tangled::Result<()> {
//! repo.labels()
//!     .delete("bug")
//!     .send()
//!     .await?;
//! println!("deleted the label bug");
//! # Ok(())
//! # }
//! ```
//!
//! # Labels on a ticket
//!
//! Change the labels of a ticket with `update` on the ticket.
//!
//! ```no_run
//! use tangled::repos::RepoHandler;
//!
//! # async fn run(repo: RepoHandler) -> tangled::Result<()> {
//! let written = repo
//!     .issues()
//!     .update(42)
//!     .add_labels(["bug"])
//!     .send()
//!     .await?;
//! println!("labelled {}", written.uri);
//! # Ok(())
//! # }
//! ```
//!
//! # Show the labels of a ticket
//!
//! A ticket only has the keys of its labels. To show the names and the
//! colors, get the definitions of the repository, then match them up with
//! [`Ticket::labels`](crate::models::Ticket::labels):
//!
//! ```no_run
//! use tangled::repos::RepoHandler;
//!
//! # async fn run(repo: RepoHandler) -> tangled::Result<()> {
//! let definitions = repo.labels().list().per_page(100).send().await?;
//! let issue = repo.issues().read(42).send().await?;
//! for label in issue.labels(&definitions.items) {
//!     println!("{} {:?}", label.name, label.color);
//! }
//! # Ok(())
//! # }
//! ```

use futures::future::BoxFuture;
use jacquard_common::deps::codegen::unicode_segmentation::UnicodeSegmentation as _;

use crate::api::tickets::record_value;
use crate::client::Tangled;
use crate::error::{Error, Result};
use crate::handler::{Collection, Deletable, Handler, Sealed};
use crate::models::labels::{
    LABEL_COLLECTION, LabelDefinition, LabelRecord, ListItem, ListOutput, MAX_NAME_GRAPHEMES,
    label_uri,
};
use crate::page::Page;
use crate::params::Direction;
use crate::resolve::RepoDid;
use crate::util::decode;
use crate::write::{WritePolicy, Written};

const LIST_DEFINITIONS: &str = "org.tangled.label.listDefinitions";
const MAX_NAME_BYTES: usize = 640;
const MAX_PER_PAGE: u16 = 1000;

/// The scope of a [`LabelHandler`]: the label definitions of one repository.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Labels {
    repo: RepoDid,
}

impl Labels {
    pub(crate) fn new(repo: RepoDid) -> Self {
        Self { repo }
    }
}

impl Sealed for Labels {}

impl Collection for Labels {
    type Key = String;
    type Item = LabelDefinition;

    fn read<'a>(
        handler: &'a Handler<Self>,
        key: &'a String,
    ) -> BoxFuture<'a, Result<LabelDefinition>> {
        Box::pin(async move {
            let definitions = definitions(&handler.client, &handler.scope.repo).await?;
            definitions
                .into_iter()
                .find(|label| label.key == key.trim())
                .ok_or_else(|| Error::NotFound {
                    item: format!("label `{key}`"),
                })
        })
    }
}

impl Deletable for Labels {
    fn delete<'a>(handler: &'a Handler<Self>, key: &'a String) -> BoxFuture<'a, Result<()>> {
        Box::pin(async move {
            let repo = &handler.scope.repo;
            let writer = crate::repos::writer(&handler.client, repo, None).await?;
            let uri = label_uri(repo, key)?;
            let current = writer.read(&uri).await?;
            writer.erase(&uri, &current.cid).await
        })
    }
}

/// A handler for the label definitions of a repository.
///
/// Created with [`RepoHandler::labels`](crate::repos::RepoHandler#method.labels).
///
/// | Call | Returns |
/// | --- | --- |
/// | [`create`](LabelHandler#method.create) | [`Written`] |
/// | [`read`](LabelHandler#method.read) | a [`LabelDefinition`] |
/// | [`list`](LabelHandler#method.list) | a [`Page`] of [`LabelDefinition`]s |
/// | [`update`](LabelHandler#method.update) | [`Written`] |
/// | [`delete`](LabelHandler#method.delete) | `()` |
///
/// [`delete`](LabelHandler#method.delete) keeps the key on the tickets, but the appview
/// does not show a label with no definition. The knot does not let you use
/// the key again.
pub type LabelHandler = Handler<Labels>;

impl Handler<Labels> {
    /// Lists the label definitions of the repository.
    ///
    /// ```no_run
    /// # async fn run(tangled: tangled::Tangled, labels: tangled::labels::LabelHandler) -> tangled::Result<()> {
    /// let first = labels.list().per_page(100).send().await?;
    /// if let Some(second) = tangled.get_page(&first).await? {
    ///     println!("{} more labels", second.items.len());
    /// }
    /// # Ok(())
    /// # }
    /// ```
    pub fn list(&self) -> ListLabelsBuilder {
        ListLabels::builder(self.client.clone(), self.scope.repo.clone())
    }

    /// Creates a label definition. This needs an account.
    ///
    /// ```no_run
    /// # async fn run(labels: tangled::labels::LabelHandler) -> tangled::Result<()> {
    /// labels
    ///     .create()
    ///     .name("needs review")
    ///     // Optional parameters
    ///     .color("#a855f7")
    ///     // Send the request
    ///     .send()
    ///     .await?;
    /// # Ok(())
    /// # }
    /// ```
    pub fn create(&self) -> CreateLabelBuilder {
        CreateLabel::builder(self.client.clone(), self.scope.repo.clone())
    }

    /// Changes a label definition. This needs an account.
    ///
    /// ```no_run
    /// # async fn run(labels: tangled::labels::LabelHandler) -> tangled::Result<()> {
    /// labels.update("bug").name("defect").send().await?;
    /// # Ok(())
    /// # }
    /// ```
    pub fn update(&self, key: impl Into<String>) -> UpdateLabelBuilder {
        UpdateLabel::builder(self.client.clone(), self.scope.repo.clone(), key.into())
    }
}

#[derive(bon::Builder)]
#[builder(
    builder_type(vis = "pub", doc {
        /// A builder for a list of label definitions. Get it from
        /// [`LabelHandler::list`](LabelHandler#method.list).
    }),
    derive(Clone),
    finish_fn(name = finish, vis = ""),
    start_fn(vis = "pub(crate)"),
    state_mod(vis = "pub"),
)]
pub(crate) struct ListLabels {
    #[builder(start_fn)]
    client: Tangled,
    #[builder(start_fn)]
    repo: RepoDid,
    /// The sort order, by the time of creation. The default is newest first.
    #[builder(default)]
    direction: Direction,
    /// The number of labels on each page, at most 1000.
    #[builder(with = |per_page: u16| per_page.min(MAX_PER_PAGE))]
    per_page: Option<u16>,
    /// The cursor of the page to get.
    #[builder(into)]
    cursor: Option<String>,
}

impl ListLabels {
    async fn run(self) -> Result<Page<LabelDefinition>> {
        labels_page(
            &self.client,
            self.repo.as_did().clone(),
            self.direction,
            self.per_page,
            self.cursor,
        )
        .await
    }
}

crate::handler::request!(
    ListLabelsBuilder,
    list_labels_builder,
    Page<LabelDefinition>
);

#[derive(bon::Builder)]
#[builder(
    builder_type(vis = "pub", doc {
        /// A builder for a new label definition. Get it from
        /// [`LabelHandler::create`](LabelHandler#method.create). The name is required.
    }),
    derive(Clone),
    finish_fn(name = finish, vis = ""),
    start_fn(vis = "pub(crate)"),
    state_mod(vis = "pub"),
    on(String, into),
)]
pub(crate) struct CreateLabel {
    #[builder(start_fn)]
    client: Tangled,
    #[builder(start_fn)]
    repo: RepoDid,
    /// Sets the name, 1 to 64 graphemes. This is required.
    name: String,
    /// Sets the color, as a hex value such as `#a855f7`.
    color: Option<String>,
    /// Sets the key. The default comes from the name.
    key: Option<String>,
    /// Sets the write policy of this request. The default is the policy of
    /// the client.
    policy: Option<WritePolicy>,
}

impl CreateLabel {
    async fn run(self) -> Result<Written> {
        check_name(&self.name)?;
        if let Some(color) = &self.color {
            check_color(color)?;
        }
        let key = self.key.unwrap_or_else(|| slug(&self.name));
        if key.is_empty() {
            return Err(Error::invalid("label key (set one with `key`)", self.name));
        }
        label_uri(&self.repo, &key)?;
        let writer = crate::repos::writer(&self.client, &self.repo, self.policy).await?;
        let record = LabelRecord {
            color: self.color.map(jacquard_common::SmolStr::new),
            created_at: jacquard_common::types::datetime::Datetime::now(),
            name: jacquard_common::SmolStr::new(self.name.trim()),
            extra_data: None,
        };
        writer
            .create_at(&self.repo, LABEL_COLLECTION, &key, record_value(&record)?)
            .await
    }
}

crate::handler::request!(CreateLabelBuilder, create_label_builder, Written);

#[derive(bon::Builder)]
#[builder(
    builder_type(vis = "pub", doc {
        /// A builder for a change to a label definition. Get it from
        /// [`LabelHandler::update`](LabelHandler#method.update).
    }),
    derive(Clone),
    finish_fn(name = finish, vis = ""),
    start_fn(vis = "pub(crate)"),
    state_mod(vis = "pub"),
    on(String, into),
)]
pub(crate) struct UpdateLabel {
    #[builder(start_fn)]
    client: Tangled,
    #[builder(start_fn)]
    repo: RepoDid,
    #[builder(start_fn)]
    key: String,
    /// Sets the name.
    name: Option<String>,
    /// Sets the color. An empty color removes the color.
    color: Option<String>,
    /// Sets the write policy of this request. The default is the policy of
    /// the client.
    policy: Option<WritePolicy>,
}

impl UpdateLabel {
    async fn run(self) -> Result<Written> {
        if self.name.is_none() && self.color.is_none() {
            return Err(Error::request(LABEL_COLLECTION, "no changes requested"));
        }
        if let Some(name) = &self.name {
            check_name(name)?;
        }
        if let Some(color) = self.color.as_deref().filter(|color| !color.is_empty()) {
            check_color(color)?;
        }
        let writer = crate::repos::writer(&self.client, &self.repo, self.policy).await?;
        let uri = label_uri(&self.repo, &self.key)?;
        let current = writer.read(&uri).await?;
        let mut record: LabelRecord = decode(LABEL_COLLECTION, &current.value)?;
        if let Some(name) = self.name {
            record.name = jacquard_common::SmolStr::new(name.trim());
        }
        if let Some(color) = self.color {
            record.color = (!color.is_empty()).then(|| jacquard_common::SmolStr::new(color));
        }
        let next = record_value(&record)?;
        writer.edit(&uri, Some(&current.cid), move |_| next).await
    }
}

crate::handler::request!(UpdateLabelBuilder, update_label_builder, Written);

#[derive(serde::Serialize)]
struct ListQuery<'a> {
    subject: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    cursor: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    limit: Option<u16>,
    order: &'static str,
}

fn labels_page(
    client: &Tangled,
    repo: jacquard_common::types::string::Did,
    direction: Direction,
    per_page: Option<u16>,
    cursor: Option<String>,
) -> futures::future::BoxFuture<'_, Result<Page<LabelDefinition>>> {
    Box::pin(async move {
        let output: ListOutput = client
            .get(
                LIST_DEFINITIONS,
                Some(&ListQuery {
                    subject: repo.as_str(),
                    cursor,
                    limit: per_page,
                    order: direction.as_str(),
                }),
            )
            .await?;
        let items = output
            .items
            .into_iter()
            .filter_map(ListItem::into_definition)
            .collect();
        Ok(Page::with_next(
            items,
            output.cursor,
            output.total,
            move |client: &Tangled, cursor: String| {
                labels_page(client, repo.clone(), direction, per_page, Some(cursor))
            },
        ))
    })
}

pub(crate) async fn definitions(client: &Tangled, repo: &RepoDid) -> Result<Vec<LabelDefinition>> {
    let first = labels_page(
        client,
        repo.as_did().clone(),
        Direction::Ascending,
        Some(MAX_PER_PAGE),
        None,
    )
    .await?;
    Ok(first.items)
}

pub(crate) fn find<'d>(
    definitions: &'d [LabelDefinition],
    wanted: &str,
) -> Option<&'d LabelDefinition> {
    let wanted = wanted.trim();
    definitions
        .iter()
        .find(|label| label.key == wanted)
        .or_else(|| definitions.iter().find(|label| label.name == wanted))
        .or_else(|| {
            definitions
                .iter()
                .find(|label| label.name.to_lowercase() == wanted.to_lowercase())
        })
}

pub(crate) fn keys_of(definitions: &[LabelDefinition], wanted: &[String]) -> Result<Vec<String>> {
    wanted
        .iter()
        .map(|wanted| {
            find(definitions, wanted)
                .map(|label| label.key.clone())
                .ok_or_else(|| Error::NotFound {
                    item: format!("label `{wanted}`"),
                })
        })
        .collect()
}

fn slug(name: &str) -> String {
    let mut out = String::new();
    for c in name.trim().to_lowercase().chars() {
        if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '~' | '-') {
            out.push(c);
        } else if !out.ends_with('-') {
            out.push('-');
        }
    }
    out.trim_matches('-').chars().take(64).collect()
}

fn check_name(name: &str) -> Result<()> {
    let graphemes = name.graphemes(true).count();
    if name.trim().is_empty() || graphemes > MAX_NAME_GRAPHEMES || name.len() > MAX_NAME_BYTES {
        return Err(Error::invalid(
            "label name (1 to 64 graphemes)",
            name.to_owned(),
        ));
    }
    Ok(())
}

fn check_color(color: &str) -> Result<()> {
    let hex = matches!(color.len(), 4 | 5 | 7 | 9)
        && color.starts_with('#')
        && color[1..].bytes().all(|byte| byte.is_ascii_hexdigit());
    match hex {
        true => Ok(()),
        false => Err(Error::invalid(
            "label color (a hex value like #a855f7)",
            color,
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn label(key: &str, name: &str) -> LabelDefinition {
        LabelDefinition {
            uri: label_uri(
                &jacquard_common::types::string::Did::new_owned("did:plc:repo").unwrap(),
                key,
            )
            .unwrap(),
            key: key.to_owned(),
            name: name.to_owned(),
            color: None,
        }
    }

    #[test]
    fn keys_come_from_names() {
        assert_eq!(slug("Good First Issue"), "good-first-issue");
        assert_eq!(slug("  needs: review!! "), "needs-review");
        assert_eq!(slug("v1.2_rc~x"), "v1.2_rc~x");
        assert_eq!(slug("🔥"), "");
    }

    #[test]
    fn labels_are_found_by_key_then_name() {
        let labels = [label("bug", "Bug"), label("gfi", "good first issue")];
        assert_eq!(find(&labels, "gfi").unwrap().key, "gfi");
        assert_eq!(find(&labels, "good first issue").unwrap().key, "gfi");
        assert_eq!(find(&labels, "BUG").unwrap().key, "bug");
        assert!(find(&labels, "missing").is_none());
        assert!(keys_of(&labels, &["missing".to_owned()]).is_err());
    }

    #[test]
    fn names_and_colors_are_checked() {
        assert!(check_name("bug").is_ok());
        assert!(check_name(" ").is_err());
        assert!(check_name(&"x".repeat(65)).is_err());
        for good in ["#abc", "#abcd", "#a855f7", "#a855f7ff"] {
            assert!(check_color(good).is_ok(), "{good}");
        }
        for bad in ["a855f7", "#a855f", "#xyzxyz", ""] {
            assert!(check_color(bad).is_err(), "{bad}");
        }
    }
}
