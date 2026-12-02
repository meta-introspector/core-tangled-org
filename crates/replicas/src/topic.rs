use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use futures::future::BoxFuture;
use parking_lot::Mutex;

pub type TopicFuture<'a, T> = BoxFuture<'a, Result<T, TopicError>>;

#[derive(Debug, thiserror::Error)]
pub enum TopicError {
    #[error("the topic is unavailable: {0}")]
    Unavailable(String),
    /// what was published to it since it went can't be pulled anymore
    #[error("the subscription is gone")]
    Gone,
}

/// every replica subscribes, and every subscription hears every message published after it
pub trait Topic: Send + Sync + 'static {
    fn publish(&self, data: Vec<u8>) -> TopicFuture<'_, ()>;
    fn subscribe(&self) -> TopicFuture<'_, Box<dyn Subscription>>;
}

/// at least once, in no particular order. a message comes back until it's acked
pub trait Subscription: Send + Sync {
    fn pull(&self) -> TopicFuture<'_, Vec<Message>>;
    fn ack(&self, ack_ids: Vec<String>) -> TopicFuture<'_, ()>;
    fn delete(&self) -> TopicFuture<'_, ()>;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Message {
    pub ack_id: String,
    pub data: Vec<u8>,
}

/// a topic in memory, for replicas in one process
#[derive(Clone, Default)]
pub struct MemoryTopic(Arc<Mutex<Memory>>);

#[derive(Default)]
struct Memory {
    subscriptions: HashMap<u64, BTreeMap<u64, Vec<u8>>>,
    next: u64,
    refuse_subscribe: bool,
    refuse_pull: bool,
}

impl MemoryTopic {
    pub fn refuse_subscribe(&self, refuse: bool) {
        self.0.lock().refuse_subscribe = refuse;
    }

    pub fn refuse_pull(&self, refuse: bool) {
        self.0.lock().refuse_pull = refuse;
    }

    /// as if every subscription expired
    pub fn drop_subscriptions(&self) {
        self.0.lock().subscriptions.clear();
    }

    pub fn subscriptions(&self) -> usize {
        self.0.lock().subscriptions.len()
    }

    fn next(&self) -> u64 {
        let mut memory = self.0.lock();
        memory.next += 1;
        memory.next
    }
}

impl Topic for MemoryTopic {
    fn publish(&self, data: Vec<u8>) -> TopicFuture<'_, ()> {
        let id = self.next();
        self.0.lock().subscriptions.values_mut().for_each(|queue| {
            queue.insert(id, data.clone());
        });
        Box::pin(async { Ok(()) })
    }

    fn subscribe(&self) -> TopicFuture<'_, Box<dyn Subscription>> {
        let id = self.next();
        let subscribed = {
            let mut memory = self.0.lock();
            match memory.refuse_subscribe {
                true => Err(TopicError::Unavailable("refused".to_owned())),
                false => {
                    memory.subscriptions.insert(id, BTreeMap::new());
                    Ok(Box::new(MemorySubscription {
                        topic: self.clone(),
                        id,
                    }) as Box<dyn Subscription>)
                }
            }
        };
        Box::pin(async { subscribed })
    }
}

struct MemorySubscription {
    topic: MemoryTopic,
    id: u64,
}

impl MemorySubscription {
    fn with_queue<T>(
        &self,
        f: impl FnOnce(&mut BTreeMap<u64, Vec<u8>>) -> T,
    ) -> Result<T, TopicError> {
        let mut memory = self.topic.0.lock();
        if memory.refuse_pull {
            return Err(TopicError::Unavailable("refused".to_owned()));
        }
        memory
            .subscriptions
            .get_mut(&self.id)
            .map(f)
            .ok_or(TopicError::Gone)
    }
}

impl Subscription for MemorySubscription {
    fn pull(&self) -> TopicFuture<'_, Vec<Message>> {
        let pulled = self.with_queue(|queue| {
            queue
                .iter()
                .map(|(id, data)| Message {
                    ack_id: id.to_string(),
                    data: data.clone(),
                })
                .collect()
        });
        Box::pin(async { pulled })
    }

    fn ack(&self, ack_ids: Vec<String>) -> TopicFuture<'_, ()> {
        let acked = self.with_queue(|queue| {
            ack_ids
                .iter()
                .filter_map(|id| id.parse().ok())
                .for_each(|id| {
                    queue.remove(&id);
                });
        });
        Box::pin(async { acked })
    }

    fn delete(&self) -> TopicFuture<'_, ()> {
        self.topic.0.lock().subscriptions.remove(&self.id);
        Box::pin(async { Ok(()) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_subscription_hears_what_comes_after_it_until_acked() {
        let topic = MemoryTopic::default();
        topic.publish(b"before".to_vec()).await.unwrap();
        let subscription = topic.subscribe().await.unwrap();
        topic.publish(b"after".to_vec()).await.unwrap();
        let pulled = subscription.pull().await.unwrap();
        assert_eq!(
            pulled.iter().map(|m| m.data.as_slice()).collect::<Vec<_>>(),
            [b"after".as_slice()]
        );
        assert_eq!(subscription.pull().await.unwrap(), pulled);
        subscription
            .ack(pulled.into_iter().map(|m| m.ack_id).collect())
            .await
            .unwrap();
        assert!(subscription.pull().await.unwrap().is_empty());
        subscription.delete().await.unwrap();
        assert!(matches!(subscription.pull().await, Err(TopicError::Gone)));
    }
}
