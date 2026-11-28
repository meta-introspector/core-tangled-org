mod common;

use common::*;

#[tokio::test]
async fn a_reaction_on_a_ticket_names_the_ticket() {
    let env = Env::new().await;

    let output = env
        .run(&["reaction", "create", "rocket", "--on", PULL])
        .await;

    assert!(output.status.success(), "{}", text(&output.stderr));
    let stdout = text(&output.stdout);
    assert!(
        stdout.contains("reacted at://did:plc:repo/org.tangled.feed.reaction/3mznew2222222"),
        "{stdout}"
    );
    let created = env.writes("com.atproto.repo.createRecord").await;
    assert_eq!(created.len(), 1);
    assert_eq!(created[0]["collection"], "org.tangled.feed.reaction");
    assert_eq!(created[0]["record"]["reaction"], "🚀");
    assert_eq!(created[0]["record"]["subject"]["uri"], ticket(PULL));
}

#[tokio::test]
async fn a_reaction_on_a_comment_names_the_comment() {
    let env = Env::new().await;

    let output = env
        .run(&["reaction", "create", "❤", "--on-comment", COMMENT])
        .await;

    assert!(output.status.success(), "{}", text(&output.stderr));
    let created = env.writes("com.atproto.repo.createRecord").await;
    assert_eq!(created[0]["record"]["reaction"], "❤️");
    assert_eq!(created[0]["record"]["subject"]["uri"], comment(COMMENT));
}

#[tokio::test]
async fn a_comment_given_as_a_ticket_is_not_found_with_a_hint() {
    let env = Env::new().await;

    let output = env
        .run(&["reaction", "create", "eyes", "--on", COMMENT])
        .await;

    assert!(!output.status.success());
    let stderr = text(&output.stderr);
    assert!(stderr.contains("--on-comment"), "{stderr}");
    assert!(env.writes("com.atproto.repo.createRecord").await.is_empty());
}

#[tokio::test]
async fn a_delete_removes_the_reaction() {
    let env = Env::new().await;

    let output = env.run(&["reaction", "delete", REACTION]).await;

    assert!(output.status.success(), "{}", text(&output.stderr));
    let deleted = env.writes("com.atproto.repo.deleteRecord").await;
    assert_eq!(deleted.len(), 1);
    assert_eq!(deleted[0]["rkey"], REACTION);
}
