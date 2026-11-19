//! Logs in, opens a pull request, comments on it, edits it, labels it, reads
//! its patches and diff, closes it, reopens it, closes it again and removes it.
//!
//! ```sh
//! TANGLED_HANDLE=alice.example.com TANGLED_PASSWORD=app-password \
//!     cargo run -p tangled-sdk --example pull_lifecycle -- OWNER NAME TARGET BASE HEAD [SOURCE [LABEL]]
//! ```

#![allow(clippy::print_stdout, clippy::print_stderr)]

mod common;

use std::time::Duration;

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

    let target = common::arg(3, "TARGET");
    let base = tangled::ObjectId::from_hex(common::arg(4, "BASE").as_bytes())
        .expect("BASE is a hex object id");
    let head = tangled::ObjectId::from_hex(common::arg(5, "HEAD").as_bytes())
        .expect("HEAD is a hex object id");

    let repo = tangled
        .resolve_repo(&common::arg(1, "OWNER"), &common::arg(2, "NAME"))
        .await?;
    let pulls = tangled.repo(repo).pulls();
    let created = pulls
        .create()
        .title("A pull request from the SDK example")
        .target_branch(target)
        .base(base)
        .head(head)
        .body("This pull request was made by `examples/pull_lifecycle.rs`.")
        .maybe_source_branch(std::env::args().nth(6))
        .send()
        .await?;
    let written = &created.ticket;
    println!("opened {}", written.uri);
    println!("  patch {}", created.patch.uri);
    if let tangled::write::Attestation::Attested { uri } = &written.attestation {
        println!("  attested by {uri}");
    }

    let comment = pulls
        .comments(written)
        .create()
        .body("A comment.")
        .send()
        .await?;
    println!("commented {}", comment.uri);

    let label = std::env::args().nth(7);
    pulls
        .update(written)
        .title("A pull request from the SDK example (edited)")
        .add_labels(label.clone())
        .send()
        .await?;
    println!("edited, with the labels {label:?}");

    let patches = pulls.patches(written);
    let mut indexed = false;
    for _ in 0..20 {
        match patches.list().send().await {
            Ok(list) if !list.is_empty() => {
                for patch in &list {
                    println!(
                        "  version {}: {} into {}, {}..{}",
                        patch.version,
                        patch.source_branch().unwrap_or("?"),
                        patch.target_branch().unwrap_or("?"),
                        patch.base()?.to_hex_with_len(8),
                        patch.head()?.to_hex_with_len(8),
                    );
                }
                let files = patches
                    .diff(tangled::patches::Version::Latest)
                    .send()
                    .await?;
                println!("  {} files changed", files.len());
                for file in &files {
                    print_file(file);
                }
                indexed = true;
                break;
            }
            Ok(_) => {}
            Err(error) if error.is_not_found() => {}
            Err(error) => return Err(error),
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
    if !indexed {
        println!("the appview has not indexed the patches yet");
    }

    pulls.close(written).send().await?;
    println!("closed");
    pulls.reopen(written).send().await?;
    println!("reopened");
    pulls.close(written).send().await?;
    println!("closed again");

    match pulls.read(written).send().await {
        Ok(pull) => println!(
            "the appview says: {} [{}], {} comments, labels {:?}",
            pull.title(),
            pull.state,
            pull.comment_count,
            pull.label_keys(),
        ),
        Err(error) if error.is_not_found() => println!("the appview has not indexed it yet"),
        Err(error) => return Err(error),
    }

    // pulls.delete(written).send().await?;
    // println!("deleted {}", written.uri);
    Ok(())
}

fn print_file(file: &tangled::models::pulls::FileDiff) {
    let (lhs, rhs) = (file.lhs_src.path.as_str(), file.rhs_src.path.as_str());
    let missing = |oid: &str| oid.is_empty() || oid.bytes().all(|byte| byte == b'0');
    let path = match (missing(&file.lhs_src.oid), missing(&file.rhs_src.oid)) {
        (true, _) => format!("{rhs} (new)"),
        (_, true) => format!("{lhs} (deleted)"),
        _ if lhs != rhs => format!("{lhs} -> {rhs}"),
        _ => rhs.to_owned(),
    };
    let added: usize = file.hunks.iter().map(|hunk| hunk.novel_rhs.len()).sum();
    let deleted: usize = file.hunks.iter().map(|hunk| hunk.novel_lhs.len()).sum();
    println!("    {path}: +{added} -{deleted}");
}
