use tangled_template::{ObjectType, Schema, Type};

pub fn schema() -> Schema {
    let account = || Type::object("Account");
    Schema::new()
        .with(
            ObjectType::new("Ticket", "an issue or a pull request")
                .field("id", Type::object("Id"), "the ticket's id, its record key")
                .field("title", Type::String, "the title")
                .field("body", Type::String, "the description, in Markdown")
                .field("state", Type::object("State"), "open or closed")
                .field("author", account(), "who opened it")
                .field(
                    "labels",
                    Type::list(Type::object("Label")),
                    "applied labels",
                )
                .field("assignees", Type::list(account()), "assigned accounts")
                .field("created", Type::Timestamp, "when it was opened")
                .field(
                    "comments",
                    Type::list(Type::object("Comment")),
                    "the comments, fetched only when used",
                )
                .field("url", Type::String, "link on the web")
                .field("kind", Type::String, "`issue` or `pull request`")
                .field("is_pull", Type::Boolean, "true for pull requests")
                .field(
                    "target_branch",
                    Type::String,
                    "branch a pull request merges into",
                )
                .field(
                    "source_branch",
                    Type::String,
                    "branch a pull request comes from; OWNER/NAME:BRANCH for a fork",
                )
                .field("repo", Type::String, "OWNER/NAME of the repository")
                .field("at_uri", Type::String, "the AT URI of the record"),
        )
        .with(
            ObjectType::new("Id", "a ticket id: the record key, such as 42 or 3mzakfuhe2222")
                .display("id")
                .field("key", Type::String, "the id without decoration"),
        )
        .with(
            ObjectType::new("State", "a ticket state")
                .display("state")
                .label_with_text()
                .field("name", Type::String, "open or closed; a merged pull request is closed")
                .field("is_open", Type::Boolean, "true if the ticket is open")
                .field("is_closed", Type::Boolean, "true if the ticket is closed or merged"),
        )
        .with(
            ObjectType::new("Account", "an account")
                .display("account")
                .field(
                    "name",
                    Type::String,
                    "the handle, or the DID if the handle is unknown",
                )
                .field("handle", Type::String, "the handle, or empty")
                .field("did", Type::String, "the DID"),
        )
        .with(
            ObjectType::new("Label", "a label on a ticket")
                .display("label")
                .field(
                    "name",
                    Type::String,
                    "display name; fetches the repository's label definitions",
                )
                .field("key", Type::String, "the key stored on the ticket")
                .field(
                    "color",
                    Type::String,
                    "hex color, such as #a855f7; fetches definitions",
                ),
        )
        .with(
            ObjectType::new("Comment", "a comment on a ticket")
                .display("comment")
                .field("id", Type::String, "record key")
                .field("at_uri", Type::String, "the AT URI of the record")
                .field(
                    "ticket",
                    Type::object("Id"),
                    "the issue or pull request it is on",
                )
                .field("author", account(), "who wrote it")
                .field("body", Type::String, "the text, in Markdown")
                .field("created", Type::Timestamp, "when it was written")
                .field(
                    "reply_to",
                    Type::String,
                    "record key of the comment it replies to, or empty",
                )
                .field(
                    "commit",
                    Type::String,
                    "the commit it is pinned to, or empty",
                )
                .field(
                    "ticket_title",
                    Type::String,
                    "the title of the ticket; set only in comment view",
                )
                .field(
                    "kind",
                    Type::String,
                    "`issue` or `pull request`; set only in comment view",
                )
                .field(
                    "url",
                    Type::String,
                    "link on the web; set only in comment view",
                ),
        )
        .with(
            ObjectType::new("Repo", "a repository")
                .field("slug", Type::String, "OWNER/NAME")
                .field("name", Type::String, "the name of the repository")
                .field("owner", account(), "the account that owns it")
                .field("did", Type::String, "the repository's did")
                .field("knot", Type::String, "the knot that hosts it")
                .field("description", Type::String, "what the repository is about")
                .field("website", Type::String, "its website, or empty")
                .field("spindle", Type::String, "the DID of its spindle, the server that runs its CI")
                .field("topics", Type::list(Type::String), "its topics")
                .field("default_branch", Type::String, "the branch that HEAD points at")
                .field("object_format", Type::String, "sha1 or sha256, or empty before the first push")
                .field("source", Type::String, "the DID or the URL it was forked or imported from")
                .field("contribution_policy", Type::String, "who can open issues and pull requests")
                .field("url", Type::String, "link on the web")
                .field("at_uri", Type::String, "the AT URI of its manifest"),
        )
        .with(
            ObjectType::new("Pipeline", "a CI pipeline on the spindle")
                .field("id", Type::String, "the pipeline id")
                .field(
                    "status",
                    Type::object("Status"),
                    "the status of the whole pipeline, from its workflows",
                )
                .field("passed", Type::Integer, "how many workflows succeeded")
                .field("total", Type::Integer, "how many workflows it has")
                .field(
                    "commit",
                    Type::CommitId,
                    "the commit it runs on; its shortest prefix is unique among the pipelines shown",
                )
                .field(
                    "trigger",
                    Type::String,
                    "`push`, `pull request`, `manual`, `schedule` or `unknown`",
                )
                .field(
                    "ref",
                    Type::String,
                    "the branch or tag; for a pull request, the target branch",
                )
                .field(
                    "source",
                    Type::String,
                    "the branch a pull request comes from; OWNER/NAME:BRANCH for a fork",
                )
                .field("created", Type::Timestamp, "when the spindle made it")
                .field(
                    "source_repo",
                    Type::String,
                    "the repository the commit came from, if it is a fork",
                )
                .field(
                    "workflows",
                    Type::list(Type::object("Workflow")),
                    "the workflows of the pipeline",
                )
                .field("url", Type::String, "link on the web")
                .field("repo", Type::String, "OWNER/NAME of the repository"),
        )
        .with(
            ObjectType::new("Secret", "a CI secret of the repository, without its value")
                .field(
                    "key",
                    Type::String,
                    "the name of the environment variable",
                )
                .field("created", Type::Timestamp, "when it was added")
                .field("created_by", account(), "who added it"),
        )
        .with(
            ObjectType::new("Collaborator", "a collaborator of the repository")
                .field("user", account(), "the collaborator")
                .field("since", Type::Timestamp, "when they could start to push"),
        )
        .with(
            ObjectType::new("Artifact", "a file attached to a tag of the repository")
                .field("id", Type::String, "its record key; `artifact delete` takes it")
                .field("name", Type::String, "the file name")
                .field("tag", Type::String, "the tags that point at its commit, or empty")
                .field(
                    "commit",
                    Type::CommitId,
                    "the commit it is attached to; its shortest prefix is unique among the artifacts shown",
                )
                .field("size", Type::String, "the size, such as 1.2 MiB")
                .field("bytes", Type::Integer, "the size in bytes")
                .field("mime", Type::String, "the media type, such as application/gzip")
                .field("created", Type::Timestamp, "when it was uploaded")
                .field("author", account(), "who uploaded it")
                .field("url", Type::String, "link to download it")
                .field("at_uri", Type::String, "the AT URI of its record"),
        )
        .with(
            ObjectType::new("Workflow", "a workflow of a pipeline")
                .field("name", Type::String, "the name of the workflow, such as build.yml")
                .field("status", Type::object("Status"), "the status of the workflow")
                .field(
                    "duration",
                    Type::String,
                    "how long it ran, such as 1m 39s; empty until it finishes",
                )
                .field("duration_secs", Type::Integer, "the duration in seconds")
                .field("error", Type::String, "why it failed, if the spindle says")
                .field("path", Type::String, "the workflow file")
                .field("url", Type::String, "link on the web"),
        )
        .with(
            ObjectType::new("Status", "the status of a workflow or a pipeline")
                .display("status")
                .label_with_text()
                .field(
                    "name",
                    Type::String,
                    "pending, blocked, running, failed, timeout, cancelled or success",
                )
                .field("symbol", Type::String, "a one character mark, such as ✓")
                .field("is_success", Type::Boolean, "true if it succeeded")
                .field("is_failed", Type::Boolean, "true if it failed or timed out")
                .field("is_running", Type::Boolean, "true while it runs")
                .field("is_finished", Type::Boolean, "true if it will not change again"),
        )
        .with(
            ObjectType::new("Listing", "the list being printed, for headers")
                .field(
                    "kind",
                    Type::String,
                    "`issues`, `pull requests`, `pipelines`, `secrets`, `collaborators` or `artifacts`",
                )
                .field("count", Type::Integer, "how many items the list has"),
        )
}
