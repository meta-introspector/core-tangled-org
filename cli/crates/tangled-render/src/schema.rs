use tangled_template::{ObjectType, Schema, Type};

pub fn schema() -> Schema {
    let handle = || Type::object("Handle");
    Schema::new()
        .with(
            ObjectType::new("Ticket", "an issue or a pull request")
                .field("id", Type::object("Id"), "the ticket's number")
                .field("title", Type::String, "the title")
                .field("body", Type::String, "the description, in markdown")
                .field("state", Type::object("State"), "open or closed")
                .field("author", handle(), "who opened it")
                .field(
                    "labels",
                    Type::list(Type::object("Label")),
                    "applied labels",
                )
                .field("assignees", Type::list(handle()), "assigned accounts")
                .field("created", Type::Timestamp, "when it was opened")
                .field("comment_count", Type::Integer, "number of comments")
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
                .field("repo", Type::String, "OWNER/NAME of the repository")
                .field("uri", Type::String, "the at-uri of the record"),
        )
        .with(
            ObjectType::new("Id", "a ticket number")
                .display("id")
                .field("key", Type::String, "the number without decoration"),
        )
        .with(
            ObjectType::new("State", "a ticket state")
                .display("state")
                .label_with_text()
                .field("name", Type::String, "open or closed; a merged pull request is closed")
                .field("is_open", Type::Boolean, "")
                .field("is_closed", Type::Boolean, ""),
        )
        .with(
            ObjectType::new("Handle", "an account")
                .display("handle")
                .field(
                    "name",
                    Type::String,
                    "the handle, or the did if the handle is unknown",
                )
                .field("handle", Type::String, "the handle, or empty")
                .field("did", Type::String, "the did"),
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
                .field("author", handle(), "who wrote it")
                .field("body", Type::String, "the text, in markdown")
                .field("created", Type::Timestamp, "when it was written"),
        )
        .with(
            ObjectType::new("Repo", "a repository")
                .field("slug", Type::String, "OWNER/NAME")
                .field("name", Type::String, "")
                .field("owner", handle(), "")
                .field("did", Type::String, "the repository's did")
                .field("knot", Type::String, "the knot that hosts it")
                .field("description", Type::String, "")
                .field("url", Type::String, "")
                .field("uri", Type::String, ""),
        )
        .with(
            ObjectType::new("Listing", "the list being printed, for headers")
                .field(
                    "kind",
                    Type::String,
                    "`issues` or `pull requests`",
                )
                .field("count", Type::Integer, "number of items"),
        )
}
