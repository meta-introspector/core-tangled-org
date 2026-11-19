//! Calls the XRPC methods that the typed API does not have.
//!
//! ```sh
//! cargo run -p tangled-sdk --example raw_api -- tangled.org
//! ```

#![allow(clippy::print_stdout, clippy::print_stderr)]

mod common;

#[derive(Debug, serde::Deserialize)]
struct Identity {
    did: String,
    pds: String,
}

trait IdentityExt {
    async fn pds_of(&self, identifier: &str) -> tangled::Result<String>;
}

impl IdentityExt for tangled::Tangled {
    async fn pds_of(&self, identifier: &str) -> tangled::Result<String> {
        let identity: Identity = self
            .get(
                "blue.microcosm.identity.resolveMiniDoc",
                Some(&[("identifier", identifier)]),
            )
            .await?;
        Ok(identity.pds)
    }
}

#[tokio::main]
async fn main() -> tangled::Result<()> {
    let tangled = common::client()?;
    let user = common::arg(1, "HANDLE");

    let identity: Identity = tangled
        .get(
            "blue.microcosm.identity.resolveMiniDoc",
            Some(&[("identifier", user.as_str())]),
        )
        .await?;
    println!("{user} is {} on {}", identity.did, identity.pds);
    println!(
        "pds again, from an extension trait: {}",
        tangled.pds_of(&user).await?
    );

    let response = tangled._get("org.tangled.does.notExist").await?;
    println!("a missing method gives HTTP {}", response.status());

    let repos = tangled
        .xrpc(
            &tangled::lexicons::org_tangled::repo::list_repos::ListRepos {
                subject: tangled.resolve_user(&user).await?,
                cursor: None,
                limit: Some(3),
                offset: None,
                order: None,
            },
        )
        .await?;
    for item in repos.items {
        println!("repo {}", item.uri);
    }
    Ok(())
}
