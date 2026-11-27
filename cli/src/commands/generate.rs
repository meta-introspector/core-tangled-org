use anyhow::Context as _;
use clap::CommandFactory as _;

use crate::cli::{Cli, GenerateArgs, GenerateTarget};

pub fn run(args: &GenerateArgs) -> anyhow::Result<()> {
    match &args.target {
        GenerateTarget::Man { dir } => {
            std::fs::create_dir_all(dir)?;
            clap_mangen::generate_to(Cli::command(), dir)
                .with_context(|| format!("writing man pages to {}", dir.display()))
        }
        GenerateTarget::Completions { shell, dir } => {
            std::fs::create_dir_all(dir)?;
            clap_complete::generate_to(*shell, &mut Cli::command(), "tangled", dir)
                .map(|_| ())
                .with_context(|| format!("writing completions to {}", dir.display()))
        }
        GenerateTarget::Markdown { file } => {
            std::fs::write(file, clap_markdown::help_markdown::<Cli>())
                .with_context(|| format!("writing {}", file.display()))
        }
    }
}
