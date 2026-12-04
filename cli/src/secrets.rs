use std::collections::BTreeMap;

use crate::store::{lock_state, read_json, state_dir, write_atomic};

const SECRETS: &str = "secrets.json";
const SECRETS_LOCK: &str = "secrets.lock";

pub fn get(key: &str) -> anyhow::Result<Option<secrecy::SecretString>> {
    let _lock = lock_state(SECRETS_LOCK)?;
    Ok(read_file()?.remove(key).map(secrecy::SecretString::from))
}

pub fn set(key: &str, value: &str) -> anyhow::Result<()> {
    let _lock = lock_state(SECRETS_LOCK)?;
    let mut all = read_file()?;
    all.insert(key.to_owned(), value.to_owned());
    write_file(&all)
}

pub fn delete(key: &str) -> anyhow::Result<()> {
    let _lock = lock_state(SECRETS_LOCK)?;
    let mut all = read_file()?;
    if all.remove(key).is_some() {
        write_file(&all)?;
    }
    Ok(())
}

fn read_file() -> anyhow::Result<BTreeMap<String, String>> {
    Ok(read_json(&state_dir()?.join(SECRETS))?.unwrap_or_default())
}

fn write_file(all: &BTreeMap<String, String>) -> anyhow::Result<()> {
    write_private(&state_dir()?, SECRETS, &serde_json::to_vec_pretty(all)?)
}

fn write_private(dir: &std::path::Path, name: &str, bytes: &[u8]) -> anyhow::Result<()> {
    write_atomic(dir, name, bytes)?;
    #[cfg(unix)]
    {
        use anyhow::Context as _;
        use std::os::unix::fs::PermissionsExt as _;
        let path = dir.join(name);
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))
            .with_context(|| format!("restricting {}", path.display()))?;
    }
    Ok(())
}

#[cfg(all(test, unix))]
mod tests {
    use std::os::unix::fs::PermissionsExt as _;

    #[test]
    fn secrets_are_private_to_the_user() {
        let dir = tempfile::tempdir().unwrap();
        super::write_private(dir.path(), "secrets.json", b"{}").unwrap();
        let mode = std::fs::metadata(dir.path().join("secrets.json"))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600);
    }
}
