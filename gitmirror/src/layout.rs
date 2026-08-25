use std::path::PathBuf;

use jacquard_common::types::did::Did;
use tracing::error;

use crate::git::TempRepository;

#[derive(Debug, Clone)]
pub(crate) struct Layout {
    scan_path: PathBuf,
}

impl Layout {
    pub fn new(scan_path: PathBuf) -> Self {
        Self { scan_path }
    }

    pub fn repo_path(&self, repo: &Did) -> PathBuf {
        self.scan_path.join(repo.to_lowercase().as_str())
    }

    pub fn open_scratch(&self, dids: &[&Did]) -> anyhow::Result<Option<TempRepository>> {
        let mut seen: Vec<&Did> = Vec::new();
        let mut object_dirs = Vec::new();
        for &did in dids {
            if seen.contains(&did) {
                continue;
            }
            seen.push(did);
            let object_dir = match std::fs::canonicalize(self.repo_path(did).join("objects")) {
                Ok(path) => path,
                Err(err) => {
                    error!(error = %err, "repo not found");
                    return Ok(None);
                },
            };
            object_dirs.push(object_dir);
        }
        if object_dirs.is_empty() {
            return Err(anyhow::anyhow!(
                "open_scratch requires at least one repo".to_owned(),
            ));
        }
        let scratch = tempfile::tempdir()?;
        gix::init_bare(scratch.path())?;

        let info_dir = scratch.path().join("objects").join("info");
        std::fs::create_dir_all(&info_dir)?;
        let alternates = object_dirs
            .iter()
            .map(|p| p.display().to_string())
            .collect::<Vec<_>>()
            .join("\n");
        std::fs::write(info_dir.join("alternates"), format!("{alternates}\n"))?;

        Ok(Some(TempRepository::open(scratch)?))
    }
}
