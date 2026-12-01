use std::path::PathBuf;

use clap::builder::TypedValueParser as _;

#[derive(Debug, clap::Parser)]
#[command(
    name = "tangled",
    version,
    propagate_version = true,
    about = "Work with Tangled repositories, issues and pull requests from the terminal",
    long_about = "Work with Tangled repositories, issues and pull requests from the terminal.\n\nInside a git or jj checkout, tangled finds the repository from your remotes, so most commands need no repository argument. Elsewhere, name one with --repo.\n\nExamples:\n\n    # the open issues of the repository in this checkout\n    tangled issue list\n\n    # the same, for any repository\n    tangled issue list -R tangled.org/core\n\n    # log in before you write anything\n    tangled auth login alice.bsky.social"
)]
pub struct Cli {
    #[command(flatten)]
    pub global: Global,
    #[command(subcommand)]
    pub command: Command,
}

#[derive(Debug, clap::Args)]
pub struct Global {
    #[arg(
        short = 'R',
        long,
        global = true,
        env = "TANGLED_REPO",
        value_name = "REPO",
        help = "Repository to use: OWNER/NAME, its Tangled URL, or its DID"
    )]
    pub repo: Option<String>,

    #[arg(
        long,
        global = true,
        value_name = "URL",
        help = "Appview to read from [config: api.appview, env: TANGLED_APPVIEW]"
    )]
    pub appview: Option<String>,

    #[arg(
        long,
        global = true,
        value_name = "URL",
        help = "Web host for the links that tangled prints [config: web.url, env: TANGLED_WEB]"
    )]
    pub web_url: Option<String>,

    #[arg(
        long,
        global = true,
        value_enum,
        help = "When to use colors [config: ui.color]"
    )]
    pub color: Option<ColorChoice>,

    #[arg(
        long,
        global = true,
        help = "Print straight to the terminal instead of a pager [config: ui.pager]"
    )]
    pub no_pager: bool,

    #[arg(short, long, global = true, help = "Hide status messages and hints")]
    pub quiet: bool,

    #[arg(
        long = "config",
        global = true,
        value_name = "NAME=VALUE",
        help = "Set a config value for this command, such as ui.color=never"
    )]
    pub config_items: Vec<String>,

    #[arg(
        long = "config-file",
        global = true,
        value_name = "PATH",
        help = "Read more config from a TOML file, after the user config"
    )]
    pub config_files: Vec<PathBuf>,

    #[arg(skip)]
    pub settings: crate::config::Settings,

    #[arg(
        long,
        global = true,
        hide = true,
        env = "TANGLED_KNOT_URL",
        value_name = "URL",
        help = "Send knot writes here, not to the knot of the repository"
    )]
    pub knot_url: Option<String>,

    #[arg(
        long,
        global = true,
        hide = true,
        env = "TANGLED_SPINDLE_URL",
        value_name = "URL",
        help = "Send pipeline and secret calls here, not to the spindle of the repository"
    )]
    pub spindle_url: Option<String>,

    #[arg(
        long,
        global = true,
        hide = true,
        env = "TANGLED_OAUTH_CLIENT_ID",
        value_name = "URL",
        help = "OAuth client ID to log in with, or `loopback` for a development client"
    )]
    pub oauth_client_id: Option<String>,

    #[arg(
        long,
        global = true,
        hide = true,
        env = "TANGLED_PLC_URL",
        value_name = "URL",
        default_value = "https://plc.directory",
        help = "PLC directory that checks the account an OAuth login returns"
    )]
    pub plc_url: String,

    #[arg(
        long,
        global = true,
        hide = true,
        env = "TANGLED_PDS_URL",
        value_name = "URL",
        help = "Send PDS calls here, not to the PDS of the saved session"
    )]
    pub pds_url: Option<String>,
}

#[derive(
    Debug,
    Clone,
    Copy,
    Default,
    PartialEq,
    Eq,
    clap::ValueEnum,
    serde::Deserialize,
    serde::Serialize,
)]
#[serde(rename_all = "lowercase")]
pub enum ColorChoice {
    #[default]
    Auto,
    Always,
    Never,
}

#[derive(Debug, clap::Subcommand)]
pub enum Command {
    #[command(about = "Log in, log out and show who you are")]
    Auth(AuthArgs),
    #[command(about = "Work with issues")]
    Issue(IssueArgs),
    #[command(about = "Work with pull requests")]
    Pr(PrArgs),
    #[command(
        about = "Comment on issues and pull requests, and reply to, edit, show and delete comments"
    )]
    Comment(CommentArgs),
    #[command(about = "React to issues, pull requests and comments with an emoji")]
    Reaction(ReactionArgs),
    #[command(about = "Show and write the attestations that are waiting")]
    Attest(AttestArgs),
    #[command(about = "View the repository and choose which remote to use")]
    Repo(RepoArgs),
    #[command(
        about = "List CI pipelines, show one and stream its logs",
        long_about = "List CI pipelines, show one and stream its logs.\n\nPipelines run on the spindle that the repository names in its settings. Reading them needs no login.\n\nExamples:\n\n    # the last 30 pipelines\n    tangled pipelines list\n\n    # the pipelines of the commit you have checked out\n    tangled pipelines list --commit HEAD\n\n    # follow a pipeline, and fail if a workflow fails\n    tangled pipelines logs 3mzcmrxt3wqeh --exit-status"
    )]
    Pipelines(PipelinesArgs),
    #[command(
        about = "Add, delete and list the CI secrets of the repository",
        long_about = "Add, delete and list the CI secrets of the repository.\n\nSecrets are values that your workflows need but that must not be in the repository, such as the token of a deployment. The spindle of the repository keeps them, and gives each one to every step of a workflow as the environment variable with the same name as its key.\n\nRequires a login as the owner or a collaborator of the repository, also to list the secrets. Nobody can read a value back, not even the account that added it.\n\nExamples:\n\n    # tangled asks for the value, and does not show what you type\n    tangled secrets add DEPLOY_TOKEN\n\n    # or pipe it in\n    cat token.txt | tangled secrets add DEPLOY_TOKEN\n\n    tangled secrets list\n    tangled secrets delete DEPLOY_TOKEN"
    )]
    Secrets(SecretsArgs),
    #[command(
        about = "Upload, list and delete the artifacts of the tags of the repository",
        long_about = "Upload, list and delete the artifacts of the tags of the repository.\n\nAn artifact is a file attached to a tag, such as a release build. The knot of the repository stores the file and the record of the artifact. Uploading and deleting require a login as an account that can triage the repository; listing needs no login.\n\nExamples:\n\n    tangled artifact upload --tag v1.2.0 dist/core-1.2.tar.gz dist/core-1.2.zip\n\n    tangled artifact list --tag v1.2.0\n\n    # by its name on the tag, or by its id from `artifact list`\n    tangled artifact delete --tag v1.2.0 core-1.2.zip\n    tangled artifact delete 3mzcmrxt3wqeh"
    )]
    Artifact(ArtifactArgs),
    #[command(about = "Call an XRPC method on the appview and print the JSON")]
    Api(ApiArgs),
    #[command(about = "Listen to repository and ticket record events")]
    Event(EventArgs),
    #[command(
        about = "Show the configuration and where it comes from",
        long_about = "Show the configuration and where it comes from.\n\ntangled reads the settings in this order, and a later one wins: the built-in defaults, NO_COLOR and PAGER, the user config file, the TANGLED_* variables, then --config-file, --config and flags such as --color.\n\nExamples:\n\n    # every value you set, and where you set it\n    tangled config list --show-origin\n\n    # the template of `issue list`\n    tangled config get formats.default.ticket_list"
    )]
    Config(ConfigArgs),
    #[command(hide = true, about = "Commands that git runs")]
    Git(GitArgs),
    #[command(
        name = "__generate",
        hide = true,
        about = "Generate man pages, completions and docs"
    )]
    Generate(GenerateArgs),
}

#[derive(Debug, clap::Args)]
pub struct IssueArgs {
    #[command(subcommand)]
    pub command: IssueCommand,
}

#[derive(Debug, clap::Args)]
pub struct EventArgs {
    #[command(subcommand)]
    pub command: EventCommand,
}

#[derive(Debug, clap::Subcommand)]
pub enum EventCommand {
    #[command(about = "Print the live record events of the repository as JSON, one per line")]
    Listen(EventListenArgs),
}

#[derive(Debug, clap::Args)]
pub struct EventListenArgs {
    #[arg(
        long,
        value_name = "ID",
        help = "Only the events of this issue or pull request: its id, such as 42 or 3mzakfuhe2222, its Tangled URL, or its AT URI"
    )]
    pub ticket: Option<String>,
    #[arg(
        long,
        value_delimiter = ',',
        value_name = "COLLECTION",
        help = "Only these collections: refs, ticket, comment, reaction, artifact or patch; repeat or separate with commas"
    )]
    pub collection: Vec<tangled::events::Collection>,
    #[arg(long, help = "Print each event as indented JSON")]
    pub pretty: bool,
    #[arg(
        long,
        env = "TANGLED_JETSTREAM",
        value_name = "URL",
        help = "Jetstream to listen to [default: wss://index.tangled.network/subscribe]"
    )]
    pub jetstream: Option<String>,
    #[arg(long, value_parser = clap::value_parser!(i64).range(0..), help = "Start from this Jetstream cursor, a time_us of an earlier event")]
    pub cursor: Option<i64>,
    #[arg(
        long,
        conflicts_with = "count",
        help = "Keep listening until you stop it"
    )]
    pub follow: bool,
    #[arg(long, value_parser = clap::value_parser!(u64).range(1..), help = "Exit after this many events [default: 1]")]
    pub count: Option<u64>,
    #[arg(long, value_name = "SECONDS", value_parser = clap::value_parser!(u64).range(1..), help = "Exit with status 8 if the events do not come in this time")]
    pub timeout: Option<u64>,
    #[arg(
        long,
        help = "Exit when the connection closes, and do not connect again"
    )]
    pub no_reconnect: bool,
}

#[derive(Debug, clap::Subcommand)]
pub enum IssueCommand {
    #[command(about = "List the issues of the repository")]
    List(TicketListArgs),
    #[command(about = "Show one issue")]
    View(ViewArgs),
    #[command(about = "Open an issue")]
    Create(CreateArgs),
    #[command(about = "Change the title or body of an issue")]
    Edit(EditArgs),
    #[command(about = "Close an issue")]
    Close(StateArgs),
    #[command(about = "Reopen a closed issue")]
    Reopen(StateArgs),
    #[command(about = "Delete an issue")]
    Delete(StateArgs),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub enum StateFilter {
    Open,
    #[value(alias = "merged", alias = "completed")]
    Closed,
    All,
}

impl StateFilter {
    pub fn states(self) -> &'static [tangled::models::TicketState] {
        match self {
            Self::Open => &[tangled::models::TicketState::Open],
            Self::Closed => &[
                tangled::models::TicketState::Closed,
                tangled::models::TicketState::Completed,
            ],
            Self::All => &tangled::models::TicketState::ALL,
        }
    }
}

#[derive(Debug, clap::Args)]
pub struct TicketListArgs {
    #[arg(
        short,
        long,
        value_enum,
        default_value = "open",
        help = "Only the tickets in this state; closed includes merged pull requests"
    )]
    pub state: StateFilter,
    #[command(flatten)]
    pub list: ListArgs,
}

#[derive(Debug, clap::Args)]
pub struct PrArgs {
    #[command(subcommand)]
    pub command: PrCommand,
}

#[derive(Debug, clap::Subcommand)]
pub enum PrCommand {
    #[command(about = "List the pull requests of the repository")]
    List(TicketListArgs),
    #[command(about = "Show one pull request")]
    View(ViewArgs),
    #[command(
        about = "Open a pull request from two commits",
        long_about = "Open a pull request from two commits.\n\nPush the commits to the knot of the repository first; tangled does not push them for you. --base and --head take a full commit hash, or a revision that tangled resolves in this checkout.\n\nExamples:\n\n    # the commits of this branch, on top of main\n    tangled pr create -t \"Fix the push\" --target main --base main --head HEAD\n\n    # with a body from a file\n    tangled pr create -t \"Fix the push\" -b - --target main --base main --head HEAD < notes.md"
    )]
    Create(PrCreateArgs),
    #[command(about = "Change the title or body of a pull request")]
    Edit(EditArgs),
    #[command(about = "Close a pull request")]
    Close(StateArgs),
    #[command(about = "Reopen a closed pull request")]
    Reopen(StateArgs),
    #[command(
        about = "Merge a pull request into its target branch",
        long_about = "Merge a pull request into its target branch.\n\nThe knot merges the commits; your checkout does not change. Requires a login as the owner or a collaborator of the repository.\n\nExamples:\n\n    # rebase the commits on the target branch\n    tangled pr merge 17\n\n    # make a merge commit, with your own message\n    tangled pr merge 17 --style merge -m \"Merge the new push path\""
    )]
    Merge(MergeArgs),
    #[command(about = "Delete a pull request")]
    Delete(StateArgs),
}

fn order_parser() -> impl clap::builder::TypedValueParser<Value = tangled::params::Direction> {
    clap::builder::PossibleValuesParser::new(["newest", "oldest"]).map(|order| {
        match order.as_str() {
            "oldest" => tangled::params::Direction::Ascending,
            _ => tangled::params::Direction::Descending,
        }
    })
}

#[derive(Debug, clap::Args)]
pub struct ListArgs {
    #[arg(
        short = 'L',
        long,
        default_value_t = 30,
        help = "Show at most this many"
    )]
    pub limit: usize,
    #[arg(long, value_parser = order_parser(), default_value = "newest", help = "Show the newest or the oldest first")]
    pub order: tangled::params::Direction,
    #[arg(
        short = 'F',
        long,
        value_name = "FORMAT",
        help = "Output format: default, json, markdown, a format from [formats] in the config, or a template; see `tangled config templates` [config: ui.format]"
    )]
    pub format: Option<String>,
}

#[derive(Debug, clap::Args)]
pub struct ViewArgs {
    #[arg(
        value_name = "ID",
        help = "Issue or pull request: its id, such as 42 or 3mzakfuhe2222, its Tangled URL, or its AT URI"
    )]
    pub id: String,
    #[arg(short, long, help = "Show the comments too")]
    pub comments: bool,
    #[arg(
        short = 'F',
        long,
        value_name = "FORMAT",
        help = "Output format: default, json, markdown, a format from [formats] in the config, or a template; see `tangled config templates` [config: ui.format]"
    )]
    pub format: Option<String>,
    #[arg(short, long, help = "Open it in the browser, and print nothing")]
    pub web: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub enum BackoffArg {
    #[value(help = "Try again at once")]
    None,
    #[value(help = "Wait the same time before each attempt")]
    Constant,
    #[value(help = "Double the wait before each attempt, with jitter")]
    Exponential,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub enum ExhaustedArg {
    #[value(help = "Undo the write on the knot")]
    Rollback,
    #[value(help = "Keep the write on the knot, without an attestation")]
    Keep,
    #[value(
        help = "Keep the write on the knot, and save the attestation for `tangled attest flush`"
    )]
    Defer,
}

#[derive(Debug, clap::Args)]
pub struct WriteArgs {
    #[arg(
        long,
        value_name = "N",
        help = "Attempts for each step; 1 does not try again [default: 1, or 4 for `pr merge`]"
    )]
    pub retries: Option<usize>,
    #[arg(long, value_enum, default_value_t = BackoffArg::Exponential, help = "How the wait between attempts grows")]
    pub backoff: BackoffArg,
    #[arg(
        long,
        default_value_t = 250,
        value_name = "MS",
        help = "Wait before the second attempt, in milliseconds"
    )]
    pub retry_delay: u64,
    #[arg(
        long,
        value_enum,
        default_value_t = ExhaustedArg::Rollback,
        help = "What to do if tangled can not write the attestation to your PDS"
    )]
    pub on_attest_failure: ExhaustedArg,
    #[arg(long, help = "Print the result as JSON")]
    pub json: bool,
}

#[derive(Debug, Clone, Default, clap::Args)]
pub struct AttachArgs {
    #[arg(
        short = 'a',
        long = "attach",
        value_name = "FILE",
        help = "Attach an image or an MP4 video; give it once for each file. Put ![alt](FILE) in the body to show it there, else it goes at the end"
    )]
    pub files: Vec<std::path::PathBuf>,
}

#[derive(Debug, clap::Args)]
pub struct CreateArgs {
    #[arg(short, long, help = "Title of the issue")]
    pub title: String,
    #[arg(
        short,
        long,
        help = "Body of the issue, in Markdown, or - to read it from stdin"
    )]
    pub body: Option<crate::stdin::Body>,
    #[command(flatten)]
    pub attach: AttachArgs,
    #[command(flatten)]
    pub write: WriteArgs,
}

#[derive(Debug, clap::Args)]
pub struct PrCreateArgs {
    #[arg(short, long, help = "Title of the pull request")]
    pub title: String,
    #[arg(
        short,
        long,
        help = "Body of the pull request, in Markdown, or - to read it from stdin"
    )]
    pub body: Option<crate::stdin::Body>,
    #[command(flatten)]
    pub attach: AttachArgs,
    #[arg(long, value_name = "BRANCH", help = "Branch to merge into")]
    pub target: String,
    #[arg(
        long,
        value_name = "REV",
        help = "Commit that the change starts from: a full hash, or a revision in this checkout"
    )]
    pub base: String,
    #[arg(
        long,
        value_name = "REV",
        help = "Last commit of the change: a full hash, or a revision in this checkout"
    )]
    pub head: String,
    #[arg(long, value_name = "BRANCH", help = "Branch that has the head commit")]
    pub source_branch: Option<String>,
    #[arg(
        long = "label",
        value_name = "LABEL",
        help = "Add a label; give it once for each label"
    )]
    pub labels: Vec<String>,
    #[command(flatten)]
    pub write: WriteArgs,
}

#[derive(Debug, clap::Args)]
pub struct CommentArgs {
    #[command(subcommand)]
    pub command: CommentCommand,
}

#[derive(Debug, clap::Subcommand)]
pub enum CommentCommand {
    #[command(
        about = "Comment on an issue or a pull request",
        long_about = "Comment on an issue or a pull request.\n\nOn a pull request, --commit pins the comment to a commit of the pull request. Comments pinned to the same commit form a thread.\n\nExamples:\n\n    tangled comment create 42 -b \"I see this too\"\n\n    # a screenshot in the body\n    tangled comment create 42 -b \"before: ![the menu](shot.png)\" -a shot.png\n\n    # a comment on the commit you have checked out\n    tangled comment create 17 -b \"this breaks the build\" --commit HEAD"
    )]
    Create(CommentCreateArgs),
    #[command(
        about = "Reply to a comment on an issue",
        long_about = "Reply to a comment on an issue.\n\nReplies are one level deep, so you can not reply to a reply. Comments on a pull request take no replies: to continue a thread there, pin your comment to the same commit with `tangled comment create --commit`.\n\nExamples:\n\n    tangled comment reply 3mzcomment222 -b \"good catch, fixed\"\n\n    # the link that the web gives for a comment works too\n    tangled comment reply 'https://tangled.org/alice/core/issues/42#comment-3mzcomment222' -b thanks"
    )]
    Reply(CommentReplyArgs),
    #[command(
        about = "Change the body, the pin or the parent of a comment",
        long_about = "Change the body, the pin or the parent of a comment.\n\nReplies are one level deep, and only comments on issues take replies. To continue a thread on a pull request, pin the comment to the same commit.\n\nExamples:\n\n    tangled comment edit 3mzcomment222 -b \"the fix is in 4a0de78\"\n\n    # move the pin to the commit you have checked out\n    tangled comment edit 3mzpinned2222 --commit HEAD"
    )]
    Edit(CommentEditArgs),
    #[command(about = "Delete a comment")]
    Delete(CommentDeleteArgs),
    #[command(about = "Show a comment")]
    View(CommentViewArgs),
}

#[derive(Debug, clap::Args)]
#[command(group(clap::ArgGroup::new("content").required(true).multiple(true).args(["body", "files"])))]
pub struct CommentCreateArgs {
    #[arg(
        value_name = "TICKET",
        help = "Issue or pull request: its id, such as 42 or 3mzakfuhe2222, its Tangled URL, or its AT URI"
    )]
    pub ticket: String,
    #[arg(
        short,
        long,
        help = "Text of the comment, in Markdown, or - to read it from stdin"
    )]
    pub body: Option<crate::stdin::Body>,
    #[command(flatten)]
    pub attach: AttachArgs,
    #[arg(
        long,
        value_name = "REV",
        help = "Pin the comment to a commit of the pull request: a full hash, or a revision in this checkout"
    )]
    pub commit: Option<String>,
    #[command(flatten)]
    pub write: WriteArgs,
}

#[derive(Debug, clap::Args)]
#[command(group(clap::ArgGroup::new("content").required(true).multiple(true).args(["body", "files"])))]
pub struct CommentReplyArgs {
    #[arg(
        value_name = "COMMENT",
        help = "Comment to reply to: its record key, its AT URI, or its Tangled URL, which ends in #comment-RKEY"
    )]
    pub comment: String,
    #[arg(
        short,
        long,
        help = "Text of the reply, in Markdown, or - to read it from stdin"
    )]
    pub body: Option<crate::stdin::Body>,
    #[command(flatten)]
    pub attach: AttachArgs,
    #[command(flatten)]
    pub write: WriteArgs,
}

#[derive(Debug, clap::Args)]
#[command(group(clap::ArgGroup::new("changes").required(true).multiple(true).args(["body", "files", "commit", "unpin", "reply_to", "detach"])))]
pub struct CommentEditArgs {
    #[arg(
        value_name = "COMMENT",
        help = "Comment to change: its record key, its AT URI, or its Tangled URL, which ends in #comment-RKEY"
    )]
    pub comment: String,
    #[arg(
        short,
        long,
        help = "New body, in Markdown, or - to read it from stdin"
    )]
    pub body: Option<crate::stdin::Body>,
    #[command(flatten)]
    pub attach: AttachArgs,
    #[arg(
        long,
        value_name = "REV",
        conflicts_with_all = ["unpin", "reply_to"],
        help = "Pin the comment to a commit of the pull request, or move its pin"
    )]
    pub commit: Option<String>,
    #[arg(long, help = "Remove the pin of the comment")]
    pub unpin: bool,
    #[arg(
        long,
        value_name = "COMMENT",
        conflicts_with = "detach",
        help = "Make the comment a reply to another comment on the same issue"
    )]
    pub reply_to: Option<String>,
    #[arg(long, help = "Make a reply a top-level comment")]
    pub detach: bool,
    #[command(flatten)]
    pub write: WriteArgs,
}

#[derive(Debug, clap::Args)]
pub struct CommentDeleteArgs {
    #[arg(
        value_name = "COMMENT",
        help = "Comment to delete: its record key, its AT URI, or its Tangled URL, which ends in #comment-RKEY"
    )]
    pub comment: String,
    #[command(flatten)]
    pub write: WriteArgs,
}

#[derive(Debug, clap::Args)]
pub struct CommentViewArgs {
    #[arg(
        value_name = "COMMENT",
        help = "Comment to show: its record key, its AT URI, or its Tangled URL, which ends in #comment-RKEY"
    )]
    pub comment: String,
    #[arg(
        short = 'F',
        long,
        value_name = "FORMAT",
        help = "Output format: default, json, markdown, a format from [formats] in the config, or a template; see `tangled config templates` [config: ui.format]"
    )]
    pub format: Option<String>,
    #[arg(short, long, help = "Open it in the browser, and print nothing")]
    pub web: bool,
}

#[derive(Debug, clap::Args)]
pub struct ReactionArgs {
    #[command(subcommand)]
    pub command: ReactionCommand,
}

#[derive(Debug, clap::Subcommand)]
pub enum ReactionCommand {
    #[command(
        about = "React to an issue, a pull request or a comment",
        long_about = "React to an issue, a pull request or a comment.\n\nName the subject with --on for an issue or a pull request, or with --on-comment for a comment. The id of a ticket and the id of a comment can look the same, so tangled does not guess.\n\nExamples:\n\n    tangled reaction create rocket --on 42\n    tangled reaction create 👀 --on-comment 3mzcomment222"
    )]
    Create(ReactionCreateArgs),
    #[command(about = "Remove a reaction")]
    Delete(ReactionDeleteArgs),
}

fn reaction_parser(raw: &str) -> Result<tangled::models::ReactionKind, String> {
    raw.parse().map_err(|_| {
        let kinds: Vec<String> = tangled::models::ReactionKind::ALL
            .iter()
            .map(|kind| format!("{} {}", kind.emoji(), kind.name()))
            .collect();
        format!("use one of: {}", kinds.join(", "))
    })
}

#[derive(Debug, clap::Args)]
#[command(group(clap::ArgGroup::new("subject").required(true).args(["on", "on_comment"])))]
pub struct ReactionCreateArgs {
    #[arg(
        value_name = "REACTION",
        value_parser = reaction_parser,
        help = "The emoji or its name: 👍 thumbs_up, 👎 thumbs_down, 😆 laugh, 🎉 hooray, 🫤 confused, ❤️ heart, 🚀 rocket, 👀 eyes"
    )]
    pub reaction: tangled::models::ReactionKind,
    #[arg(
        long,
        value_name = "TICKET",
        help = "Issue or pull request: its id, such as 42 or 3mzakfuhe2222, its Tangled URL, or its AT URI"
    )]
    pub on: Option<String>,
    #[arg(
        long,
        value_name = "COMMENT",
        help = "Comment: its record key, its AT URI, or its Tangled URL, which ends in #comment-RKEY"
    )]
    pub on_comment: Option<String>,
    #[command(flatten)]
    pub write: WriteArgs,
}

#[derive(Debug, clap::Args)]
pub struct ReactionDeleteArgs {
    #[arg(
        value_name = "REACTION",
        help = "Reaction to remove: its record key or its AT URI, which `tangled reaction create` prints"
    )]
    pub reaction: String,
    #[command(flatten)]
    pub write: WriteArgs,
}

#[derive(Debug, clap::Args)]
#[command(group(clap::ArgGroup::new("changes").required(true).multiple(true).args(["title", "body", "files"])))]
pub struct EditArgs {
    #[arg(
        value_name = "ID",
        help = "Issue or pull request: its id, such as 42 or 3mzakfuhe2222, its Tangled URL, or its AT URI"
    )]
    pub id: String,
    #[arg(short, long, help = "New title")]
    pub title: Option<String>,
    #[arg(
        short,
        long,
        help = "New body, in Markdown, or - to read it from stdin"
    )]
    pub body: Option<crate::stdin::Body>,
    #[command(flatten)]
    pub attach: AttachArgs,
    #[command(flatten)]
    pub write: WriteArgs,
}

#[derive(Debug, clap::Args)]
pub struct StateArgs {
    #[arg(
        value_name = "ID",
        help = "Issue or pull request: its id, such as 42 or 3mzakfuhe2222, its Tangled URL, or its AT URI"
    )]
    pub id: String,
    #[command(flatten)]
    pub write: WriteArgs,
}

#[derive(Debug, clap::Args)]
pub struct MergeArgs {
    #[arg(
        value_name = "ID",
        help = "Issue or pull request: its id, such as 42 or 3mzakfuhe2222, its Tangled URL, or its AT URI"
    )]
    pub id: String,
    #[arg(
        short,
        long,
        value_parser = merge_style_parser(),
        default_value = "rebase",
        help = "How to put the commits on the target branch"
    )]
    pub style: tangled::models::MergeStyle,
    #[arg(
        short,
        long,
        help = "Message of the merge commit, or - to read it from stdin [default: Merge pull request #ID, then the title]"
    )]
    pub message: Option<crate::stdin::Body>,
    #[arg(
        long,
        value_name = "NAME <EMAIL>",
        value_parser = author_parser,
        help = "Author of the merge commit [default: the committer of the knot]"
    )]
    pub author: Option<(String, String)>,
    #[arg(
        long,
        conflicts_with_all = ["style", "message", "author"],
        help = "Only mark the pull request as merged, if its commits are on the target branch already"
    )]
    pub manual: bool,
    #[command(flatten)]
    pub write: WriteArgs,
}

fn merge_style_parser() -> impl clap::builder::TypedValueParser<Value = tangled::models::MergeStyle>
{
    let visible = tangled::models::MergeStyle::ALL.map(|style| {
        let help = match style {
            tangled::models::MergeStyle::Merge => "Make a merge commit",
            _ => "Put the commits on top of the target branch",
        };
        clap::builder::PossibleValue::new(style.as_str()).help(help)
    });
    let hidden = [
        "rebase-merge",
        "squash-rebase",
        "squash-rebase-merge",
        "fast-forward-only",
    ]
    .map(|name| clap::builder::PossibleValue::new(name).hide(true));
    clap::builder::PossibleValuesParser::new(visible.into_iter().chain(hidden))
        .try_map(|style| style.parse::<tangled::models::MergeStyle>())
}

fn author_parser(raw: &str) -> Result<(String, String), String> {
    let (name, rest) = raw
        .trim()
        .split_once('<')
        .ok_or_else(|| "write the author as `Name <email>`".to_owned())?;
    let email = rest
        .strip_suffix('>')
        .ok_or_else(|| "write the author as `Name <email>`".to_owned())?
        .trim();
    let name = name.trim();
    if name.is_empty() || email.is_empty() {
        return Err("write the author as `Name <email>`".to_owned());
    }
    Ok((name.to_owned(), email.to_owned()))
}

#[derive(Debug, clap::Args)]
pub struct GitArgs {
    #[command(subcommand)]
    pub command: GitCommand,
}

#[derive(Debug, clap::Subcommand)]
pub enum GitCommand {
    #[command(about = "Answer git with a push token, as a git credential helper")]
    Credential(CredentialArgs),
}

#[derive(Debug, clap::Args)]
pub struct CredentialArgs {
    #[arg(value_enum, help = "What git asks the helper to do")]
    pub operation: CredentialOperation,
    #[arg(long, env = "TANGLED_HANDLE", hide = true)]
    pub handle: Option<String>,
    #[arg(long, env = "TANGLED_PASSWORD", hide = true, hide_env_values = true)]
    pub password: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub enum CredentialOperation {
    Get,
    Store,
    Erase,
}

#[derive(Debug, clap::Args)]
pub struct AuthArgs {
    #[command(subcommand)]
    pub command: AuthCommand,
}

#[derive(Debug, clap::Subcommand)]
pub enum AuthCommand {
    #[command(
        about = "Log in through your PDS in the browser",
        long_about = "Log in through your PDS in the browser.\n\ntangled opens an OAuth login on your PDS, and listens on 127.0.0.1 for the answer. The session asks for the same scopes as the Tangled website, and tangled keeps it in the system keyring.\n\nWith --app-password, log in with an app password instead. An app password is not scoped, so prefer OAuth. tangled reads the password from --password, then TANGLED_PASSWORD, then one line of stdin.\n\nExamples:\n\n    tangled auth login alice.bsky.social\n\n    # on a machine with no browser, open the link somewhere else\n    tangled auth login alice.bsky.social --no-browser"
    )]
    Login(LoginArgs),
    #[command(
        about = "Show the account you are logged in as, and refresh the session if it needs it"
    )]
    Status,
    #[command(about = "End the session and delete it from this machine")]
    Logout,
    #[command(
        about = "Let git push this repository over HTTPS with your login",
        long_about = "Let git push this repository over HTTPS with your login.\n\nA knot accepts a push over HTTPS only with a short-lived token from your PDS. This command sets tangled as the git credential helper for the knot of this repository, in the git config of this repository only. On each push, git asks tangled for a new token, and tangled asks your PDS for one with the session of `tangled auth login`.\n\nRun it in each clone. Run it again if the repository moves to another knot. Pushes over SSH do not use it.\n\nIn CI, set TANGLED_HANDLE and TANGLED_PASSWORD to an app password, and tangled logs in for each push without saving a session.\n\nExamples:\n\n    tangled auth setup-git\n    git push origin main"
    )]
    SetupGit,
}

#[derive(Debug, clap::Args)]
pub struct LoginArgs {
    #[arg(
        value_name = "HANDLE",
        required_unless_present = "username",
        help = "Handle or DID to log in as"
    )]
    pub handle: Option<String>,
    #[arg(
        short,
        long,
        value_name = "HANDLE",
        hide = true,
        conflicts_with = "handle"
    )]
    pub username: Option<String>,
    #[arg(long, help = "Print the login link instead of opening a browser")]
    pub no_browser: bool,
    #[arg(
        long,
        help = "Keep the session in a file in the state directory, not in the system keyring"
    )]
    pub insecure_storage: bool,
    #[arg(long, help = "Log in with an app password, not OAuth")]
    pub app_password: bool,
    #[arg(
        short,
        long,
        env = "TANGLED_PASSWORD",
        hide_env_values = true,
        help = "App password, with --app-password"
    )]
    pub password: Option<String>,
    #[arg(
        long,
        value_name = "CODE",
        requires = "app_password",
        help = "Code from the two-factor email of your PDS, with --app-password"
    )]
    pub auth_factor: Option<String>,
    #[arg(
        long,
        value_name = "URL",
        requires = "app_password",
        help = "PDS to log in to, with --app-password"
    )]
    pub pds: Option<String>,
}

#[derive(Debug, clap::Args)]
pub struct AttestArgs {
    #[command(subcommand)]
    pub command: AttestCommand,
}

#[derive(Debug, clap::Subcommand)]
pub enum AttestCommand {
    #[command(about = "List the attestations that are waiting to be written")]
    Pending,
    #[command(
        about = "Write the waiting attestations to your PDS",
        long_about = "Write the waiting attestations to your PDS.\n\nAn attestation is the record on your PDS that says you made a write on a knot. When tangled can not write one, --on-attest-failure defer keeps the write on the knot and saves the attestation here, so that you can try again later."
    )]
    Flush(FlushArgs),
}

#[derive(Debug, clap::Args)]
pub struct FlushArgs {
    #[command(flatten)]
    pub write: WriteArgs,
}

#[derive(Debug, clap::Args)]
pub struct RepoArgs {
    #[command(subcommand)]
    pub command: RepoCommand,
}

#[derive(Debug, clap::Subcommand)]
pub enum RepoCommand {
    #[command(about = "Show the repository that tangled uses")]
    View(RepoViewArgs),
    #[command(
        about = "Choose which remote tangled uses in this checkout",
        long_about = "Choose which remote tangled uses in this checkout.\n\ntangled keeps the choice as remote.<name>.tangled-resolved in the git config. Without a remote name, it lists the remotes you can choose from."
    )]
    SetDefault(SetDefaultArgs),
    #[command(
        about = "Change the description, website, spindle or topics of the repository",
        long_about = "Change the description, website, spindle or topics of the repository.\n\nOnly the owner can change them. tangled reads the manifest from the knot, changes it, and writes it back."
    )]
    Edit(RepoEditArgs),
    #[command(
        about = "Create a repository on a knot",
        long_about = "Create a repository on a knot.\n\nThe knot makes the repository and its did, then tangled declares it on your pds. If the declaration fails, tangled deletes the repository from the knot again."
    )]
    Create(RepoCreateArgs),
    #[command(
        about = "Delete the repository",
        long_about = "Delete the repository.\n\nOnly the owner can delete it. tangled deletes the declaration from your PDS, then the repository from its knot. If the knot fails, run `tangled repo delete -R DID` to try again later."
    )]
    Delete(RepoDeleteArgs),
}

#[derive(Debug, clap::Args)]
pub struct RepoCreateArgs {
    #[arg(value_name = "NAME", help = "Name of the repository")]
    pub name: String,
    #[arg(long, value_name = "HOST", help = "Knot that hosts the repository")]
    pub knot: String,
    #[arg(short, long, help = "Description, or - to read from stdin")]
    pub description: Option<crate::stdin::Body>,
    #[arg(long, value_name = "URL", help = "Website")]
    pub website: Option<String>,
    #[arg(
        long,
        value_name = "DID|URL",
        help = "Spindle, as a did:web or the url of the spindle"
    )]
    pub spindle: Option<String>,
    #[arg(
        long = "topic",
        value_name = "TOPIC",
        help = "Topic; give it once for each topic"
    )]
    pub topics: Vec<String>,
    #[arg(
        long,
        value_name = "BRANCH",
        help = "Default branch [default: set by the knot]"
    )]
    pub default_branch: Option<String>,
    #[command(flatten)]
    pub write: WriteArgs,
}

#[derive(Debug, clap::Args)]
pub struct RepoDeleteArgs {
    #[arg(long, help = "Delete without asking for the name of the repository")]
    pub yes: bool,
    #[command(flatten)]
    pub write: WriteArgs,
}

#[derive(Debug, clap::Args)]
#[command(group(clap::ArgGroup::new("changes").required(true).multiple(true).args([
    "description",
    "no_description",
    "website",
    "no_website",
    "spindle",
    "no_spindle",
    "topics",
    "add_topics",
    "remove_topics",
    "no_topics",
])))]
pub struct RepoEditArgs {
    #[arg(
        short,
        long,
        conflicts_with = "no_description",
        help = "New description, or - to read from stdin"
    )]
    pub description: Option<crate::stdin::Body>,
    #[arg(long, help = "Remove the description")]
    pub no_description: bool,
    #[arg(
        long,
        value_name = "URL",
        conflicts_with = "no_website",
        help = "New website"
    )]
    pub website: Option<String>,
    #[arg(long, help = "Remove the website")]
    pub no_website: bool,
    #[arg(
        long,
        value_name = "DID|URL",
        conflicts_with = "no_spindle",
        help = "New spindle: its did:web, or its URL"
    )]
    pub spindle: Option<String>,
    #[arg(long, help = "Remove the spindle")]
    pub no_spindle: bool,
    #[arg(
        long = "topic",
        value_name = "TOPIC",
        conflicts_with_all = ["add_topics", "remove_topics", "no_topics"],
        help = "Set the topics; give it once for each topic"
    )]
    pub topics: Vec<String>,
    #[arg(long = "add-topic", value_name = "TOPIC", help = "Add a topic")]
    pub add_topics: Vec<String>,
    #[arg(long = "remove-topic", value_name = "TOPIC", help = "Remove a topic")]
    pub remove_topics: Vec<String>,
    #[arg(
        long,
        conflicts_with_all = ["add_topics", "remove_topics"],
        help = "Remove all the topics"
    )]
    pub no_topics: bool,
    #[command(flatten)]
    pub write: WriteArgs,
}

#[derive(Debug, clap::Args)]
pub struct RepoViewArgs {
    #[arg(
        short = 'F',
        long,
        value_name = "FORMAT",
        help = "Output format: default, json, markdown, a format from [formats] in the config, or a template; see `tangled config templates` [config: ui.format]"
    )]
    pub format: Option<String>,
}

#[derive(Debug, clap::Args)]
pub struct SetDefaultArgs {
    #[arg(value_name = "REMOTE", help = "Name of the git remote to use")]
    pub remote: Option<String>,
    #[arg(long, conflicts_with = "remote", help = "Forget the stored choice")]
    pub unset: bool,
}

#[derive(Debug, clap::Args)]
pub struct PipelinesArgs {
    #[command(subcommand)]
    pub command: PipelinesCommand,
}

#[derive(Debug, clap::Subcommand)]
pub enum PipelinesCommand {
    #[command(about = "List the pipelines of the repository, the newest first")]
    List(PipelineListArgs),
    #[command(about = "Show one pipeline and the status of its workflows")]
    View(PipelineViewArgs),
    #[command(
        about = "Stream the logs of a pipeline until its workflows finish",
        long_about = "Stream the logs of a pipeline until its workflows finish.\n\nThe spindle sends every line from the start, then follows the workflows while they run. With more than one workflow, each line starts with the name of its workflow."
    )]
    Logs(PipelineLogsArgs),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub enum TriggerArg {
    Push,
    #[value(alias = "pull", alias = "pr")]
    PullRequest,
    Manual,
    Schedule,
}

impl TriggerArg {
    pub fn kind(self) -> tangled::models::pipelines::TriggerKind {
        match self {
            Self::Push => tangled::models::pipelines::TriggerKind::Push,
            Self::PullRequest => tangled::models::pipelines::TriggerKind::PullRequest,
            Self::Manual => tangled::models::pipelines::TriggerKind::Manual,
            Self::Schedule => tangled::models::pipelines::TriggerKind::Schedule,
        }
    }
}

#[derive(Debug, clap::Args)]
pub struct PipelineListArgs {
    #[arg(
        short,
        long,
        value_name = "REV",
        help = "Only the pipelines of this commit: a hash, a branch or HEAD, resolved in this checkout"
    )]
    pub commit: Vec<String>,
    #[arg(
        short,
        long,
        value_enum,
        value_delimiter = ',',
        help = "Only the pipelines that these events started; repeat or separate with commas"
    )]
    pub trigger: Vec<TriggerArg>,
    #[arg(
        short = 'L',
        long,
        default_value_t = 30,
        help = "Show at most this many pipelines"
    )]
    pub limit: usize,
    #[arg(
        short = 'F',
        long,
        value_name = "FORMAT",
        help = "Output format: default, json, markdown, a format from [formats] in the config, or a template; see `tangled config templates` [config: ui.format]"
    )]
    pub format: Option<String>,
}

#[derive(Debug, clap::Args)]
pub struct PipelineViewArgs {
    #[arg(
        value_name = "ID",
        help = "ID of the pipeline, as `tangled pipelines list` shows it"
    )]
    pub id: String,
    #[arg(
        short = 'F',
        long,
        value_name = "FORMAT",
        help = "Output format: default, json, markdown, a format from [formats] in the config, or a template; see `tangled config templates` [config: ui.format]"
    )]
    pub format: Option<String>,
    #[arg(short, long, help = "Open it in the browser, and print nothing")]
    pub web: bool,
}

#[derive(Debug, clap::Args)]
pub struct PipelineLogsArgs {
    #[arg(
        value_name = "ID",
        help = "ID of the pipeline, as `tangled pipelines list` shows it"
    )]
    pub id: String,
    #[arg(
        short,
        long,
        value_name = "NAME",
        help = "Only this workflow, such as build.yml; repeat for more"
    )]
    pub workflow: Vec<String>,
    #[arg(long, help = "Print each log frame as one line of JSON")]
    pub json: bool,
    #[arg(long, help = "Exit with status 1 if a workflow did not succeed")]
    pub exit_status: bool,
}

#[derive(Debug, clap::Args)]
pub struct SecretsArgs {
    #[command(subcommand)]
    pub command: SecretsCommand,
}

#[derive(Debug, clap::Subcommand)]
pub enum SecretsCommand {
    #[command(about = "List the keys of the secrets, never their values")]
    List(SecretListArgs),
    #[command(
        about = "Add a secret",
        long_about = "Add a secret.\n\ntangled reads the value from --value, else from stdin. On a terminal, it asks for the value and does not show what you type. From a pipe, it removes one line ending at the end, so `echo token | tangled secrets add KEY` stores `token`.\n\nA secret can not be changed. To give it a new value, delete it, then add it again."
    )]
    Add(SecretAddArgs),
    #[command(about = "Delete a secret")]
    Delete(SecretDeleteArgs),
}

fn secret_key(raw: &str) -> Result<String, String> {
    let mut chars = raw.chars();
    let starts = chars
        .next()
        .is_some_and(|first| first.is_ascii_alphabetic() || first == '_');
    if starts && chars.all(|c| c.is_ascii_alphanumeric() || c == '_') && raw.len() <= 50 {
        Ok(raw.to_owned())
    } else {
        Err("use letters, digits and `_`, not a digit first, at most 50 bytes".to_owned())
    }
}

#[derive(Debug, clap::Args)]
pub struct ArtifactArgs {
    #[command(subcommand)]
    pub command: ArtifactCommand,
}

#[derive(Debug, clap::Subcommand)]
pub enum ArtifactCommand {
    #[command(about = "List the artifacts of the repository, or of one tag")]
    List(ArtifactListArgs),
    #[command(
        about = "Upload files and attach them to a tag",
        long_about = "Upload files and attach them to a tag.\n\nFor each file, tangled uploads the file to the knot, then writes the record of the artifact. The artifact points at the commit of the tag. If a file fails, tangled stops, and the files before it stay attached."
    )]
    Upload(ArtifactUploadArgs),
    #[command(
        about = "Delete an artifact",
        long_about = "Delete an artifact, by its id, or by its name on a tag.\n\nWithout --tag, ARTIFACT is the id of the artifact, as `artifact list` shows it, or its AT URI. With --tag, ARTIFACT is the name of the file on that tag."
    )]
    Delete(ArtifactDeleteArgs),
}

#[derive(Debug, clap::Args)]
pub struct ArtifactListArgs {
    #[arg(long, value_name = "TAG", help = "Only the artifacts of this tag")]
    pub tag: Option<String>,
    #[command(flatten)]
    pub list: ListArgs,
}

#[derive(Debug, clap::Args)]
pub struct ArtifactUploadArgs {
    #[arg(long, value_name = "TAG", help = "Tag to attach the files to")]
    pub tag: String,
    #[arg(
        value_name = "FILE",
        required = true,
        help = "Files to upload; each one becomes an artifact"
    )]
    pub files: Vec<std::path::PathBuf>,
    #[arg(
        long,
        value_name = "NAME",
        help = "Name of the artifact, if it is not the file name; only with one file"
    )]
    pub name: Option<String>,
    #[command(flatten)]
    pub write: WriteArgs,
}

#[derive(Debug, clap::Args)]
pub struct ArtifactDeleteArgs {
    #[arg(
        value_name = "ARTIFACT",
        help = "Id or AT URI of the artifact; with --tag, its name on that tag"
    )]
    pub artifact: String,
    #[arg(
        long,
        value_name = "TAG",
        help = "Find the artifact by its name on this tag"
    )]
    pub tag: Option<String>,
    #[command(flatten)]
    pub write: WriteArgs,
}

#[derive(Debug, clap::Args)]
pub struct SecretListArgs {
    #[arg(
        short = 'F',
        long,
        value_name = "FORMAT",
        help = "Output format: default, json, markdown, a format from [formats] in the config, or a template; see `tangled config templates` [config: ui.format]"
    )]
    pub format: Option<String>,
}

#[derive(Debug, clap::Args)]
pub struct SecretAddArgs {
    #[arg(
        value_name = "KEY",
        value_parser = secret_key,
        help = "Name of the environment variable, such as DEPLOY_TOKEN"
    )]
    pub key: String,
    #[arg(
        long,
        value_name = "VALUE",
        help = "The value; other programs on this machine can see the arguments of a command, so prefer stdin"
    )]
    pub value: Option<String>,
}

#[derive(Debug, clap::Args)]
pub struct SecretDeleteArgs {
    #[arg(value_name = "KEY", value_parser = secret_key, help = "Key of the secret")]
    pub key: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub enum MethodArg {
    Get,
    Post,
}

#[derive(Debug, clap::Args)]
pub struct ApiArgs {
    #[arg(
        value_name = "NSID",
        help = "NSID of the method, such as org.tangled.repo.listIssues"
    )]
    pub nsid: String,
    #[arg(
        short = 'f',
        long = "field",
        value_name = "KEY=VALUE",
        help = "Query parameter for GET, or JSON field for POST"
    )]
    pub fields: Vec<String>,
    #[arg(short = 'X', long, value_enum, default_value_t = MethodArg::Get, help = "HTTP method")]
    pub method: MethodArg,
}

#[derive(Debug, clap::Args)]
pub struct GenerateArgs {
    #[command(subcommand)]
    pub target: GenerateTarget,
}

#[derive(Debug, clap::Subcommand)]
pub enum GenerateTarget {
    #[command(about = "Write man pages into a directory")]
    Man {
        #[arg(value_name = "DIR")]
        dir: PathBuf,
    },
    #[command(about = "Write a shell completion script into a directory")]
    Completions {
        #[arg(value_enum)]
        shell: clap_complete::Shell,
        #[arg(value_name = "DIR")]
        dir: PathBuf,
    },
    #[command(about = "Write the command reference as Markdown")]
    Markdown {
        #[arg(value_name = "FILE")]
        file: PathBuf,
    },
}

#[derive(Debug, clap::Args)]
pub struct ConfigArgs {
    #[command(subcommand)]
    pub command: ConfigCommand,
}

#[derive(Debug, clap::Subcommand)]
pub enum ConfigCommand {
    #[command(about = "List config values as NAME = VALUE")]
    List(ConfigListArgs),
    #[command(about = "Print one config value")]
    Get(ConfigGetArgs),
    #[command(about = "Print the path of the user config file")]
    Path,
    #[command(about = "Describe the template types, functions and methods")]
    Templates,
}

#[derive(Debug, clap::Args)]
pub struct ConfigListArgs {
    #[arg(
        value_name = "NAME",
        help = "Only the values under this name, such as ui or formats.default"
    )]
    pub name: Option<String>,
    #[arg(long, help = "Show the built-in defaults too")]
    pub include_defaults: bool,
    #[arg(long, help = "Show where each value was set")]
    pub show_origin: bool,
}

#[derive(Debug, clap::Args)]
pub struct ConfigGetArgs {
    #[arg(
        value_name = "NAME",
        help = "Name of the value, such as ui.color or formats.default.ticket_list"
    )]
    pub name: String,
}

#[cfg(test)]
mod tests {
    use clap::Parser as _;

    fn parses(args: &[&str]) -> bool {
        super::Cli::try_parse_from(std::iter::once("tangled").chain(args.iter().copied())).is_ok()
    }

    #[test]
    fn comments_go_through_the_comment_command() {
        assert!(parses(&["comment", "create", "42", "-b", "hi"]));
        assert!(parses(&[
            "comment", "create", "42", "-b", "hi", "--commit", "HEAD"
        ]));
        assert!(parses(&["comment", "reply", "3mzakfuhe2222", "-b", "hi"]));
        assert!(parses(&["comment", "delete", "3mzakfuhe2222"]));
        assert!(!parses(&["issue", "comment", "42", "-b", "hi"]));
        assert!(!parses(&["pr", "comment", "42", "-b", "hi"]));
        assert!(!parses(&[
            "comment",
            "reply",
            "3mzakfuhe2222",
            "-b",
            "hi",
            "--commit",
            "HEAD"
        ]));
    }

    #[test]
    fn a_reaction_has_one_subject_and_a_known_kind() {
        assert!(parses(&["reaction", "create", "🚀", "--on", "42"]));
        assert!(parses(&[
            "reaction",
            "create",
            "rocket",
            "--on",
            "3mzakfuhe2222"
        ]));
        assert!(parses(&[
            "reaction",
            "create",
            "❤",
            "--on-comment",
            "3mzakfuhe2222"
        ]));
        assert!(parses(&["reaction", "delete", "3mzbajvlbdm5j"]));
        assert!(!parses(&["reaction", "create", "rocket"]));
        assert!(!parses(&[
            "reaction",
            "create",
            "rocket",
            "--on",
            "42",
            "--on-comment",
            "3mz"
        ]));
        assert!(!parses(&["reaction", "create", "🙂", "--on", "42"]));
    }

    #[test]
    fn an_edit_takes_one_pin_and_one_parent() {
        let edit = |flags: &[&str]| {
            let mut args = vec!["comment", "edit", "3mzakfuhe2222"];
            args.extend_from_slice(flags);
            parses(&args)
        };
        assert!(edit(&["-b", "new"]));
        assert!(edit(&["--unpin", "--detach"]));
        assert!(edit(&["--commit", "HEAD", "--detach"]));
        assert!(edit(&["--unpin", "--reply-to", "3mzbajvlbdm5j"]));
        assert!(!edit(&[]));
        assert!(!edit(&["--commit", "HEAD", "--unpin"]));
        assert!(!edit(&["--reply-to", "3mzbajvlbdm5j", "--detach"]));
        assert!(!edit(&["--commit", "HEAD", "--reply-to", "3mzbajvlbdm5j"]));
    }
}
