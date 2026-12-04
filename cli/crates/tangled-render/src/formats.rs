use std::collections::BTreeMap;
use std::fmt;

use tangled_template::{Engine, Palette, Source, StyleSpec, Styled, Template, Value};

#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
pub struct FormatDef {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<bool>,
    #[serde(flatten)]
    pub templates: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Copy)]
pub struct Theme<'a> {
    pub formats: &'a BTreeMap<String, FormatDef>,
    pub aliases: &'a BTreeMap<String, String>,
    pub colors: &'a BTreeMap<String, StyleSpec>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Choice {
    Json,
    Named(String),
    Inline(String),
}

impl Choice {
    pub fn parse(value: &str, formats: &BTreeMap<String, FormatDef>) -> Self {
        if value == "json" {
            Self::Json
        } else if formats.contains_key(value) {
            Self::Named(value.to_owned())
        } else {
            Self::Inline(value.to_owned())
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Slot {
    TicketList,
    TicketListHeader,
    TicketView,
    CommentView,
    RepoView,
    PipelineList,
    PipelineListHeader,
    PipelineView,
    SecretList,
    SecretListHeader,
    CollaboratorList,
    CollaboratorListHeader,
    ArtifactList,
    ArtifactListHeader,
}

impl Slot {
    pub fn key(self) -> &'static str {
        match self {
            Self::TicketList => "ticket_list",
            Self::TicketListHeader => "ticket_list_header",
            Self::TicketView => "ticket_view",
            Self::CommentView => "comment_view",
            Self::RepoView => "repo_view",
            Self::PipelineList => "pipeline_list",
            Self::PipelineListHeader => "pipeline_list_header",
            Self::PipelineView => "pipeline_view",
            Self::SecretList => "secret_list",
            Self::SecretListHeader => "secret_list_header",
            Self::CollaboratorList => "collaborator_list",
            Self::CollaboratorListHeader => "collaborator_list_header",
            Self::ArtifactList => "artifact_list",
            Self::ArtifactListHeader => "artifact_list_header",
        }
    }

    fn this(self) -> &'static str {
        match self {
            Self::TicketList | Self::TicketView => "Ticket",
            Self::TicketListHeader
            | Self::PipelineListHeader
            | Self::SecretListHeader
            | Self::CollaboratorListHeader
            | Self::ArtifactListHeader => "Listing",
            Self::CommentView => "Comment",
            Self::RepoView => "Repo",
            Self::PipelineList | Self::PipelineView => "Pipeline",
            Self::SecretList => "Secret",
            Self::CollaboratorList => "Collaborator",
            Self::ArtifactList => "Artifact",
        }
    }

    fn is_header(self) -> bool {
        matches!(
            self,
            Self::TicketListHeader
                | Self::PipelineListHeader
                | Self::SecretListHeader
                | Self::CollaboratorListHeader
                | Self::ArtifactListHeader
        )
    }
}

const DISPLAYS: &[&str] = &[
    "id",
    "state",
    "account",
    "label",
    "timestamp",
    "comment",
    "status",
];

#[derive(Debug)]
pub enum SetupError {
    Template(tangled_template::Error),
    Color { key: String, message: String },
}

impl fmt::Display for SetupError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Template(error) => error.fmt(f),
            Self::Color { key, message } => {
                write!(f, "invalid color for colors.\"{key}\": {message}")
            }
        }
    }
}

impl std::error::Error for SetupError {}

impl From<tangled_template::Error> for SetupError {
    fn from(error: tangled_template::Error) -> Self {
        Self::Template(error)
    }
}

pub struct Renderer {
    engine: Engine,
    palette: Palette,
    color: bool,
    inline: Option<String>,
    sources: BTreeMap<String, Source>,
}

impl Renderer {
    pub fn new(
        theme: Theme<'_>,
        choice: &Choice,
        constants: &[(&str, Value)],
    ) -> Result<Self, SetupError> {
        let (name, inline) = match choice {
            Choice::Named(name) => (name.as_str(), None),
            Choice::Inline(text) => ("default", Some(text.clone())),
            Choice::Json => ("default", None),
        };
        let mut sources = BTreeMap::new();
        for format in ["default", name] {
            if let Some(definition) = theme.formats.get(format) {
                for (key, text) in &definition.templates {
                    sources.insert(
                        key.clone(),
                        Source::new(text.clone(), format!("formats.{format}.{key}")),
                    );
                }
            }
        }
        let mut engine = Engine::new(crate::schema::schema());
        for (declaration, definition) in theme.aliases {
            engine.alias(declaration, definition)?;
        }
        for key in DISPLAYS {
            if let Some(source) = sources.get(*key) {
                engine.display(*key, source.clone());
            }
        }
        for (name, value) in constants {
            engine.constant(*name, value.clone());
        }
        let mut palette = Palette::new();
        for (key, spec) in theme.colors {
            palette
                .rule(key, spec)
                .map_err(|message| SetupError::Color {
                    key: key.clone(),
                    message,
                })?;
        }
        let color = theme
            .formats
            .get(name)
            .and_then(|format| format.color)
            .unwrap_or(true);
        Ok(Self {
            engine,
            palette,
            color,
            inline,
            sources,
        })
    }

    pub fn template(&self, slot: Slot) -> Result<Option<Template>, tangled_template::Error> {
        let source = match &self.inline {
            Some(_) if slot.is_header() => return Ok(None),
            Some(text) => Source::new(text.clone(), "the -F template"),
            None => match self.sources.get(slot.key()) {
                Some(source) => source.clone(),
                None => return Ok(None),
            },
        };
        self.engine.compile(&source, Some(slot.this())).map(Some)
    }

    pub fn palette(&self) -> &Palette {
        &self.palette
    }

    pub fn allows_color(&self) -> bool {
        self.color
    }
}

pub fn list(header: Option<(&Template, &Value)>, item: &Template, values: &[Value]) -> Styled {
    let mut out = Styled::new();
    if values.is_empty() {
        return out;
    }
    if let Some((header, listing)) = header {
        out.push(header.render(listing));
    }
    for value in values {
        let rendered = item.render(value);
        let newline = !rendered.ends_with_newline();
        out.push(rendered);
        if newline {
            out.push_str("\n");
        }
    }
    out
}

pub fn single(template: &Template, value: &Value) -> Styled {
    let mut out = template.render(value);
    if !out.ends_with_newline() {
        out.push_str("\n");
    }
    out
}
