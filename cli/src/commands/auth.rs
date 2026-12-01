use std::io::{BufRead, IsTerminal, Write as _};

use anyhow::{Context as _, bail};

use super::git::{RepoConfig, is_ours};
use crate::cli::{AuthCommand, Global, LoginArgs};
use crate::context::Context;
use crate::git_credential::Knot;
use crate::session::{self, Method, OAuthLogin};

pub async fn run(context: Context, global: &Global, command: AuthCommand) -> anyhow::Result<()> {
    match command {
        AuthCommand::Login(args) => login(&context, global, args).await,
        AuthCommand::Status => status(&context, global).await,
        AuthCommand::Logout => logout(&context, global).await,
        AuthCommand::SetupGit => super::git::setup(context).await,
    }
}

fn read_password() -> anyhow::Result<String> {
    let stdin = std::io::stdin();
    let password = if stdin.is_terminal() {
        rpassword::prompt_password("app password: ").context("reading the password")?
    } else {
        let mut line = String::new();
        stdin
            .lock()
            .read_line(&mut line)
            .context("reading the password")?;
        line.trim_end_matches(['\n', '\r']).to_owned()
    };
    if password.is_empty() {
        bail!("no password given; pass --password, set TANGLED_PASSWORD, or pipe it in");
    }
    Ok(password)
}

async fn login(context: &Context, global: &Global, args: LoginArgs) -> anyhow::Result<()> {
    let handle = args
        .handle
        .as_deref()
        .or(args.username.as_deref())
        .context("no handle given")?;
    let account = if args.app_password {
        let password = match args.password {
            Some(password) => password,
            None => read_password()?,
        };
        let storage = crate::secrets::Storage::choose(args.insecure_storage, &context.ui)?;
        let mut login = context
            .client
            .with_session_store(session::CliStore(storage))
            .login(handle, password);
        if let Some(code) = &args.auth_factor {
            login = login.auth_factor(code);
        }
        if let Some(pds) = &args.pds {
            login = login.pds(pds);
        }
        let client = login.send().await?;
        session::save_password_login(&client, storage)?
    } else {
        session::login_oauth(
            context,
            global,
            OAuthLogin {
                handle,
                insecure_storage: args.insecure_storage,
                open_browser: !args.no_browser,
            },
        )
        .await?
    };
    writeln!(
        context.ui.stdout(),
        "logged in as {} ({}) on {}",
        account.handle,
        account.did,
        account.pds
    )?;
    Ok(())
}

async fn status(context: &Context, global: &Global) -> anyhow::Result<()> {
    let opened = session::open(context, global).await?;
    let info = opened.client.current().user().await?;
    let account = &opened.account;
    let mut out = context.ui.stdout();
    writeln!(out, "logged in as {} ({})", info.handle, info.did)?;
    writeln!(out, "pds: {}", account.pds)?;
    match &account.method {
        Method::Oauth {
            client_id, scope, ..
        } => {
            writeln!(out, "method: OAuth, client {client_id}")?;
            writeln!(
                out,
                "scopes: {} requested",
                scope.split_whitespace().count()
            )?;
        }
        Method::Password => writeln!(out, "method: app password (not scoped)")?,
    }
    writeln!(
        out,
        "storage: {}",
        match account.storage {
            crate::secrets::Storage::Keyring => "system keyring",
            crate::secrets::Storage::File => "file in the state directory",
        }
    )?;
    if opened.client.refreshed() {
        writeln!(out, "session: refreshed")?;
    }
    if info.active == Some(false) {
        writeln!(out, "account: deactivated")?;
    }
    if let Some(line) = git_status(context).await {
        writeln!(out, "git: {line}")?;
    }
    Ok(())
}

async fn git_status(context: &Context) -> Option<String> {
    let context = context.clone().with_repo().await.ok()?;
    let knot = Knot::new(context.repo().ok()?.repo.knot().ok()?);
    let helper = RepoConfig::find().ok()?.helper(&knot).ok()?;
    Some(match helper {
        Some(helper) if is_ours(&helper) => format!("pushes to {knot} over HTTPS use tangled"),
        _ => format!("run `tangled auth setup-git` to push to {knot} over HTTPS"),
    })
}

async fn logout(context: &Context, global: &Global) -> anyhow::Result<()> {
    let ui = &context.ui;
    match session::open(context, global).await {
        Ok(opened) => {
            let handle = opened.account.handle.clone();
            session::logout(opened, ui).await?;
            writeln!(ui.stdout(), "logged out of {handle}")?;
        }
        Err(error) => {
            if session::forget_without_pds()? {
                writeln!(
                    ui.warning(),
                    "the session could not be opened ({error:#}), so tangled only deleted it from this machine"
                )?;
                writeln!(ui.stdout(), "logged out")?;
            } else {
                writeln!(ui.stdout(), "not logged in")?;
            }
        }
    }
    Ok(())
}
