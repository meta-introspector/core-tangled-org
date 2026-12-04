use std::fmt::Write as _;

use anyhow::{anyhow, bail};

use crate::cli::{ConfigArgs, ConfigCommand, Global};
use crate::config::{self, Origin};
use crate::ui::Ui;

pub fn run(global: &Global, ui: &Ui, args: ConfigArgs) -> anyhow::Result<()> {
    let settings = &global.settings;
    let mut out = String::new();
    match args.command {
        ConfigCommand::Path => {
            let _ = writeln!(out, "{}", settings.stack.user_path.display());
        }
        ConfigCommand::Get(args) => {
            let path = config::name_path(&args.name)?;
            let merged = settings.stack.merged();
            let value =
                lookup(&merged, &path).ok_or_else(|| anyhow!("`{}` is not set", args.name))?;
            match value {
                toml::Value::String(text) => out.push_str(text),
                toml::Value::Table(_) => bail!(
                    "`{}` is a table; run `tangled config list {}` to see its values",
                    args.name,
                    args.name
                ),
                other => {
                    let _ = write!(out, "{other}");
                }
            }
            if !out.ends_with('\n') {
                out.push('\n');
            }
        }
        ConfigCommand::List(args) => {
            let prefix = args.name.as_deref().map(config::name_path).transpose()?;
            for (path, value) in config::flatten(&settings.stack.merged()) {
                if let Some(prefix) = &prefix
                    && !path.starts_with(prefix)
                {
                    continue;
                }
                let layer = settings.stack.origin_of(&path);
                if !args.include_defaults
                    && layer.is_some_and(|layer| layer.origin == Origin::Default)
                {
                    continue;
                }
                let _ = write!(out, "{} = {}", config::display_name(&path), show(&value));
                if args.show_origin
                    && let Some(layer) = layer
                {
                    let _ = write!(out, "  # {}: {}", layer.origin, layer.name);
                }
                out.push('\n');
            }
            if out.is_empty() && !args.include_defaults {
                out.push_str("# no values are set outside the built-in defaults; pass --include-defaults to see them\n");
            }
        }
        ConfigCommand::Templates => out = templates(),
    }
    ui.page(out.as_bytes())
}

fn lookup<'a>(table: &'a toml::Table, path: &[String]) -> Option<&'a toml::Value> {
    let (first, rest) = path.split_first()?;
    let value = table.get(first)?;
    if rest.is_empty() {
        return Some(value);
    }
    match value {
        toml::Value::Table(inner) => lookup(inner, rest),
        _ => None,
    }
}

fn show(value: &toml::Value) -> String {
    match value {
        toml::Value::String(text) if text.contains('\n') && !text.contains("'''") => {
            format!(
                "'''\n{}'''",
                if text.ends_with('\n') {
                    text.clone()
                } else {
                    format!("{text}\n")
                }
            )
        }
        other => other.to_string(),
    }
}

fn aligned(out: &mut String, rows: &[(String, String)], indent: &str) {
    let width = rows
        .iter()
        .map(|(left, _)| left.chars().count())
        .max()
        .unwrap_or(0);
    for (left, right) in rows {
        if right.is_empty() {
            let _ = writeln!(out, "{indent}{left}");
        } else {
            let _ = writeln!(out, "{indent}{left:<width$}  {right}");
        }
    }
}

fn templates() -> String {
    let mut out = String::new();
    out.push_str("Templates in a [formats.NAME] table, and the type of `self` in each:\n");
    let rows: Vec<_> = config::TEMPLATE_KEYS
        .iter()
        .map(|(key, ty, doc)| (format!("{key} ({ty})"), (*doc).to_owned()))
        .collect();
    aligned(&mut out, &rows, "  ");
    out.push_str(
        "\nTypes; the fields of `self` are also keywords, so `title` means `self.title()`:\n",
    );
    for object in tangled_render::schema().types.values() {
        let _ = writeln!(out, "  {}: {}", object.name, object.doc);
        let rows: Vec<_> = object
            .fields
            .iter()
            .map(|(name, field)| (format!("{name}(): {}", field.ty), field.doc.clone()))
            .collect();
        aligned(&mut out, &rows, "    ");
    }
    out.push_str("\nFunctions:\n");
    let rows: Vec<_> = tangled_template::FUNCTIONS
        .iter()
        .map(|(name, doc)| ((*name).to_owned(), (*doc).to_owned()))
        .collect();
    aligned(&mut out, &rows, "  ");
    out.push_str("\nMethods:\n");
    for (ty, methods) in tangled_template::METHODS {
        let _ = writeln!(out, "  {ty}");
        let rows: Vec<_> = methods
            .iter()
            .map(|(name, doc)| ((*name).to_owned(), (*doc).to_owned()))
            .collect();
        aligned(&mut out, &rows, "    ");
    }
    out.push_str(
        "\nOperators: ++ (concatenate), || && ! (logic), == != < <= > >=, + - * / %.\n\
         Strings are \"double quoted\" with escapes, or 'single quoted' and raw.\n\
         Keywords: `self`, and in views `show_comments` (true with --comments).\n\
         Colors: label(\"name\", x) plus a [colors] table; values are labelled with their\n\
         field and type, such as `state open`, `id`, `account`, `label`, `title`.\n",
    );
    out
}
