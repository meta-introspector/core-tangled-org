use std::collections::BTreeMap;

use serde_json::json;
use tangled_template::{Options, StyleSpec, Value, render};

use crate::pipelines::{duration_text, overall_status};
use crate::*;

const DEFAULTS: &str = include_str!("../../../src/config/defaults.toml");

#[derive(serde::Deserialize)]
struct Defaults {
    formats: BTreeMap<String, FormatDef>,
    #[serde(rename = "template-aliases")]
    aliases: BTreeMap<String, String>,
    colors: BTreeMap<String, StyleSpec>,
}

fn defaults() -> Defaults {
    toml::from_str(DEFAULTS).unwrap()
}

fn renderer(defaults: &Defaults, format: &str, show_comments: bool) -> Renderer {
    let theme = Theme {
        formats: &defaults.formats,
        aliases: &defaults.aliases,
        colors: &defaults.colors,
    };
    let choice = Choice::parse(format, &defaults.formats);
    Renderer::new(
        theme,
        &choice,
        &[("show_comments", Value::Boolean(show_comments))],
    )
    .unwrap_or_else(|error| panic!("{error}"))
}

fn raw_ticket(
    rkey: &str,
    title: &str,
    handle: &str,
    labels: &[&str],
    comments: i64,
) -> serde_json::Value {
    json!({
        "uri": format!("at://did:plc:repo/org.tangled.track.ticket/{rkey}"),
        "author": { "did": format!("did:plc:{handle}"), "handle": handle },
        "state": "open",
        "commentCount": comments,
        "value": {
            "title": { "text": title },
            "body": { "text": "steps:\n1. push\n2. watch it fail" },
            "tangledLabels": labels.iter().map(|key| json!({ "key": key })).collect::<Vec<_>>(),
            "assignees": ["did:plc:bob"],
            "createdAt": jiff::Timestamp::now().checked_sub(jiff::SignedDuration::from_hours(50)).unwrap().to_string(),
        }
    })
}

fn label_defs() -> Vec<LabelDef> {
    vec![
        LabelDef {
            key: "bug".into(),
            name: "bug".into(),
            color: Some((0xef, 0x44, 0x44)),
        },
        LabelDef {
            key: "enhancement".into(),
            name: "enhancement".into(),
            color: None,
        },
    ]
}

fn tickets() -> Vec<Value> {
    let defs = label_defs();
    [
        raw_ticket(
            "14",
            "Update the remote url if it changed",
            "oppi.li",
            &["bug"],
            2,
        ),
        raw_ticket("13", "Support for GitHub Enterprise", "alice.test", &[], 0),
        raw_ticket(
            "8",
            "Add an easier upgrade command",
            "bob.example.com",
            &["bug", "enhancement"],
            1,
        ),
    ]
    .iter()
    .map(|raw| {
        let parsed = Ticket::from_value(raw).unwrap();
        ticket(
            Kind::Issue,
            &parsed,
            Extras {
                url: Some("https://tangled.org/alice.test/core/issues/1"),
                repo: "alice.test/core",
                labels: &defs,
                ..Extras::default()
            },
        )
    })
    .collect()
}

fn list_text(renderer: &Renderer, color: bool) -> String {
    let item = renderer.template(Slot::TicketList).unwrap().unwrap();
    let header = renderer.template(Slot::TicketListHeader).unwrap();
    let values = tickets();
    let listing = listing("issues", values.len());
    let document = list(header.as_ref().map(|h| (h, &listing)), &item, &values);
    render(
        &document,
        renderer.palette(),
        &Options {
            color: color && renderer.allows_color(),
            ..Options::default()
        },
    )
}

#[test]
fn default_list_is_a_gh_style_table() {
    let defaults = defaults();
    assert_eq!(
        list_text(&renderer(&defaults, "default", false), false),
        "14  Update the remote url if it changed  @oppi.li       bug \n\
         13  Support for GitHub Enterprise        @alice.test\n\
         8   Add an easier upgrade command        @bob.exampl…   bug   enhancement \n"
    );
}

#[test]
fn default_list_colors_ids_and_label_chips() {
    let defaults = defaults();
    let text = list_text(&renderer(&defaults, "default", false), true);
    let first = text.lines().next().unwrap();
    assert!(first.starts_with("\x1b[36m14\x1b[0m  "), "{first:?}");
    assert!(
        first.contains("\x1b[38;2;255;255;255m\x1b[48;2;239;68;68m bug \x1b[0m"),
        "{first:?}"
    );
    let last = text.lines().last().unwrap();
    assert!(
        last.contains("\x1b[30m\x1b[107m enhancement \x1b[0m"),
        "{last:?}"
    );
}

#[test]
fn markdown_list_has_a_header_and_no_color() {
    let defaults = defaults();
    let renderer = renderer(&defaults, "markdown", false);
    assert!(!renderer.allows_color());
    let text = list_text(&renderer, true);
    let mut lines = text.lines();
    assert_eq!(
        lines.next(),
        Some("| id | state | title | author | comments | opened |")
    );
    assert_eq!(lines.next(), Some("|---|---|---|---|---|---|"));
    let row = lines.next().unwrap();
    assert!(
        row.starts_with("| `14` | open | Update the remote url if it changed | oppi.li | 2 | "),
        "{row}"
    );
    assert!(!text.contains('\x1b'));
}

#[test]
fn default_view_lines_up_its_fields() {
    let defaults = defaults();
    let renderer = renderer(&defaults, "default", false);
    let template = renderer.template(Slot::TicketView).unwrap().unwrap();
    let mut handles = std::collections::HashMap::new();
    handles.insert("did:plc:bob".to_owned(), "bob.test".to_owned());
    let raw = raw_ticket("14", "Update the remote url", "oppi.li", &["bug"], 2);
    let value = ticket(
        Kind::Issue,
        &Ticket::from_value(&raw).unwrap(),
        Extras {
            url: Some("https://tangled.org/x/y/issues/14"),
            labels: &label_defs(),
            handles: Some(&handles),
            ..Extras::default()
        },
    );
    let text = render(
        &single(&template, &value),
        renderer.palette(),
        &Options::default(),
    );
    assert_eq!(
        text,
        "Update the remote url 14\n\
         \n\
         state      open\n\
         author     @oppi.li\n\
         opened     2 days ago\n\
         labels      bug \n\
         assignees  @bob.test\n\
         comments   2\n\
         \nsteps:\n1. push\n2. watch it fail\n\
         \n\
         view this issue on tangled: https://tangled.org/x/y/issues/14\n"
    );
    assert!(!template.uses("Ticket", "comments"));
    assert!(template.uses("Ticket", "assignees"));
}

#[test]
fn comments_are_used_only_when_asked_for() {
    let defaults = defaults();
    for format in ["default", "markdown"] {
        assert!(
            !renderer(&defaults, format, false)
                .template(Slot::TicketView)
                .unwrap()
                .unwrap()
                .uses("Ticket", "comments")
        );
        assert!(
            renderer(&defaults, format, true)
                .template(Slot::TicketView)
                .unwrap()
                .unwrap()
                .uses("Ticket", "comments")
        );
    }
    let list = renderer(&defaults, "default", false)
        .template(Slot::TicketList)
        .unwrap()
        .unwrap();
    assert!(list.uses("Label", "name") && list.uses("Label", "color"));
    assert!(!list.uses("Ticket", "comments") && !list.uses("Ticket", "assignees"));
    let markdown = renderer(&defaults, "markdown", false)
        .template(Slot::TicketList)
        .unwrap()
        .unwrap();
    assert!(!markdown.uses("Label", "name"));
}

#[test]
fn inline_templates_replace_the_main_slot_and_keep_displays() {
    let defaults = defaults();
    let renderer = renderer(
        &defaults,
        r#"id ++ " " ++ state ++ " " ++ title.upper()"#,
        false,
    );
    assert!(renderer.template(Slot::TicketListHeader).unwrap().is_none());
    let text = list_text(&renderer, false);
    assert_eq!(
        text.lines().next(),
        Some("14 open UPDATE THE REMOTE URL IF IT CHANGED")
    );
}

#[test]
fn named_formats_inherit_from_default() {
    let mut defaults = defaults();
    defaults.formats.insert(
        "compact".into(),
        FormatDef {
            color: None,
            templates: [
                (
                    "ticket_list".to_owned(),
                    "row(id, labels.map(|l| l.name()).join(\",\"), title)".to_owned(),
                ),
                ("id".to_owned(), "self.key()".to_owned()),
            ]
            .into(),
        },
    );
    let text = list_text(&renderer(&defaults, "compact", false), false);
    assert_eq!(
        text.lines().last(),
        Some("8   bug,enhancement  Add an easier upgrade command")
    );
}

#[test]
fn bad_templates_report_where_they_came_from() {
    let mut defaults = defaults();
    defaults
        .formats
        .get_mut("default")
        .unwrap()
        .templates
        .insert("handle".into(), "nme".into());
    let theme = Theme {
        formats: &defaults.formats,
        aliases: &defaults.aliases,
        colors: &defaults.colors,
    };
    let renderer = Renderer::new(theme, &Choice::Named("default".into()), &[]).unwrap();
    let error = renderer
        .template(Slot::TicketList)
        .err()
        .unwrap()
        .to_string();
    assert!(
        error.starts_with("invalid template in formats.default.handle"),
        "{error}"
    );
    assert!(error.contains("`name`"), "{error}");
    let inline = Renderer::new(theme, &Choice::parse("titl", &defaults.formats), &[]).unwrap();
    assert!(
        inline
            .template(Slot::TicketList)
            .err()
            .unwrap()
            .to_string()
            .starts_with("invalid template in the -F template")
    );
}

#[test]
fn comment_author_is_the_editor() {
    let raw = json!({ "uri": "at://did:plc:repo/org.tangled.feed.comment/1", "editor": "did:plc:bob", "createdAt": "x" });
    assert_eq!(Comment::from_value(&raw).unwrap().author.did, "did:plc:bob");
    let bare = json!({ "uri": "at://did:plc:repo/org.tangled.feed.comment/1", "createdAt": "x" });
    assert_eq!(
        Comment::from_value(&bare).unwrap().author.did,
        "did:plc:repo"
    );
}

fn sample_pipelines() -> Vec<Value> {
    let created = jiff::Timestamp::now()
        .checked_sub(jiff::SignedDuration::from_hours(3))
        .unwrap()
        .to_string();
    let run = |name: &str, status: &str, secs: Option<u64>, error: &str| WorkflowFields {
        name: name.into(),
        status: status.into(),
        duration_secs: secs,
        error: error.into(),
        path: format!(".tangled/workflows/{name}"),
        url: String::new(),
    };
    let fields = [
        PipelineFields {
            id: "3n35vybsr2a22".into(),
            commit: "555c58a4f00dfeed".into(),
            trigger: "pull request".into(),
            git_ref: "master".into(),
            source: "alice.test/core:fix-lint".into(),
            created: Some(created.clone()),
            url: "https://tangled.org/tangled.org/core/pipelines/3n35vybsr2a22/workflow/fmt.yml"
                .into(),
            repo: "tangled.org/core".into(),
            workflows: vec![
                run("fmt.yml", "success", Some(32), ""),
                run(
                    "commit-lint.yml",
                    "failed",
                    Some(99),
                    "The step exited with code 1.",
                ),
            ],
            ..PipelineFields::default()
        },
        PipelineFields {
            id: "3n35v5fyujt22".into(),
            commit: "a54dca5f00000000".into(),
            trigger: "push".into(),
            git_ref: "master".into(),
            created: Some(created),
            repo: "tangled.org/core".into(),
            workflows: vec![
                run("test.yml", "running", None, ""),
                run("fmt.yml", "success", Some(3700), ""),
            ],
            ..PipelineFields::default()
        },
    ];
    pipelines(&fields)
}

fn pipeline_text(renderer: &Renderer, slot: Slot, color: bool) -> String {
    let values = sample_pipelines();
    let template = renderer.template(slot).unwrap().unwrap();
    let document = match slot {
        Slot::PipelineView => single(&template, &values[0]),
        _ => {
            let header = renderer.template(Slot::PipelineListHeader).unwrap();
            let listing = listing("pipelines", values.len());
            list(header.as_ref().map(|h| (h, &listing)), &template, &values)
        }
    };
    render(
        &document,
        renderer.palette(),
        &Options {
            color: color && renderer.allows_color(),
            ..Options::default()
        },
    )
}

#[test]
fn overall_status_prefers_work_in_progress_then_failures() {
    assert_eq!(overall_status(["success", "running", "failed"]), "running");
    assert_eq!(overall_status(["success", "failed"]), "failed");
    assert_eq!(overall_status(["success", "success"]), "success");
    assert_eq!(overall_status(["success", "mystery"]), "success");
    assert_eq!(overall_status(["mystery"]), "unknown");
    assert_eq!(overall_status([]), "pending");
}

#[test]
fn durations_read_like_a_clock() {
    assert_eq!(duration_text(42), "42s");
    assert_eq!(duration_text(99), "1m 39s");
    assert_eq!(duration_text(3700), "1h 1m");
}

#[test]
fn default_pipeline_list_is_a_table() {
    let defaults = defaults();
    assert_eq!(
        pipeline_text(
            &renderer(&defaults, "default", false),
            Slot::PipelineList,
            false
        ),
        "3n35vybsr2a22  1/2  ✗  failed   pull request  master  ← alice.test/core:fix-lint  555c58a4  3 hours ago\n\
         3n35v5fyujt22  1/2  ●  running  push          master                              a54dca5f  3 hours ago\n"
    );
}

#[test]
fn default_pipeline_list_colors_statuses() {
    let defaults = defaults();
    let text = pipeline_text(
        &renderer(&defaults, "default", false),
        Slot::PipelineList,
        true,
    );
    let first = text.lines().next().unwrap();
    assert!(first.contains("\x1b[31m✗\x1b[0m"), "{first:?}");
    assert!(first.contains("\x1b[31mfailed\x1b[0m"), "{first:?}");
}

#[test]
fn default_pipeline_view_lists_workflows() {
    let defaults = defaults();
    let text = pipeline_text(
        &renderer(&defaults, "default", false),
        Slot::PipelineView,
        false,
    );
    assert_eq!(
        text,
        "pipeline 3n35vybsr2a22 ✗ failed\n\
         \n\
         trigger  pull request\n\
         ref      master\n\
         source   alice.test/core:fix-lint\n\
         commit   555c58a4f00dfeed\n\
         created  3 hours ago\n\
         \n\
         ✓ success  fmt.yml          32s\n\
         ✗ failed   commit-lint.yml  1m 39s  The step exited with code 1.\n\
         \n\
         view this pipeline on tangled: https://tangled.org/tangled.org/core/pipelines/3n35vybsr2a22/workflow/fmt.yml\n"
    );
}

#[test]
fn markdown_pipelines_are_tables() {
    let defaults = defaults();
    let markdown = renderer(&defaults, "markdown", false);
    let list = pipeline_text(&markdown, Slot::PipelineList, true);
    assert!(
        list.starts_with("| id | passed | status | trigger |"),
        "{list}"
    );
    assert!(
        list.contains("| 3n35vybsr2a22 | 1/2 | failed | pull request | master | alice.test/core:fix-lint | 555c58a4 |"),
        "{list}"
    );
    assert!(!list.contains('\x1b'), "{list}");
    let view = pipeline_text(&markdown, Slot::PipelineView, true);
    assert!(view.starts_with("# Pipeline 3n35vybsr2a22\n"), "{view}");
    assert!(
        view.contains("| commit-lint.yml | failed | 1m 39s | The step exited with code 1. |"),
        "{view}"
    );
}

fn raw_comment(rkey: &str, text: &str, extra: serde_json::Value) -> Comment {
    let mut raw = json!({
        "uri": format!("at://did:plc:repo/org.tangled.feed.comment/{rkey}"),
        "body": { "text": text },
        "editor": "did:plc:bob",
        "createdAt": "2026-11-20T10:00:00Z",
    });
    raw.as_object_mut()
        .unwrap()
        .extend(extra.as_object().unwrap().clone());
    Comment::from_value(&raw).unwrap()
}

#[test]
fn replies_follow_their_parent_and_pins_show_the_commit() {
    let defaults = defaults();
    let comments = [
        raw_comment("3mzfirst22222", "first", json!({})),
        raw_comment(
            "3mzpinned2222",
            "pinned",
            json!({ "embed": { "repo": "did:plc:repo", "commit": "ae47abd582bb137cfbd234ab33332e4064efc98d" } }),
        ),
        raw_comment(
            "3mzreply22222",
            "reply",
            json!({ "replyTo": { "uri": "at://did:plc:repo/org.tangled.feed.comment/3mzfirst22222", "cid": "x" } }),
        ),
    ];
    let raw = raw_ticket("a-b_c.d:e~f", "Fix it", "oppi.li", &[], 3);
    let value = ticket(
        Kind::Pull,
        &Ticket::from_value(&raw).unwrap(),
        Extras {
            comments: Some(&comments),
            ..Extras::default()
        },
    );
    for (format, expected) in [
        (
            "default",
            [
                " 3mzfirst22222\nfirst\n",
                "\n    did:plc:bob · ",
                " · pinned to ae47abd 3mzpinned2222\npinned\n",
            ],
        ),
        (
            "markdown",
            [
                " · `3mzfirst22222`\n\nfirst\n",
                "### ↳ did:plc:bob · ",
                " · pinned to `ae47abd` · `3mzpinned2222`\n\npinned\n",
            ],
        ),
    ] {
        let renderer = renderer(&defaults, format, true);
        let template = renderer.template(Slot::TicketView).unwrap().unwrap();
        let text = render(
            &single(&template, &value),
            renderer.palette(),
            &Options::default(),
        );
        let at: Vec<usize> = expected
            .iter()
            .map(|part| {
                text.find(part)
                    .unwrap_or_else(|| panic!("{format}: no {part:?} in\n{text}"))
            })
            .collect();
        assert!(at.is_sorted(), "{format}: comments out of order in\n{text}");
    }
}

#[test]
fn markdown_front_matter_quotes_the_id() {
    let defaults = defaults();
    let renderer = renderer(&defaults, "markdown", false);
    let template = renderer.template(Slot::TicketView).unwrap().unwrap();
    for rkey in ["true", "42", "a-b_c.d:e~f"] {
        let raw = raw_ticket(rkey, "Fix it", "oppi.li", &[], 0);
        let value = ticket(
            Kind::Issue,
            &Ticket::from_value(&raw).unwrap(),
            Extras::default(),
        );
        let text = render(
            &single(&template, &value),
            renderer.palette(),
            &Options::default(),
        );
        assert!(text.contains(&format!("\nid: \"{rkey}\"\n")), "{text}");
    }
}

#[test]
fn comment_view_shows_the_ticket_the_pin_and_the_link() {
    let defaults = defaults();
    let mut comment = raw_comment(
        "3mzpinned2222",
        "looks good",
        json!({
            "subject": { "uri": "at://did:plc:repo/org.tangled.track.ticket/17", "cid": "x" },
            "embed": { "repo": "did:plc:repo", "commit": "ae47abd582bb137cfbd234ab33332e4064efc98d" },
        }),
    );
    comment.author.handle = Some("bob.test".to_owned());
    let value = comment_view(
        &comment,
        CommentExtras {
            kind: Some(Kind::Pull),
            ticket_title: "Fix the push",
            url: Some("https://tangled.org/x/y/pulls/17#comment-3mzpinned2222"),
        },
    );
    let text = |format: &str| {
        let renderer = renderer(&defaults, format, false);
        let template = renderer.template(Slot::CommentView).unwrap().unwrap();
        render(
            &single(&template, &value),
            renderer.palette(),
            &Options::default(),
        )
    };

    let default = text("default");
    assert!(
        default.starts_with("comment 3mzpinned2222\n\non         17 Fix the push\n"),
        "{default}"
    );
    assert!(default.contains("\nauthor     @bob.test\n"), "{default}");
    assert!(default.contains("\npinned to  ae47abd\n"), "{default}");
    assert!(!default.contains("reply to"), "{default}");
    assert!(
        default.ends_with(
            "\nlooks good\n\nview this comment on tangled: https://tangled.org/x/y/pulls/17#comment-3mzpinned2222\n"
        ),
        "{default}"
    );

    let markdown = text("markdown");
    for line in [
        "---\nid: \"3mzpinned2222\"\n",
        "\nticket: \"17\"\nkind: pull request\nauthor: bob.test\n",
        "\ncommit: ae47abd582bb137cfbd234ab33332e4064efc98d\n",
        "\nuri: at://did:plc:repo/org.tangled.feed.comment/3mzpinned2222\n---\n\nlooks good\n",
    ] {
        assert!(markdown.contains(line), "no {line:?} in\n{markdown}");
    }
}

#[test]
fn comment_view_without_its_ticket_shows_the_id_alone() {
    let defaults = defaults();
    let comment = raw_comment(
        "3mzreply22222",
        "",
        json!({
            "subject": { "uri": "at://did:plc:repo/org.tangled.track.ticket/42", "cid": "x" },
            "replyTo": { "uri": "at://did:plc:repo/org.tangled.feed.comment/3mzfirst22222", "cid": "x" },
        }),
    );
    let value = comment_view(&comment, CommentExtras::default());
    let renderer = renderer(&defaults, "default", false);
    let template = renderer.template(Slot::CommentView).unwrap().unwrap();
    let text = render(
        &single(&template, &value),
        renderer.palette(),
        &Options::default(),
    );
    assert!(text.contains("\non        42\n"), "{text}");
    assert!(text.contains("\nreply to  3mzfirst22222\n"), "{text}");
    assert!(text.ends_with("\nno text\n"), "{text}");
}
