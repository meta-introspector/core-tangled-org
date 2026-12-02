use std::sync::Arc;
use std::time::Duration;

use tokio::task::JoinHandle;
use tokio::time::{Instant, sleep, sleep_until, timeout};
use tokio_util::sync::CancellationToken;
use tracing::{info, warn};

use crate::seal::Sealed;
use crate::topic::{Subscription, TopicError, TopicFuture};

// when the listener refused everything it was handed, like a full inbox
const REFUSED: Duration = Duration::from_secs(1);
const CALL_TIMEOUT: Duration = Duration::from_secs(10);
const DELETE_TIMEOUT: Duration = Duration::from_secs(5);
const RETRY_FIRST: Duration = Duration::from_secs(1);
const RETRY_MAX: Duration = Duration::from_secs(8);
// messages starting with this are followers' own, and never reach a listener
const CANARY: &[u8] = b"replicas canary\0";
const CANARY_EVERY: Duration = Duration::from_secs(10);
/// how long since our own canary came back before the listener goes deaf
pub const HEALTH: Duration = Duration::from_secs(30);

pub trait Listener: Send + Sync + 'static {
    /// false leaves the message unacked, so it comes back
    fn heard(&self, data: &[u8]) -> bool;
    fn deaf(&self);
    /// messages sent while deaf may be lost
    fn hearing(&self);
}

/// the listener starts deaf and hears once its own canary comes back.
/// cancelling deletes the subscription
pub fn follow(
    topic: Sealed,
    listener: Arc<dyn Listener>,
    cancel: CancellationToken,
) -> JoinHandle<()> {
    listener.deaf();
    let follower = Follower {
        topic,
        listener,
        cancel,
        retry: RETRY_FIRST,
        deaf: true,
    };
    tokio::spawn(follower.run())
}

struct Follower {
    topic: Sealed,
    listener: Arc<dyn Listener>,
    cancel: CancellationToken,
    retry: Duration,
    deaf: bool,
}

impl Follower {
    async fn run(mut self) {
        while let Some(subscription) = self.subscribe().await {
            if !self.listen(&*subscription).await {
                match timeout(DELETE_TIMEOUT, subscription.delete()).await {
                    Ok(Ok(())) => info!("deleted the subscription"),
                    Ok(Err(error)) => warn!(%error, "couldn't delete the subscription"),
                    Err(_) => warn!("deleting the subscription timed out"),
                }
                return;
            }
            self.deafen();
        }
    }

    async fn subscribe(&mut self) -> Option<Box<dyn Subscription>> {
        loop {
            match self.call(self.topic.subscribe()).await? {
                Ok(subscription) => return Some(subscription),
                Err(error) => warn!(%error, "couldn't subscribe, retrying"),
            }
            self.back_off().await?;
        }
    }

    /// true means the topic dropped the subscription, false means cancelled
    async fn listen(&mut self, subscription: &dyn Subscription) -> bool {
        let canary = [CANARY, subscription.name().as_bytes()].concat();
        let mut canary_at = Instant::now();
        let mut heard_at: Option<Instant> = None;
        loop {
            if self.tend(&canary, &mut canary_at, heard_at).await.is_none() {
                return false;
            }
            // the pull stays open across canaries, because dropping it could strand what it was handed
            let pull = subscription.pull();
            tokio::pin!(pull);
            let pulled = loop {
                tokio::select! {
                    _ = self.cancel.cancelled() => return false,
                    pulled = &mut pull => break pulled,
                    _ = sleep_until(canary_at) => {}
                }
                if self.tend(&canary, &mut canary_at, heard_at).await.is_none() {
                    return false;
                }
            };
            match pulled {
                Ok(messages) => {
                    self.retry = RETRY_FIRST;
                    let refused_all = !messages.is_empty();
                    let opened: Vec<_> = messages
                        .into_iter()
                        .map(|message| (message.ack_id, self.topic.open(&message.data)))
                        .collect();
                    let canary_back = opened.iter().any(|(_, opened)| {
                        opened
                            .as_ref()
                            .is_some_and(|(age, data)| *age < HEALTH && *data == canary)
                    });
                    if canary_back {
                        heard_at = Some(Instant::now());
                        if self.deaf {
                            self.deaf = false;
                            info!("hearing the topic");
                            self.listener.hearing();
                        }
                    }
                    let acks: Vec<_> = opened
                        .into_iter()
                        .filter(|(_, opened)| match opened {
                            None => {
                                warn!("dropping a message that doesn't open");
                                true
                            }
                            Some((_, data)) => {
                                data.starts_with(CANARY) || self.listener.heard(data)
                            }
                        })
                        .map(|(ack_id, _)| ack_id)
                        .collect();
                    if acks.is_empty() {
                        if refused_all && self.pause(REFUSED).await.is_none() {
                            return false;
                        }
                    } else {
                        match self.call(subscription.ack(acks)).await {
                            None => return false,
                            Some(Err(error)) => {
                                warn!(%error, "couldn't ack, the messages will come again")
                            }
                            Some(Ok(())) => {}
                        }
                    }
                }
                Err(TopicError::Gone) => {
                    warn!("the subscription is gone, subscribing again");
                    return true;
                }
                Err(error) => {
                    warn!(%error, "couldn't pull");
                    if self.back_off().await.is_none() {
                        return false;
                    }
                }
            }
        }
    }

    /// publishes a canary when one is due, and goes deaf when ours hasn't come back in time.
    /// None means cancelled
    async fn tend(
        &mut self,
        canary: &[u8],
        canary_at: &mut Instant,
        heard_at: Option<Instant>,
    ) -> Option<()> {
        if Instant::now() >= *canary_at {
            *canary_at = Instant::now() + CANARY_EVERY;
            if let Err(error) = self.call(self.topic.publish(canary)).await? {
                warn!(%error, "couldn't publish a canary");
            }
        }
        if heard_at.is_none_or(|at| at.elapsed() >= HEALTH) {
            self.deafen();
        }
        Some(())
    }

    fn deafen(&mut self) {
        if !self.deaf {
            self.deaf = true;
            warn!("not hearing the topic");
            self.listener.deaf();
        }
    }

    /// None means cancelled
    async fn call<T>(&self, call: TopicFuture<'_, T>) -> Option<Result<T, TopicError>> {
        tokio::select! {
            _ = self.cancel.cancelled() => None,
            called = timeout(CALL_TIMEOUT, call) => Some(called.unwrap_or_else(|_| {
                Err(TopicError::Unavailable("timed out".to_owned()))
            })),
        }
    }

    async fn pause(&self, duration: Duration) -> Option<()> {
        tokio::select! {
            _ = self.cancel.cancelled() => None,
            _ = sleep(duration) => Some(()),
        }
    }

    async fn back_off(&mut self) -> Option<()> {
        let wait = self.retry;
        self.retry = (wait * 2).min(RETRY_MAX);
        self.pause(wait).await
    }
}

#[cfg(test)]
mod tests {
    use parking_lot::Mutex;

    use bobbin_runtime::{Clock, OsEntropy, SimClock, SystemClock, UnixMicros};

    use super::*;
    use crate::topic::MemoryTopic;

    const SECRET: &[u8] = b"secret";

    #[derive(Debug, Clone, PartialEq, Eq)]
    enum Heard {
        Deaf,
        Hearing,
        Message(Vec<u8>),
    }

    #[derive(Default)]
    struct Recorder {
        heard: Mutex<Vec<Heard>>,
        refuse_next: Mutex<bool>,
    }

    impl Recorder {
        fn take(&self) -> Vec<Heard> {
            std::mem::take(&mut self.heard.lock())
        }
    }

    impl Listener for Recorder {
        fn heard(&self, data: &[u8]) -> bool {
            self.heard.lock().push(Heard::Message(data.to_vec()));
            !std::mem::take(&mut *self.refuse_next.lock())
        }

        fn deaf(&self) {
            self.heard.lock().push(Heard::Deaf);
        }

        fn hearing(&self) {
            self.heard.lock().push(Heard::Hearing);
        }
    }

    fn sealed(topic: &MemoryTopic, secret: &[u8], clock: Arc<dyn Clock>) -> Sealed {
        Sealed::new(Arc::new(topic.clone()), secret, clock, Arc::new(OsEntropy))
    }

    fn start(topic: &MemoryTopic) -> (Arc<Recorder>, CancellationToken, JoinHandle<()>) {
        let recorder = Arc::new(Recorder::default());
        let cancel = CancellationToken::new();
        let topic = sealed(topic, SECRET, Arc::new(SystemClock::new()));
        let handle = follow(topic, recorder.clone(), cancel.clone());
        (recorder, cancel, handle)
    }

    #[tokio::test(start_paused = true)]
    async fn deaf_until_its_canary_comes_back_then_hears_every_message() {
        let topic = MemoryTopic::default();
        let (recorder, _cancel, _handle) = start(&topic);
        assert_eq!(recorder.take(), [Heard::Deaf]);
        sleep(Duration::from_secs(2)).await;
        assert_eq!(recorder.take(), [Heard::Hearing]);
        let ours = sealed(&topic, SECRET, Arc::new(SystemClock::new()));
        ours.publish(b"one").await.unwrap();
        sleep(Duration::from_secs(2)).await;
        assert_eq!(recorder.take(), [Heard::Message(b"one".to_vec())]);
    }

    #[tokio::test(start_paused = true)]
    async fn a_message_on_a_quiet_topic_is_heard_at_once() {
        let topic = MemoryTopic::default();
        let (recorder, _cancel, _handle) = start(&topic);
        sleep(Duration::from_millis(2300)).await;
        assert_eq!(recorder.take(), [Heard::Deaf, Heard::Hearing]);
        let ours = sealed(&topic, SECRET, Arc::new(SystemClock::new()));
        ours.publish(b"one").await.unwrap();
        sleep(Duration::from_millis(50)).await;
        assert_eq!(recorder.take(), [Heard::Message(b"one".to_vec())]);
    }

    #[tokio::test(start_paused = true)]
    async fn a_refused_subscription_stays_deaf_until_one_is_made() {
        let topic = MemoryTopic::default();
        topic.refuse_subscribe(true);
        let (recorder, _cancel, _handle) = start(&topic);
        sleep(Duration::from_secs(300)).await;
        assert_eq!(recorder.take(), [Heard::Deaf]);
        topic.refuse_subscribe(false);
        sleep(RETRY_MAX * 2).await;
        assert_eq!(recorder.take(), [Heard::Hearing]);
    }

    #[tokio::test(start_paused = true)]
    async fn pulls_failing_past_the_health_window_go_deaf_until_they_work() {
        let topic = MemoryTopic::default();
        let (recorder, _cancel, _handle) = start(&topic);
        sleep(Duration::from_secs(2)).await;
        recorder.take();
        topic.refuse_pull(true);
        sleep(HEALTH / 2).await;
        assert_eq!(recorder.take(), Vec::<Heard>::new());
        sleep(HEALTH).await;
        assert_eq!(recorder.take(), [Heard::Deaf]);
        topic.refuse_pull(false);
        sleep(RETRY_MAX * 2).await;
        assert_eq!(recorder.take(), [Heard::Hearing]);
    }

    #[tokio::test(start_paused = true)]
    async fn pulls_that_answer_while_nothing_is_delivered_are_deaf() {
        let topic = MemoryTopic::default();
        topic.swallow(true);
        let (recorder, _cancel, _handle) = start(&topic);
        sleep(HEALTH * 2).await;
        assert_eq!(recorder.take(), [Heard::Deaf]);
        topic.swallow(false);
        sleep(Duration::from_secs(20)).await;
        assert_eq!(recorder.take(), [Heard::Hearing]);
        topic.swallow(true);
        sleep(HEALTH * 2).await;
        assert_eq!(recorder.take(), [Heard::Deaf]);
    }

    #[tokio::test(start_paused = true)]
    async fn a_message_that_doesnt_open_never_reaches_the_listener() {
        let topic = MemoryTopic::default();
        let (recorder, _cancel, _handle) = start(&topic);
        sleep(Duration::from_secs(2)).await;
        assert_eq!(recorder.take(), [Heard::Deaf, Heard::Hearing]);
        topic.deliver(b"forged".to_vec());
        let stranger = sealed(&topic, b"another secret", Arc::new(SystemClock::new()));
        stranger.publish(b"forged").await.unwrap();
        sleep(Duration::from_secs(5)).await;
        assert_eq!(recorder.take(), Vec::<Heard>::new());
    }

    #[tokio::test(start_paused = true)]
    async fn a_forged_canary_doesnt_make_it_hear() {
        let topic = MemoryTopic::default();
        topic.swallow(true);
        let (recorder, _cancel, _handle) = start(&topic);
        sleep(Duration::from_secs(1)).await;
        let clock = SystemClock::new();
        let then = clock.now_unix_micros().raw() - HEALTH.as_micros() as u64;
        let stale = sealed(
            &topic,
            SECRET,
            Arc::new(SimClock::at(UnixMicros::new(then))),
        );
        for _ in 0..6 {
            topic.deliver(b"replicas canary\0memory-1".to_vec());
            topic.deliver(stale.seal(b"replicas canary\0memory-1"));
            sleep(Duration::from_secs(10)).await;
        }
        assert_eq!(recorder.take(), [Heard::Deaf]);
    }

    #[tokio::test(start_paused = true)]
    async fn a_lost_subscription_goes_deaf_and_subscribes_again() {
        let topic = MemoryTopic::default();
        let (recorder, _cancel, _handle) = start(&topic);
        sleep(Duration::from_secs(2)).await;
        recorder.take();
        topic.drop_subscriptions();
        sleep(Duration::from_secs(5)).await;
        assert_eq!(recorder.take(), [Heard::Deaf, Heard::Hearing]);
        assert_eq!(topic.subscriptions(), 1);
    }

    #[tokio::test(start_paused = true)]
    async fn a_message_the_listener_refuses_comes_again() {
        let topic = MemoryTopic::default();
        let (recorder, _cancel, _handle) = start(&topic);
        sleep(Duration::from_secs(2)).await;
        recorder.take();
        *recorder.refuse_next.lock() = true;
        let ours = sealed(&topic, SECRET, Arc::new(SystemClock::new()));
        ours.publish(b"one").await.unwrap();
        sleep(Duration::from_secs(5)).await;
        assert_eq!(
            recorder.take(),
            [
                Heard::Message(b"one".to_vec()),
                Heard::Message(b"one".to_vec())
            ]
        );
    }

    #[tokio::test(start_paused = true)]
    async fn cancelling_deletes_the_subscription() {
        let topic = MemoryTopic::default();
        let (_recorder, cancel, handle) = start(&topic);
        sleep(Duration::from_secs(2)).await;
        assert_eq!(topic.subscriptions(), 1);
        cancel.cancel();
        handle.await.unwrap();
        assert_eq!(topic.subscriptions(), 0);
    }
}
