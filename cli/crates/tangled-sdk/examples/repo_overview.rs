//! Prints a repository, its open issues and its pull requests, with the labels
//! of each issue and the latest patch of each pull request.
//!
//! ```sh
//! cargo run -p tangled-sdk --example repo_overview -- tangled.org core
//! ```

#![allow(clippy::print_stdout, clippy::print_stderr)]

mod common;

use futures::TryStreamExt as _;

#[tokio::main]
async fn main() -> tangled::Result<()> {
    let tangled = common::client()?;
    let owner = common::arg(1, "OWNER");
    let name = common::arg(2, "NAME");

    let repo = tangled.repo(tangled.resolve_repo(&owner, &name).await?);
    let info = repo.get().send().await?;
    println!("{name} by {owner} ({})", info.did);
    println!("  knot: {}", info.knot.as_deref().unwrap_or("none"));
    if let Some(description) = &info.description {
        println!("  {description}");
    }

    let first = repo.labels().list().send().await?;
    let definitions = tangled.all_pages(first).await?;

    let issues = repo.issues().list().per_page(10).send().await?;
    println!("\nopen issues ({} in total):", issues.total.unwrap_or(0));
    for issue in &issues {
        let labels: Vec<String> = issue
            .labels(&definitions)
            .into_iter()
            .map(|label| label.name)
            .collect();
        println!(
            "  #{} {} by {} ({} comments) {labels:?}",
            issue.rkey(),
            issue.title(),
            issue.author.name(),
            issue.comment_count,
        );
    }

    let pulls = repo
        .pulls()
        .list()
        .states(tangled::models::TicketState::ALL)
        .per_page(10)
        .send()
        .await?;
    println!("\npull requests:");
    let mut stream = std::pin::pin!(pulls.into_stream(&tangled));
    while let Some(pull) = stream.try_next().await? {
        println!(
            "  #{} {} [{}] into {}",
            pull.rkey(),
            pull.title(),
            pull.state,
            pull.target_branch().unwrap_or("?"),
        );
        let patches = repo.pulls().patches(&pull);
        let latest = patches
            .read(tangled::patches::Version::Latest)
            .send()
            .await?;
        let files = patches.diff(latest.version).send().await?;
        println!(
            "    version {}: {}..{} changes {} files",
            latest.version,
            latest.base()?.to_hex_with_len(7),
            latest.head()?.to_hex_with_len(7),
            files.len(),
        );
    }
    Ok(())
}
