use globset::{GlobBuilder, GlobSet, GlobSetBuilder};
use knot_types::{ChangedFiles, Listing, ParseError, RefName};
use serde::Deserialize;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkflowName(String);

impl WorkflowName {
    pub fn new(value: impl Into<String>) -> Result<Self, ParseError> {
        let value = value.into();
        let valid =
            !value.is_empty() && !value.contains('/') && !value.chars().any(char::is_control);
        match valid {
            true => Ok(Self(value)),
            false => Err(ParseError::Invalid {
                kind: "workflow name",
                value,
            }),
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

fn engine_is_named(engine: &str) -> Result<(), ParseError> {
    match !engine.chars().any(|c| c.is_whitespace() || c.is_control()) {
        true => Ok(()),
        false => Err(ParseError::Invalid {
            kind: "engine reference",
            value: engine.to_string(),
        }),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CloneDepth {
    Full,
    Limited,
}

impl CloneDepth {
    fn parse(depth: i64) -> Result<Self, ParseError> {
        match u32::try_from(depth) {
            Ok(0) => Ok(Self::Full),
            Ok(_) => Ok(Self::Limited),
            Err(_) => Err(ParseError::Invalid {
                kind: "clone depth",
                value: depth.to_string(),
            }),
        }
    }
}

pub struct RawWorkflow {
    pub name: WorkflowName,
    pub contents: Vec<u8>,
}

pub enum Trigger {
    Push { ref_name: RefName },
}

impl Trigger {
    fn kind(&self) -> &'static str {
        match self {
            Trigger::Push { .. } => "push",
        }
    }
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Diagnostics {
    pub errors: Vec<String>,
    pub warnings: Vec<String>,
}

impl Diagnostics {
    fn error(&mut self, path: &str, message: impl AsRef<str>) {
        self.errors
            .push(format!("error: {path}: {}", message.as_ref()));
    }

    fn warning(&mut self, path: &str, kind: &str, reason: &str) {
        self.warnings
            .push(format!("warning: {path}: {kind}: {reason}"));
    }

    fn combine(mut self, other: Diagnostics) -> Diagnostics {
        self.errors.extend(other.errors);
        self.warnings.extend(other.warnings);
        self
    }

    pub fn is_empty(&self) -> bool {
        self.errors.is_empty() && self.warnings.is_empty()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompiledWorkflow {
    pub name: WorkflowName,
}

pub struct Compiled {
    pub workflows: Vec<CompiledWorkflow>,
    pub diagnostics: Diagnostics,
}

pub fn compile(raw: &[RawWorkflow], trigger: &Trigger, changed: &ChangedFiles) -> Compiled {
    let (expanded, expand_diag) = expand(raw);
    let (workflows, diagnostics) = expanded
        .iter()
        .map(|workflow| compile_one(workflow, trigger, changed))
        .fold(
            (Vec::new(), expand_diag),
            |(mut workflows, diagnostics), (compiled, diag)| {
                workflows.extend(compiled);
                (workflows, diagnostics.combine(diag))
            },
        );
    Compiled {
        workflows,
        diagnostics,
    }
}

// a file may hold several workflows under a top-level workflows key, each
// named by its key and compiled as if it were a file of that name. mirrors
// workflow.Expand in the spindle
const WORKFLOWS_KEY: &str = "workflows";

fn expand(raw: &[RawWorkflow]) -> (Vec<RawWorkflow>, Diagnostics) {
    let mut diag = Diagnostics::default();
    let mut out: Vec<RawWorkflow> = Vec::with_capacity(raw.len());
    let mut seen: Vec<(String, String)> = Vec::with_capacity(raw.len());
    for file in raw {
        let workflows = match expand_file(file) {
            Ok(workflows) => workflows,
            Err(error) => {
                diag.error(file.name.as_str(), error);
                continue;
            }
        };
        for workflow in workflows {
            if let Some((_, other)) = seen.iter().find(|(name, _)| name == workflow.name.as_str()) {
                diag.error(
                    file.name.as_str(),
                    format!(
                        "workflow \"{}\" is already defined in {other}",
                        workflow.name.as_str()
                    ),
                );
                continue;
            }
            seen.push((
                workflow.name.as_str().to_string(),
                file.name.as_str().to_string(),
            ));
            out.push(workflow);
        }
    }
    (out, diag)
}

fn expand_file(file: &RawWorkflow) -> Result<Vec<RawWorkflow>, String> {
    let unchanged = || {
        Ok(vec![RawWorkflow {
            name: file.name.clone(),
            contents: file.contents.clone(),
        }])
    };
    // compile_one reports what's wrong with a file that doesn't parse, as it always has
    let Ok(serde_norway::Value::Mapping(root)) =
        serde_norway::from_slice::<serde_norway::Value>(&file.contents)
    else {
        return unchanged();
    };
    let Some(workflows) = root.get(WORKFLOWS_KEY) else {
        return unchanged();
    };
    if root.len() != 1 {
        return Err(format!(
            "a file with {WORKFLOWS_KEY} can't have other top-level keys, put them in each workflow"
        ));
    }
    let serde_norway::Value::Mapping(workflows) = workflows else {
        return Err(format!(
            "{WORKFLOWS_KEY} must map workflow names to workflows"
        ));
    };
    if workflows.is_empty() {
        return Err(format!(
            "{WORKFLOWS_KEY} must map workflow names to workflows"
        ));
    }
    workflows
        .iter()
        .map(|(name, body)| {
            let name = match name {
                serde_norway::Value::String(name) if is_workflow_key(name) => name,
                other => {
                    return Err(format!(
                        "workflow name {other:?} must start with a letter or digit and use only letters, digits, '.', '_' and '-'"
                    ));
                }
            };
            if !body.is_mapping() {
                return Err(format!("workflow \"{name}\" must be a mapping"));
            }
            let contents = serde_norway::to_string(body)
                .map_err(|error| format!("workflow \"{name}\": {error}"))?;
            let name = WorkflowName::new(name.clone()).map_err(|error| error.to_string())?;
            Ok(RawWorkflow {
                name,
                contents: contents.into_bytes(),
            })
        })
        .collect()
}

fn is_workflow_key(name: &str) -> bool {
    let mut chars = name.chars();
    let first_ok = chars.next().is_some_and(|c| c.is_ascii_alphanumeric());
    first_ok
        && name.len() <= 128
        && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
}

fn compile_one(
    raw: &RawWorkflow,
    trigger: &Trigger,
    changed: &ChangedFiles,
) -> (Option<CompiledWorkflow>, Diagnostics) {
    let mut diag = Diagnostics::default();
    let parsed = match parse(&raw.contents) {
        Ok(parsed) => parsed,
        Err(error) => {
            diag.error(raw.name.as_str(), error.to_string());
            return (None, diag);
        }
    };
    let matched = match workflow_matches(&parsed.when, trigger, changed) {
        Ok(matched) => matched,
        Err(error) => {
            diag.error(
                raw.name.as_str(),
                format!("failed to execute workflow: {error}"),
            );
            return (None, diag);
        }
    };
    if !matched {
        diag.warning(
            raw.name.as_str(),
            "workflow skipped",
            &format!("didn't match trigger {}", trigger.kind()),
        );
        return (None, diag);
    }
    let depth = match CloneDepth::parse(parsed.clone.depth) {
        Ok(depth) => depth,
        Err(error) => {
            diag.error(raw.name.as_str(), error.to_string());
            return (None, diag);
        }
    };
    analyze_clone(&parsed.clone, depth, raw.name.as_str(), &mut diag);
    if parsed.engine.is_empty() {
        diag.error(raw.name.as_str(), "missing engine");
        return (None, diag);
    }
    match engine_is_named(&parsed.engine) {
        Ok(()) => (
            Some(CompiledWorkflow {
                name: raw.name.clone(),
            }),
            diag,
        ),
        Err(error) => {
            diag.error(raw.name.as_str(), error.to_string());
            (None, diag)
        }
    }
}

fn analyze_clone(clone: &CloneOpts, depth: CloneDepth, path: &str, diag: &mut Diagnostics) {
    if !clone.skip {
        return;
    }
    [
        ("tags", clone.tags.is_some()),
        ("submodules", clone.submodules.is_some()),
        ("depth", depth == CloneDepth::Limited),
    ]
    .into_iter()
    .filter(|(_, set)| *set)
    .for_each(|(key, _)| {
        diag.warning(
            path,
            "invalid configuration",
            &format!("`clone.{key}` has no effect with `clone.skip`"),
        );
    });
}

fn workflow_matches(
    when: &[Constraint],
    trigger: &Trigger,
    changed: &ChangedFiles,
) -> Result<bool, String> {
    if when.is_empty() {
        return Ok(true);
    }
    when.iter()
        .map(|constraint| constraint_matches(constraint, trigger, changed))
        .collect::<Result<Vec<bool>, String>>()
        .map(|results| results.contains(&true))
}

fn constraint_matches(
    constraint: &Constraint,
    trigger: &Trigger,
    changed: &ChangedFiles,
) -> Result<bool, String> {
    match trigger {
        Trigger::Push { ref_name } => {
            let event = constraint.event.0.iter().any(|kind| kind == "push");
            let reference = if let Some(branch) = ref_name.branch_name() {
                glob_set(&constraint.branch.0)?.is_match(branch.as_str())
            } else if let Some(tag) = ref_name.tag_name() {
                glob_set(&constraint.tag.0)?.is_match(tag.as_str())
            } else {
                false
            };
            let globs = glob_set(&constraint.paths.0)?;
            let listed = changed
                .paths()
                .iter()
                .any(|path| globs.is_match(path.as_str()));
            // We aren't the one deciding whether this workflow runs, remember,
            // spindles are, and spindles will decide from the
            // atproto record we will emit.
            let paths = constraint.paths.0.is_empty()
                || listed
                || matches!(changed.listing(), Listing::Truncated);
            Ok(paths && event && reference)
        }
    }
}

fn glob_set(patterns: &[String]) -> Result<GlobSet, String> {
    patterns
        .iter()
        .try_fold(GlobSetBuilder::new(), |mut builder, pattern| {
            GlobBuilder::new(pattern)
                .literal_separator(true)
                .build()
                .map(|glob| {
                    builder.add(glob);
                    builder
                })
                .map_err(|error| error.to_string())
        })
        .and_then(|builder| builder.build().map_err(|error| error.to_string()))
}

fn parse(contents: &[u8]) -> Result<WorkflowFile, serde_norway::Error> {
    serde_norway::from_slice(contents)
}

#[derive(Debug, Default, Deserialize)]
struct WorkflowFile {
    #[serde(default)]
    engine: String,
    #[serde(default)]
    when: Vec<Constraint>,
    #[serde(default)]
    clone: CloneOpts,
}

#[derive(Debug, Default, Deserialize)]
struct Constraint {
    #[serde(default)]
    event: StringList,
    #[serde(default)]
    branch: StringList,
    #[serde(default)]
    tag: StringList,
    #[serde(default)]
    paths: StringList,
}

#[derive(Debug, Default, Deserialize)]
struct CloneOpts {
    #[serde(default)]
    skip: bool,
    #[serde(default)]
    depth: i64,
    #[serde(default)]
    submodules: Option<bool>,
    #[serde(default)]
    tags: Option<bool>,
}

#[derive(Debug, Default)]
struct StringList(Vec<String>);

impl<'de> Deserialize<'de> for StringList {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum OneOrMany {
            One(String),
            Many(Vec<String>),
        }
        Ok(match OneOrMany::deserialize(deserializer)? {
            OneOrMany::One(value) => StringList(vec![value]),
            OneOrMany::Many(values) => StringList(values),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn raw(name: &str, contents: &str) -> RawWorkflow {
        RawWorkflow {
            name: WorkflowName::new(name).unwrap(),
            contents: contents.as_bytes().to_vec(),
        }
    }

    fn changed(values: &[&str]) -> ChangedFiles {
        let mut budget = knot_types::ChangedFilesBudget::new();
        let _ = values
            .iter()
            .try_for_each(|value| budget.admit(knot_types::RepoPath::new(*value).unwrap()));
        budget.finish()
    }

    fn push(reference: &str) -> Trigger {
        Trigger::Push {
            ref_name: RefName::new(reference).unwrap(),
        }
    }

    #[test]
    fn workflow_name_round_trips_through_as_str() {
        let name = WorkflowName::new("test.yml").unwrap();
        assert_eq!(name.as_str(), "test.yml");
        assert_eq!(name, WorkflowName::new("test.yml".to_string()).unwrap());
        assert_ne!(name, WorkflowName::new("ci.yml").unwrap());
    }

    #[test]
    fn a_matching_branch_push_compiles_the_workflow() {
        let workflows = [raw(
            "test.yml",
            "engine: nixery.dev/x\nwhen:\n  - event: push\n    branch: [main]\n",
        )];
        let compiled = compile(&workflows, &push("refs/heads/main"), &ChangedFiles::none());
        assert_eq!(
            compiled
                .workflows
                .iter()
                .map(|workflow| workflow.name.as_str())
                .collect::<Vec<&str>>(),
            vec!["test.yml"]
        );
        assert!(
            compiled.diagnostics.is_empty(),
            "{:?}",
            compiled.diagnostics
        );
    }

    #[test]
    fn a_paths_constraint_matches_changed_files_and_never_their_parent_directories() {
        let changed = changed(&["src/deep/main.rs"]);
        let cases: &[(&str, usize)] = &[
            ("", 1),
            ("\n    paths: ['src/**']", 1),
            ("\n    paths: ['**/main.rs']", 1),
            ("\n    paths: ['docs/**']", 0),
            ("\n    paths: ['src']", 0),
            ("\n    paths: ['*']", 0),
            ("\n    paths: ['docs/**', 'src/**']", 1),
        ];
        cases.iter().for_each(|(constraint, count)| {
            let yaml = format!(
                "engine: nixery.dev/x\nwhen:\n  - event: push\n    branch: ['**']{constraint}\n"
            );
            let compiled = compile(&[raw("ci.yml", &yaml)], &push("refs/heads/main"), &changed);
            assert_eq!(compiled.workflows.len(), *count, "{yaml}");
        });

        let unmatched_branch = compile(
            &[raw(
                "ci.yml",
                "engine: nixery.dev/x\nwhen:\n  - event: push\n    branch: [release]\n    paths: ['[']\n",
            )],
            &push("refs/heads/main"),
            &changed,
        );
        assert!(
            !unmatched_branch.diagnostics.errors.is_empty(),
            "compile reports a malformed paths glob even when the branch already decided the match: {:?}",
            unmatched_branch.diagnostics
        );
    }

    #[test]
    fn a_truncated_listing_assumes_a_paths_match() {
        let yaml = "engine: nixery.dev/x\nwhen:\n  - event: push\n    branch: ['**']\n    paths: ['src/**']\n";
        assert_eq!(
            compile(
                &[raw("ci.yml", yaml)],
                &push("refs/heads/main"),
                &changed(&["docs/only.md"])
            )
            .workflows
            .len(),
            0,
            "a complete listing that misses the globs skips the workflow"
        );

        let assumed = compile(
            &[raw("ci.yml", yaml)],
            &push("refs/heads/main"),
            &ChangedFiles::unknown(),
        );
        assert_eq!(
            assumed.workflows.len(),
            1,
            "a listing the record couldn't hold rules no glob out"
        );
    }

    #[test]
    fn compile_cases() {
        let tag = "engine: nixery.dev/x\nwhen:\n  - event: push\n    tag: ['v*']\n";
        let single_star =
            "engine: nixery.dev/x\nwhen:\n  - event: push\n    branch: ['feature/*']\n";
        let cases: &[(&str, &str, usize, Option<&str>)] = &[
            (
                "engine: nixery.dev/x\nwhen:\n  - event: push\n    branch: [dev]\n",
                "refs/heads/main",
                0,
                Some("workflow skipped"),
            ),
            ("engine: nixery.dev/x\n", "refs/heads/anything", 1, None),
            (
                "when:\n  - event: push\n    branch: ['*']\n",
                "refs/heads/main",
                0,
                Some("missing engine"),
            ),
            (
                "engine: nixery.dev/x\nclone:\n  skip: true\n  submodules: true\n",
                "refs/heads/main",
                1,
                Some("`clone.submodules` has no effect with `clone.skip`"),
            ),
            (
                "engine: nixery.dev/x\nclone:\n  skip: true\n  submodules: false\n",
                "refs/heads/main",
                1,
                Some("`clone.submodules` has no effect with `clone.skip`"),
            ),
            (
                "engine: nixery.dev/x\nclone:\n  skip: true\n  tags: true\n",
                "refs/heads/main",
                1,
                Some("`clone.tags` has no effect with `clone.skip`"),
            ),
            (
                "engine: nixery.dev/x\nclone:\n  skip: true\n",
                "refs/heads/main",
                1,
                None,
            ),
            (
                "engine: nixery.dev/x\nwhen:\n  - event: push\n    branch: '**'\n",
                "refs/heads/feature/x",
                1,
                None,
            ),
            (tag, "refs/tags/v1.0", 1, None),
            (tag, "refs/heads/v1.0", 0, None),
            (single_star, "refs/heads/feature/x", 1, None),
            (single_star, "refs/heads/feature/x/y", 0, None),
        ];
        cases.iter().for_each(|(yaml, reference, count, diag)| {
            let compiled = compile(
                &[raw("ci.yml", yaml)],
                &push(reference),
                &ChangedFiles::none(),
            );
            assert_eq!(compiled.workflows.len(), *count, "{yaml}");
            let messages: Vec<&String> = compiled
                .diagnostics
                .errors
                .iter()
                .chain(compiled.diagnostics.warnings.iter())
                .collect();
            match diag {
                Some(sub) => assert!(
                    messages.iter().any(|message| message.contains(sub)),
                    "{sub}: {messages:?}"
                ),
                None => assert!(
                    compiled.diagnostics.errors.is_empty()
                        && !messages
                            .iter()
                            .any(|message| message.contains("invalid configuration")),
                    "{yaml}: {messages:?}"
                ),
            }
        });
    }

    fn names(compiled: &Compiled) -> Vec<&str> {
        compiled
            .workflows
            .iter()
            .map(|workflow| workflow.name.as_str())
            .collect()
    }

    #[test]
    fn each_workflow_in_a_file_compiles_as_if_it_were_its_own_file() {
        let workflows = [
            raw(
                "ci.yml",
                "workflows:\n  test:\n    engine: namespace\n    when: [{event: push, branch: main}]\n  lint:\n    engine: nixery\n    when: [{event: pull_request, branch: main}]\n",
            ),
            raw(
                "docs.yml",
                "engine: nixery\nwhen: [{event: push, branch: main}]\n",
            ),
        ];
        let compiled = compile(&workflows, &push("refs/heads/main"), &ChangedFiles::none());
        assert!(
            compiled.diagnostics.errors.is_empty(),
            "{:?}",
            compiled.diagnostics.errors
        );
        assert_eq!(names(&compiled), ["test", "docs.yml"]);
        assert!(
            compiled
                .diagnostics
                .warnings
                .iter()
                .any(|w| w.starts_with("warning: lint:"))
        );
    }

    #[test]
    fn a_file_with_workflows_and_other_keys_is_refused() {
        for contents in [
            "engine: nixery\nworkflows:\n  a: {engine: dummy}\n",
            "workflows: [a]\n",
            "workflows: {}\n",
            "workflows:\n  a: run\n",
            "workflows:\n  a/b: {engine: dummy}\n",
            "workflows:\n  .a: {engine: dummy}\n",
        ] {
            let compiled = compile(
                &[raw("ci.yml", contents)],
                &push("refs/heads/main"),
                &ChangedFiles::none(),
            );
            assert!(compiled.workflows.is_empty(), "{contents}");
            assert_eq!(
                compiled.diagnostics.errors.len(),
                1,
                "{contents}: {:?}",
                compiled.diagnostics.errors
            );
        }
    }

    #[test]
    fn a_workflow_name_claimed_twice_keeps_the_first() {
        let workflows = [
            raw("a.yml", "workflows:\n  test: {engine: dummy}\n"),
            raw("b.yml", "workflows:\n  test: {engine: nixery}\n"),
        ];
        let compiled = compile(&workflows, &push("refs/heads/main"), &ChangedFiles::none());
        assert_eq!(names(&compiled), ["test"]);
        assert_eq!(
            compiled.diagnostics.errors,
            ["error: b.yml: workflow \"test\" is already defined in a.yml"]
        );
    }
}
