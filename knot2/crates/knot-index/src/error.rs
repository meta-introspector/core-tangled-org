use knot_cob::CobError;
use knot_git::GitError;

#[derive(Debug, thiserror::Error)]
pub enum IndexError {
    #[error(transparent)]
    Cob(#[from] CobError),
    #[error("chain: {0}")]
    Chain(String),
    #[error(transparent)]
    Git(#[from] GitError),
    #[error("the repo directories wouldn't list: {0}")]
    Listing(std::io::Error),
}

impl From<knot_cob2::Error> for IndexError {
    fn from(error: knot_cob2::Error) -> Self {
        Self::Chain(error.to_string())
    }
}
