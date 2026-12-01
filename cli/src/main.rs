mod attach;
mod cli;
mod commands;
mod config;
mod context;
mod detect;
mod git_credential;
mod secrets;
mod session;
mod stdin;
mod store;
mod transport;
mod ui;

use std::io::Write as _;
use std::process::ExitCode;
use std::sync::Arc;

use clap::CommandFactory as _;

#[tokio::main]
async fn main() -> ExitCode {
    let mut cli = parse();
    let loaded = config::Settings::load(&cli.global).map(|settings| {
        secrets::Storage::prefer(settings.config.auth.storage);
        cli.global.settings = settings;
    });
    let ui = Arc::new(ui::Ui::new(&cli.global));
    let result = match loaded {
        Ok(()) => commands::run(cli, Arc::clone(&ui)).await,
        Err(error) => Err(error),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) if ui::is_broken_pipe(&error) => ExitCode::SUCCESS,
        Err(error) => {
            ui.error(&error);
            if error
                .chain()
                .any(|cause| cause.is::<tokio::time::error::Elapsed>())
            {
                ExitCode::from(8)
            } else {
                ExitCode::FAILURE
            }
        }
    }
}

fn command() -> clap::Command {
    fn relax(command: clap::Command) -> clap::Command {
        command.arg_required_else_help(false).mut_subcommands(relax)
    }
    relax(cli::Cli::command())
}

fn parse() -> cli::Cli {
    let mut command = command();
    let error = match command.try_get_matches_from_mut(std::env::args_os()) {
        Ok(matches) => match <cli::Cli as clap::FromArgMatches>::from_arg_matches(&matches) {
            Ok(cli) => return cli,
            Err(error) => error.format(&mut command),
        },
        Err(error) => error,
    };
    if !matches!(
        error.kind(),
        clap::error::ErrorKind::MissingRequiredArgument | clap::error::ErrorKind::MissingSubcommand
    ) {
        error.exit()
    }
    let mut target = &command;
    let mut path = vec![
        std::ffi::OsString::from(command.get_name()),
        "--help".into(),
    ];
    for arg in std::env::args_os().skip(1) {
        if let Some(sub) = arg.to_str().and_then(|name| target.find_subcommand(name)) {
            path.insert(path.len() - 1, sub.get_name().into());
            target = sub;
        }
    }
    let help = match command.try_get_matches_from_mut(path) {
        Err(help) => help.render().ansi().to_string(),
        Ok(_) => String::new(),
    };
    let rendered = error.render().ansi().to_string();
    let mut message = rendered.split("\n\n").next().unwrap_or(&rendered);
    if error.kind() == clap::error::ErrorKind::MissingSubcommand {
        message = message.lines().next().unwrap_or(message);
    }
    let _ = writeln!(
        anstream::stderr().lock(),
        "{message}\n\n{}",
        help.trim_end()
    );
    std::process::exit(2)
}

#[cfg(test)]
mod tests {
    use clap::CommandFactory as _;

    #[test]
    fn cli_is_well_formed() {
        crate::cli::Cli::command().debug_assert();
        crate::command().debug_assert();
    }
}
