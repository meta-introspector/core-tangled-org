use std::fmt;
use std::io::{self, IsTerminal, Write};
use std::process::Stdio;
use std::rc::Rc;

use crate::cli::{ColorChoice, Global};
use crate::config::{Pager, Program};

pub struct Ui {
    color: bool,
    stderr_color: bool,
    pager: Option<Program>,
    width: Option<usize>,
    quiet: bool,
    palette: tangled_template::Palette,
}

impl Ui {
    pub fn new(global: &Global) -> Self {
        let config = &global.settings.config;
        let terminal = io::stdout().is_terminal();
        let pager = match &config.ui.pager {
            Pager::Run(program) if terminal => Some(program.clone()),
            _ => None,
        };
        let width = terminal
            .then(terminal_size::terminal_size)
            .flatten()
            .map(|(width, _)| usize::from(width.0));
        let mut palette = tangled_template::Palette::new();
        for (labels, spec) in &config.colors {
            let _ = palette.rule(labels, spec);
        }
        Self {
            color: colorful(config.ui.color, &io::stdout()),
            stderr_color: colorful(config.ui.color, &io::stderr()),
            pager,
            width,
            quiet: global.quiet,
            palette,
        }
    }

    pub fn render(
        &self,
        document: &tangled_template::Styled,
        renderer: &tangled_render::Renderer,
    ) -> String {
        tangled_template::render(
            document,
            renderer.palette(),
            &tangled_template::Options {
                color: self.color && renderer.allows_color(),
                width: self.width,
                gap: 2,
            },
        )
    }

    pub fn page(&self, bytes: &[u8]) -> anyhow::Result<()> {
        if let Some(program) = &self.pager {
            match page(program, bytes) {
                Ok(true) => return Ok(()),
                Ok(false) => writeln!(
                    self.warning(),
                    "the pager `{program}` failed, so tangled is printing straight to the terminal"
                )?,
                Err(error) => writeln!(
                    self.warning(),
                    "could not run the pager `{program}`: {error}"
                )?,
            }
        }
        let mut stdout = self.stdout();
        stdout.write_all(bytes)?;
        stdout.flush()?;
        Ok(())
    }

    pub fn stdout(&self) -> io::StdoutLock<'static> {
        io::stdout().lock()
    }

    pub fn status(&self) -> Notice {
        self.notice(!self.quiet, &["status", "punct"], "· ")
    }

    pub fn warning(&self) -> Notice {
        self.notice(true, &["warning", "heading"], "warning: ")
    }

    pub fn hint(&self) -> Notice {
        self.notice(!self.quiet, &["hint", "heading"], "hint: ")
    }

    pub fn error(&self, error: &anyhow::Error) {
        let mut stderr = io::stderr().lock();
        let heading = self.heading(&["error", "heading"], "error: ");
        let _ = writeln!(stderr, "{heading}{error:#}");
        let heading = self.heading(&["hint", "heading"], "hint: ");
        for hinted in error
            .chain()
            .filter_map(|cause| cause.downcast_ref::<Hinted>())
        {
            for hint in &hinted.hints {
                let _ = writeln!(stderr, "{heading}{hint}");
            }
        }
    }

    fn notice(&self, shown: bool, labels: &[&str], heading: &str) -> Notice {
        Notice {
            stream: shown.then(|| io::stderr().lock()),
            heading: Some(self.heading(labels, heading)),
        }
    }

    pub fn paint(&self, labels: &[&str], text: &str) -> String {
        self.styled(self.color, labels, text)
    }

    fn heading(&self, labels: &[&str], text: &str) -> String {
        self.styled(self.stderr_color, labels, text)
    }

    fn styled(&self, color: bool, labels: &[&str], text: &str) -> String {
        if !color {
            return text.to_owned();
        }
        let labels: Vec<Rc<str>> = labels.iter().copied().map(Rc::from).collect();
        let style = self.palette.style(&labels, None, None);
        format!("{}{text}{}", style.render(), style.render_reset())
    }
}

fn colorful<S: anstream::stream::RawStream>(choice: ColorChoice, stream: &S) -> bool {
    match choice {
        ColorChoice::Always => true,
        ColorChoice::Never => false,
        ColorChoice::Auto => !matches!(
            anstream::AutoStream::choice(stream),
            anstream::ColorChoice::Never
        ),
    }
}

pub struct Notice {
    stream: Option<io::StderrLock<'static>>,
    heading: Option<String>,
}

impl Write for Notice {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let Some(stream) = &mut self.stream else {
            return Ok(bytes.len());
        };
        if let Some(heading) = self.heading.take() {
            stream.write_all(heading.as_bytes())?;
        }
        stream.write(bytes)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.stream.as_mut().map_or(Ok(()), Write::flush)
    }
}

#[derive(Debug)]
struct Hinted {
    error: anyhow::Error,
    hints: Vec<String>,
}

impl fmt::Display for Hinted {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(&self.error, f)
    }
}

impl std::error::Error for Hinted {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        self.error.source()
    }
}

pub trait Hint {
    fn hint(self, hint: impl fmt::Display) -> anyhow::Error;
}

impl Hint for anyhow::Error {
    fn hint(self, hint: impl fmt::Display) -> anyhow::Error {
        match self.downcast::<Hinted>() {
            Ok(mut hinted) => {
                hinted.hints.push(hint.to_string());
                hinted.into()
            }
            Err(error) => Hinted {
                error,
                hints: vec![hint.to_string()],
            }
            .into(),
        }
    }
}

pub fn is_broken_pipe(error: &anyhow::Error) -> bool {
    error.chain().any(|cause| {
        cause
            .downcast_ref::<io::Error>()
            .is_some_and(|error| error.kind() == io::ErrorKind::BrokenPipe)
    })
}

pub fn renderer(
    global: &Global,
    format: Option<&str>,
    constants: &[(&str, tangled_template::Value)],
) -> anyhow::Result<Option<Renderer>> {
    let settings = &global.settings;
    let value = format.unwrap_or(&settings.config.ui.format);
    let choice = tangled_render::Choice::parse(value, &settings.config.formats);
    if choice == tangled_render::Choice::Json {
        return Ok(None);
    }
    let inner = tangled_render::Renderer::new(settings.theme(), &choice, constants)?;
    let misnamed = match &choice {
        tangled_render::Choice::Inline(value) if looks_like_name(value) => {
            let formats = std::iter::once("json")
                .chain(settings.config.formats.keys().map(String::as_str))
                .collect::<Vec<_>>()
                .join(", ");
            Some(format!(
                "`{value}` is not a format either; the formats are {formats}"
            ))
        }
        _ => None,
    };
    Ok(Some(Renderer { inner, misnamed }))
}

fn looks_like_name(value: &str) -> bool {
    !value.is_empty()
        && value
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

pub struct Renderer {
    inner: tangled_render::Renderer,
    misnamed: Option<String>,
}

impl std::ops::Deref for Renderer {
    type Target = tangled_render::Renderer;

    fn deref(&self) -> &Self::Target {
        &self.inner
    }
}

impl Renderer {
    pub fn template(
        &self,
        slot: tangled_render::Slot,
    ) -> anyhow::Result<Option<tangled_template::Template>> {
        self.inner
            .template(slot)
            .map_err(|error| match (&self.misnamed, error.error.kind()) {
                (Some(hint), tangled_template::TemplateParseErrorKind::NoSuchKeyword { .. }) => {
                    anyhow::Error::new(error).hint(hint)
                }
                _ => error.into(),
            })
    }

    pub fn required(
        &self,
        slot: tangled_render::Slot,
    ) -> anyhow::Result<tangled_template::Template> {
        self.template(slot)?
            .ok_or_else(|| anyhow::anyhow!("the format has no `{}` template", slot.key()))
    }
}

fn page(program: &Program, bytes: &[u8]) -> io::Result<bool> {
    let mut child = program
        .command()
        .env(
            "LESS",
            std::env::var("LESS").unwrap_or_else(|_| "FRX".into()),
        )
        .stdin(Stdio::piped())
        .spawn()?;
    if let Some(mut stdin) = child.stdin.take() {
        match stdin.write_all(bytes) {
            Err(error) if error.kind() != io::ErrorKind::BrokenPipe => return Err(error),
            _ => {}
        }
    }
    Ok(child.wait()?.success())
}
