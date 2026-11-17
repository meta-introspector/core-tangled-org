use std::collections::HashMap;
use std::path::Path;

use serde_json::Value;

use crate::Method;

/// every lexicon under a root, by id
pub struct Lexicons {
    docs: HashMap<String, Value>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    Repo,
    Repos,
    RepoUri,
    Other,
}

#[derive(Clone, Debug)]
pub(crate) struct Field {
    /// dotted for a field nested in a procedure's body
    pub(crate) path: String,
    pub(crate) kind: Kind,
    pub(crate) required: bool,
    pub(crate) array: bool,
}

impl Lexicons {
    pub fn load(root: &Path) -> Self {
        let mut docs = HashMap::new();
        let mut dirs = vec![root.to_owned()];
        while let Some(dir) = dirs.pop() {
            let entries =
                std::fs::read_dir(&dir).unwrap_or_else(|e| panic!("read {}: {e}", dir.display()));
            for entry in entries {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    dirs.push(path);
                } else if path.extension().is_some_and(|ext| ext == "json") {
                    let text = std::fs::read_to_string(&path).unwrap();
                    let doc: Value = serde_json::from_str(&text)
                        .unwrap_or_else(|e| panic!("parse {}: {e}", path.display()));
                    if let Some(id) = doc["id"].as_str() {
                        docs.insert(id.to_owned(), doc);
                    }
                }
            }
        }
        Self { docs }
    }

    pub(crate) fn add(&mut self, doc: Value) {
        let id = doc["id"].as_str().expect("a lexicon has an id").to_owned();
        self.docs.insert(id, doc);
    }

    pub(crate) fn routes(&self) -> Vec<(String, Method)> {
        let mut routes: Vec<_> = self
            .docs
            .iter()
            .filter_map(|(id, doc)| Some((id.clone(), method(&doc["defs"]["main"])?)))
            .collect();
        routes.sort();
        routes
    }

    pub(crate) fn method(&self, nsid: &str) -> Option<Method> {
        method(&self.docs.get(nsid)?["defs"]["main"])
    }

    pub(crate) fn fields(&self, nsid: &str) -> Option<Vec<Field>> {
        let doc = self.docs.get(nsid)?;
        let main = &doc["defs"]["main"];
        let schema = match method(main)? {
            Method::Get => &main["parameters"],
            Method::Post => &main["input"]["schema"],
        };
        let mut fields = Vec::new();
        collect(&doc["defs"], schema, "", true, &mut fields);
        Some(fields)
    }
}

fn method(main: &Value) -> Option<Method> {
    match main["type"].as_str()? {
        "query" => Some(Method::Get),
        "procedure" => Some(Method::Post),
        _ => None,
    }
}

fn collect(defs: &Value, schema: &Value, prefix: &str, required: bool, out: &mut Vec<Field>) {
    let Some(properties) = schema["properties"].as_object() else {
        return;
    };
    let wanted: Vec<&str> = schema["required"]
        .as_array()
        .map(|names| names.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    for (name, property) in properties {
        let path = format!("{prefix}{name}");
        let required = required && wanted.contains(&name.as_str());
        let local = property["ref"].as_str().and_then(|r| r.strip_prefix('#'));
        if let (Some("ref"), Some(def)) = (property["type"].as_str(), local) {
            collect(defs, &defs[def], &format!("{path}."), required, out);
            continue;
        }
        out.push(Field {
            path,
            kind: kind(property),
            required,
            array: property["type"] == "array",
        });
    }
}

fn kind(property: &Value) -> Kind {
    let names_a_repo = |schema: &Value| {
        schema["type"] == "string"
            && matches!(schema["format"].as_str(), Some("did" | "at-identifier"))
    };
    if names_a_repo(property) {
        Kind::Repo
    } else if property["type"] == "array" && names_a_repo(&property["items"]) {
        Kind::Repos
    } else if property["type"] == "string" && property["format"] == "at-uri" {
        Kind::RepoUri
    } else {
        Kind::Other
    }
}
