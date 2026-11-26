//! Pages through the issues, the pull requests and the comments of a
//! repository, a few items at a time.
//!
//! A list call returns one page. This example shows the two ways to get the
//! pages after it: a loop with `Tangled::get_page`, and a stream from
//! `Page::into_stream` that gets the next page when you read past the end of
//! the one before.
//!
//! ```sh
//! cargo run -p tangled-sdk --example paginate_tickets -- tangled.org core [PER_PAGE [PAGES]]
//! ```

#![allow(clippy::print_stdout, clippy::print_stderr)]

mod common;

use futures::StreamExt as _;
use futures::TryStreamExt as _;

#[tokio::main]
async fn main() -> tangled::Result<()> {
    let tangled = common::client()?;
    let repo = tangled.repo(
        tangled
            .resolve_repo(&common::arg(1, "OWNER"), &common::arg(2, "NAME"))
            .await?,
    );
    let per_page: u8 = std::env::args()
        .nth(3)
        .map_or(Ok(5), |text| text.parse())
        .expect("PER_PAGE is a number from 1 to 255");
    let pages: usize = std::env::args()
        .nth(4)
        .map_or(Ok(3), |text| text.parse())
        .expect("PAGES is a number");

    let mut page = repo
        .issues()
        .list()
        .states(tangled::models::TicketState::ALL)
        .direction(tangled::params::Direction::Ascending)
        .per_page(per_page)
        .send()
        .await?;
    println!(
        "issues, oldest first, {per_page} on each page ({} in total):",
        page.total
            .map_or_else(|| "?".to_owned(), |total| total.to_string()),
    );
    let mut first_issue = None;
    for number in 1..=pages {
        println!("  page {number}, cursor {:?}", page.cursor);
        for issue in &page {
            println!("    #{} {} [{}]", issue.rkey(), issue.title(), issue.state);
            first_issue.get_or_insert_with(|| issue.rkey());
        }
        match tangled.get_page(&page).await? {
            Some(next) => page = next,
            None => {
                println!("  that was the last page");
                break;
            }
        }
    }

    let limit = usize::from(per_page) * pages;
    let first = repo
        .pulls()
        .list()
        .states(tangled::models::TicketState::ALL)
        .per_page(per_page)
        .send()
        .await?;
    println!("\nthe newest {limit} pull requests, {per_page} on each page:");
    let mut pulls = std::pin::pin!(first.into_stream(&tangled).take(limit));
    while let Some(pull) = pulls.try_next().await? {
        println!(
            "  #{} {} into {}",
            pull.rkey(),
            pull.title(),
            pull.target_branch().unwrap_or("?"),
        );
    }

    let Some(issue) = first_issue else {
        return Ok(());
    };
    let comments = repo.issues().comments(&issue);
    let mut page = comments.list().per_page(per_page).send().await?;
    println!("\ncomments of issue #{issue}:");
    loop {
        for comment in &page {
            println!("  {} at {}", comment.uri, comment.created_at);
        }
        if !page.has_next() {
            break;
        }
        page = match tangled.get_page(&page).await? {
            Some(next) => next,
            None => break,
        };
    }
    Ok(())
}
