mod template;

use confique::Config;

pub use template::{Key, Line, Lines, NoKeys, Segment, Shape, Template, TemplateError};

#[derive(Debug)]
pub struct MessageLines(Vec<String>);

impl std::ops::Deref for MessageLines {
    type Target = [String];

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl<'de> confique::serde::Deserialize<'de> for MessageLines {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: confique::serde::Deserializer<'de>,
    {
        struct Shaped;

        impl<'de> confique::serde::de::Visitor<'de> for Shaped {
            type Value = MessageLines;

            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("a list of lines, or one newline-separated string")
            }

            fn visit_str<E: confique::serde::de::Error>(
                self,
                value: &str,
            ) -> Result<MessageLines, E> {
                Ok(MessageLines(value.lines().map(str::to_string).collect()))
            }

            fn visit_seq<A: confique::serde::de::SeqAccess<'de>>(
                self,
                mut seq: A,
            ) -> Result<MessageLines, A::Error> {
                std::iter::from_fn(|| seq.next_element().transpose())
                    .collect::<Result<Vec<String>, _>>()
                    .map(MessageLines)
            }
        }

        deserializer.deserialize_any(Shaped)
    }
}

// Each msg field defines the enum of placeholders it accepts,
// so a typo'ed `{handel}` in a given config gets caught at startup,
// rather than printed at some poor pusher mid-push.
macro_rules! keys {
    ( $( $name:ident { $( $variant:ident = $placeholder:literal ),+ $(,)? } )+ ) => {
        $(
            #[derive(Debug, Clone, Copy, PartialEq, Eq)]
            pub enum $name {
                $( $variant, )+
            }

            impl Key for $name {
                const PLACEHOLDERS: &'static [(&'static str, Self)] =
                    &[ $( ($placeholder, Self::$variant), )+ ];
            }
        )+
    };
}

macro_rules! config_type {
    (Lines) => {
        MessageLines
    };
    (Line) => {
        String
    };
}

macro_rules! parse_field {
    (Lines, $field:expr, $value:expr) => {
        Template::parse_lines($field, $value)
    };
    (Line, $field:expr, $value:expr) => {
        Template::parse($field, $value)
    };
}

macro_rules! message_group {
    (
        $config:ident => $catalog:ident @ $prefix:literal {
            $( $field:ident : $shape:ident<$keys:ty> @ $env:literal = $default:tt ),+ $(,)?
        }
    ) => {
        #[derive(Debug, ::confique::Config)]
        pub struct $config {
            $(
                #[config(env = $env, default = $default)]
                pub $field: config_type!($shape),
            )+
        }

        #[derive(Debug)]
        pub struct $catalog {
            $( pub $field: Template<$keys, $shape>, )+
        }

        impl $catalog {
            pub fn parse(config: &$config) -> Result<Self, TemplateError> {
                Ok(Self {
                    $(
                        $field: parse_field!(
                            $shape,
                            concat!($prefix, ".", stringify!($field)),
                            &config.$field
                        )?,
                    )+
                })
            }
        }
    };
}

keys! {
    KnotKey { Knot = "knot" }
    PushAckKey { Knot = "knot", Refs = "refs" }
    UrlKey { Url = "url" }
    CiLogsKey { Host = "host", Port = "port", Repo = "repo", Sha = "sha" }
    GreetingKey { User = "user", Knot = "knot" }
    AuthorizedKey { Authorized = "authorized" }
    CountKey { Count = "count" }
    RefKey { Ref = "ref" }
    ErrorKey { Error = "error" }
    CommandKey { Command = "command" }
    VersionKey { Version = "version" }
    AlgorithmKey { Algorithm = "algorithm" }
    ValueKey { Value = "value" }
    OidKey { Oid = "oid" }
    DetailKey { Detail = "detail" }
    DeclaredComputedKey { Declared = "declared", Computed = "computed" }
    DeclaredReceivedKey { Declared = "declared", Received = "received" }
    DeclaredLimitKey { Declared = "declared", Limit = "limit" }
    FreeFloorKey { Free = "free", Floor = "floor" }
    WhatLimitKey { What = "what", Limit = "limit" }
}

message_group! {
    PushConfig => PushMessages @ "messages.push" {
        ack: Lines<PushAckKey> @ "KNOT_MESSAGES_PUSH_ACK" = ["{knot} received {refs}."],
        pull_request: Lines<UrlKey> @ "KNOT_MESSAGES_PUSH_PULL_REQUEST" = [
            "",
            "-> Open pull request for this branch:",
            " {url}",
            ""
        ],
        pipeline_clean: Lines<NoKeys> @ "KNOT_MESSAGES_PUSH_PIPELINE_CLEAN" = ["pipeline compiled with no diagnostics"],
        pipeline_none: Lines<NoKeys> @ "KNOT_MESSAGES_PUSH_PIPELINE_NONE" = ["no pipelines to compile"],
        ci_logs: Lines<CiLogsKey> @ "KNOT_MESSAGES_PUSH_CI_LOGS" = [
            "-> Browse CI logs in your terminal:",
            "   ssh -t -p {port} {host} {repo} {sha}"
        ],
    }
}

message_group! {
    FetchConfig => FetchMessages @ "messages.fetch" {
        motd: Lines<KnotKey> @ "KNOT_MESSAGES_FETCH_MOTD" = ["Thanks for using {knot}!"],
        enumerating: Lines<CountKey> @ "KNOT_MESSAGES_FETCH_ENUMERATING" = ["Enumerating objects: {count}, done."],
        total: Lines<CountKey> @ "KNOT_MESSAGES_FETCH_TOTAL" = ["Total {count}, done."],
        fatal: Line<ErrorKey> @ "KNOT_MESSAGES_FETCH_FATAL" = "knot: {error}",
    }
}

message_group! {
    RejectConfig => RejectMessages @ "messages.reject" {
        reserved_refs: Line<NoKeys> @ "KNOT_MESSAGES_REJECT_RESERVED_REFS" = "refs/cobs/*, refs/cob-checkpoints/*, refs/hidden/*, refs/atproto/* and refs/tngl/* are reserved and can't be pushed",
        cob_create_only: Line<NoKeys> @ "KNOT_MESSAGES_REJECT_COB_CREATE_ONLY" = "existing refs/cobs/* object cannot be modified or deleted over the wire",
        cob_delete: Line<NoKeys> @ "KNOT_MESSAGES_REJECT_COB_DELETE" = "refs/cobs/* stores append-only collaborative objects and cannot be deleted",
        hidden_reserved: Line<NoKeys> @ "KNOT_MESSAGES_REJECT_HIDDEN_RESERVED" = "refs/hidden/* is reserved for server-side fork staging and cannot be pushed",
        atproto_reserved: Line<NoKeys> @ "KNOT_MESSAGES_REJECT_ATPROTO_RESERVED" = "refs/atproto/* is reserved for the knot's atproto commit chain and can't be pushed",
        tngl_reserved: Line<NoKeys> @ "KNOT_MESSAGES_REJECT_TNGL_RESERVED" = "refs/tngl/* is reserved for knot-written keep refs and can't be pushed",
        checkpoint_reserved: Line<NoKeys> @ "KNOT_MESSAGES_REJECT_CHECKPOINT_RESERVED" = "refs/cob-checkpoints/* is reserved for knot-written collaborative-object snapshots and can't be pushed",
        cob_verification: Line<ErrorKey> @ "KNOT_MESSAGES_REJECT_COB_VERIFICATION" = "collaborative-object verification failed: {error}",
        ref_exists: Line<NoKeys> @ "KNOT_MESSAGES_REJECT_REF_EXISTS" = "reference already exists",
        stale_old_value: Line<NoKeys> @ "KNOT_MESSAGES_REJECT_STALE_OLD_VALUE" = "stale info: old value doesn't match",
        missing_objects: Line<NoKeys> @ "KNOT_MESSAGES_REJECT_MISSING_OBJECTS" = "missing necessary objects",
        missing_objects_for: Line<RefKey> @ "KNOT_MESSAGES_REJECT_MISSING_OBJECTS_FOR" = "missing necessary objects for {ref}",
        atomic_failed: Line<NoKeys> @ "KNOT_MESSAGES_REJECT_ATOMIC_FAILED" = "atomic transaction failed",
        atomic_aborted: Line<NoKeys> @ "KNOT_MESSAGES_REJECT_ATOMIC_ABORTED" = "atomic push aborted",
        authorization_unavailable: Line<NoKeys> @ "KNOT_MESSAGES_REJECT_AUTHORIZATION_UNAVAILABLE" = "authorization unavailable",
        unpacker_error: Line<NoKeys> @ "KNOT_MESSAGES_REJECT_UNPACKER_ERROR" = "unpacker error",
        ref_snapshot_unavailable: Line<NoKeys> @ "KNOT_MESSAGES_REJECT_REF_SNAPSHOT_UNAVAILABLE" = "ref snapshot unavailable",
        object_migration_failed: Line<NoKeys> @ "KNOT_MESSAGES_REJECT_OBJECT_MIGRATION_FAILED" = "object migration failed",
    }
}

message_group! {
    SshConfig => SshMessages @ "messages.ssh" {
        greeting: Lines<GreetingKey> @ "KNOT_MESSAGES_SSH_GREETING" = [
            "Hi {user}! You're authenticated to {knot} knot.",
            "This knot serves git over ssh, so there's no shell here. :P",
            "Clone repo with: git clone {knot}:<repoDID>"
        ],
        greeting_unknown: Lines<KnotKey> @ "KNOT_MESSAGES_SSH_GREETING_UNKNOWN" = [
            "Hi there! This is the {knot} knot.",
            "This knot serves git over ssh, so there's no shell here. :P",
            "Clone repo with: git clone {knot}:<repoDID>",
            "Publish your ssh key to your atproto account so this knot can identify your pushes.",
            "Put your handle in the url, as in yourhandle@{knot}:<repoDID>, so your ssh client can find your registered key on its own."
        ],
        unsupported_command: Line<NoKeys> @ "KNOT_MESSAGES_SSH_UNSUPPORTED_COMMAND" = "knot: unsupported command",
        too_many_operations: Line<NoKeys> @ "KNOT_MESSAGES_SSH_TOO_MANY_OPERATIONS" = "knot: too many concurrent operations from your address, try again shortly",
        repo_not_found: Line<NoKeys> @ "KNOT_MESSAGES_SSH_REPO_NOT_FOUND" = "knot: repository not found",
        index_warming: Line<NoKeys> @ "KNOT_MESSAGES_SSH_INDEX_WARMING" = "knot: repository index is warming, retry shortly",
        lfs_disabled: Line<NoKeys> @ "KNOT_MESSAGES_SSH_LFS_DISABLED" = "knot: LFS isn't enabled on this knot",
        key_not_registered: Line<AuthorizedKey> @ "KNOT_MESSAGES_SSH_KEY_NOT_REGISTERED" = "knot: this ssh key doesn't match any key published by the accounts that may push here. Authorized: {authorized}. If your agent offers several keys, add -o IdentitiesOnly=yes so it offers your registered key.",
        identity_unavailable: Line<NoKeys> @ "KNOT_MESSAGES_SSH_IDENTITY_UNAVAILABLE" = "knot: couldn't read the account records needed to check your ssh key, retry shortly",
        push_denied: Line<NoKeys> @ "KNOT_MESSAGES_SSH_PUSH_DENIED" = "knot: you aren't authorized to push to this repository.",
        shutting_down: Line<NoKeys> @ "KNOT_MESSAGES_SSH_SHUTTING_DOWN" = "knot: server is shutting down",
        archive_malformed: Line<NoKeys> @ "KNOT_MESSAGES_SSH_ARCHIVE_MALFORMED" = "knot: malformed upload-archive request",
        archive_timeout: Line<NoKeys> @ "KNOT_MESSAGES_SSH_ARCHIVE_TIMEOUT" = "knot: upload-archive request timed out",
        archive_failed: Line<NoKeys> @ "KNOT_MESSAGES_SSH_ARCHIVE_FAILED" = "knot: upload-archive failed",
        advertise_failed: Line<NoKeys> @ "KNOT_MESSAGES_SSH_ADVERTISE_FAILED" = "knot: cannot advertise refs",
        push_too_large: Line<NoKeys> @ "KNOT_MESSAGES_SSH_PUSH_TOO_LARGE" = "knot: push exceeds configured size limit",
        receive_deadline: Line<NoKeys> @ "KNOT_MESSAGES_SSH_RECEIVE_DEADLINE" = "knot: receive exceeded its time budget",
        malformed_pack: Line<NoKeys> @ "KNOT_MESSAGES_SSH_MALFORMED_PACK" = "knot: malformed pack stream",
        receive_read_error: Line<NoKeys> @ "KNOT_MESSAGES_SSH_RECEIVE_READ_ERROR" = "knot: receive read error",
        receive_ended_early: Line<NoKeys> @ "KNOT_MESSAGES_SSH_RECEIVE_ENDED_EARLY" = "knot: receive stream ended early",
        receive_failed: Line<NoKeys> @ "KNOT_MESSAGES_SSH_RECEIVE_FAILED" = "knot: receive-pack failed",
    }
}

message_group! {
    HttpConfig => HttpMessages @ "messages.http" {
        push_denied: Line<NoKeys> @ "KNOT_MESSAGES_HTTP_PUSH_DENIED" = "you aren't authorized to push to this repository",
        repo_not_found: Line<NoKeys> @ "KNOT_MESSAGES_HTTP_REPO_NOT_FOUND" = "repository not found",
        push_too_large: Line<NoKeys> @ "KNOT_MESSAGES_HTTP_PUSH_TOO_LARGE" = "push exceeds the configured size limit",
        malformed_pack: Line<ErrorKey> @ "KNOT_MESSAGES_HTTP_MALFORMED_PACK" = "malformed pack stream: {error}",
        receive_ended_early: Line<NoKeys> @ "KNOT_MESSAGES_HTTP_RECEIVE_ENDED_EARLY" = "receive stream ended early",
    }
}

message_group! {
    LfsConfig => LfsMessages @ "messages.lfs" {
        invalid_oid: Line<ValueKey> @ "KNOT_MESSAGES_LFS_INVALID_OID" = "invalid LFS oid {value}",
        hash_mismatch: Line<DeclaredComputedKey> @ "KNOT_MESSAGES_LFS_HASH_MISMATCH" = "oid mismatch, declared {declared}, computed {computed}",
        size_mismatch: Line<DeclaredReceivedKey> @ "KNOT_MESSAGES_LFS_SIZE_MISMATCH" = "size mismatch, declared {declared}, received {received}",
        size_limit_exceeded: Line<DeclaredLimitKey> @ "KNOT_MESSAGES_LFS_SIZE_LIMIT_EXCEEDED" = "object size {declared} exceeds limit {limit}",
        free_space_denied: Line<FreeFloorKey> @ "KNOT_MESSAGES_LFS_FREE_SPACE_DENIED" = "free space {free} below floor {floor}",
        not_found: Line<OidKey> @ "KNOT_MESSAGES_LFS_NOT_FOUND" = "object {oid} not found",
        framing: Line<DetailKey> @ "KNOT_MESSAGES_LFS_FRAMING" = "protocol framing fault: {detail}",
        too_many: Line<WhatLimitKey> @ "KNOT_MESSAGES_LFS_TOO_MANY" = "too many {what} in one message, limit {limit}",
        unknown_command: Line<CommandKey> @ "KNOT_MESSAGES_LFS_UNKNOWN_COMMAND" = "unknown command {command}",
        unsupported_version: Line<VersionKey> @ "KNOT_MESSAGES_LFS_UNSUPPORTED_VERSION" = "unsupported version {version}",
        unsupported_hash: Line<AlgorithmKey> @ "KNOT_MESSAGES_LFS_UNSUPPORTED_HASH" = "unsupported hash algorithm {algorithm}",
        put_on_download: Line<NoKeys> @ "KNOT_MESSAGES_LFS_PUT_ON_DOWNLOAD" = "put-object isn't allowed on a download channel",
        verify_on_download: Line<NoKeys> @ "KNOT_MESSAGES_LFS_VERIFY_ON_DOWNLOAD" = "verify-object isn't allowed on a download channel",
        get_on_upload: Line<NoKeys> @ "KNOT_MESSAGES_LFS_GET_ON_UPLOAD" = "get-object isn't allowed on an upload channel",
        put_no_body: Line<NoKeys> @ "KNOT_MESSAGES_LFS_PUT_NO_BODY" = "put-object is missing its object body",
    }
}

#[derive(Debug, Config)]
pub struct MessagesConfig {
    #[config(nested)]
    pub push: PushConfig,
    #[config(nested)]
    pub fetch: FetchConfig,
    #[config(nested)]
    pub reject: RejectConfig,
    #[config(nested)]
    pub ssh: SshConfig,
    #[config(nested)]
    pub http: HttpConfig,
    #[config(nested)]
    pub lfs: LfsConfig,
}

impl MessagesConfig {
    pub fn defaults() -> Self {
        Self::builder()
            .load()
            .expect("message defaults satisfy every field")
    }
}

#[derive(Debug)]
pub struct Catalog {
    pub push: PushMessages,
    pub fetch: FetchMessages,
    pub reject: RejectMessages,
    pub ssh: SshMessages,
    pub http: HttpMessages,
    pub lfs: LfsMessages,
}

impl Catalog {
    pub fn parse(config: &MessagesConfig) -> Result<Self, TemplateError> {
        Ok(Self {
            push: PushMessages::parse(&config.push)?,
            fetch: FetchMessages::parse(&config.fetch)?,
            reject: RejectMessages::parse(&config.reject)?,
            ssh: SshMessages::parse(&config.ssh)?,
            http: HttpMessages::parse(&config.http)?,
            lfs: LfsMessages::parse(&config.lfs)?,
        })
    }

    pub fn defaults() -> Self {
        Self::parse(&MessagesConfig::defaults()).expect("built-in message templates parse")
    }
}

pub fn default_catalog() -> &'static Catalog {
    static DEFAULTS: std::sync::LazyLock<Catalog> = std::sync::LazyLock::new(Catalog::defaults);
    &DEFAULTS
}

pub fn count_refs(applied: usize) -> String {
    match applied {
        1 => "1 ref".to_string(),
        n => format!("{n} refs"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_defaults_parse_into_a_full_catalog() {
        let catalog = Catalog::defaults();
        assert_eq!(catalog.reject.ref_exists.text(), "reference already exists");
        assert_eq!(
            catalog.ssh.repo_not_found.text(),
            "knot: repository not found"
        );
    }

    #[test]
    fn the_pull_request_block_matches_the_shipped_shape() {
        let catalog = Catalog::defaults();
        let url = "https://oyster.cafe/nel.pet/anemone/pulls/new";
        let block = catalog
            .push
            .pull_request
            .lines(|UrlKey::Url| url.to_string());
        assert_eq!(
            block,
            vec![
                "\u{200b}".to_string(),
                "-> Open pull request for this branch:".to_string(),
                format!(" {url}"),
                "\u{200b}".to_string(),
            ]
        );
    }

    #[test]
    fn the_greeting_names_the_user_and_the_knot() {
        let catalog = Catalog::defaults();
        let lines = catalog.ssh.greeting.lines(|key| match key {
            GreetingKey::User => "@nel.pet".to_string(),
            GreetingKey::Knot => "oyster.cafe".to_string(),
        });
        assert!(lines[0].contains("@nel.pet"));
        assert!(lines.iter().any(|line| line.contains("oyster.cafe")));
    }

    #[test]
    fn an_unidentified_visitor_is_greeted_and_shown_what_a_push_needs() {
        let catalog = Catalog::defaults();
        let lines = catalog
            .ssh
            .greeting_unknown
            .lines(|KnotKey::Knot| "oyster.cafe".to_string());
        assert!(lines[0].contains("oyster.cafe"));
        assert!(
            lines.iter().any(|line| line.contains("ssh key")),
            "a visitor the knot can't identify learns what a push needs: {lines:?}"
        );

        let denial = catalog
            .ssh
            .key_not_registered
            .line(|AuthorizedKey::Authorized| "@nel.pet".to_string());
        assert!(
            denial.contains("@nel.pet"),
            "the denial lists who may push instead: {denial}"
        );
    }

    #[test]
    fn an_empty_lines_template_mutes_the_message() {
        let template: Template<NoKeys, Lines> =
            Template::parse_lines("messages.test", &[]).unwrap();
        assert!(template.text_lines().is_empty());
    }

    #[test]
    fn an_unknown_placeholder_is_a_parse_error() {
        let error = Template::<KnotKey, Lines>::parse_lines(
            "messages.fetch.motd",
            &["hi {handle}".to_string()],
        )
        .unwrap_err();
        assert_eq!(
            error,
            TemplateError::UnknownPlaceholder {
                field: "messages.fetch.motd",
                name: "handle".to_string(),
            }
        );
    }

    #[test]
    fn doubled_braces_render_as_literal_braces() {
        let template: Template<NoKeys, Line> =
            Template::parse("messages.test", "a {{literal}} brace").unwrap();
        assert_eq!(template.text(), "a {literal} brace");
    }

    #[test]
    fn line_templates_reject_empty_and_multiline_text() {
        assert_eq!(
            Template::<NoKeys, Line>::parse("messages.test", "").unwrap_err(),
            TemplateError::Empty {
                field: "messages.test"
            }
        );
        assert_eq!(
            Template::<NoKeys, Line>::parse("messages.test", "a\nb").unwrap_err(),
            TemplateError::Multiline {
                field: "messages.test"
            }
        );
    }

    #[test]
    fn unbalanced_braces_are_parse_errors() {
        assert_eq!(
            Template::<NoKeys, Line>::parse("messages.test", "open {").unwrap_err(),
            TemplateError::UnclosedBrace {
                field: "messages.test"
            }
        );
        assert_eq!(
            Template::<NoKeys, Line>::parse("messages.test", "close }").unwrap_err(),
            TemplateError::StrayBrace {
                field: "messages.test"
            }
        );
    }

    #[test]
    fn ref_counts_pluralize() {
        assert_eq!(count_refs(1), "1 ref");
        assert_eq!(count_refs(3), "3 refs");
    }
}
