//! RabbitMQ (AMQP 0-9-1) transport adapter.
//!
//! [`RabbitPublisher`] publishes a canonical [`Message`] to the default exchange
//! keyed by the message name, as a persistent message, waiting for the
//! **publisher confirm** (the durable publish threshold). [`RabbitSource`]
//! consumes single-active-consumer queues with a prefetch of one, so a queue
//! is delivered in order to one consumer at a time. An ack acknowledges the
//! delivery; a nack (a retry) requeues it in its place.
//!
//! Requires the `rabbitmq` feature. Integration-tested in
//! `tests/transports/rabbitmq_transport` against a broker (see `compose.yaml`).

use std::collections::hash_map::DefaultHasher;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures_util::stream::{BoxStream, SelectAll, StreamExt};
use futures_util::FutureExt;
use lapin::message::Delivery;
use lapin::options::{
    BasicAckOptions, BasicConsumeOptions, BasicNackOptions, BasicPublishOptions, BasicQosOptions,
    ConfirmSelectOptions, QueueDeclareOptions,
};
use lapin::protocol::constants::REPLY_SUCCESS;
use lapin::types::{AMQPValue, FieldTable, ShortString};
use lapin::{BasicProperties, Channel, Connection, ConnectionProperties};

use super::source::{MessageSource, ReceivedMessage};
use super::{retryable, MessagePublisher, TransportError};
use super::{strip_address_prefix, Message, WireEnvelope};

/// AMQP `delivery_mode` of a message the broker writes to disk, so it
/// outlives a broker restart in a durable queue. A transient message
/// (the default) is dropped when the broker restarts.
const PERSISTENT: u8 = 2;

fn settle_result(context: &str, settled: bool) -> Result<(), TransportError> {
    if settled {
        Ok(())
    } else {
        Err(TransportError::retryable(format!(
            "{context}: acker unavailable"
        )))
    }
}

/// Connect and open a channel with publisher confirms enabled: every channel
/// publishes, a consumer's too (it queues the copy of a retried message).
pub(super) async fn connect_channel(uri: &str) -> Result<Channel, TransportError> {
    let connection = Connection::connect(uri, ConnectionProperties::default())
        .await
        .map_err(|err| retryable("amqp connect", err))?;
    let channel = connection
        .create_channel()
        .await
        .map_err(|err| retryable("amqp channel", err))?;
    channel
        .confirm_select(ConfirmSelectOptions::default())
        .await
        .map_err(|err| retryable("amqp confirm_select", err))?;
    Ok(channel)
}

/// Publishes canonical messages to the default exchange, keyed by message name.
pub struct RabbitPublisher {
    channel: Channel,
}

impl RabbitPublisher {
    /// Wrap an existing channel. Enable publisher confirms on it, or a
    /// publish is not known to be stored when it returns.
    pub fn new(channel: Channel) -> Self {
        Self { channel }
    }

    /// Connect to an AMQP URI and enable publisher confirms.
    pub async fn connect(uri: &str) -> Result<Self, TransportError> {
        Ok(Self::new(connect_channel(uri).await?))
    }
}

/// Publish `message` to `exchange` with `routing_key` and wait for the
/// publisher confirm. The message travels as a [`WireEnvelope`]: its headers
/// are the AMQP header table, its payload the body.
pub(super) async fn publish_confirmed(
    channel: &Channel,
    exchange: &str,
    routing_key: &str,
    message: Message,
) -> Result<(), TransportError> {
    let envelope = WireEnvelope::encode(message)?;
    let mut headers = FieldTable::default();
    for (key, value) in envelope.headers {
        headers.insert(ShortString::from(key), AMQPValue::LongString(value.into()));
    }
    let properties = BasicProperties::default()
        .with_delivery_mode(PERSISTENT)
        .with_headers(headers);
    publish_raw(
        channel,
        exchange,
        routing_key,
        &envelope.payload,
        properties,
    )
    .await
}

/// Publish `payload` with `properties` as they are and wait for the
/// publisher confirm.
async fn publish_raw(
    channel: &Channel,
    exchange: &str,
    routing_key: &str,
    payload: &[u8],
    properties: BasicProperties,
) -> Result<(), TransportError> {
    let confirm = channel
        .basic_publish(
            ShortString::from(exchange),
            ShortString::from(routing_key),
            BasicPublishOptions::default(),
            payload,
            properties,
        )
        .await
        .map_err(|err| retryable("amqp publish", err))?;
    let confirmation = confirm
        .await
        .map_err(|err| retryable("amqp publisher confirm", err))?;
    if confirmation.is_nack() {
        return Err(TransportError::retryable("amqp publisher confirm: nack"));
    }
    Ok(())
}

impl MessagePublisher for RabbitPublisher {
    async fn publish(&self, message: Message) -> Result<(), TransportError> {
        // The default exchange routes to the queue named by the routing key.
        let routing_key = message.name.clone();
        publish_confirmed(&self.channel, "", &routing_key, message).await
    }
}

/// How long [`RabbitSource::recv`] waits for the broker to push a delivery
/// before it reports that nothing is available.
pub const RECEIVE_WAIT: Duration = Duration::from_millis(200);

/// The queue arguments every queue a consumer reads is declared with: one
/// consumer of the queue is active at a time (`x-single-active-consumer`), so
/// replicas take over from each other instead of splitting the queue.
pub(super) fn queue_arguments() -> FieldTable {
    let mut arguments = FieldTable::default();
    arguments.insert(
        ShortString::from("x-single-active-consumer"),
        AMQPValue::Boolean(true),
    );
    arguments
}

/// Declare the durable queue `queue` with [`queue_arguments`].
pub(super) async fn declare_queue(channel: &Channel, queue: &str) -> Result<(), TransportError> {
    channel
        .queue_declare(
            ShortString::from(queue),
            QueueDeclareOptions {
                durable: true,
                ..Default::default()
            },
            queue_arguments(),
        )
        .await
        .map_err(|err| retryable("amqp queue_declare", err))?;
    Ok(())
}

type Deliveries = SelectAll<BoxStream<'static, (String, Result<Delivery, lapin::Error>)>>;

/// Attempts this consumer counted for the messages it handed back, by
/// [`delivery_key`]. A requeued message keeps its headers, so its count
/// lives here: the consumer that takes it over sees it flagged as
/// redelivered and counts from there.
type Counted = Arc<Mutex<HashMap<u64, u32>>>;

/// Consumes one or more queues, resolving the message name from the
/// delivery's routing key (stripping a configured prefix — used by
/// [`RabbitBus`](super::RabbitBus) for its `{ns}.cmd.` command queues).
///
/// Every queue is a single-active-consumer queue read with a prefetch of
/// one: the broker hands this consumer one delivery of a queue at a time, in
/// queue order, and only while no other consumer of the queue is active. A
/// handed-back delivery is requeued in its place, so it is delivered again
/// before the messages behind it.
pub struct RabbitSource {
    deliveries: Deliveries,
    strip_prefix: Option<String>,
    counted: Counted,
    /// Kept open for the run: closing it hands every unacknowledged delivery
    /// back to its queue and lets another consumer become active.
    channel: Channel,
}

impl RabbitSource {
    /// Consume `queue` on `channel`. With the default exchange the routing
    /// key equals the queue name, so the delivered routing key is the message
    /// name consumers subscribe to. Declare the queue with
    /// [`x-single-active-consumer`](https://www.rabbitmq.com/docs/consumers#single-active-consumer)
    /// for one active consumer.
    pub async fn new(channel: Channel, queue: impl Into<String>) -> Result<Self, TransportError> {
        Self::consume(channel, vec![queue.into()], None).await
    }

    /// Consume several queues on one channel, optionally stripping
    /// `strip_prefix` from each delivery's routing key when deriving the
    /// message name.
    pub(super) async fn consume(
        channel: Channel,
        queues: Vec<String>,
        strip_prefix: Option<String>,
    ) -> Result<Self, TransportError> {
        channel
            .basic_qos(1, BasicQosOptions::default())
            .await
            .map_err(|err| retryable("amqp basic_qos", err))?;
        let mut deliveries = Deliveries::default();
        for queue in queues {
            let consumer = channel
                .basic_consume(
                    ShortString::from(queue.as_str()),
                    ShortString::from(""),
                    BasicConsumeOptions::default(),
                    FieldTable::default(),
                )
                .await
                .map_err(|err| retryable("amqp basic_consume", err))?;
            deliveries.push(
                consumer
                    .map(move |delivery| (queue.clone(), delivery))
                    .boxed(),
            );
        }
        Ok(Self {
            deliveries,
            strip_prefix,
            counted: Counted::default(),
            channel,
        })
    }

    /// Connect, declare a durable single-active-consumer queue, and consume
    /// it. The default exchange routes a message published with routing key
    /// == `queue` into this queue, so the queue name is the message name
    /// consumers subscribe to.
    pub async fn connect(uri: &str, queue: &str) -> Result<Self, TransportError> {
        let channel = connect_channel(uri).await?;
        declare_queue(&channel, queue).await?;
        Self::new(channel, queue).await
    }
}

impl MessageSource for RabbitSource {
    type Received = RabbitReceived;

    fn transport_name(&self) -> &'static str {
        "rabbitmq"
    }

    async fn recv(&mut self) -> Result<Option<Self::Received>, TransportError> {
        let Ok(next) = tokio::time::timeout(RECEIVE_WAIT, self.deliveries.next()).await else {
            return Ok(None);
        };
        let Some((queue, delivery)) = next else {
            return Err(TransportError::retryable(
                "amqp consumer: the broker cancelled the consumer",
            ));
        };
        let delivery = delivery.map_err(|err| retryable("amqp delivery", err))?;
        let routing_key = delivery.routing_key.to_string();
        let name = strip_address_prefix(routing_key, self.strip_prefix.as_deref());
        Ok(Some(RabbitReceived::from_delivery(
            delivery,
            name,
            &queue,
            self.counted.clone(),
        )))
    }

    async fn finish(&mut self) -> Result<(), TransportError> {
        self.channel
            .close(REPLY_SUCCESS, ShortString::from("consumer finished"))
            .await
            .map_err(|err| retryable("amqp channel close", err))
    }
}

/// A source dropped without [`finish`](MessageSource::finish) (its task
/// aborted or panicked) closes its channel before its consumers go. Dropping
/// a consumer cancels it at once, and the broker would then activate the
/// queue's next consumer while this channel still held the unacknowledged
/// delivery, which would come back behind the next message. Closing the
/// channel first hands it back in its place and ends the consumers with it.
impl Drop for RabbitSource {
    fn drop(&mut self) {
        // The first poll queues `channel.close` ahead of the cancels the
        // consumers send when they drop; the reply is not awaited.
        let _ = self
            .channel
            .close(REPLY_SUCCESS, ShortString::from("consumer dropped"))
            .now_or_never();
    }
}

/// Identifies a message across its redeliveries on one queue.
fn delivery_key(queue: &str, delivery: &Delivery) -> u64 {
    let mut hasher = DefaultHasher::new();
    queue.hash(&mut hasher);
    delivery.routing_key.as_str().hash(&mut hasher);
    delivery.data.hash(&mut hasher);
    format!("{:?}", delivery.properties.headers()).hash(&mut hasher);
    hasher.finish()
}

/// An AMQP delivery plus its settle handle.
pub struct RabbitReceived {
    delivery: Delivery,
    message: Message,
    decode_error: Option<TransportError>,
    attempts: u32,
    key: u64,
    counted: Counted,
}

impl RabbitReceived {
    /// Build from a delivery whose address names the message `name`. Used by
    /// [`RabbitBus`](super::RabbitBus), which derives the name from the routing
    /// key (stripping its `{ns}.cmd.` prefix for commands) rather than the queue.
    ///
    /// The attempt is one more than this consumer counted for the message,
    /// or 2 for a message the broker flags as redelivered that this consumer
    /// has not counted (another consumer handed it back or ended without
    /// settling it), or 1.
    fn from_delivery(delivery: Delivery, name: String, queue: &str, counted: Counted) -> Self {
        let key = delivery_key(queue, &delivery);
        let first = 1 + u32::from(delivery.redelivered);
        let attempts = counted
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .get(&key)
            .map_or(first, |count| count.saturating_add(1).max(first));
        let headers: Vec<(String, String)> = delivery
            .properties
            .headers()
            .as_ref()
            .into_iter()
            .flat_map(|headers| headers.inner())
            .map(|(key, value)| (key.to_string(), amqp_value_to_string(value)))
            .collect();
        let (message, decode_error) = WireEnvelope {
            name,
            headers,
            payload: delivery.data.clone(),
        }
        .decode();
        Self {
            delivery,
            message,
            decode_error,
            attempts,
            key,
            counted,
        }
    }

    fn count(&self, handed_back: bool) {
        let mut counted = self
            .counted
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if handed_back {
            counted.insert(self.key, self.attempts);
        } else {
            counted.remove(&self.key);
        }
    }
}

impl ReceivedMessage for RabbitReceived {
    fn message(&self) -> &Message {
        &self.message
    }

    /// Counted by this consumer across its own redeliveries of the message.
    /// A consumer that takes a requeued message over counts it afresh (from
    /// 2, as a redelivery).
    fn attempts(&self) -> u32 {
        self.attempts
    }

    fn decode_error(&self) -> Option<&TransportError> {
        self.decode_error.as_ref()
    }

    async fn ack(self) -> Result<(), TransportError> {
        self.count(false);
        let settled = self
            .delivery
            .ack(BasicAckOptions::default())
            .await
            .map_err(|err| retryable("amqp ack", err))?;
        settle_result("amqp ack", settled)
    }

    /// The delivery stays unacknowledged for the delay, holding the queue
    /// (its prefetch is one); then it is requeued in its place, so it is the
    /// queue's next delivery. If this consumer dies first, the broker
    /// requeues it the same way.
    async fn nack(self, delay: Duration) -> Result<(), TransportError> {
        tokio::time::sleep(delay).await;
        self.count(true);
        let settled = self
            .delivery
            .nack(BasicNackOptions {
                requeue: true,
                ..Default::default()
            })
            .await
            .map_err(|err| retryable("amqp nack", err))?;
        settle_result("amqp nack", settled)
    }
}

fn amqp_value_to_string(value: &AMQPValue) -> String {
    match value {
        AMQPValue::LongString(s) => s.to_string(),
        AMQPValue::ShortString(s) => s.to_string(),
        other => format!("{other:?}"),
    }
}
