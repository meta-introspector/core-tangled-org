use std::io::{IsTerminal as _, Read, Write as _};
use std::sync::atomic::{AtomicBool, Ordering};

use anyhow::Context as _;

use crate::ui::Ui;

static READ: AtomicBool = AtomicBool::new(false);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Body {
    Text(String),
    Stdin,
}

impl Body {
    pub fn text(self, ui: &Ui) -> anyhow::Result<String> {
        match self {
            Self::Text(text) => Ok(text),
            Self::Stdin => {
                let stdin = std::io::stdin();
                if stdin.is_terminal() {
                    writeln!(
                        ui.status(),
                        "reading the body from stdin; end it with ctrl-d"
                    )?;
                }
                read(stdin.lock())
            }
        }
    }
}

pub fn read(mut reader: impl Read) -> anyhow::Result<String> {
    let mut text = String::new();
    reader
        .read_to_string(&mut text)
        .context("could not read stdin")?;
    text.truncate(text.trim_end().len());
    Ok(text)
}

pub fn is_blank(text: &str) -> bool {
    text.trim().is_empty()
}

impl std::str::FromStr for Body {
    type Err = String;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        if value != "-" {
            return Ok(Self::Text(value.to_owned()));
        }
        if READ.swap(true, Ordering::SeqCst) {
            return Err("stdin can only be read once".to_owned());
        }
        Ok(Self::Stdin)
    }
}

#[cfg(test)]
mod tests {
    use super::{is_blank, read};

    #[test]
    fn trims_only_the_end() {
        let text = read("    indented code\n\ntext\n\n\n".as_bytes()).unwrap();
        assert_eq!(text, "    indented code\n\ntext");
    }

    #[test]
    fn empty_input_is_blank() {
        assert!(is_blank(&read("".as_bytes()).unwrap()));
        assert!(is_blank(&read(" \n\t\n".as_bytes()).unwrap()));
    }
}
