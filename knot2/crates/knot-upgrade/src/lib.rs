pub mod cob2;
mod driver;
pub mod legacy_1_20;

use std::path::{Path, PathBuf};

use knot_types::{RepoDid, UnixMicros};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

pub use driver::{Summary, startup, warm_up};

pub type Failure = Box<dyn std::error::Error + Send + Sync>;

pub trait Migration: Send + Sync + 'static {
    const NAME: &'static str;
    type State: Serialize + DeserializeOwned + Default + Send;

    fn warm(&self, target: &Target, state: &mut Self::State) -> Result<Outcome, Failure>;
    fn cut_over(&self, target: &Target, state: &mut Self::State) -> Result<UnixMicros, Failure>;
    fn floor(&self, target: &Target) -> Result<UnixMicros, Failure>;
}

pub struct Target {
    pub did: RepoDid,
    pub git_dir: PathBuf,
}

pub enum Outcome {
    Unchanged,
    Warm,
    Retry,
    Mismatch(String),
}

#[derive(Serialize, Deserialize, Default)]
pub struct Sidecar<S> {
    #[serde(default)]
    pub cut_over: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(default)]
    pub state: S,
}

impl<S: Serialize + DeserializeOwned + Default> Sidecar<S> {
    pub fn path<M: Migration>(git_dir: &Path) -> PathBuf {
        git_dir.join(format!("tangled.migrate.{}.json", M::NAME))
    }

    pub fn read(path: &Path) -> Option<Result<Self, serde_json::Error>> {
        std::fs::read(path)
            .ok()
            .map(|bytes| serde_json::from_slice(&bytes))
    }

    fn load(path: &Path, did: &RepoDid) -> Self {
        match Self::read(path) {
            Some(Ok(sidecar)) => sidecar,
            Some(Err(error)) => {
                tracing::warn!(repo = %did, %error, "the migration sidecar didn't decode, so the repo starts over");
                Self::default()
            }
            None => Self::default(),
        }
    }

    fn write(&self, path: &Path) -> std::io::Result<()> {
        let dir = path.parent().unwrap_or(Path::new("."));
        let staged = tempfile::Builder::new()
            .prefix(".tangled.migrate.")
            .tempfile_in(dir)?;
        std::fs::write(staged.path(), serde_json::to_vec(self)?)?;
        staged.persist(path).map_err(|error| error.error)?;
        Ok(())
    }
}
