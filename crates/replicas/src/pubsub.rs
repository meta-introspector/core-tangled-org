use std::sync::Arc;
use std::time::Duration;

use base64::{Engine as _, engine::general_purpose::STANDARD};
use bobbin_runtime::Entropy;
use parking_lot::Mutex;
use reqwest::{Method, StatusCode};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::time::Instant;
use url::Url;

use crate::topic::{Message, Subscription, Topic, TopicError, TopicFuture};

const API: &str = "https://pubsub.googleapis.com/";
const METADATA: &str = "http://metadata.google.internal/";
const TOKEN_PATH: &str = "computeMetadata/v1/instance/service-accounts/default/token";
const TIMEOUT: Duration = Duration::from_secs(10);
// pub/sub holds a pull open for as long as it likes, and our canary normally ends it well before
const PULL_TIMEOUT: Duration = Duration::from_secs(30);
const TOKEN_MARGIN: Duration = Duration::from_secs(60);
const ACK_DEADLINE_SECS: u64 = 30;
// the shortest retention pub/sub allows
const RETENTION: &str = "600s";
// the shortest pub/sub allows. it cleans up after replicas that died
const EXPIRY: &str = "86400s";
const MAX_MESSAGES: usize = 100;

/// only works on a google instance, using its default service account
#[derive(Clone)]
pub struct PubSub(Arc<Client>);

struct Client {
    http: reqwest::Client,
    api: Url,
    metadata: Url,
    topic: String,
    project: String,
    topic_id: String,
    entropy: Arc<dyn Entropy>,
    token: Mutex<Option<(String, Instant)>>,
}

#[derive(Deserialize)]
struct AccessToken {
    access_token: String,
    expires_in: u64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Pulled {
    #[serde(default)]
    received_messages: Vec<Received>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Received {
    ack_id: String,
    message: PubsubMessage,
}

#[derive(Deserialize)]
struct PubsubMessage {
    #[serde(default)]
    data: String,
}

impl PubSub {
    /// needs the full name, `projects/<project>/topics/<topic>`
    pub fn new(topic: &str, entropy: Arc<dyn Entropy>) -> Result<Self, String> {
        let url = |url| Url::parse(url).expect("literal is a url");
        Self::with_endpoints(topic, entropy, url(API), url(METADATA))
    }

    pub fn with_endpoints(
        topic: &str,
        entropy: Arc<dyn Entropy>,
        api: Url,
        metadata: Url,
    ) -> Result<Self, String> {
        let Some(("projects", rest)) = topic.split_once('/') else {
            return Err(format!("{topic} isn't projects/<project>/topics/<topic>"));
        };
        let Some((project, topic_id)) = rest.split_once("/topics/") else {
            return Err(format!("{topic} isn't projects/<project>/topics/<topic>"));
        };
        if project.is_empty() || topic_id.is_empty() || topic_id.contains('/') {
            return Err(format!("{topic} isn't projects/<project>/topics/<topic>"));
        }
        let http = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(TIMEOUT)
            .build()
            .map_err(|error| error.to_string())?;
        Ok(Self(Arc::new(Client {
            http,
            api,
            metadata,
            topic: topic.to_owned(),
            project: project.to_owned(),
            topic_id: topic_id.to_owned(),
            entropy,
            token: Mutex::new(None),
        })))
    }
}

impl Client {
    async fn token(&self) -> Result<String, TopicError> {
        if let Some((token, until)) = self.token.lock().clone()
            && Instant::now() < until
        {
            return Ok(token);
        }
        let url = self.metadata.join(TOKEN_PATH).expect("literal is a path");
        let response = self
            .http
            .get(url)
            .header("metadata-flavor", "Google")
            .send()
            .await
            .map_err(unavailable)?;
        if !response.status().is_success() {
            return Err(TopicError::Unavailable(format!(
                "metadata server answered {}",
                response.status()
            )));
        }
        let fetched: AccessToken = response.json().await.map_err(unavailable)?;
        let until =
            Instant::now() + Duration::from_secs(fetched.expires_in).saturating_sub(TOKEN_MARGIN);
        *self.token.lock() = Some((fetched.access_token.clone(), until));
        Ok(fetched.access_token)
    }

    async fn call(
        &self,
        method: Method,
        name: &str,
        body: Option<Value>,
    ) -> Result<Value, TopicError> {
        self.call_within(TIMEOUT, method, name, body).await
    }

    async fn call_within(
        &self,
        timeout: Duration,
        method: Method,
        name: &str,
        body: Option<Value>,
    ) -> Result<Value, TopicError> {
        let url = self
            .api
            .join(&format!("v1/{name}"))
            .map_err(|error| TopicError::Unavailable(error.to_string()))?;
        let mut request = self
            .http
            .request(method, url)
            .timeout(timeout)
            .bearer_auth(self.token().await?);
        if let Some(body) = body {
            request = request.json(&body);
        }
        let response = request.send().await.map_err(unavailable)?;
        match response.status() {
            StatusCode::NOT_FOUND => Err(TopicError::Gone),
            status if status.is_success() => {
                let bytes = response.bytes().await.map_err(unavailable)?;
                Ok(serde_json::from_slice(&bytes).unwrap_or(Value::Null))
            }
            status => Err(TopicError::Unavailable(format!(
                "pub/sub answered {status}"
            ))),
        }
    }
}

fn unavailable(error: impl std::fmt::Display) -> TopicError {
    TopicError::Unavailable(error.to_string())
}

impl Topic for PubSub {
    fn publish(&self, data: Vec<u8>) -> TopicFuture<'_, ()> {
        Box::pin(async move {
            let body = json!({"messages": [{"data": STANDARD.encode(data)}]});
            let name = format!("{}:publish", self.0.topic);
            self.0.call(Method::POST, &name, Some(body)).await.map(drop)
        })
    }

    fn subscribe(&self) -> TopicFuture<'_, Box<dyn Subscription>> {
        Box::pin(async move {
            let name = format!(
                "projects/{}/subscriptions/{}-{:016x}",
                self.0.project,
                self.0.topic_id,
                self.0.entropy.next_u64()
            );
            let body = json!({
                "topic": self.0.topic,
                "ackDeadlineSeconds": ACK_DEADLINE_SECS,
                "messageRetentionDuration": RETENTION,
                "expirationPolicy": {"ttl": EXPIRY},
            });
            self.0.call(Method::PUT, &name, Some(body)).await?;
            Ok(Box::new(PubSubSubscription {
                client: Arc::clone(&self.0),
                name,
            }) as Box<dyn Subscription>)
        })
    }
}

struct PubSubSubscription {
    client: Arc<Client>,
    name: String,
}

impl Subscription for PubSubSubscription {
    fn name(&self) -> &str {
        &self.name
    }

    fn pull(&self) -> TopicFuture<'_, Vec<Message>> {
        Box::pin(async move {
            let body = json!({"maxMessages": MAX_MESSAGES});
            let name = format!("{}:pull", self.name);
            let pulled = self
                .client
                .call_within(PULL_TIMEOUT, Method::POST, &name, Some(body))
                .await?;
            let pulled = Pulled::deserialize(pulled).map_err(unavailable)?;
            pulled
                .received_messages
                .into_iter()
                .map(|received| {
                    Ok(Message {
                        ack_id: received.ack_id,
                        data: STANDARD
                            .decode(received.message.data)
                            .map_err(unavailable)?,
                    })
                })
                .collect()
        })
    }

    fn ack(&self, ack_ids: Vec<String>) -> TopicFuture<'_, ()> {
        Box::pin(async move {
            let name = format!("{}:acknowledge", self.name);
            let body = json!({"ackIds": ack_ids});
            self.client
                .call(Method::POST, &name, Some(body))
                .await
                .map(drop)
        })
    }

    fn delete(&self) -> TopicFuture<'_, ()> {
        Box::pin(async move {
            match self.client.call(Method::DELETE, &self.name, None).await {
                Ok(_) | Err(TopicError::Gone) => Ok(()),
                Err(error) => Err(error),
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use bobbin_runtime::SeededEntropy;
    use wiremock::matchers::{header, method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    use super::*;

    const TOPIC: &str = "projects/tngl/topics/notices";

    async fn mock(server: &MockServer, verb: &str, at: &str, answer: Value) {
        Mock::given(method(verb))
            .and(path(at))
            .respond_with(ResponseTemplate::new(200).set_body_json(answer))
            .mount(server)
            .await;
    }

    #[test]
    fn a_topic_is_named_in_full() {
        let entropy = || Arc::new(SeededEntropy::new(1)) as Arc<dyn Entropy>;
        assert!(PubSub::new(TOPIC, entropy()).is_ok());
        for bad in [
            "notices",
            "projects/tngl",
            "projects//topics/n",
            "projects/tngl/topics/",
        ] {
            assert!(PubSub::new(bad, entropy()).is_err(), "{bad}");
        }
    }

    #[tokio::test]
    async fn a_replica_subscribes_pulls_acks_and_deletes_as_its_service_account() {
        let (api, metadata) = (MockServer::start().await, MockServer::start().await);
        Mock::given(method("GET"))
            .and(path(format!("/{TOKEN_PATH}")))
            .and(header("metadata-flavor", "Google"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(json!({"access_token": "sa-token", "expires_in": 3599})),
            )
            .expect(1)
            .mount(&metadata)
            .await;
        let pubsub = PubSub::with_endpoints(
            TOPIC,
            Arc::new(SeededEntropy::new(1)),
            Url::parse(&api.uri()).unwrap(),
            Url::parse(&metadata.uri()).unwrap(),
        )
        .unwrap();
        mock(
            &api,
            "POST",
            "/v1/projects/tngl/topics/notices:publish",
            json!({"messageIds": ["1"]}),
        )
        .await;
        let subscription_path =
            |id: u64| format!("/v1/projects/tngl/subscriptions/notices-{id:016x}");
        let name = subscription_path(SeededEntropy::new(1).next_u64());
        mock(&api, "PUT", &name, json!({})).await;
        mock(
            &api,
            "POST",
            &format!("{name}:pull"),
            json!({"receivedMessages": [{"ackId": "a1", "message": {"data": STANDARD.encode(b"hi")}}]}),
        )
        .await;
        mock(&api, "POST", &format!("{name}:acknowledge"), json!({})).await;
        mock(&api, "DELETE", &name, json!({})).await;

        pubsub.publish(b"hi".to_vec()).await.unwrap();
        let subscription = pubsub.subscribe().await.unwrap();
        let pulled = subscription.pull().await.unwrap();
        assert_eq!(
            pulled,
            [Message {
                ack_id: "a1".to_owned(),
                data: b"hi".to_vec()
            }]
        );
        subscription.ack(vec!["a1".to_owned()]).await.unwrap();
        subscription.delete().await.unwrap();

        let requests = api.received_requests().await.unwrap();
        let body = |at: &str| {
            let request = requests.iter().find(|r| r.url.path() == at).unwrap();
            assert_eq!(request.headers["authorization"], "Bearer sa-token");
            serde_json::from_slice::<Value>(&request.body).unwrap_or(Value::Null)
        };
        assert_eq!(
            body("/v1/projects/tngl/topics/notices:publish"),
            json!({"messages": [{"data": STANDARD.encode(b"hi")}]})
        );
        let created = body(&name);
        assert_eq!(created["topic"], TOPIC);
        assert_eq!(created["messageRetentionDuration"], RETENTION);
        assert_eq!(created["expirationPolicy"]["ttl"], EXPIRY);
        assert_eq!(
            body(&format!("{name}:acknowledge")),
            json!({"ackIds": ["a1"]})
        );
        assert!(
            requests
                .iter()
                .any(|r| r.method.as_str() == "DELETE" && r.url.path() == name)
        );
    }

    #[tokio::test]
    async fn a_missing_subscription_is_gone() {
        let (api, metadata) = (MockServer::start().await, MockServer::start().await);
        mock(
            &metadata,
            "GET",
            &format!("/{TOKEN_PATH}"),
            json!({"access_token": "t", "expires_in": 3599}),
        )
        .await;
        let pubsub = PubSub::with_endpoints(
            TOPIC,
            Arc::new(SeededEntropy::new(1)),
            Url::parse(&api.uri()).unwrap(),
            Url::parse(&metadata.uri()).unwrap(),
        )
        .unwrap();
        Mock::given(method("PUT"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
            .mount(&api)
            .await;
        Mock::given(method("POST"))
            .respond_with(ResponseTemplate::new(404))
            .mount(&api)
            .await;
        let subscription = pubsub.subscribe().await.unwrap();
        assert!(matches!(subscription.pull().await, Err(TopicError::Gone)));
    }
}
