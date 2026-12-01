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
    cli::Cli::command().mut_subcommands(relax)
}

fn parse() -> cli::Cli {
    let mut command = command();
    command
        .try_get_matches_from_mut(std::env::args_os())
        .and_then(|matches| <cli::Cli as clap::FromArgMatches>::from_arg_matches(&matches))
        .unwrap_or_else(|error| error.format(&mut command).exit())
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
