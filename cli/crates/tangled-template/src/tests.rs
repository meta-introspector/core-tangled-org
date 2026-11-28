use crate::*;

fn schema() -> Schema {
    Schema::new()
        .with(
            ObjectType::new("Ticket", "a ticket")
                .field("id", Type::object("Id"), "")
                .field("title", Type::String, "")
                .field("state", Type::object("State"), "")
                .field("author", Type::object("Handle"), "")
                .field("labels", Type::list(Type::object("Label")), "")
                .field("comments", Type::list(Type::String), "")
                .field("count", Type::Integer, "")
                .field("created", Type::Timestamp, "")
                .field("commit", Type::CommitId, ""),
        )
        .with(ObjectType::new("Id", "").display("id"))
        .with(
            ObjectType::new("State", "")
                .display("state")
                .label_with_text(),
        )
        .with(
            ObjectType::new("Handle", "")
                .display("handle")
                .field("did", Type::String, ""),
        )
        .with(
            ObjectType::new("Label", "")
                .display("label")
                .field("name", Type::String, "")
                .field("color", Type::String, ""),
        )
}

fn label(name: &str, color: &str) -> Value {
    Value::from(
        Object::new("Label", name)
            .with("name", name)
            .with("color", color),
    )
}

fn ticket(id: &str, title: &str, author: &str, labels: Vec<Value>) -> Value {
    Value::from(
        Object::new("Ticket", title)
            .with("id", Object::new("Id", id))
            .with("title", title)
            .with("state", Object::new("State", "open"))
            .with(
                "author",
                Object::new("Handle", author).with("did", "did:plc:x"),
            )
            .with("labels", Value::list(labels))
            .with(
                "comments",
                Value::list([Value::from("first"), Value::from("second")]),
            )
            .with("count", 3_i64)
            .with(
                "created",
                "2026-11-01T10:00:00Z".parse::<jiff::Timestamp>().unwrap(),
            )
            .with(
                "commit",
                CommitId::new("ae47abd582bb137cfbd234ab33332e4064efc98d", 3),
            ),
    )
}

fn engine() -> Engine {
    let mut engine = Engine::new(schema());
    engine.display("id", Source::new(r##"label("punct", "#") ++ self"##, "id"));
    engine.display("handle", Source::new(r#""@" ++ self"#, "handle"));
    engine.display(
        "label",
        Source::new(
            r#"label("punct", "(") ++ self.name() ++ label("punct", ")")"#,
            "label",
        ),
    );
    engine
}

fn plain(engine: &Engine, text: &str, value: &Value) -> String {
    let template = engine
        .compile(&Source::new(text, "test"), Some("Ticket"))
        .unwrap_or_else(|error| panic!("{error}"));
    render(
        &template.render(value),
        &Palette::new(),
        &Options::default(),
    )
}

fn error(engine: &Engine, text: &str) -> String {
    match engine.compile(&Source::new(text, "test"), Some("Ticket")) {
        Ok(_) => panic!("`{text}` compiled"),
        Err(error) => error.to_string(),
    }
}

fn sample() -> Value {
    ticket(
        "42",
        "crash on push",
        "alice.test",
        vec![label("bug", "#ff0000")],
    )
}

#[test]
fn literals_and_concatenation() {
    let engine = engine();
    assert_eq!(
        plain(&engine, r#""a" ++ 'b' ++ 1 ++ true"#, &sample()),
        "ab1true"
    );
    assert_eq!(plain(&engine, "1 + 2 * 3", &sample()), "7");
    assert_eq!(plain(&engine, "", &sample()), "");
}

#[test]
fn fields_are_keywords_and_methods() {
    let engine = engine();
    assert_eq!(plain(&engine, "title", &sample()), "crash on push");
    assert_eq!(
        plain(&engine, "self.title().upper()", &sample()),
        "CRASH ON PUSH"
    );
    assert_eq!(plain(&engine, "author.did()", &sample()), "did:plc:x");
}

#[test]
fn types_render_through_their_display_templates() {
    let engine = engine();
    assert_eq!(
        plain(
            &engine,
            r#"id ++ " " ++ author ++ " " ++ labels"#,
            &sample()
        ),
        "#42 @alice.test (bug)"
    );
    assert_eq!(plain(&engine, "state", &sample()), "open");
}

#[test]
fn rows_line_up_and_drop_trailing_space() {
    let engine = engine();
    let template = engine
        .compile(
            &Source::new("row(id, title, author, labels)", "test"),
            Some("Ticket"),
        )
        .unwrap();
    let mut document = Styled::new();
    for value in [
        sample(),
        ticket("7", "short", "bob.test", vec![]),
        ticket(
            "1234",
            "a much longer title",
            "carol.example.com",
            vec![label("enhancement", "")],
        ),
    ] {
        document.push(template.render(&value));
    }
    let text = render(&document, &Palette::new(), &Options::default());
    assert_eq!(
        text,
        "#42    crash on push        @alice.test         (bug)\n\
         #7     short                @bob.test\n\
         #1234  a much longer title  @carol.example.com  (enhancement)\n"
    );
}

#[test]
fn rows_shrink_to_the_terminal_width() {
    let engine = engine();
    let template = engine
        .compile(
            &Source::new("row(id, title, author)", "test"),
            Some("Ticket"),
        )
        .unwrap();
    let value = ticket(
        "1",
        "a title that is far too long to fit",
        "al.test",
        vec![],
    );
    let options = Options {
        width: Some(30),
        ..Options::default()
    };
    let text = render(&template.render(&value), &Palette::new(), &options);
    assert_eq!(text, "#1  a title that is…  @al.test\n");
    assert!(unicode_width::UnicodeWidthStr::width(text.trim_end()) <= 30);
}

#[test]
fn the_first_column_is_never_cut() {
    let engine = engine();
    let template = engine
        .compile(
            &Source::new("row(id, title, author)", "test"),
            Some("Ticket"),
        )
        .unwrap();
    let value = ticket(
        "3mzakfuhe2222",
        "a title that is far too long to fit",
        "al.test",
        vec![],
    );
    let options = Options {
        width: Some(30),
        ..Options::default()
    };
    let text = render(&template.render(&value), &Palette::new(), &options);
    assert!(text.starts_with("#3mzakfuhe2222  "), "{text}");
}

#[test]
fn text_between_rows_starts_a_new_table() {
    let engine = engine();
    let rows = engine
        .compile(&Source::new("row(id, title)", "test"), Some("Ticket"))
        .unwrap();
    let mut document = rows.render(&sample());
    document.push(rows.render(&ticket("7", "x", "b", vec![])));
    document.push_str("--\n");
    document.push(rows.render(&ticket("123456", "y", "c", vec![])));
    let text = render(&document, &Palette::new(), &Options::default());
    assert_eq!(text, "#42  crash on push\n#7   x\n--\n#123456  y\n");
}

#[test]
fn colors_follow_labels_and_hex_values() {
    let engine = engine();
    let mut palette = Palette::new();
    palette
        .rule(
            "punct",
            &StyleSpec::Table(StyleTable {
                dim: Some(true),
                ..StyleTable::default()
            }),
        )
        .unwrap();
    palette
        .rule("state open", &StyleSpec::Color("green".into()))
        .unwrap();
    palette
        .rule("id", &StyleSpec::Color("cyan".into()))
        .unwrap();
    let options = Options {
        color: true,
        ..Options::default()
    };
    let render_with = |text: &str| {
        let template = engine
            .compile(&Source::new(text, "test"), Some("Ticket"))
            .unwrap();
        render(&template.render(&sample()), &palette, &options)
    };
    assert_eq!(render_with("state"), "\x1b[32mopen\x1b[0m");
    assert_eq!(
        render_with("id"),
        "\x1b[2m\x1b[36m#\x1b[0m\x1b[36m42\x1b[0m"
    );
    assert_eq!(
        render_with("color('#a855f7', \"·\")"),
        "\x1b[38;2;168;85;247m·\x1b[0m"
    );
    assert_eq!(
        render_with("background('#ef4444', \" bug \")"),
        "\x1b[38;2;255;255;255m\x1b[48;2;239;68;68m bug \x1b[0m"
    );
    assert_eq!(
        render_with("background('#fde047', \"x\")"),
        "\x1b[38;2;0;0;0m\x1b[48;2;253;224;71mx\x1b[0m"
    );
    assert!(
        palette
            .rule("x", &StyleSpec::Color("plaid".into()))
            .is_err()
    );
}

#[test]
fn aliases_come_from_jj_dsl() {
    let mut engine = engine();
    engine.alias("shout(x)", r#"x.upper() ++ "!""#).unwrap();
    engine.alias("headline", "shout(title)").unwrap();
    assert_eq!(plain(&engine, "headline", &sample()), "CRASH ON PUSH!");
    engine.alias("loop", "loop").unwrap();
    assert!(error(&engine, "loop").contains("expanded recursively"));
}

#[test]
fn errors_point_at_the_problem_and_suggest_names() {
    let engine = engine();
    let message = error(&engine, "titel");
    assert!(message.starts_with("invalid template in test"), "{message}");
    assert!(
        message.contains("Keyword `titel` doesn't exist"),
        "{message}"
    );
    assert!(
        message.contains("hint: did you mean") && message.contains("`title`"),
        "{message}"
    );
    assert!(
        error(&engine, "title.uper()").contains("Method `uper` doesn't exist for type `String`")
    );
    assert!(error(&engine, "ifx(1, 2)").contains("Function `ifx` doesn't exist"));
    assert!(
        error(&engine, r#"count ++ ("a" + 1)"#).contains("Expected expression of type `Integer`")
    );
    assert!(error(&engine, r#"title ++"#).contains("1:9"));
    assert!(error(&engine, "if(count, 1)").contains("Expected expression of type `Boolean`"));
}

#[test]
fn display_errors_name_their_own_origin() {
    let mut engine = engine();
    engine.display("handle", Source::new("nope", "formats.mine.handle"));
    assert!(error(&engine, "author").starts_with("invalid template in formats.mine.handle"));
}

#[test]
fn usage_records_fields_and_skips_dead_branches() {
    let mut engine = engine();
    engine.constant("show_comments", false);
    let compile = |engine: &Engine, text: &str| {
        engine
            .compile(&Source::new(text, "test"), Some("Ticket"))
            .unwrap()
    };
    let template = compile(&engine, "if(show_comments, comments.join(\", \"), title)");
    assert!(template.uses("Ticket", "title"));
    assert!(!template.uses("Ticket", "comments"));
    assert!(!compile(&engine, "show_comments && comments").uses("Ticket", "comments"));
    assert!(compile(&engine, "labels").uses("Label", "name"));
    assert!(!compile(&engine, "labels.len()").uses("Label", "name"));
    engine.constant("show_comments", true);
    assert!(
        compile(&engine, "if(show_comments, comments.join(\", \"))").uses("Ticket", "comments")
    );
}

#[test]
fn lists_map_filter_and_join() {
    let engine = engine();
    let value = ticket(
        "1",
        "t",
        "a",
        vec![label("bug", ""), label("docs", ""), label("bugfix", "")],
    );
    assert_eq!(
        plain(&engine, r#"labels.map(|l| l.name()).join(",")"#, &value),
        "bug,docs,bugfix"
    );
    assert_eq!(
        plain(
            &engine,
            r#"labels.filter(|l| l.name().contains(glob:"bug*")).len()"#,
            &value
        ),
        "2"
    );
    assert_eq!(
        plain(&engine, r#"labels.any(|l| l.name() == "docs")"#, &value),
        "true"
    );
    assert_eq!(
        plain(
            &engine,
            r#"labels.take(1) ++ "|" ++ labels.skip(2)"#,
            &value
        ),
        "(bug)|(bugfix)"
    );
    assert_eq!(plain(&engine, "labels.first().name()", &value), "bug");
}

#[test]
fn strings_and_timestamps() {
    let engine = engine();
    assert_eq!(
        plain(
            &engine,
            r#"title.substr(0, 5) ++ "|" ++ title.substr(-4)"#,
            &sample()
        ),
        "crash|push"
    );
    assert_eq!(
        plain(&engine, r#"title.replace(" ", "_")"#, &sample()),
        "crash_on_push"
    );
    assert_eq!(plain(&engine, r#"created.format("%Y")"#, &sample()), "2026");
    assert!(plain(&engine, "created.ago()", &sample()).ends_with("ago"));
    assert!(error(&engine, r#"created.format("%")"#).contains("Invalid time format"));
}

#[test]
fn layout_functions() {
    let engine = engine();
    assert_eq!(
        plain(&engine, r#"pad_start(6, "ab") ++ "|""#, &sample()),
        "    ab|"
    );
    assert_eq!(
        plain(&engine, r#"pad_end(4, "ab", "-") ++ "|""#, &sample()),
        "ab--|"
    );
    assert_eq!(
        plain(&engine, r#"truncate_end(6, title, "…")"#, &sample()),
        "crash…"
    );
    assert_eq!(
        plain(&engine, r#"indent("> ", "a\n\nb")"#, &sample()),
        "> a\n\n> b"
    );
    assert_eq!(
        plain(&engine, r#"separate(" · ", "a", "", "b")"#, &sample()),
        "a · b"
    );
    assert_eq!(plain(&engine, r#"surround("(", ")", "")"#, &sample()), "");
    assert_eq!(plain(&engine, r#"coalesce("", "x")"#, &sample()), "x");
    assert_eq!(
        plain(&engine, r#"if(count > 2, "many", "few")"#, &sample()),
        "many"
    );
    assert_eq!(plain(&engine, r#"stringify(id).len()"#, &sample()), "3");
    assert_eq!(
        plain(&engine, r#"json(labels.map(|l| l.name()))"#, &sample()),
        r#"["bug"]"#
    );
}

#[test]
fn objects_compare_with_strings() {
    let engine = engine();
    assert_eq!(
        plain(&engine, r#"if(state == "open", "yes", "no")"#, &sample()),
        "yes"
    );
}

#[test]
fn commit_ids_have_the_jj_methods() {
    let engine = engine();
    let value = sample();
    assert_eq!(
        plain(&engine, "commit", &value),
        "ae47abd582bb137cfbd234ab33332e4064efc98d"
    );
    assert_eq!(
        plain(&engine, "commit.normal_hex()", &value),
        "ae47abd582bb137cfbd234ab33332e4064efc98d"
    );
    assert_eq!(plain(&engine, "commit.short()", &value), "ae47abd582bb");
    assert_eq!(plain(&engine, "commit.short(4)", &value), "ae47");
    assert_eq!(plain(&engine, "commit.shortest()", &value), "ae4");
    assert_eq!(plain(&engine, "commit.shortest(8)", &value), "ae47abd5");
    assert_eq!(plain(&engine, "commit.shortest(1)", &value), "ae4");
    assert_eq!(plain(&engine, "commit.shortest(8).prefix()", &value), "ae4");
    assert_eq!(plain(&engine, "commit.shortest(8).rest()", &value), "7abd5");
    assert_eq!(
        plain(&engine, "commit.shortest(6).upper()", &value),
        "AE47AB"
    );
    assert_eq!(
        plain(&engine, "commit.shortest(6).upper().lower()", &value),
        "ae47ab"
    );
    assert_eq!(
        plain(
            &engine,
            r#"if(commit == "ae47abd582bb137cfbd234ab33332e4064efc98d", "same")"#,
            &value
        ),
        "same"
    );
    assert!(
        error(&engine, "commit.longest()").contains("CommitId"),
        "{}",
        error(&engine, "commit.longest()")
    );
    assert!(error(&engine, r#"commit.short("x")"#).contains("Integer"));
}

#[test]
fn shortest_prefixes_are_labelled_for_colors() {
    let engine = engine();
    let template = engine
        .compile(&Source::new("commit.shortest(6)", "test"), Some("Ticket"))
        .unwrap();
    let mut palette = Palette::new();
    palette
        .rule("prefix", &StyleSpec::Color("blue".into()))
        .unwrap();
    palette
        .rule("rest", &StyleSpec::Color("bright black".into()))
        .unwrap();
    let text = render(
        &template.render(&sample()),
        &palette,
        &Options {
            color: true,
            ..Options::default()
        },
    );
    assert_eq!(text, "\x1b[34mae4\x1b[0m\x1b[90m7ab\x1b[0m");
}

#[test]
fn unique_prefixes_are_found_among_the_ids_given() {
    let ids = CommitId::unique_among(["abc123", "abd456", "f00", "abc123", "ABC999"]);
    let shortest: Vec<String> = ids
        .iter()
        .map(|id| {
            let found = id.shortest(0);
            format!("{}{}", found.prefix, found.rest)
        })
        .collect();
    assert_eq!(shortest, ["abc1", "abd", "f", "abc1", "abc9"]);
    assert_eq!(CommitId::unique_among(["only"])[0].shortest(0).prefix, "o");
    assert_eq!(
        CommitId::new("", 4).shortest(8),
        ShortestIdPrefix::default()
    );
}
