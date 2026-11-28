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
async fn unpin_and_detach_remove_the_pin_and_the_parent() {
    let env = Env::new().await;

    let unpinned = env.run(&["comment", "edit", PINNED, "--unpin"]).await;
    let detached = env.run(&["comment", "edit", REPLY, "--detach"]).await;

    assert!(unpinned.status.success(), "{}", text(&unpinned.stderr));
    assert!(detached.status.success(), "{}", text(&detached.stderr));
    let edits = env.writes("com.atproto.repo.putRecord").await;
    assert_eq!(edits.len(), 2);
    assert_eq!(edits[0]["rkey"], PINNED);
    assert!(edits[0]["record"].get("embed").is_none(), "{}", edits[0]);
    assert_eq!(edits[1]["rkey"], REPLY);
    assert!(edits[1]["record"].get("replyTo").is_none(), "{}", edits[1]);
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
