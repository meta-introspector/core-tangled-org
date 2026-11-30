mod common;

use common::*;

#[tokio::test]
async fn a_comment_on_a_pull_can_be_pinned() {
    let env = Env::new().await;

    let output = env
        .run(&["comment", "create", PULL, "-b", "here", "--commit", COMMIT])
        .await;

    assert!(output.status.success(), "{}", text(&output.stderr));
    let created = env.writes("com.atproto.repo.createRecord").await;
    assert_eq!(created.len(), 1);
    assert_eq!(created[0]["record"]["subject"]["uri"], ticket(PULL));
    assert_eq!(created[0]["record"]["embed"]["commit"]["oid"], COMMIT);
}

#[tokio::test]
async fn a_pin_on_an_issue_is_refused() {
    let env = Env::new().await;

    let output = env
        .run(&["comment", "create", ISSUE, "-b", "here", "--commit", COMMIT])
        .await;

    assert!(!output.status.success());
    let stderr = text(&output.stderr);
    assert!(
        stderr.contains(&format!(
            "{ISSUE} is an issue; --commit only works on a pull request"
        )),
        "{stderr}"
    );
    assert!(env.writes("com.atproto.repo.createRecord").await.is_empty());
}

#[tokio::test]
async fn a_reply_can_not_be_pinned() {
    let env = Env::new().await;

    let output = env
        .run(&["comment", "edit", REPLY, "--commit", COMMIT])
        .await;

    assert!(!output.status.success());
    let stderr = text(&output.stderr);
    assert!(
        stderr.contains("is a reply, and a reply can not be pinned"),
        "{stderr}"
    );
    assert!(stderr.contains("--detach"), "{stderr}");
    assert!(env.writes("com.atproto.repo.putRecord").await.is_empty());
}

#[tokio::test]
async fn a_pinned_comment_can_not_become_a_reply() {
    let env = Env::new().await;

    let output = env
        .run(&["comment", "edit", PINNED, "--reply-to", COMMENT])
        .await;

    assert!(!output.status.success());
    let stderr = text(&output.stderr);
    assert!(stderr.contains("is pinned to ae47abd"), "{stderr}");
    assert!(stderr.contains("--unpin"), "{stderr}");
    assert!(env.writes("com.atproto.repo.putRecord").await.is_empty());
}

#[tokio::test]
async fn an_edit_that_changes_nothing_says_so() {
    let env = Env::new().await;

    let output = env.run(&["comment", "edit", COMMENT, "--unpin"]).await;

    assert!(!output.status.success());
    let stderr = text(&output.stderr);
    assert!(
        stderr.contains(&format!("{COMMENT} is not pinned")),
        "{stderr}"
    );
}

#[tokio::test]
async fn a_reply_to_a_reply_is_refused() {
    let env = Env::new().await;

    let output = env.run(&["comment", "reply", REPLY, "-b", "hi"]).await;

    assert!(!output.status.success());
    let stderr = text(&output.stderr);
    assert!(stderr.contains("replies are one level deep"), "{stderr}");
    assert!(env.writes("com.atproto.repo.createRecord").await.is_empty());
}

#[tokio::test]
async fn a_comment_view_in_json_is_the_comment_as_the_appview_gives_it() {
    let env = Env::new().await;

    let output = env.run(&["comment", "view", PINNED, "-F", "json"]).await;

    assert!(output.status.success(), "{}", text(&output.stderr));
    let shown: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(shown["uri"], comment(PINNED));
    assert_eq!(shown["subject"]["uri"], ticket(PULL));
    assert_eq!(shown["body"]["text"], "hello");
}

#[tokio::test]
async fn a_comment_view_shows_the_comment_and_its_parent() {
    let env = Env::new().await;

    let output = env.run(&["comment", "view", REPLY]).await;

    assert!(output.status.success(), "{}", text(&output.stderr));
    let stdout = text(&output.stdout);
    assert!(
        stdout.starts_with(&format!("comment {REPLY}\n")),
        "{stdout}"
    );
    assert!(stdout.contains(&format!(" {PULL}\n")), "{stdout}");
    assert!(stdout.contains(&format!(" {COMMENT}\n")), "{stdout}");
    assert!(stdout.ends_with("\nhello\n"), "{stdout}");
}

#[tokio::test]
async fn a_comment_view_of_a_missing_comment_says_so() {
    let env = Env::new().await;

    let output = env.run(&["comment", "view", "3mzmissing222"]).await;

    assert!(!output.status.success());
    let stderr = text(&output.stderr);
    assert!(stderr.contains("no comment 3mzmissing222 in"), "{stderr}");
}

#[tokio::test]
async fn an_attached_image_takes_its_place_in_the_body() {
    let env = Env::new().await;
    let shot = env.file("shot.png", PNG);
    let body = format!("| before |\n| --- |\n| ![the menu]({shot}) |");

    let output = env
        .run(&[
            "comment", "create", PULL, "-b", &body, "--attach", &shot, "--json",
        ])
        .await;

    assert!(output.status.success(), "{}", text(&output.stderr));
    let created = env.writes("com.atproto.repo.createRecord").await;
    let written = &created[0]["record"]["body"];
    let link = format!("https://tangled.org/blob/did:plc:repo/{BLOB}");
    assert_eq!(
        written["text"],
        format!("| before |\n| --- |\n| ![the menu]({link}) |")
    );
    let printed: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(printed["attachments"][0]["cid"], BLOB);
    assert_eq!(printed["attachments"][0]["mime"], "image/png");
}

#[tokio::test]
async fn a_comment_can_be_only_an_attachment() {
    let env = Env::new().await;
    let shot = env.file("shot.png", PNG);

    let output = env.run(&["comment", "create", PULL, "-a", &shot]).await;

    assert!(output.status.success(), "{}", text(&output.stderr));
    let created = env.writes("com.atproto.repo.createRecord").await;
    assert_eq!(
        created[0]["record"]["body"]["text"],
        format!("![shot.png](https://tangled.org/blob/did:plc:repo/{BLOB})")
    );
}

#[tokio::test]
async fn an_edit_with_only_an_attachment_keeps_the_text() {
    let env = Env::new().await;
    let shot = env.file("shot.png", PNG);

    let output = env.run(&["comment", "edit", COMMENT, "-a", &shot]).await;

    assert!(output.status.success(), "{}", text(&output.stderr));
    let edited = env.writes("com.atproto.repo.putRecord").await;
    assert_eq!(
        edited[0]["record"]["body"]["text"],
        format!("hello\n\n![shot.png](https://tangled.org/blob/did:plc:repo/{BLOB})")
    );
}

#[tokio::test]
async fn a_file_that_is_not_an_image_is_refused_before_any_upload() {
    let env = Env::new().await;
    let notes = env.file("notes.txt", b"plain words");

    let output = env
        .run(&["comment", "create", PULL, "-b", "see", "-a", &notes])
        .await;

    assert!(!output.status.success());
    let stderr = text(&output.stderr);
    assert!(stderr.contains("only images and mp4 videos"), "{stderr}");
    assert_eq!(env.calls("com.atproto.repo.uploadBlob").await, 0);
    assert!(env.writes("com.atproto.repo.createRecord").await.is_empty());
}

#[tokio::test]
async fn a_comment_needs_a_body_or_an_attachment() {
    let env = Env::new().await;

    let output = env.run(&["comment", "create", PULL]).await;

    assert!(!output.status.success());
    assert!(
        text(&output.stderr).contains("--attach"),
        "{}",
        text(&output.stderr)
    );
}
