use std::io::Write as _;
use std::time::Duration;

use anyhow::Context as _;
use futures::TryStreamExt as _;
use tangled::Events as _;

use crate::cli::EventListenArgs;
use crate::context::{Collection, Context};

pub async fn run(context: Context, args: EventListenArgs) -> anyhow::Result<()> {
    let listening = listen(context, &args);
    tokio::select! {
        result = async {
            match args.timeout {
                Some(seconds) => tokio::time::timeout(Duration::from_secs(seconds), listening)
                    .await.context("event listener timed out")?,
                None => listening.await,
            }
        } => result,
        result = tokio::signal::ctrl_c() => result.context("listening for Ctrl-C"),
    }
}

async fn listen(context: Context, args: &EventListenArgs) -> anyhow::Result<()> {
    let ui = std::sync::Arc::clone(&context.ui);
    let mut events = match &args.ticket {
        Some(id) => {
            let ticket = context.with_collection(Collection::Tickets).at(id).await?;
            tangled::events::Events::for_ticket(&ticket.uri()?)?
        }
        None => context.with_repo().await?.repo()?.repo.events(),
    };
    if let Some(endpoint) = &args.jetstream {
        events = events.endpoint(endpoint)?;
    }
    if let Some(cursor) = args.cursor {
        events = events.cursor(cursor)?;
    }
    if !args.collection.is_empty() {
        events = events.collections(args.collection.iter().copied());
    }
    let mut stream = events.reconnect(!args.no_reconnect).subscribe().await?;
    writeln!(ui.status(), "listening for events")?;
    let mut remaining = (!args.follow).then_some(args.count.unwrap_or(1));
    while let Some(event) = stream.try_next().await? {
        let mut json = if args.pretty {
            serde_json::to_vec_pretty(&event)
        } else {
            serde_json::to_vec(&event)
        }
        .context("encoding event")?;
        json.push(b'\n');
        let mut stdout = ui.stdout();
        stdout.write_all(&json)?;
        stdout.flush()?;
        if let Some(count) = &mut remaining {
            *count -= 1;
            if *count == 0 {
                break;
            }
        }
    }
    Ok(())
}
