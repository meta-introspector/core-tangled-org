pub mod cob2;
mod driver;
pub mod legacy_1_20;

use std::path::PathBuf;

use knot_types::RepoDid;

pub use driver::startup;

pub type Failure = Box<dyn std::error::Error + Send + Sync>;

pub struct Target {
    pub did: RepoDid,
    pub git_dir: PathBuf,
}
