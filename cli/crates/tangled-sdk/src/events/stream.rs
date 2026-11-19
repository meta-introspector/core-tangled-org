use std::time::Duration;

use futures::StreamExt as _;

use super::filter::Filter;
use super::{Events, JetstreamMessage, Scope, cursor};
use crate::error::{Error, Result};

/// A stream of events from [`Events::subscribe`].
pub type EventStream = futures::stream::BoxStream<'static, Result<JetstreamMessage>>;

impl Events {
    /// Connects to the server and returns the stream.
    ///
    /// # Errors
    ///
    /// - [`Error::Invalid`] if there are no collections, or a collection is not in
    ///   the scope.
    /// - [`Error::Transport`] if the first connection fails.
    pub async fn subscribe(self) -> Result<EventStream> {
        let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
        self.subscribe_with(
            jacquard_common::websocket::tungstenite_client::TungsteniteClient::new(),
        )
        .await
    }

    /// Connects with a WebSocket client that you supply, and returns the stream.
    ///
    /// See [`subscribe`](Events::subscribe).
    pub async fn subscribe_with<W>(self, client: W) -> Result<EventStream>
    where
        W: jacquard_common::websocket::WebSocketClient + Send + 'static,
    {
        if self.collections.is_empty() {
            return Err(Error::invalid("event collections", "empty"));
        }
        if let Some(collection) = self
            .collections
            .iter()
            .find(|collection| !self.scope.collections().contains(collection))
        {
            return Err(Error::invalid(
                "collection for this event scope",
                collection.to_string(),
            ));
        }
        let collections: Vec<_> = match &self.scope {
            Scope::Repo(_) => self.collections.iter().copied().collect(),
            Scope::Ticket { .. } => self.scope.collections().to_vec(),
        };
        let mut endpoint = self.endpoint;
        {
            let mut query = endpoint.query_pairs_mut();
            query.append_pair("wantedDids", &self.scope.repo());
            for collection in collections {
                query.append_pair("wantedCollections", collection.nsid());
            }
        }
        let mut resume_cursor = self.cursor;
        let mut connection = connect(&client, &endpoint, resume_cursor).await?;
        let mut filter = Filter::new(self.scope, self.collections);
        Ok(async_stream::try_stream! {
            loop {
                let (sender, mut messages) = connection.into_stream();
                while let Some(message) = messages.next().await {
                    match message {
                        Ok(event) => {
                            resume_cursor = Some(resume_cursor.unwrap_or(0).max(cursor(&event)));
                            if filter.accepts(&event)? {
                                yield event;
                            }
                        }
                        Err(error) if matches!(error.kind(), jacquard_common::stream::StreamErrorKind::Closed | jacquard_common::stream::StreamErrorKind::Transport) => {
                            if !self.reconnect && *error.kind() != jacquard_common::stream::StreamErrorKind::Closed {
                                Err(transport(error))?;
                            }
                            break;
                        }
                        Err(error) => Err(Error::Decode { nsid: "jetstream".into(), message: error.to_string() })?,
                    }
                }
                drop(messages);
                drop(sender);
                if !self.reconnect {
                    break;
                }
                let mut delay = self.retry_delay;
                loop {
                    futures_timer::Delay::new(delay).await;
                    match connect(&client, &endpoint, resume_cursor).await {
                        Ok(next) => {
                            connection = next;
                            break;
                        }
                        Err(_) => delay = delay.saturating_mul(2).min(Duration::from_secs(30)),
                    }
                }
            }
        }.boxed())
    }
}

async fn connect<W: jacquard_common::websocket::WebSocketClient>(
    client: &W,
    endpoint: &url::Url,
    cursor: Option<i64>,
) -> Result<jacquard_common::xrpc::SubscriptionStream<jacquard_common::jetstream::JetstreamStream>>
{
    let mut endpoint = endpoint.clone();
    if let Some(cursor) = cursor {
        endpoint
            .query_pairs_mut()
            .append_pair("cursor", &cursor.to_string());
    }
    let uri = jacquard_common::deps::fluent_uri::Uri::parse(endpoint.as_str())
        .map_err(|_| Error::invalid("jetstream URL", endpoint.as_str()))?;
    let connecting = std::pin::pin!(client.connect(uri));
    let deadline = futures_timer::Delay::new(Duration::from_secs(10));
    match futures::future::select(connecting, deadline).await {
        futures::future::Either::Left((connected, _)) => connected
            .map(jacquard_common::xrpc::SubscriptionStream::new)
            .map_err(transport),
        futures::future::Either::Right(((), _)) => Err(transport(std::io::Error::new(
            std::io::ErrorKind::TimedOut,
            "the jetstream connection timed out",
        ))),
    }
}

fn transport(error: impl std::error::Error + Send + Sync + 'static) -> Error {
    Error::Transport {
        nsid: "jetstream".into(),
        sent: true,
        source: Box::new(error),
    }
}
