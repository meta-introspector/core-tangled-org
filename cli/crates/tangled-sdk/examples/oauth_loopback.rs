//! Logs in with atproto OAuth. The SDK runs the redirect server on
//! `127.0.0.1` and prints the link to open.
//!
//! ```sh
//! cargo run -p tangled-sdk --features loopback --example oauth_loopback -- alice.example.com
//! ```

#![allow(clippy::print_stdout, clippy::print_stderr)]

mod common;

#[tokio::main]
async fn main() -> tangled::Result<()> {
    let handle = common::arg(1, "HANDLE");
    let config = match std::env::var("TANGLED_PLC") {
        Ok(plc) => tangled::oauth::OAuthConfig::loopback("atproto transition:generic").plc(plc),
        Err(_) => tangled::oauth::OAuthConfig::loopback("atproto transition:generic"),
    };
    let tangled = common::client()?
        .oauth(config)?
        .loopback(&handle)
        .on_url(|url| println!("open this link to log in:\n\n  {url}\n"))
        .send()
        .await?;
    let me = tangled.current().user().await?;
    println!("logged in as {} ({})", me.handle, me.did);
    Ok(())
}
