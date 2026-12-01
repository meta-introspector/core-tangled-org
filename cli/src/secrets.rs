use std::collections::BTreeMap;
use std::io::Write as _;
use std::sync::{Arc, OnceLock};

use anyhow::{Context as _, anyhow};

use crate::store::{lock_state, read_json, state_dir, write_atomic};

const KEYRING_SERVICE: &str = "tangled";
const SECRETS: &str = "secrets.json";
const SECRETS_LOCK: &str = "secrets.lock";

static PREFERENCE: OnceLock<crate::config::StorageChoice> = OnceLock::new();

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Storage {
    Keyring,
    File,
}

impl Storage {
    pub fn forced() -> Option<Self> {
        match PREFERENCE.get().copied().unwrap_or_default() {
            crate::config::StorageChoice::Auto => None,
            crate::config::StorageChoice::Keyring => Some(Self::Keyring),
            crate::config::StorageChoice::File => Some(Self::File),
        }
    }

    pub fn prefer(choice: crate::config::StorageChoice) {
        let _ = PREFERENCE.set(choice);
    }

    pub fn choose(insecure: bool, ui: &crate::ui::Ui) -> anyhow::Result<Self> {
        if let Some(forced) = Self::forced() {
            return Ok(forced);
        }
        if insecure {
            return Ok(Self::File);
        }
        match keyring_ready() {
            Ok(()) => Ok(Self::Keyring),
            Err(error) => {
                writeln!(
                    ui.warning(),
                    "{error:#}; tangled keeps the session in a file instead"
                )?;
                Ok(Self::File)
            }
        }
    }

    pub fn get(self, key: &str) -> anyhow::Result<Option<secrecy::SecretString>> {
        match self {
            Self::Keyring => match off_runtime(|| Ok(entry(key)?.get_password()))? {
                Ok(secret) => Ok(Some(secrecy::SecretString::from(secret))),
                Err(keyring_core::Error::NoEntry) => Ok(None),
                Err(error) => Err(error).context("reading from the system keyring"),
            },
            Self::File => {
                let _lock = file_lock()?;
                Ok(read_file()?.remove(key).map(secrecy::SecretString::from))
            }
        }
    }

    pub fn set(self, key: &str, value: &str) -> anyhow::Result<()> {
        match self {
            Self::Keyring => off_runtime(|| Ok(entry(key)?.set_password(value)))?
                .context("writing to the system keyring"),
            Self::File => {
                let _lock = file_lock()?;
                let mut all = read_file()?;
                all.insert(key.to_owned(), value.to_owned());
                write_file(&all)
            }
        }
    }

    pub fn delete(self, key: &str) -> anyhow::Result<()> {
        match self {
            Self::Keyring => match off_runtime(|| Ok(entry(key)?.delete_credential()))? {
                Ok(()) | Err(keyring_core::Error::NoEntry) => Ok(()),
                Err(error) => Err(error).context("removing from the system keyring"),
            },
            Self::File => {
                let _lock = file_lock()?;
                let mut all = read_file()?;
                if all.remove(key).is_some() {
                    write_file(&all)?;
                }
                Ok(())
            }
        }
    }
}

fn platform_store() -> anyhow::Result<Arc<keyring_core::CredentialStore>, keyring_core::Error> {
    #[cfg(target_os = "macos")]
    let store: Arc<keyring_core::CredentialStore> =
        apple_native_keyring_store::keychain::Store::new()?;
    #[cfg(target_os = "windows")]
    let store: Arc<keyring_core::CredentialStore> = windows_native_keyring_store::Store::new()?;
    #[cfg(target_os = "linux")]
    let store: Arc<keyring_core::CredentialStore> =
        zbus_secret_service_keyring_store::Store::new()?;
    #[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
    return Err(keyring_core::Error::NoDefaultStore);
    #[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
    Ok(store)
}

fn keyring_ready() -> anyhow::Result<()> {
    static STORE: OnceLock<anyhow::Result<(), String>> = OnceLock::new();
    STORE
        .get_or_init(|| {
            std::thread::scope(|scope| scope.spawn(platform_store).join())
                .map_err(|_| keyring_core::Error::NoDefaultStore)
                .flatten()
                .map(keyring_core::set_default_store)
                .map_err(|error| error.to_string())
        })
        .clone()
        .map_err(|error| anyhow!("the system keyring is not available: {error}"))
}

fn off_runtime<T: Send>(work: impl FnOnce() -> anyhow::Result<T> + Send) -> anyhow::Result<T> {
    std::thread::scope(|scope| scope.spawn(work).join())
        .map_err(|_| anyhow!("the system keyring thread panicked"))?
}

fn entry(key: &str) -> anyhow::Result<keyring_core::Entry> {
    keyring_ready()?;
    keyring_core::Entry::new(KEYRING_SERVICE, key).context("opening the system keyring")
}

fn file_lock() -> anyhow::Result<std::fs::File> {
    lock_state(SECRETS_LOCK)
}

fn read_file() -> anyhow::Result<BTreeMap<String, String>> {
    Ok(read_json(&state_dir()?.join(SECRETS))?.unwrap_or_default())
}

fn write_file(all: &BTreeMap<String, String>) -> anyhow::Result<()> {
    write_atomic(&state_dir()?, SECRETS, &serde_json::to_vec_pretty(all)?)
}
