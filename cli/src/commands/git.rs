use std::io::{self, Write as _};
use std::path::PathBuf;
use std::process::Command;
use std::time::Duration;

use crate::cli::{CredentialArgs, CredentialOperation, Global};
use crate::context::Context;
use crate::git_credential::{Knot, Reply, Request};
use crate::session;

const TOKEN_LIFETIME: Duration = Duration::from_secs(240);

#[derive(Debug, thiserror::Error)]
pub enum CredentialError {
    #[error("{0:#}")]
    Session(anyhow::Error),
    #[error("this session cannot mint push tokens for {knot}; run `tangled auth login` again")]
    Refused {
        knot: Knot,
        #[source]
        source: tangled::Error,
    },
    #[error("the PDS gave no push token for {knot}")]
    Mint {
        knot: Knot,
        #[source]
        source: tangled::Error,
    },
}

pub async fn credential(
    context: &Context,
    global: &Global,
    args: CredentialArgs,
) -> anyhow::Result<()> {
    let mut stdin = io::stdin().lock();
    if args.operation != CredentialOperation::Get {
        io::copy(&mut stdin, &mut io::sink())?;
        return Ok(());
    }
    let reply = match Request::parse(stdin)?.knot() {
        None => Reply::Silent,
        Some(knot) => match push_token(context, global, &knot).await {
            Ok(reply) => reply,
            Err(error) => {
                context.ui.error(&error.into());
                Reply::Quit
            }
        },
    };
    reply.write(io::stdout().lock())?;
    Ok(())
}

async fn push_token(
    context: &Context,
    global: &Global,
    knot: &Knot,
) -> Result<Reply, CredentialError> {
    let _lock = session::lock().map_err(CredentialError::Session)?;
    let opened = session::open(context, global)
        .await
        .map_err(CredentialError::Session)?;
    opened
        .client
        .current()
        .push_token(knot.host())
        .expires_in(TOKEN_LIFETIME)
        .send()
        .await
        .map_err(|source| {
            let knot = knot.clone();
            if is_refusal(&source) {
                CredentialError::Refused { knot, source }
            } else {
                CredentialError::Mint { knot, source }
            }
        })
        .map(Reply::Credential)
}

fn is_refusal(error: &tangled::Error) -> bool {
    matches!(error, tangled::Error::Auth { .. })
        || matches!(
            error.status(),
            Some(http::StatusCode::UNAUTHORIZED | http::StatusCode::FORBIDDEN)
        )
}

#[derive(Debug, thiserror::Error)]
pub enum RepoConfigError {
    #[error("this directory is not in a git or jj repository")]
    NoRepository,
    #[error("running {program}")]
    Spawn {
        program: &'static str,
        #[source]
        source: io::Error,
    },
    #[error("`git config {key}` failed: {stderr}")]
    Config { key: String, stderr: String },
}

pub struct RepoConfig {
    git_dir: PathBuf,
}

impl RepoConfig {
    pub fn find() -> Result<Self, RepoConfigError> {
        [
            ("git", &["rev-parse", "--absolute-git-dir"][..]),
            ("jj", &["git", "root"][..]),
        ]
        .into_iter()
        .find_map(|(program, args)| {
            let output = Command::new(program).args(args).output().ok()?;
            let dir = String::from_utf8(output.stdout).ok()?;
            let dir = dir.trim();
            (output.status.success() && !dir.is_empty()).then(|| PathBuf::from(dir))
        })
        .map(|git_dir| Self { git_dir })
        .ok_or(RepoConfigError::NoRepository)
    }

    fn git(&self, key: &str, args: &[&str]) -> Result<Option<String>, RepoConfigError> {
        let output = Command::new("git")
            .arg("--git-dir")
            .arg(&self.git_dir)
            .args(["config", "--local"])
            .args(args)
            .output()
            .map_err(|source| RepoConfigError::Spawn {
                program: "git",
                source,
            })?;
        match output.status.code() {
            Some(0) => Ok(Some(String::from_utf8_lossy(&output.stdout).into_owned())),
            Some(1) if output.stderr.is_empty() => Ok(None),
            _ => Err(RepoConfigError::Config {
                key: key.to_owned(),
                stderr: String::from_utf8_lossy(&output.stderr).trim().to_owned(),
            }),
        }
    }

    pub fn set_helper(&self, knot: &Knot, helper: &str) -> Result<(), RepoConfigError> {
        let key = helper_key(knot);
        self.git(&key, &["--replace-all", &key, ""])?;
        self.git(&key, &["--add", &key, helper])?;
        Ok(())
    }

    pub fn helper(&self, knot: &Knot) -> Result<Option<String>, RepoConfigError> {
        let key = helper_key(knot);
        Ok(self
            .git(&key, &["--get-all", &key])?
            .and_then(|all| all.lines().last().map(str::to_owned))
            .filter(|helper| !helper.is_empty()))
    }
}

fn helper_key(knot: &Knot) -> String {
    format!("credential.{}.helper", knot.url())
}

pub fn helper_command() -> io::Result<String> {
    let running = std::env::current_exe()?;
    let canonical = running.canonicalize()?;
    let name = running
        .file_name()
        .ok_or_else(|| io::Error::other(format!("{} has no file name", running.display())))?;
    let program = std::env::var_os("PATH")
        .map(|path| std::env::split_paths(&path).collect::<Vec<_>>())
        .unwrap_or_default()
        .into_iter()
        .map(|dir| dir.join(name))
        .find(|candidate| candidate.canonicalize().ok().as_ref() == Some(&canonical))
        .unwrap_or(running);
    Ok(format!(
        "!{} git credential",
        shell_words::quote(&program.to_string_lossy())
    ))
}

pub fn is_ours(helper: &str) -> bool {
    helper.starts_with('!') && helper.ends_with(" git credential")
}

pub async fn setup(context: Context) -> anyhow::Result<()> {
    let context = context.with_repo().await?;
    let target = context.repo()?;
    let knot = Knot::new(target.repo.knot()?);
    let config = RepoConfig::find()?;
    config.set_helper(&knot, &helper_command()?)?;
    writeln!(
        context.ui.stdout(),
        "git now asks tangled for push credentials to {knot} in this repository"
    )?;
    Ok(())
}
