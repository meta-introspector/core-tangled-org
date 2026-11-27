//! Logs in, opens an issue, comments on it, edits it, labels it, closes it
//! and removes it.
//!
//! ```sh
//! TANGLED_HANDLE=alice.example.com TANGLED_PASSWORD=app-password \
//!     cargo run -p tangled-sdk --example issue_lifecycle -- OWNER NAME [LABEL]
//! ```

#![allow(clippy::print_stdout, clippy::print_stderr)]

mod common;

#[tokio::main]
async fn main() -> tangled::Result<()> {
    let tangled = common::client()?
        .login(
            common::var("TANGLED_HANDLE"),
            common::var("TANGLED_PASSWORD"),
        )
        .send()
        .await?
        .with_observer(|event: tangled::write::Event<'_>| eprintln!("  write: {event:?}"));
    let tangled = tangled::initialise(tangled);
    let me = tangled.current().user().await?;
    println!("logged in as {} ({})", me.handle, me.did);

    let repo = tangled
        .resolve_repo(&common::arg(1, "OWNER"), &common::arg(2, "NAME"))
        .await?;
    let repo = tangled.repo(repo);
    let issues = repo.issues();
    let written = issues
        .create()
        .title("An issue from the SDK example")
        .body("This issue was made by `examples/issue_lifecycle.rs`.")
        .send()
        .await?;
    println!("created {}", written.uri);
    if let tangled::write::Attestation::Attested { uri } = &written.attestation {
        println!("  attested by {uri}");
    }

    let comment = repo
        .comments()
        .create(&written)
        .body("A comment.")
        .send()
        .await?;
    println!("commented {}", comment.uri);

    let label = std::env::args().nth(3);
    issues
        .update(&written)
        .title("An issue from the SDK example (edited)")
        .add_labels(label.clone())
        .send()
        .await?;
    println!("edited, with the labels {label:?}");

    issues.close(&written).send().await?;
    println!("closed");

    match issues.read(&written).send().await {
        Ok(issue) => println!("the appview says: {} [{}]", issue.title(), issue.state),
        Err(error) if error.is_not_found() => println!("the appview has not indexed it yet"),
        Err(error) => return Err(error),
    }

    issues.delete(&written).send().await?;
    println!("deleted {}", written.uri);
    Ok(())
}
