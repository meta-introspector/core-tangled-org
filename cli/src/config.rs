use std::collections::BTreeMap;
use std::fmt;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, anyhow, bail};

use crate::cli::ColorChoice;

pub const DEFAULTS: &str = include_str!("config/defaults.toml");

pub const TEMPLATE_KEYS: &[(&str, &str, &str)] = &[
    (
        "ticket_list",
        "Ticket",
        "one row of `issue list` and `pull list`",
    ),
    (
        "ticket_list_header",
        "Listing",
        "printed once above a ticket list",
    ),
    ("ticket_view", "Ticket", "`issue view` and `pr view`"),
    ("comment", "Comment", "how a comment prints"),
    ("comment_view", "Comment", "`comment view`"),
    ("id", "Id", "how a ticket id prints"),
    ("state", "State", "how a ticket state prints"),
    ("account", "Account", "how an account prints"),
    ("label", "Label", "how a label prints"),
    ("timestamp", "Timestamp", "how a time prints"),
    ("repo_view", "Repo", "`repo view`"),
    ("pipeline_list", "Pipeline", "one row of `pipeline list`"),
    (
        "pipeline_list_header",
        "Listing",
        "printed once above a pipeline list",
    ),
    ("pipeline_view", "Pipeline", "`pipeline view`"),
    ("secret_list", "Secret", "one row of `secret list`"),
    (
        "secret_list_header",
        "Listing",
        "printed once above a secret list",
    ),
    (
        "collaborator_list",
        "Collaborator",
        "one row of `repo collaborator list`",
    ),
    (
        "collaborator_list_header",
        "Listing",
        "printed once above a collaborator list",
    ),
    ("artifact_list", "Artifact", "one row of `artifact list`"),
    (
        "artifact_list_header",
        "Listing",
        "printed once above an artifact list",
    ),
    (
        "status",
        "Status",
        "how a workflow or pipeline status prints",
    ),
];

const SECTIONS: &[&str] = &[
    "api",
    "web",
    "ui",
    "auth",
    "formats",
    "template-aliases",
    "colors",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Origin {
    Default,
    EnvBase,
    User,
    EnvOverride,
    Arg,
}

impl fmt::Display for Origin {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Default => "default",
            Self::EnvBase | Self::EnvOverride => "env",
            Self::User => "user",
            Self::Arg => "cli",
        })
    }
}

#[derive(Debug, Clone)]
pub struct Layer {
    pub origin: Origin,
    pub name: String,
    pub table: toml::Table,
}

#[derive(Debug, Clone, Default)]
pub struct Stack {
    pub layers: Vec<Layer>,
    pub user_path: PathBuf,
}

#[derive(Debug, Default)]
pub struct Overrides {
    pub items: Vec<String>,
    pub files: Vec<PathBuf>,
    pub flags: Vec<(&'static str, toml::Value)>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct Api {
    pub appview: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct Web {
    pub url: String,
}

const DEFAULT_PAGER: [&str; 2] = ["less", "-FRX"];

#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
#[serde(try_from = "PagerSetting", into = "PagerSetting")]
pub enum Pager {
    #[default]
    Off,
    Run(Program),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Program {
    pub name: String,
    pub args: Vec<String>,
}

impl Program {
    pub fn command(&self) -> std::process::Command {
        let mut command = std::process::Command::new(&self.name);
        command.args(&self.args);
        command
    }
}

impl std::fmt::Display for Program {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&shell_words::join(
            std::iter::once(&self.name).chain(&self.args),
        ))
    }
}

#[derive(serde::Deserialize, serde::Serialize)]
#[serde(untagged)]
enum PagerSetting {
    Enabled(bool),
    Argv(Vec<String>),
    Line(String),
}

impl TryFrom<PagerSetting> for Pager {
    type Error = String;

    fn try_from(setting: PagerSetting) -> Result<Self, Self::Error> {
        let words = match setting {
            PagerSetting::Enabled(false) => return Ok(Self::Off),
            PagerSetting::Enabled(true) => DEFAULT_PAGER.map(str::to_owned).to_vec(),
            PagerSetting::Argv(words) => words,
            PagerSetting::Line(line) => shell_words::split(&line)
                .map_err(|error| format!("`{line}` is not a pager command: {error}"))?,
        };
        match words.split_first() {
            None => Ok(Self::Off),
            Some((name, _)) if name == "cat" => Ok(Self::Off),
            Some((name, args)) => Ok(Self::Run(Program {
                name: name.clone(),
                args: args.to_vec(),
            })),
        }
    }
}

impl From<Pager> for PagerSetting {
    fn from(pager: Pager) -> Self {
        match pager {
            Pager::Off => Self::Enabled(false),
            Pager::Run(program) => {
                Self::Argv(std::iter::once(program.name).chain(program.args).collect())
            }
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct Ui {
    pub color: ColorChoice,
    pub pager: Pager,
    pub format: String,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum StorageChoice {
    #[default]
    Auto,
    Keyring,
    File,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct Auth {
    pub storage: StorageChoice,
}

#[derive(Debug, Clone, Default)]
pub struct Config {
    pub api: Api,
    pub web: Web,
    pub ui: Ui,
    pub auth: Auth,
    pub formats: BTreeMap<String, tangled_render::FormatDef>,
    pub template_aliases: BTreeMap<String, String>,
    pub colors: BTreeMap<String, tangled_template::StyleSpec>,
}

#[derive(Debug, Clone, Default)]
pub struct Settings {
    pub config: Config,
    pub stack: Stack,
}

impl Settings {
    pub fn load(global: &crate::cli::Global) -> anyhow::Result<Self> {
        let mut flags = Vec::new();
        if let Some(appview) = &global.appview {
            flags.push(("api.appview", toml::Value::String(appview.clone())));
        }
        if let Some(url) = &global.web_url {
            flags.push(("web.url", toml::Value::String(url.clone())));
        }
        if let Some(color) = global.color {
            let name = match color {
                ColorChoice::Auto => "auto",
                ColorChoice::Always => "always",
                ColorChoice::Never => "never",
            };
            flags.push(("ui.color", toml::Value::String(name.to_owned())));
        }
        if global.no_pager {
            flags.push(("ui.pager", toml::Value::Boolean(false)));
        }
        let stack = Stack::load(&Overrides {
            items: global.config_items.clone(),
            files: global.config_files.clone(),
            flags,
        })?;
        let config = stack.config()?;
        Ok(Self { config, stack })
    }

    pub fn theme(&self) -> tangled_render::Theme<'_> {
        tangled_render::Theme {
            formats: &self.config.formats,
            aliases: &self.config.template_aliases,
            colors: &self.config.colors,
        }
    }
}

pub fn user_path() -> anyhow::Result<(PathBuf, bool)> {
    if let Some(path) = std::env::var_os("TANGLED_CONFIG") {
        return Ok((PathBuf::from(path), true));
    }
    Ok((crate::store::dir()?.join("config.toml"), false))
}

fn parse_file(path: &Path) -> anyhow::Result<toml::Table> {
    let text =
        std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
    toml::from_str(&text).map_err(|error| anyhow!("{} is not valid TOML:\n{error}", path.display()))
}

fn set(table: &mut toml::Table, path: &[String], value: toml::Value) {
    let Some((last, parents)) = path.split_last() else {
        return;
    };
    let mut current = table;
    for key in parents {
        let entry = current
            .entry(key.clone())
            .or_insert_with(|| toml::Value::Table(toml::Table::new()));
        if !entry.is_table() {
            *entry = toml::Value::Table(toml::Table::new());
        }
        let toml::Value::Table(next) = entry else {
            return;
        };
        current = next;
    }
    current.insert(last.clone(), value);
}

fn dotted(name: &str) -> Vec<String> {
    name.split('.').map(str::to_owned).collect()
}

fn merge(into: &mut toml::Table, from: &toml::Table) {
    for (key, value) in from {
        match (into.get_mut(key), value) {
            (Some(toml::Value::Table(existing)), toml::Value::Table(incoming)) => {
                merge(existing, incoming);
            }
            _ => {
                into.insert(key.clone(), value.clone());
            }
        }
    }
}

fn key_path(name: &str) -> Option<Vec<String>> {
    let table: toml::Table = toml::from_str(&format!("{name} = 0")).ok()?;
    let mut path = Vec::new();
    let mut current = &table;
    loop {
        let (key, value) = current.iter().next()?;
        path.push(key.clone());
        match value {
            toml::Value::Table(next) if next.len() == 1 => current = next,
            toml::Value::Integer(0) => return Some(path),
            _ => return None,
        }
    }
}

pub fn name_path(name: &str) -> anyhow::Result<Vec<String>> {
    key_path(name.trim()).ok_or_else(|| anyhow!("`{name}` is not a config name, such as ui.color"))
}

pub fn parse_item(item: &str) -> anyhow::Result<(Vec<String>, toml::Value)> {
    let found = item.match_indices('=').find_map(|(index, _)| {
        key_path(item[..index].trim()).map(|path| (path, &item[index + 1..]))
    });
    let Some((path, raw)) = found else {
        bail!("--config takes NAME=VALUE, such as `ui.color=never`; got `{item}`");
    };
    let value = toml::from_str::<toml::Table>(&format!("value = {raw}"))
        .ok()
        .and_then(|mut table| table.remove("value"))
        .unwrap_or_else(|| toml::Value::String(raw.to_owned()));
    Ok((path, value))
}

impl Stack {
    pub fn load(overrides: &Overrides) -> anyhow::Result<Self> {
        let mut stack = Self::default();
        let defaults: toml::Table =
            toml::from_str(DEFAULTS).context("reading the built-in config")?;
        stack.push(Origin::Default, "built-in defaults", defaults);

        let mut base = toml::Table::new();
        if std::env::var("NO_COLOR").is_ok_and(|value| !value.is_empty()) {
            set(&mut base, &dotted("ui.color"), "never".into());
        }
        if let Ok(pager) = std::env::var("PAGER") {
            set(&mut base, &dotted("ui.pager"), pager.into());
        }
        stack.push(Origin::EnvBase, "NO_COLOR and PAGER", base);

        let (path, explicit) = user_path()?;
        if explicit || path.exists() {
            let table = parse_file(&path)?;
            stack.push(Origin::User, path.display().to_string(), table);
        }
        stack.user_path = path;

        let mut overriding = toml::Table::new();
        for (variable, name) in [
            ("TANGLED_APPVIEW", "api.appview"),
            ("TANGLED_WEB", "web.url"),
            ("TANGLED_KEYRING", "auth.storage"),
            ("TANGLED_PAGER", "ui.pager"),
            ("TANGLED_FORMAT", "ui.format"),
        ] {
            if let Ok(value) = std::env::var(variable) {
                set(&mut overriding, &dotted(name), value.into());
            }
        }
        stack.push(Origin::EnvOverride, "TANGLED_* variables", overriding);

        for file in &overrides.files {
            let table = parse_file(file)?;
            stack.push(
                Origin::Arg,
                format!("--config-file {}", file.display()),
                table,
            );
        }
        let mut items = toml::Table::new();
        for item in &overrides.items {
            let (path, value) = parse_item(item)?;
            set(&mut items, &path, value);
        }
        stack.push(Origin::Arg, "--config", items);
        let mut flags = toml::Table::new();
        for (name, value) in &overrides.flags {
            set(&mut flags, &dotted(name), value.clone());
        }
        stack.push(Origin::Arg, "command-line flags", flags);
        Ok(stack)
    }

    fn push(&mut self, origin: Origin, name: impl Into<String>, table: toml::Table) {
        if origin == Origin::Default || !table.is_empty() {
            self.layers.push(Layer {
                origin,
                name: name.into(),
                table,
            });
        }
    }

    pub fn merged(&self) -> toml::Table {
        let mut merged = toml::Table::new();
        for layer in &self.layers {
            merge(&mut merged, &layer.table);
        }
        merged
    }

    pub fn origin_of(&self, path: &[String]) -> Option<&Layer> {
        self.layers.iter().rev().find(|layer| {
            let mut current = &layer.table;
            for (index, key) in path.iter().enumerate() {
                match current.get(key) {
                    Some(toml::Value::Table(next)) if index + 1 < path.len() => current = next,
                    Some(_) if index + 1 == path.len() => return true,
                    _ => return false,
                }
            }
            false
        })
    }

    fn setters(&self, section: &str) -> String {
        let names: Vec<&str> = self
            .layers
            .iter()
            .filter(|layer| layer.origin != Origin::Default && layer.table.contains_key(section))
            .map(|layer| layer.name.as_str())
            .collect();
        if names.is_empty() {
            String::new()
        } else {
            format!(" (set by {})", names.join(", "))
        }
    }

    fn section<T: serde::de::DeserializeOwned + Default>(
        &self,
        merged: &toml::Table,
        name: &str,
    ) -> anyhow::Result<T> {
        let Some(value) = merged.get(name) else {
            return Ok(T::default());
        };
        value.clone().try_into().map_err(|error| {
            anyhow!(
                "invalid config in [{name}]{}: {}",
                self.setters(name),
                error.message()
            )
        })
    }

    pub fn config(&self) -> anyhow::Result<Config> {
        let merged = self.merged();
        for key in merged.keys() {
            if !SECTIONS.contains(&key.as_str()) {
                let similar = suggest(key, SECTIONS.iter().copied());
                bail!(
                    "unknown config section [{key}]{}{similar}",
                    self.setters(key)
                );
            }
        }
        let config = Config {
            api: self.section(&merged, "api")?,
            web: self.section(&merged, "web")?,
            ui: self.section(&merged, "ui")?,
            auth: self.section(&merged, "auth")?,
            formats: self.section(&merged, "formats")?,
            template_aliases: self.section(&merged, "template-aliases")?,
            colors: self.section(&merged, "colors")?,
        };
        if config.formats.contains_key("json") {
            bail!(
                "`json` is a built-in format and can't be defined in [formats]{}",
                self.setters("formats")
            );
        }
        for (name, format) in &config.formats {
            for key in format.templates.keys() {
                if !TEMPLATE_KEYS.iter().any(|(known, _, _)| known == key) {
                    let similar = suggest(key, TEMPLATE_KEYS.iter().map(|(known, _, _)| *known));
                    bail!(
                        "unknown template formats.{name}.{key}{}{similar}",
                        self.setters("formats")
                    );
                }
            }
        }
        Ok(config)
    }
}

fn suggest<'a>(name: &str, candidates: impl Iterator<Item = &'a str>) -> String {
    let best = candidates
        .map(|candidate| (strsim(name, candidate), candidate))
        .filter(|(distance, _)| *distance <= 3)
        .min_by_key(|(distance, _)| *distance);
    match best {
        Some((_, candidate)) => format!("; did you mean `{candidate}`?"),
        None => String::new(),
    }
}

fn strsim(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut previous: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.chars().enumerate() {
        let mut current = vec![i + 1];
        for (j, cb) in b.iter().enumerate() {
            let cost = usize::from(ca != *cb);
            current.push(
                (previous[j] + cost)
                    .min(previous[j + 1] + 1)
                    .min(current[j] + 1),
            );
        }
        previous = current;
    }
    previous[b.len()]
}

pub fn flatten(table: &toml::Table) -> Vec<(Vec<String>, toml::Value)> {
    let mut out = Vec::new();
    fn walk(
        table: &toml::Table,
        prefix: &mut Vec<String>,
        out: &mut Vec<(Vec<String>, toml::Value)>,
    ) {
        for (key, value) in table {
            prefix.push(key.clone());
            match value {
                toml::Value::Table(inner) => walk(inner, prefix, out),
                other => out.push((prefix.clone(), other.clone())),
            }
            prefix.pop();
        }
    }
    walk(table, &mut Vec::new(), &mut out);
    out
}

pub fn display_name(path: &[String]) -> String {
    path.iter()
        .map(|key| {
            if !key.is_empty()
                && key
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
            {
                key.clone()
            } else {
                toml::Value::String(key.clone()).to_string()
            }
        })
        .collect::<Vec<_>>()
        .join(".")
}

#[cfg(test)]
mod tests {
    use serde::Deserialize as _;

    use super::*;

    fn pager(value: toml::Value) -> Result<Pager, String> {
        Pager::deserialize(value).map_err(|error| error.to_string())
    }

    fn run(name: &str, args: &[&str]) -> Pager {
        Pager::Run(Program {
            name: name.into(),
            args: args.iter().map(|arg| (*arg).to_owned()).collect(),
        })
    }

    #[test]
    fn pager_takes_a_bool_a_list_or_a_command_line() {
        assert_eq!(pager(false.into()), Ok(Pager::Off));
        assert_eq!(pager(true.into()), Ok(run("less", &["-FRX"])));
        assert_eq!(
            pager(toml::Value::Array(vec![
                "delta".into(),
                "--paging=always".into()
            ])),
            Ok(run("delta", &["--paging=always"]))
        );
        assert_eq!(
            pager("less -R --prompt='a b'".into()),
            Ok(run("less", &["-R", "--prompt=a b"]))
        );
        assert_eq!(pager("".into()), Ok(Pager::Off));
        assert_eq!(pager("cat".into()), Ok(Pager::Off));
        assert!(pager("less 'open".into()).is_err());
    }

    fn stack(user: &str, items: &[&str]) -> Stack {
        let mut stack = Stack::default();
        stack.push(
            Origin::Default,
            "built-in defaults",
            toml::from_str(DEFAULTS).unwrap(),
        );
        stack.push(Origin::User, "config.toml", toml::from_str(user).unwrap());
        let mut table = toml::Table::new();
        for item in items {
            let (path, value) = parse_item(item).unwrap();
            set(&mut table, &path, value);
        }
        stack.push(Origin::Arg, "--config", table);
        stack
    }

    #[test]
    fn defaults_parse_and_validate() {
        let config = stack("", &[]).config().unwrap();
        assert_eq!(config.api.appview, "https://api.tangled.org");
        assert_eq!(config.ui.format, "default");
        assert_eq!(
            config.ui.pager,
            Pager::Run(Program {
                name: "less".into(),
                args: vec!["-FRX".into()],
            })
        );
        assert!(
            config.formats["default"]
                .templates
                .contains_key("ticket_list")
        );
        assert_eq!(config.formats["markdown"].color, Some(false));
    }

    #[test]
    fn later_layers_win_and_tables_merge() {
        let config = stack(
            "[ui]\ncolor = \"always\"\n[formats.default]\nlabel = 'name'\n",
            &["ui.color=never", "formats.mine.ticket_list=row(id, title)"],
        )
        .config()
        .unwrap();
        assert_eq!(config.ui.color, ColorChoice::Never);
        assert_eq!(config.formats["default"].templates["label"], "name");
        assert!(
            config.formats["default"]
                .templates
                .contains_key("ticket_view")
        );
        assert_eq!(
            config.formats["mine"].templates["ticket_list"],
            "row(id, title)"
        );
    }

    #[test]
    fn config_items_parse_toml_or_bare_strings() {
        assert_eq!(
            parse_item("ui.pager=false").unwrap(),
            (dotted("ui.pager"), toml::Value::Boolean(false))
        );
        assert_eq!(
            parse_item("colors.\"state open\"=blue").unwrap(),
            (
                vec!["colors".into(), "state open".into()],
                toml::Value::String("blue".into())
            )
        );
        assert_eq!(
            parse_item("formats.x.id='#' ++ self").unwrap().1,
            toml::Value::String("'#' ++ self".into())
        );
        assert!(parse_item("nonsense").is_err());
    }

    #[test]
    fn mistakes_are_reported_with_their_source() {
        let error = stack("[ui]\ncolor = \"sometimes\"\n", &[])
            .config()
            .unwrap_err()
            .to_string();
        assert!(
            error.starts_with("invalid config in [ui] (set by config.toml)"),
            "{error}"
        );
        let error = stack("[uii]\n", &[]).config().unwrap_err().to_string();
        assert!(
            error.contains("unknown config section [uii]") && error.contains("did you mean `ui`?"),
            "{error}"
        );
        let error = stack("", &["formats.mine.tikcet_list=x"])
            .config()
            .unwrap_err()
            .to_string();
        assert!(
            error.contains("formats.mine.tikcet_list") && error.contains("`ticket_list`"),
            "{error}"
        );
        let error = stack("", &["formats.json.ticket_list=x"])
            .config()
            .unwrap_err()
            .to_string();
        assert!(error.contains("`json` is a built-in format"), "{error}");
    }

    #[test]
    fn origins_name_the_winning_layer() {
        let stack = stack("[ui]\ncolor = \"always\"\n", &["ui.format=markdown"]);
        assert_eq!(
            stack.origin_of(&dotted("ui.color")).unwrap().origin,
            Origin::User
        );
        assert_eq!(
            stack.origin_of(&dotted("ui.format")).unwrap().origin,
            Origin::Arg
        );
        assert_eq!(
            stack.origin_of(&dotted("api.appview")).unwrap().origin,
            Origin::Default
        );
        assert_eq!(
            display_name(&["colors".into(), "state open".into()]),
            "colors.\"state open\""
        );
    }
}
