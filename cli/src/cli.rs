use std::path::PathBuf;

use clap::builder::TypedValueParser as _;

const FORMAT_HELP: &str = "Output format: default, json, markdown, a named format from [formats], or a template; see `tangled config templates` [config: ui.format]";

#[derive(Debug, clap::Parser)]
#[command(
    name = "tangled",
    version,
    propagate_version = true,
    about = "Work with Tangled repositories, issues and pull requests from the terminal",
    long_about = "Work with Tangled repositories, issues and pull requests from the terminal.\n\nInside a git or jj checkout, tangled finds the repository from your remotes, so most commands don't need a repository argument. Elsewhere, pass --repo.\n\nExamples:\n\n    # List the open issues of the repository in this checkout\n    tangled issue list\n\n    # The same, for any repository\n    tangled issue list -R tangled.org/core\n\n    # Log in before you write anything\n    tangled auth login alice.bsky.social"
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
        help = "Repository to work with: OWNER/NAME, a Tangled URL or a DID"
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
        help = "Base URL for the web links that tangled prints [config: web.url, env: TANGLED_WEB]"
    )]
    pub web_url: Option<String>,

    #[arg(
        long,
        global = true,
        value_enum,
        help = "When to colorize output [config: ui.color]"
    )]
    pub color: Option<ColorChoice>,

    #[arg(long, global = true, help = "Disable the pager [config: ui.pager]")]
    pub no_pager: bool,

    #[arg(short, long, global = true, help = "Silence status messages and hints")]
    pub quiet: bool,

    #[arg(
        long = "config",
        global = true,
        value_name = "NAME=VALUE",
        help = "Set a config option for this command, such as ui.color=never (can be repeated)"
    )]
    pub config_items: Vec<String>,

    #[arg(
        long = "config-file",
        global = true,
        value_name = "PATH",
        help = "Read additional config from a TOML file, after the user config (can be repeated)"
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
        help = "Send knot writes here instead of to the repository's knot"
    )]
    pub knot_url: Option<String>,

    #[arg(
        long,
        global = true,
        hide = true,
        env = "TANGLED_SPINDLE_URL",
        value_name = "URL",
        help = "Send pipeline and secret calls here instead of to the repository's spindle"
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
        help = "PLC directory used to verify the account an OAuth login returns"
    )]
    pub plc_url: String,

    #[arg(
        long,
        global = true,
        hide = true,
        env = "TANGLED_PDS_URL",
        value_name = "URL",
        help = "Send PDS calls here instead of to the saved session's PDS"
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
    #[command(about = "Work with authentication")]
    Auth(AuthArgs),
    #[command(about = "Work with issues", alias = "issues")]
    Issue(IssueArgs),
    #[command(
        about = "Work with pull requests",
        visible_alias = "pr",
        aliases = ["pulls", "prs"]
    )]
    Pull(PullArgs),
    #[command(about = "Work with comments", alias = "comments")]
    Comment(CommentArgs),
    #[command(about = "Work with reactions", alias = "reactions")]
    Reaction(ReactionArgs),
    #[command(
        about = "Work with pending attestations",
        visible_alias = "attest",
        alias = "attestations"
    )]
    Attestation(AttestationArgs),
    #[command(about = "Work with repositories", aliases = ["repos", "repository"])]
    Repo(RepoArgs),
    #[command(
        about = "Work with CI pipelines",
        long_about = "Work with CI pipelines.\n\nPipelines run on the spindle set in the repository's settings. Reading them doesn't require logging in.\n\nExamples:\n\n    # List the last 30 pipelines\n    tangled pipeline list\n\n    # List the pipelines of the commit you have checked out\n    tangled pipeline list --commit HEAD\n\n    # Follow a pipeline, and fail if any workflow fails\n    tangled pipeline logs 3mzcmrxt3wqeh --exit-status\n\n    # Show the latest pipeline on the default branch\n    tangled pipeline status\n\n    # Start the manual workflows on the commit you have checked out\n    tangled pipeline trigger --input ENVIRONMENT=staging\n\n    # Run the failed workflows of a pipeline again\n    tangled pipeline retry 3mzcmrxt3wqeh --failed",
        alias = "pipelines"
    )]
    Pipeline(PipelineArgs),
    #[command(
        about = "Work with CI secrets",
        long_about = "Work with CI secrets.\n\nSecrets are values that your workflows need but that shouldn't live in the repository, such as a deploy token. The repository's spindle stores them, and exposes each one to every workflow step as an environment variable named after its key.\n\nRequires logging in as the owner or a collaborator, even to list secrets. Nobody can read a value back, not even the account that added it.\n\nExamples:\n\n    # Prompt for the value without echoing it\n    tangled secret add DEPLOY_TOKEN\n\n    # Or pipe it in\n    cat token.txt | tangled secret add DEPLOY_TOKEN\n\n    tangled secret list\n    tangled secret delete DEPLOY_TOKEN",
        alias = "secrets"
    )]
    Secret(SecretArgs),
    #[command(
        about = "Work with artifacts",
        long_about = "Work with artifacts.\n\nAn artifact is a file attached to a tag, such as a release build. The repository's knot stores both the file and its record. Uploading and deleting require logging in as an account that can triage the repository; listing doesn't require logging in.\n\nExamples:\n\n    tangled artifact upload --tag v1.2.0 dist/core-1.2.tar.gz dist/core-1.2.zip\n\n    tangled artifact list --tag v1.2.0\n\n    # Delete by name on the tag, or by the ID from `tangled artifact list`\n    tangled artifact delete --tag v1.2.0 core-1.2.zip\n    tangled artifact delete 3mzcmrxt3wqeh",
        alias = "artifacts"
    )]
    Artifact(ArtifactArgs),
    #[command(about = "Call an XRPC method on the appview and print the JSON response")]
    Api(ApiArgs),
    #[command(about = "Work with record events", alias = "events")]
    Event(EventArgs),
    #[command(
        about = "Work with config options",
        long_about = "Work with config options.\n\ntangled reads settings in this order, and later ones take precedence: built-in defaults, NO_COLOR and PAGER, the user config file, TANGLED_* environment variables, then --config-file, --config and flags such as --color.\n\nExamples:\n\n    # Show every option you've set, and where you set it\n    tangled config list --show-origin\n\n    # Show the template that `tangled issue list` uses\n    tangled config get formats.default.ticket_list"
    )]
    Config(ConfigArgs),
    #[command(hide = true, about = "Commands for git to run")]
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
    #[command(about = "Print the repository's live record events as JSON, one per line")]
    Listen(EventListenArgs),
}

#[derive(Debug, clap::Args)]
pub struct EventListenArgs {
    #[arg(
        long,
        value_name = "ID",
        help = "Only events for this issue or pull request: a number like 42, a record key, a Tangled URL or an AT URI"
    )]
    pub ticket: Option<String>,
    #[arg(
        long,
        value_delimiter = ',',
        value_name = "COLLECTION",
        help = "Only events in these collections: refs, ticket, comment, reaction, artifact or patch (can be repeated or comma-separated)"
    )]
    pub collection: Vec<tangled::events::Collection>,
    #[arg(long, help = "Pretty-print each event")]
    pub pretty: bool,
    #[arg(
        long,
        env = "TANGLED_JETSTREAM",
        value_name = "URL",
        help = "Jetstream to listen to [default: wss://index.tangled.network/subscribe]"
    )]
    pub jetstream: Option<String>,
    #[arg(long, value_parser = clap::value_parser!(i64).range(0..), help = "Start from this Jetstream cursor, the time_us of an earlier event")]
    pub cursor: Option<i64>,
    #[arg(
        long,
        conflicts_with = "count",
        help = "Keep listening until interrupted"
    )]
    pub follow: bool,
    #[arg(long, value_parser = clap::value_parser!(u64).range(1..), help = "Exit after this many events [default: 1]")]
    pub count: Option<u64>,
    #[arg(long, value_name = "SECONDS", value_parser = clap::value_parser!(u64).range(1..), help = "Exit with status 8 if the events don't arrive within this many seconds")]
    pub timeout: Option<u64>,
    #[arg(long, help = "Exit when the connection closes instead of reconnecting")]
    pub no_reconnect: bool,
}

#[derive(Debug, clap::Subcommand)]
pub enum IssueCommand {
    #[command(about = "List issues", visible_alias = "ls")]
    List(TicketListArgs),
    #[command(about = "Show an issue", alias = "show")]
    View(ViewArgs),
    #[command(about = "Create an issue", alias = "new")]
    Create(CreateArgs),
    #[command(about = "Edit the title or body of an issue")]
    Edit(EditArgs),
    #[command(about = "Close an issue")]
    Close(StateArgs),
    #[command(about = "Reopen a closed issue")]
    Reopen(StateArgs),
    #[command(about = "Delete an issue", visible_alias = "rm")]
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
        help = "Only show items in this state; closed includes merged pull requests"
    )]
    pub state: StateFilter,
    #[command(flatten)]
    pub list: ListArgs,
}

#[derive(Debug, clap::Args)]
pub struct PullArgs {
    #[command(subcommand)]
    pub command: PullCommand,
}

#[derive(Debug, clap::Subcommand)]
pub enum PullCommand {
    #[command(about = "List pull requests", visible_alias = "ls")]
    List(TicketListArgs),
    #[command(about = "Show a pull request", alias = "show")]
    View(ViewArgs),
    #[command(
        about = "Create a pull request from a range of commits",
        long_about = "Create a pull request from a range of commits.\n\nPush the commits to the repository's knot first; tangled doesn't push them for you. --base and --head take a full commit hash, or a revision that tangled resolves in this checkout.\n\nExamples:\n\n    # Propose the commits of this branch on top of main\n    tangled pull create -t \"Fix the push\" --target main --base main --head HEAD\n\n    # Read the body from a file\n    tangled pull create -t \"Fix the push\" -b - --target main --base main --head HEAD < notes.md",
        alias = "new"
    )]
    Create(PullCreateArgs),
    #[command(about = "Edit the title or body of a pull request")]
    Edit(EditArgs),
    #[command(about = "Close a pull request")]
    Close(StateArgs),
    #[command(about = "Reopen a closed pull request")]
    Reopen(StateArgs),
    #[command(
        about = "Merge a pull request into its target branch",
        long_about = "Merge a pull request into its target branch.\n\nThe knot performs the merge; your checkout doesn't change. Requires logging in as the owner or a collaborator.\n\nExamples:\n\n    # Rebase the commits onto the target branch\n    tangled pull merge 17\n\n    # Create a merge commit with your own message\n    tangled pull merge 17 --style merge -m \"Merge the new push path\""
    )]
    Merge(MergeArgs),
    #[command(about = "Delete a pull request", visible_alias = "rm")]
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
        value_parser = clap::value_parser!(u16).range(1..=1000),
        help = "Limit the number of results, up to 1000"
    )]
    pub limit: u16,
    #[arg(long, value_parser = order_parser(), default_value = "newest", help = "Show the newest or oldest first")]
    pub order: tangled::params::Direction,
    #[arg(
        short = 'F',
        long,
        value_name = "FORMAT",
        help = FORMAT_HELP
    )]
    pub format: Option<String>,
}

#[derive(Debug, clap::Args)]
pub struct ViewArgs {
    #[arg(
        value_name = "ID",
        help = "Issue or pull request: a number like 42, a record key, a Tangled URL or an AT URI"
    )]
    pub id: String,
    #[arg(short, long, help = "Include the comments")]
    pub comments: bool,
    #[arg(
        short = 'F',
        long,
        value_name = "FORMAT",
        help = FORMAT_HELP
    )]
    pub format: Option<String>,
    #[arg(short, long, help = "Open it in the browser instead of printing it")]
    pub web: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub enum BackoffArg {
    #[value(help = "Retry immediately")]
    None,
    #[value(help = "Wait the same amount of time between attempts")]
    Constant,
    #[value(help = "Double the wait between attempts, with jitter")]
    Exponential,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub enum ExhaustedArg {
    #[value(help = "Undo the write on the knot")]
    Rollback,
    #[value(help = "Keep the write on the knot, without an attestation")]
    Keep,
    #[value(
        help = "Keep the write on the knot, and queue the attestation for `tangled attestation flush`"
    )]
    Defer,
}

#[derive(Debug, clap::Args)]
pub struct WriteArgs {
    #[arg(
        long,
        value_name = "N",
        help = "Number of attempts per step; 1 means no retries [default: 1, or 4 for `pull merge`]"
    )]
    pub retries: Option<usize>,
    #[arg(long, value_enum, default_value_t = BackoffArg::Exponential, help = "How the wait between attempts grows")]
    pub backoff: BackoffArg,
    #[arg(
        long,
        default_value_t = 250,
        value_name = "MS",
        help = "Delay before the first retry, in milliseconds"
    )]
    pub retry_delay: u64,
    #[arg(
        long,
        value_enum,
        default_value_t = ExhaustedArg::Rollback,
        help = "What to do if the attestation can't be written to your PDS"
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
        help = "Attach an image or MP4 video (can be repeated); put ![alt](FILE) in the body to place it, otherwise it goes at the end"
    )]
    pub files: Vec<std::path::PathBuf>,
}

#[derive(Debug, clap::Args)]
pub struct CreateArgs {
    #[arg(short, long, help = "Title of the issue")]
    pub title: String,
    #[arg(short, long, help = "Body in Markdown, or - to read it from stdin")]
    pub body: Option<crate::stdin::Body>,
    #[command(flatten)]
    pub attach: AttachArgs,
    #[command(flatten)]
    pub write: WriteArgs,
}

#[derive(Debug, clap::Args)]
pub struct PullCreateArgs {
    #[arg(short, long, help = "Title of the pull request")]
    pub title: String,
    #[arg(short, long, help = "Body in Markdown, or - to read it from stdin")]
    pub body: Option<crate::stdin::Body>,
    #[command(flatten)]
    pub attach: AttachArgs,
    #[arg(long, value_name = "BRANCH", help = "Branch to merge into")]
    pub target: String,
    #[arg(
        long,
        value_name = "REV",
        help = "Commit that the change starts from: a full hash or a revision in this checkout"
    )]
    pub base: String,
    #[arg(
        long,
        value_name = "REV",
        help = "Last commit of the change: a full hash or a revision in this checkout"
    )]
    pub head: String,
    #[arg(
        long,
        value_name = "BRANCH",
        help = "Branch that contains the head commit"
    )]
    pub source_branch: Option<String>,
    #[arg(
        long = "label",
        value_name = "LABEL",
        help = "Add a label (can be repeated)"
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
        about = "Comment on an issue or pull request",
        long_about = "Comment on an issue or pull request.\n\nOn a pull request, --commit pins the comment to one of its commits. Comments pinned to the same commit form a thread.\n\nExamples:\n\n    tangled comment create 42 -b \"I see this too\"\n\n    # Include a screenshot in the body\n    tangled comment create 42 -b \"before: ![the menu](shot.png)\" -a shot.png\n\n    # Comment on the commit you have checked out\n    tangled comment create 17 -b \"this breaks the build\" --commit HEAD",
        alias = "new"
    )]
    Create(CommentCreateArgs),
    #[command(
        about = "Reply to a comment on an issue",
        long_about = "Reply to a comment on an issue.\n\nReplies are only one level deep, so you can't reply to a reply. Comments on pull requests don't take replies: to continue a thread there, pin your comment to the same commit with `tangled comment create --commit`.\n\nExamples:\n\n    tangled comment reply 3mzcomment222 -b \"good catch, fixed\"\n\n    # A comment's web link works too\n    tangled comment reply 'https://tangled.org/alice/core/issues/42#comment-3mzcomment222' -b thanks"
    )]
    Reply(CommentReplyArgs),
    #[command(
        about = "Edit the body, pin or parent of a comment",
        long_about = "Edit the body, pin or parent of a comment.\n\nReplies are only one level deep, and only comments on issues take replies. To continue a thread on a pull request, pin the comment to the same commit.\n\nExamples:\n\n    tangled comment edit 3mzcomment222 -b \"the fix is in 4a0de78\"\n\n    # Move the pin to the commit you have checked out\n    tangled comment edit 3mzpinned2222 --commit HEAD"
    )]
    Edit(CommentEditArgs),
    #[command(about = "Delete a comment", visible_alias = "rm")]
    Delete(CommentDeleteArgs),
    #[command(about = "Show a comment", alias = "show")]
    View(CommentViewArgs),
}

#[derive(Debug, clap::Args)]
#[command(group(clap::ArgGroup::new("content").required(true).multiple(true).args(["body", "files"])))]
pub struct CommentCreateArgs {
    #[arg(
        value_name = "TICKET",
        help = "Issue or pull request to comment on: a number like 42, a record key, a Tangled URL or an AT URI"
    )]
    pub ticket: String,
    #[arg(short, long, help = "Body in Markdown, or - to read it from stdin")]
    pub body: Option<crate::stdin::Body>,
    #[command(flatten)]
    pub attach: AttachArgs,
    #[arg(
        long,
        value_name = "REV",
        help = "Pin the comment to a commit of the pull request: a full hash or a revision in this checkout"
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
        help = "Comment to reply to: a record key, an AT URI, or a Tangled URL ending in #comment-RKEY"
    )]
    pub comment: String,
    #[arg(short, long, help = "Body in Markdown, or - to read it from stdin")]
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
        help = "Comment to edit: a record key, an AT URI, or a Tangled URL ending in #comment-RKEY"
    )]
    pub comment: String,
    #[arg(short, long, help = "New body in Markdown, or - to read it from stdin")]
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
    #[arg(long, help = "Remove the comment's pin")]
    pub unpin: bool,
    #[arg(
        long,
        value_name = "COMMENT",
        conflicts_with = "detach",
        help = "Make the comment a reply to another comment on the same issue"
    )]
    pub reply_to: Option<String>,
    #[arg(long, help = "Turn a reply into a top-level comment")]
    pub detach: bool,
    #[command(flatten)]
    pub write: WriteArgs,
}

#[derive(Debug, clap::Args)]
pub struct CommentDeleteArgs {
    #[arg(
        value_name = "COMMENT",
        help = "Comment to delete: a record key, an AT URI, or a Tangled URL ending in #comment-RKEY"
    )]
    pub comment: String,
    #[command(flatten)]
    pub write: WriteArgs,
}

#[derive(Debug, clap::Args)]
pub struct CommentViewArgs {
    #[arg(
        value_name = "COMMENT",
        help = "Comment to show: a record key, an AT URI, or a Tangled URL ending in #comment-RKEY"
    )]
    pub comment: String,
    #[arg(
        short = 'F',
        long,
        value_name = "FORMAT",
        help = FORMAT_HELP
    )]
    pub format: Option<String>,
    #[arg(short, long, help = "Open it in the browser instead of printing it")]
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
        about = "React to an issue, pull request or comment",
        long_about = "React to an issue, pull request or comment.\n\nUse --on for an issue or pull request, and --on-comment for a comment. Their IDs can look alike, so tangled doesn't guess.\n\nExamples:\n\n    tangled reaction create rocket --on 42\n    tangled reaction create 👀 --on-comment 3mzcomment222",
        alias = "new"
    )]
    Create(ReactionCreateArgs),
    #[command(about = "Delete a reaction", visible_alias = "rm")]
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
        help = "Emoji or its name: 👍 thumbs_up, 👎 thumbs_down, 😆 laugh, 🎉 hooray, 🫤 confused, ❤️ heart, 🚀 rocket, 👀 eyes"
    )]
    pub reaction: tangled::models::ReactionKind,
    #[arg(
        long,
        value_name = "TICKET",
        help = "Issue or pull request to react to: a number like 42, a record key, a Tangled URL or an AT URI"
    )]
    pub on: Option<String>,
    #[arg(
        long,
        value_name = "COMMENT",
        help = "Comment to react to: a record key, an AT URI, or a Tangled URL ending in #comment-RKEY"
    )]
    pub on_comment: Option<String>,
    #[command(flatten)]
    pub write: WriteArgs,
}

#[derive(Debug, clap::Args)]
pub struct ReactionDeleteArgs {
    #[arg(
        value_name = "REACTION",
        help = "Reaction to delete: a record key or an AT URI, as printed by `tangled reaction create`"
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
        help = "Issue or pull request: a number like 42, a record key, a Tangled URL or an AT URI"
    )]
    pub id: String,
    #[arg(short, long, help = "New title")]
    pub title: Option<String>,
    #[arg(short, long, help = "New body in Markdown, or - to read it from stdin")]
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
        help = "Issue or pull request: a number like 42, a record key, a Tangled URL or an AT URI"
    )]
    pub id: String,
    #[command(flatten)]
    pub write: WriteArgs,
}

#[derive(Debug, clap::Args)]
pub struct MergeArgs {
    #[arg(
        value_name = "ID",
        help = "Pull request: a number like 17, a record key, a Tangled URL or an AT URI"
    )]
    pub id: String,
    #[arg(
        short,
        long,
        value_parser = merge_style_parser(),
        default_value = "rebase",
        help = "How to land the commits on the target branch"
    )]
    pub style: tangled::models::MergeStyle,
    #[arg(
        short,
        long,
        help = "Message for the merge commit, or - to read it from stdin [default: Merge pull request #ID, then the title]"
    )]
    pub message: Option<crate::stdin::Body>,
    #[arg(
        long,
        value_name = "NAME <EMAIL>",
        value_parser = author_parser,
        help = "Author of the merge commit [default: the knot's committer]"
    )]
    pub author: Option<(String, String)>,
    #[arg(
        long,
        conflicts_with_all = ["style", "message", "author"],
        help = "Only mark the pull request as merged, when its commits are already on the target branch"
    )]
    pub manual: bool,
    #[command(flatten)]
    pub write: WriteArgs,
}

fn merge_style_parser() -> impl clap::builder::TypedValueParser<Value = tangled::models::MergeStyle>
{
    let visible = tangled::models::MergeStyle::ALL.map(|style| {
        let help = match style {
            tangled::models::MergeStyle::Merge => "Create a merge commit",
            _ => "Rebase the commits onto the target branch",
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
    #[command(about = "Act as a git credential helper that answers with a push token")]
    Credential(CredentialArgs),
}

#[derive(Debug, clap::Args)]
pub struct CredentialArgs {
    #[arg(value_enum, help = "Operation that git requests")]
    pub operation: CredentialOperation,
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
        long_about = "Log in through your PDS in the browser.\n\ntangled starts an OAuth login on your PDS, and listens on 127.0.0.1 for the response. The session requests the same scopes as the Tangled website, and is stored in a file in the state directory that only you can read.\n\nWith --password, or with TANGLED_PASSWORD set, tangled logs in with the account's password instead. Password sessions aren't scoped, so prefer OAuth.\n\nExamples:\n\n    tangled auth login alice.bsky.social\n\n    # On a machine without a browser, open the link elsewhere\n    tangled auth login alice.bsky.social --no-browser\n\n    # In CI\n    TANGLED_PASSWORD=$PASSWORD tangled auth login alice.bsky.social"
    )]
    Login(LoginArgs),
    #[command(about = "Show the account you're logged in as, and refresh the session if needed")]
    Status,
    #[command(about = "Log out and delete the session from this machine")]
    Logout,
    #[command(
        about = "Configure git to push to this repository over HTTPS",
        long_about = "Configure git to push to this repository over HTTPS.\n\nKnots only accept pushes over HTTPS with a short-lived token from your PDS. This command sets tangled as the git credential helper for the repository's knot, in this repository's git config only. On each push, git asks tangled for a fresh token, which tangled requests from your PDS with the session from `tangled auth login`.\n\nRun it once in each clone, and again if the repository moves to another knot. Pushes over SSH don't need it.\n\nLog in with `tangled auth login` first. In CI, log in with a password: `TANGLED_PASSWORD=<password> tangled auth login <handle>`.\n\nExamples:\n\n    tangled auth setup-git\n    git push origin main"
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
        short,
        long,
        env = "TANGLED_PASSWORD",
        hide_env_values = true,
        value_name = "PASSWORD",
        help = "Log in with the account's password instead of OAuth"
    )]
    pub password: Option<String>,
    #[arg(
        long,
        value_name = "CODE",
        requires = "password",
        help = "Two-factor code that your PDS emailed you, with --password"
    )]
    pub auth_factor: Option<String>,
    #[arg(
        long,
        value_name = "URL",
        requires = "password",
        help = "PDS to log in to, with --password"
    )]
    pub pds: Option<String>,
}

#[derive(Debug, clap::Args)]
pub struct AttestationArgs {
    #[command(subcommand)]
    pub command: AttestationCommand,
}

#[derive(Debug, clap::Subcommand)]
pub enum AttestationCommand {
    #[command(about = "List attestations that are waiting to be written")]
    Pending,
    #[command(
        about = "Write pending attestations to your PDS",
        long_about = "Write pending attestations to your PDS.\n\nAn attestation is a record on your PDS that vouches for a write you made on a knot. When tangled can't write one, `--on-attest-failure defer` keeps the write on the knot and queues the attestation here, so you can retry later."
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
    #[command(about = "Show the repository", alias = "show")]
    View(RepoViewArgs),
    #[command(
        about = "Choose which remote tangled uses in this checkout",
        long_about = "Choose which remote tangled uses in this checkout.\n\ntangled stores the choice as remote.<name>.tangled-resolved in the git config. Without a remote name, it lists the remotes you can choose from."
    )]
    SetDefault(SetDefaultArgs),
    #[command(
        about = "Edit the description, website, spindle or topics of the repository",
        long_about = "Edit the description, website, spindle or topics of the repository.\n\nOnly the owner can edit them. tangled reads the manifest from the knot, applies the changes, and writes it back."
    )]
    Edit(RepoEditArgs),
    #[command(
        about = "Create a repository on a knot",
        long_about = "Create a repository on a knot.\n\nThe knot creates the repository and its DID, then tangled declares it on your PDS. If the declaration fails, tangled deletes the repository from the knot again.",
        alias = "new"
    )]
    Create(RepoCreateArgs),
    #[command(
        about = "Delete the repository",
        long_about = "Delete the repository.\n\nOnly the owner can delete it. tangled deletes the declaration from your PDS, then the repository from its knot. If the knot fails, retry later with `tangled repo delete -R DID`.",
        visible_alias = "rm"
    )]
    Delete(RepoDeleteArgs),
    #[command(
        about = "Work with the collaborators of the repository",
        long_about = "Work with the collaborators of the repository.\n\nA collaborator can push to the repository, and maintain its issues, pull requests and CI secrets. The repository's knot stores the collaborators. Adding and removing require logging in as the owner; listing doesn't require logging in.\n\nExamples:\n\n    tangled repo collaborator add bob.tngl.sh\n\n    tangled repo collaborator list\n\n    # Remove by handle or by DID\n    tangled repo collaborator remove bob.tngl.sh\n    tangled repo collaborator remove did:plc:z72i7hdynmk6r22z27h6tvur",
        visible_alias = "collab",
        alias = "collaborators"
    )]
    Collaborator(CollaboratorArgs),
}

#[derive(Debug, clap::Args)]
pub struct CollaboratorArgs {
    #[command(subcommand)]
    pub command: CollaboratorCommand,
}

#[derive(Debug, clap::Subcommand)]
pub enum CollaboratorCommand {
    #[command(
        about = "List collaborators, newest first",
        long_about = "List collaborators, newest first.\n\nThe owner of the repository is not listed.",
        visible_alias = "ls"
    )]
    List(ListArgs),
    #[command(
        about = "Add a collaborator",
        long_about = "Add a collaborator.\n\nThe collaborator can push to the repository as soon as the knot writes the record.",
        aliases = ["create", "new"]
    )]
    Add(CollaboratorAddArgs),
    #[command(
        about = "Remove a collaborator",
        long_about = "Remove a collaborator.\n\nThe account can't push to the repository any more. Its issues, pull requests and comments stay.",
        visible_alias = "rm",
        alias = "delete"
    )]
    Remove(CollaboratorRemoveArgs),
}

#[derive(Debug, clap::Args)]
pub struct CollaboratorAddArgs {
    #[arg(value_name = "USER", help = "Account to add: a handle or a DID")]
    pub user: String,
    #[command(flatten)]
    pub write: WriteArgs,
}

#[derive(Debug, clap::Args)]
pub struct CollaboratorRemoveArgs {
    #[arg(
        value_name = "USER",
        help = "Collaborator to remove: a handle or a DID"
    )]
    pub user: String,
    #[command(flatten)]
    pub write: WriteArgs,
}

#[derive(Debug, clap::Args)]
pub struct RepoCreateArgs {
    #[arg(value_name = "NAME", help = "Name of the repository")]
    pub name: String,
    #[arg(long, value_name = "HOST", help = "Knot to host the repository")]
    pub knot: String,
    #[arg(short, long, help = "Description, or - to read it from stdin")]
    pub description: Option<crate::stdin::Body>,
    #[arg(long, value_name = "URL", help = "Website URL")]
    pub website: Option<String>,
    #[arg(long, value_name = "DID|URL", help = "Spindle: a did:web or a URL")]
    pub spindle: Option<String>,
    #[arg(long = "topic", value_name = "TOPIC", help = "Topic (can be repeated)")]
    pub topics: Vec<String>,
    #[arg(
        long,
        value_name = "BRANCH",
        help = "Default branch [default: chosen by the knot]"
    )]
    pub default_branch: Option<String>,
    #[arg(
        long,
        value_enum,
        value_name = "VISIBILITY",
        default_value = "public",
        help = "Who can access the repository"
    )]
    pub visibility: VisibilityArg,
    #[command(flatten)]
    pub write: WriteArgs,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub enum VisibilityArg {
    #[value(help = "Any account, and anyone without an account")]
    Public,
    #[value(help = "The owner and the collaborators of the repository")]
    Private,
}

impl From<VisibilityArg> for tangled::models::repos::Visibility {
    fn from(visibility: VisibilityArg) -> Self {
        match visibility {
            VisibilityArg::Public => Self::Public,
            VisibilityArg::Private => Self::Private,
        }
    }
}

#[derive(Debug, clap::Args)]
pub struct RepoDeleteArgs {
    #[arg(long, help = "Don't ask to confirm the name of the repository")]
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
        help = "New description, or - to read it from stdin"
    )]
    pub description: Option<crate::stdin::Body>,
    #[arg(long, help = "Remove the description")]
    pub no_description: bool,
    #[arg(
        long,
        value_name = "URL",
        conflicts_with = "no_website",
        help = "New website URL"
    )]
    pub website: Option<String>,
    #[arg(long, help = "Remove the website")]
    pub no_website: bool,
    #[arg(
        long,
        value_name = "DID|URL",
        conflicts_with = "no_spindle",
        help = "New spindle: a did:web or a URL"
    )]
    pub spindle: Option<String>,
    #[arg(long, help = "Remove the spindle")]
    pub no_spindle: bool,
    #[arg(
        long = "topic",
        value_name = "TOPIC",
        conflicts_with_all = ["add_topics", "remove_topics", "no_topics"],
        help = "Replace the topics (can be repeated)"
    )]
    pub topics: Vec<String>,
    #[arg(
        long = "add-topic",
        value_name = "TOPIC",
        help = "Add a topic (can be repeated)"
    )]
    pub add_topics: Vec<String>,
    #[arg(
        long = "remove-topic",
        value_name = "TOPIC",
        help = "Remove a topic (can be repeated)"
    )]
    pub remove_topics: Vec<String>,
    #[arg(
        long,
        conflicts_with_all = ["add_topics", "remove_topics"],
        help = "Remove all topics"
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
        help = FORMAT_HELP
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
pub struct PipelineArgs {
    #[command(subcommand)]
    pub command: PipelineCommand,
}

#[derive(Debug, clap::Subcommand)]
pub enum PipelineCommand {
    #[command(about = "List pipelines, newest first", visible_alias = "ls")]
    List(PipelineListArgs),
    #[command(
        about = "Show a pipeline and the status of its workflows",
        alias = "show"
    )]
    View(PipelineViewArgs),
    #[command(
        about = "Stream a pipeline's logs until its workflows finish",
        long_about = "Stream a pipeline's logs until its workflows finish.\n\nThe spindle sends every line from the start, then follows the workflows while they run. With more than one workflow, each line is prefixed with the name of its workflow."
    )]
    Logs(PipelineLogsArgs),
    #[command(
        about = "Show the latest pipeline on a branch",
        long_about = "Show the latest pipeline on a branch.\n\nThe branch is the default branch of the repository unless --branch is given. The pipeline is the newest one that ran on the commit at the tip of the branch."
    )]
    Status(PipelineStatusArgs),
    #[command(
        about = "Start the manual workflows on a commit",
        long_about = "Start the manual workflows on a commit.\n\nOnly workflows with the manual trigger can be started. tangled prints the ID of each pipeline that the spindle starts.\n\nWithout --ref, the ref is the branch or tag that REV names, or else the branch or tag of the repository whose tip is the commit, preferring the default branch."
    )]
    Trigger(PipelineTriggerArgs),
    #[command(about = "Cancel a pipeline, or some of its workflows")]
    Cancel(PipelineCancelArgs),
    #[command(about = "Approve a pipeline whose workflows are waiting for approval")]
    Approve(PipelineApproveArgs),
    #[command(
        about = "Run a pipeline again, or some of its workflows",
        long_about = "Run a pipeline again, or some of its workflows.\n\nThe spindle starts a new pipeline and leaves the original one as it was. tangled prints the ID of the new pipeline.",
        visible_alias = "rerun"
    )]
    Retry(PipelineRetryArgs),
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
        help = "Only pipelines for this commit: a hash, branch or HEAD, resolved in this checkout (can be repeated)"
    )]
    pub commit: Vec<String>,
    #[arg(
        short,
        long,
        value_enum,
        value_delimiter = ',',
        help = "Only pipelines started by these events (can be repeated or comma-separated)"
    )]
    pub trigger: Vec<TriggerArg>,
    #[arg(
        short = 'L',
        long,
        default_value_t = 30,
        value_parser = clap::value_parser!(u16).range(1..=1000),
        help = "Limit the number of pipelines, up to 1000"
    )]
    pub limit: u16,
    #[arg(
        short = 'F',
        long,
        value_name = "FORMAT",
        help = FORMAT_HELP
    )]
    pub format: Option<String>,
}

#[derive(Debug, clap::Args)]
pub struct PipelineViewArgs {
    #[arg(
        value_name = "ID",
        help = "Pipeline ID, as shown by `tangled pipeline list`"
    )]
    pub id: String,
    #[arg(
        short = 'F',
        long,
        value_name = "FORMAT",
        help = FORMAT_HELP
    )]
    pub format: Option<String>,
    #[arg(short, long, help = "Open it in the browser instead of printing it")]
    pub web: bool,
}

#[derive(Debug, clap::Args)]
pub struct PipelineLogsArgs {
    #[arg(
        value_name = "ID",
        help = "Pipeline ID, as shown by `tangled pipeline list`"
    )]
    pub id: String,
    #[arg(
        short,
        long,
        value_name = "NAME",
        help = "Only this workflow, such as build.yml (can be repeated)"
    )]
    pub workflow: Vec<String>,
    #[arg(long, help = "Print each log frame as a line of JSON")]
    pub json: bool,
    #[arg(long, help = "Exit with status 1 if any workflow didn't succeed")]
    pub exit_status: bool,
}

#[derive(Debug, clap::Args)]
pub struct PipelineStatusArgs {
    #[arg(short, long, help = "Branch to show, instead of the default branch")]
    pub branch: Option<String>,
    #[arg(long, help = "Exit with status 1 if the pipeline didn't succeed")]
    pub exit_status: bool,
    #[arg(
        short = 'F',
        long,
        value_name = "FORMAT",
        help = FORMAT_HELP
    )]
    pub format: Option<String>,
}

#[derive(Debug, clap::Args)]
pub struct PipelineTriggerArgs {
    #[arg(
        value_name = "REV",
        default_value = "HEAD",
        help = "Commit to run on: a hash, branch, tag or HEAD"
    )]
    pub rev: String,
    #[arg(
        short,
        long = "ref",
        value_name = "REF",
        help = "Ref the commit came from, such as main or refs/tags/v1"
    )]
    pub git_ref: Option<String>,
    #[arg(
        short,
        long,
        value_name = "NAME",
        help = "Only this workflow, such as deploy.yml (can be repeated)"
    )]
    pub workflow: Vec<String>,
    #[arg(
        short,
        long,
        value_name = "KEY=VALUE",
        value_parser = parse_input,
        help = "Input for the workflows, given to them as TANGLED_INPUT_<KEY> (can be repeated)"
    )]
    pub input: Vec<(String, String)>,
}

fn parse_input(input: &str) -> Result<(String, String), String> {
    match input.split_once('=') {
        Some((key, value)) if !key.is_empty() => Ok((key.to_owned(), value.to_owned())),
        _ => Err(format!("`{input}` is not KEY=VALUE")),
    }
}

#[derive(Debug, clap::Args)]
pub struct PipelineCancelArgs {
    #[arg(
        value_name = "ID",
        help = "Pipeline ID, as shown by `tangled pipeline list`"
    )]
    pub id: String,
    #[arg(
        short,
        long,
        value_name = "NAME",
        help = "Only this workflow, such as build.yml (can be repeated)"
    )]
    pub workflow: Vec<String>,
}

#[derive(Debug, clap::Args)]
pub struct PipelineApproveArgs {
    #[arg(
        value_name = "ID",
        help = "Pipeline ID, as shown by `tangled pipeline list`"
    )]
    pub id: String,
}

#[derive(Debug, clap::Args)]
pub struct PipelineRetryArgs {
    #[arg(
        value_name = "ID",
        help = "Pipeline ID, as shown by `tangled pipeline list`"
    )]
    pub id: String,
    #[arg(
        short,
        long,
        value_name = "NAME",
        help = "Only this workflow, such as build.yml (can be repeated)"
    )]
    pub workflow: Vec<String>,
    #[arg(
        long,
        conflicts_with = "workflow",
        help = "Only the workflows that failed, timed out or were cancelled"
    )]
    pub failed: bool,
}

#[derive(Debug, clap::Args)]
pub struct SecretArgs {
    #[command(subcommand)]
    pub command: SecretCommand,
}

#[derive(Debug, clap::Subcommand)]
pub enum SecretCommand {
    #[command(about = "List secret keys, never their values", visible_alias = "ls")]
    List(SecretListArgs),
    #[command(
        about = "Add a secret",
        long_about = "Add a secret.\n\ntangled reads the value from --value, or else from stdin. On a terminal, it prompts for the value without echoing it. From a pipe, it strips one trailing newline, so `echo token | tangled secret add KEY` stores `token`.\n\nSecrets can't be changed. To give one a new value, delete it and add it again.",
        aliases = ["create", "new"]
    )]
    Add(SecretAddArgs),
    #[command(about = "Delete a secret", visible_alias = "rm")]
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
        Err("use up to 50 letters, digits or `_`, not starting with a digit".to_owned())
    }
}

#[derive(Debug, clap::Args)]
pub struct ArtifactArgs {
    #[command(subcommand)]
    pub command: ArtifactCommand,
}

#[derive(Debug, clap::Subcommand)]
pub enum ArtifactCommand {
    #[command(
        about = "List artifacts, of the repository or of one tag",
        visible_alias = "ls"
    )]
    List(ArtifactListArgs),
    #[command(
        about = "Upload files and attach them to a tag",
        long_about = "Upload files and attach them to a tag.\n\nFor each file, tangled uploads it to the knot, then writes an artifact record that points at the tag's commit. If a file fails, tangled stops, and the files before it stay attached."
    )]
    Upload(ArtifactUploadArgs),
    #[command(
        about = "Delete an artifact",
        long_about = "Delete an artifact by its ID, or by its name on a tag.\n\nWithout --tag, ARTIFACT is the artifact's ID, as shown by `tangled artifact list`, or its AT URI. With --tag, ARTIFACT is the file name on that tag.",
        visible_alias = "rm"
    )]
    Delete(ArtifactDeleteArgs),
}

#[derive(Debug, clap::Args)]
pub struct ArtifactListArgs {
    #[arg(long, value_name = "TAG", help = "Only artifacts of this tag")]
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
        help = "Files to upload; each becomes an artifact"
    )]
    pub files: Vec<std::path::PathBuf>,
    #[arg(
        long,
        value_name = "NAME",
        help = "Name of the artifact, if not the file name (only with a single file)"
    )]
    pub name: Option<String>,
    #[command(flatten)]
    pub write: WriteArgs,
}

#[derive(Debug, clap::Args)]
pub struct ArtifactDeleteArgs {
    #[arg(
        value_name = "ARTIFACT",
        help = "ID or AT URI of the artifact; with --tag, its name on that tag"
    )]
    pub artifact: String,
    #[arg(
        long,
        value_name = "TAG",
        help = "Look the artifact up by its name on this tag"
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
        help = FORMAT_HELP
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
        help = "Value of the secret; other programs on this machine can see command arguments, so prefer stdin"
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
        help = "Query parameter for GET, or JSON field for POST (can be repeated)"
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
    #[command(about = "List config options as NAME = VALUE", visible_alias = "ls")]
    List(ConfigListArgs),
    #[command(about = "Print the value of a config option")]
    Get(ConfigGetArgs),
    #[command(about = "Print the path to the user config file")]
    Path,
    #[command(about = "Describe the template types, functions and methods")]
    Templates,
}

#[derive(Debug, clap::Args)]
pub struct ConfigListArgs {
    #[arg(
        value_name = "NAME",
        help = "Only options under this name, such as ui or formats.default"
    )]
    pub name: Option<String>,
    #[arg(long, help = "Include the built-in defaults")]
    pub include_defaults: bool,
    #[arg(long, help = "Show where each option was set")]
    pub show_origin: bool,
}

#[derive(Debug, clap::Args)]
pub struct ConfigGetArgs {
    #[arg(
        value_name = "NAME",
        help = "Name of the option, such as ui.color or formats.default.ticket_list"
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
    fn nouns_are_singular_and_take_shorthands() {
        for group in ["pull", "pr", "pulls", "prs"] {
            assert!(parses(&[group, "ls"]));
            assert!(parses(&[group, "rm", "17"]));
        }
        for group in ["issue", "issues"] {
            assert!(parses(&[group, "new", "-t", "x"]));
            assert!(parses(&[group, "show", "42"]));
        }
        for group in ["pipeline", "pipelines"] {
            assert!(parses(&[group, "ls"]));
        }
        for group in ["secret", "secrets"] {
            assert!(parses(&[group, "add", "KEY"]));
        }
        for group in ["attestation", "attest"] {
            assert!(parses(&[group, "pending"]));
        }
        assert!(parses(&["comment", "rm", "3mzakfuhe2222"]));
        assert!(parses(&["reaction", "rm", "3mzakfuhe2222"]));
        assert!(parses(&["artifact", "rm", "3mzakfuhe2222"]));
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
