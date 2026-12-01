mod parse;
mod select;

pub use parse::{ParseError, RemoteUrl, RepoPath, parse_remote_url};
pub use select::{
    Candidate, Hosts, PRIORITY, Remote, Resolved, Selection, candidates, parse_git_config_resolved,
    parse_git_remote_v, parse_jj_remote_list, select,
};
