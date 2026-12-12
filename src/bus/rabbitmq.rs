//! RabbitMQ (AMQP 0-9-1) transport adapter.
//!
//! [`RabbitPublisher`] publishes a canonical [`Message`] to the default exchange
//! keyed by the message name, as a persistent message, waiting for the
//! **publisher confirm** (the durable publish threshold). [`RabbitSource`]
//! reads queues in one of two ways, chosen by whether its router is
//! [ordered](super::MessageRouter::ordered):
//!
//! - **Unordered** (handlers, commands, snapshot projectors): it polls with
//!   `basic.get`, so the replicas of a group compete for a queue's messages.
//!   A retry queues a copy that counts the failed delivery behind the
//!   queue's other messages and acknowledges the original, so the attempt
//!   count travels with the message and a failing message does not hold up
//!   the ones behind it.
//! - **Ordered** (a stream-ordered projector): the queue is declared
//!   `x-single-active-consumer` and consumed with `basic.consume` and a
//!   prefetch of one, so it is delivered in order to one consumer at a time.
//!   A retry requeues the delivery in its place.
//!
//! Requires the `rabbitmq` feature. Integration-tested in
//! `tests/transports/rabbitmq_transport` against a broker (see `compose.yaml`).

use std::collections::hash_map::DefaultHasher;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures_util::stream::{self, BoxStream, SelectAll, StreamExt};
use futures_util::FutureExt;
use lapin::message::Delivery;
use lapin::options::{
    BasicAckOptions, BasicConsumeOptions, BasicGetOptions, BasicNackOptions, BasicPublishOptions,
    BasicQosOptions, ConfirmSelectOptions, QueueDeclareOptions,
};
use lapin::protocol::constants::REPLY_SUCCESS;
use lapin::protocol::{AMQPErrorKind, AMQPSoftError};
use lapin::types::{AMQPValue, FieldTable, ShortString};
use lapin::{BasicProperties, Channel, Connection, ConnectionProperties, ErrorKind};

use super::source::{MessageSource, ReceivedMessage};
use super::wire_envelope::parse_failed_deliveries;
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

/// Connect to an AMQP URI.
pub(super) async fn connect(uri: &str) -> Result<Connection, TransportError> {
    Connection::connect(uri, ConnectionProperties::default())
        .await
        .map_err(|err| retryable("amqp connect", err))
}

/// Open a channel on `connection` with publisher confirms enabled: every
/// channel publishes, an unordered consumer's too (it queues the copy of a
/// retried message).
pub(super) async fn confirmed_channel(connection: &Connection) -> Result<Channel, TransportError> {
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

/// Connect and open a channel with publisher confirms enabled. The
/// connection lives as long as the channel.
pub(super) async fn connect_channel(uri: &str) -> Result<Channel, TransportError> {
    confirmed_channel(&connect(uri).await?).await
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

/// How long an ordered [`RabbitSource::recv`] waits for the broker to push a
/// delivery before it reports that nothing is available.
pub const RECEIVE_WAIT: Duration = Duration::from_millis(200);

/// How long an idle unordered [`RabbitSource`] waits between polls.
pub const POLL_INTERVAL: Duration = Duration::from_millis(50);

/// The longest a retry holds its delivery unacknowledged before handing it
/// back; a longer backoff is cut to it. The broker closes a channel that
/// holds a delivery past its `consumer_timeout` (30 minutes by default), so
/// a hold stays far below it.
pub const MAX_RETRY_HOLD: Duration = Duration::from_secs(60);

/// Whether the broker refused a declaration because the queue exists with
/// other properties or arguments (`PRECONDITION_FAILED`, 406).
fn precondition_failed(error: &lapin::Error) -> bool {
    matches!(
        error.kind(),
        ErrorKind::ProtocolError(amqp)
            if *amqp.kind() == AMQPErrorKind::Soft(AMQPSoftError::PRECONDITIONFAILED)
    )
}

/// Declare the durable queue `queue`, with `x-single-active-consumer` when
/// `single_active`.
///
/// A queue that exists with other arguments is refused by the broker, which
/// also closes `channel`: that error is permanent, since declaring again
/// cannot change it. Declare on a channel nothing else uses.
pub(super) async fn declare_queue(
    channel: &Channel,
    queue: &str,
    single_active: bool,
) -> Result<(), TransportError> {
    let mut arguments = FieldTable::default();
    if single_active {
        arguments.insert(
            ShortString::from("x-single-active-consumer"),
            AMQPValue::Boolean(true),
        );
    }
    channel
        .queue_declare(
            ShortString::from(queue),
            QueueDeclareOptions {
                durable: true,
                ..Default::default()
            },
            arguments,
        )
        .await
        .map_err(|err| {
            if precondition_failed(&err) {
                let (wanted, has) = if single_active {
                    ("a single active consumer", "without one")
                } else {
                    ("competing consumers", "with a single active consumer")
                };
                TransportError::permanent(format!(
                    "amqp queue_declare `{queue}`: this consumer needs {wanted}, and the queue \
                     exists {has} (or with other arguments), declared by another program or \
                     version; this consumer cannot read it until it is deleted (once nothing \
                     reads it and it is drained) and declared again: {err}"
                ))
            } else {
                retryable("amqp queue_declare", err)
            }
        })?;
    Ok(())
}

type Deliveries = SelectAll<BoxStream<'static, (String, Result<Delivery, TransportError>)>>;

/// The message an ordered consumer handed back last, per queue: a key from
/// [`delivery_key`] and the attempts it counted. A requeued message keeps
/// its headers and comes back first (prefetch one, in its place), so one
/// entry per queue is all the count needs; a consumer that takes it over
/// sees it flagged as redelivered and counts from there.
type HandedBack = Arc<Mutex<HashMap<String, (u64, u32)>>>;

/// Consumes one or more queues, resolving the message name from the
/// delivery's routing key (stripping a configured prefix — used by
/// [`RabbitBus`](super::RabbitBus) for its `{ns}.cmd.` command queues).
///
/// An unordered source polls with `basic.get`; polling is *sticky*: each
/// `recv` starts at the queue that last yielded a message, so draining a
/// busy queue costs one `basic.get` per message. `recv` reports nothing
/// available after one empty cycle over all queues; an idle consumer then
/// waits [`POLL_INTERVAL`] before the next cycle.
///
/// An ordered source reads single-active-consumer queues with
/// `basic.consume` and a prefetch of one: the broker hands it one delivery
/// of a queue at a time, in queue order, and only while no other consumer of
/// the queue is active. A handed-back delivery is requeued in its place, so
/// it is delivered again before the messages behind it.
pub struct RabbitSource {
    feed: Feed,
    strip_prefix: Option<String>,
    /// Kept open for the run: closing it hands every unacknowledged delivery
    /// back to its queue (and lets an ordered queue's next consumer become
    /// active).
    channel: Channel,
}

enum Feed {
    Polled {
        queues: Vec<String>,
        /// Index of the queue that most recently yielded a message.
        current: usize,
    },
    Consumed {
        deliveries: Deliveries,
        handed_back: HandedBack,
    },
}

impl RabbitSource {
    /// Read `queue` on `channel`. With the default exchange the routing key
    /// equals the queue name, so the delivered routing key is the message
    /// name consumers subscribe to. Enable publisher confirms on the channel:
    /// an unordered retry queues a copy of the message on it.
    ///
    /// An `ordered` source needs the queue declared with
    /// [`x-single-active-consumer`](https://www.rabbitmq.com/docs/consumers#single-active-consumer)
    /// for one active consumer.
    pub async fn new(
        channel: Channel,
        queue: impl Into<String>,
        ordered: bool,
    ) -> Result<Self, TransportError> {
        Self::consume(channel, vec![queue.into()], None, ordered).await
    }

    /// Read several queues on one channel, optionally stripping
    /// `strip_prefix` from each delivery's routing key when deriving the
    /// message name.
    pub(super) async fn consume(
        channel: Channel,
        queues: Vec<String>,
        strip_prefix: Option<String>,
        ordered: bool,
    ) -> Result<Self, TransportError> {
        let feed = if ordered {
            Feed::Consumed {
                deliveries: consume_in_order(&channel, queues).await?,
                handed_back: HandedBack::default(),
            }
        } else {
            Feed::Polled { queues, current: 0 }
        };
        Ok(Self {
            feed,
            strip_prefix,
            channel,
        })
    }

    /// Connect, declare a durable queue (single-active-consumer when
    /// `ordered`), and read it. The default exchange routes a message
    /// published with routing key == `queue` into this queue, so the queue
    /// name is the message name consumers subscribe to.
    pub async fn connect(uri: &str, queue: &str, ordered: bool) -> Result<Self, TransportError> {
        let channel = connect_channel(uri).await?;
        declare_queue(&channel, queue, ordered).await?;
        Self::new(channel, queue, ordered).await
    }
}

/// `basic.consume` every queue with a prefetch of one. A consumer the broker
/// cancels (its queue deleted, a failover) ends with an error, so the run
/// ends and is started again instead of reading the other queues alone.
async fn consume_in_order(
    channel: &Channel,
    queues: Vec<String>,
) -> Result<Deliveries, TransportError> {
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
        let cancelled = TransportError::retryable(format!(
            "amqp consumer of `{queue}`: the broker cancelled the consumer"
        ));
        let named = queue.clone();
        deliveries.push(
            consumer
                .map(move |delivery| {
                    (
                        named.clone(),
                        delivery.map_err(|err| retryable("amqp delivery", err)),
                    )
                })
                .chain(stream::once(async move { (queue, Err(cancelled)) }))
                .boxed(),
        );
    }
    Ok(deliveries)
}

impl MessageSource for RabbitSource {
    type Received = RabbitReceived;

    fn transport_name(&self) -> &'static str {
        "rabbitmq"
    }

    async fn recv(&mut self) -> Result<Option<Self::Received>, TransportError> {
        let strip_prefix = self.strip_prefix.as_deref();
        match &mut self.feed {
            Feed::Polled { queues, current } => {
                for offset in 0..queues.len() {
                    let index = (*current + offset) % queues.len();
                    let got = self
                        .channel
                        .basic_get(
                            ShortString::from(queues[index].as_str()),
                            BasicGetOptions::default(),
                        )
                        .await
                        .map_err(|err| retryable("amqp basic_get", err))?;
                    if let Some(get) = got {
                        *current = index;
                        let routing_key = get.delivery.routing_key.to_string();
                        let name = strip_address_prefix(routing_key, strip_prefix);
                        return Ok(Some(RabbitReceived::copied(
                            get.delivery,
                            name,
                            self.channel.clone(),
                            queues[index].clone(),
                        )));
                    }
                }
                Ok(None)
            }
            Feed::Consumed {
                deliveries,
                handed_back,
            } => {
                let Ok(next) = tokio::time::timeout(RECEIVE_WAIT, deliveries.next()).await else {
                    return Ok(None);
                };
                let Some((queue, delivery)) = next else {
                    return Err(TransportError::retryable(
                        "amqp consumer: the broker cancelled every consumer",
                    ));
                };
                let delivery = delivery?;
                let routing_key = delivery.routing_key.to_string();
                let name = strip_address_prefix(routing_key, strip_prefix);
                Ok(Some(RabbitReceived::in_place(
                    delivery,
                    name,
                    queue,
                    handed_back.clone(),
                )))
            }
        }
    }

    async fn ready(&mut self) {
        if matches!(self.feed, Feed::Polled { .. }) {
            tokio::time::sleep(POLL_INTERVAL).await
        }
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
    /// The queue the delivery came from.
    queue: String,
    retry: Retry,
}

/// How a delivery is handed back.
enum Retry {
    /// Queue a copy that counts it behind the queue's other messages, then
    /// acknowledge it (an unordered source).
    Copy {
        /// The name the delivery's address gave the message: the copy is
        /// addressed to the queue, which does not name it.
        name: String,
        /// The channel the delivery came from; the copy is published there.
        channel: Channel,
    },
    /// Requeue it in its place (an ordered source).
    InPlace { key: u64, handed_back: HandedBack },
}

impl RabbitReceived {
    /// A delivery of an unordered source. Its attempt is one more than the
    /// deliveries its [`FAILED_DELIVERIES`](WireEnvelope::FAILED_DELIVERIES)
    /// header counts, and one more again when the broker flags it as
    /// redelivered: a consumer that received it ended without settling it.
    fn copied(delivery: Delivery, name: String, channel: Channel, queue: String) -> Self {
        let failed = header(&delivery, WireEnvelope::FAILED_DELIVERIES)
            .and_then(|value| parse_failed_deliveries(&value).ok())
            .unwrap_or(0);
        let attempts = failed
            .saturating_add(1)
            .saturating_add(u32::from(delivery.redelivered));
        Self::new(
            delivery,
            name.clone(),
            attempts,
            queue,
            Retry::Copy { name, channel },
        )
    }

    /// A delivery of an ordered source. Its attempt is one more than this
    /// consumer counted for the message it handed back last on the queue, or
    /// 2 for a message the broker flags as redelivered that this consumer
    /// has not counted (another consumer handed it back or ended without
    /// settling it), or 1.
    fn in_place(delivery: Delivery, name: String, queue: String, handed_back: HandedBack) -> Self {
        let key = delivery_key(&queue, &delivery);
        let first = 1 + u32::from(delivery.redelivered);
        let attempts = handed_back
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .get(&queue)
            .filter(|(counted, _)| *counted == key)
            .map_or(first, |(_, count)| count.saturating_add(1).max(first));
        Self::new(
            delivery,
            name,
            attempts,
            queue,
            Retry::InPlace { key, handed_back },
        )
    }

    fn new(delivery: Delivery, name: String, attempts: u32, queue: String, retry: Retry) -> Self {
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
            queue,
            retry,
        }
    }

    /// Queue a copy of this delivery on its own queue that counts it as
    /// failed, with every property and header it arrived with. The copy is
    /// addressed to the queue, so it names its message in a
    /// [`NAME`](WireEnvelope::NAME) header.
    async fn queue_copy(&self, name: &str, channel: &Channel) -> Result<(), TransportError> {
        let mut headers = self
            .delivery
            .properties
            .headers()
            .as_ref()
            .map(|headers| headers.inner().clone())
            .unwrap_or_default();
        headers.retain(|key, _| {
            !key.as_str()
                .eq_ignore_ascii_case(WireEnvelope::FAILED_DELIVERIES)
        });
        headers.insert(
            ShortString::from(WireEnvelope::FAILED_DELIVERIES),
            AMQPValue::LongString(self.attempts.to_string().into()),
        );
        if !headers
            .keys()
            .any(|key| key.as_str().eq_ignore_ascii_case(WireEnvelope::NAME))
        {
            headers.insert(
                ShortString::from(WireEnvelope::NAME),
                AMQPValue::LongString(name.to_owned().into()),
            );
        }
        let properties = self
            .delivery
            .properties
            .clone()
            .with_delivery_mode(PERSISTENT)
            .with_headers(FieldTable::from(headers));
        publish_raw(channel, "", &self.queue, &self.delivery.data, properties).await
    }

    /// Record (`Some`) or forget (`None`) the count of the message an
    /// ordered consumer hands back on this delivery's queue.
    fn hand_back(&self, attempts: Option<u32>) {
        let Retry::InPlace { key, handed_back } = &self.retry else {
            return;
        };
        let mut handed_back = handed_back
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        match attempts {
            Some(attempts) => {
                handed_back.insert(self.queue.clone(), (*key, attempts));
            }
            None => {
                handed_back.remove(&self.queue);
            }
        }
    }

    async fn requeue(self) -> Result<(), TransportError> {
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

    async fn acknowledge(self) -> Result<(), TransportError> {
        let settled = self
            .delivery
            .ack(BasicAckOptions::default())
            .await
            .map_err(|err| retryable("amqp ack", err))?;
        settle_result("amqp ack", settled)
    }
}

fn header(delivery: &Delivery, key: &str) -> Option<String> {
    delivery
        .properties
        .headers()
        .as_ref()?
        .inner()
        .iter()
        .find(|(name, _)| name.as_str().eq_ignore_ascii_case(key))
        .map(|(_, value)| amqp_value_to_string(value))
}

impl ReceivedMessage for RabbitReceived {
    fn message(&self) -> &Message {
        &self.message
    }

    /// An unordered source's count travels with the message, so a consumer
    /// that takes over continues it. An ordered source counts across its own
    /// redeliveries of the message; a consumer that takes a requeued message
    /// over counts it afresh (from 2, as a redelivery).
    fn attempts(&self) -> u32 {
        self.attempts
    }

    fn decode_error(&self) -> Option<&TransportError> {
        self.decode_error.as_ref()
    }

    async fn ack(self) -> Result<(), TransportError> {
        self.hand_back(None);
        self.acknowledge().await
    }

    /// The delivery stays unacknowledged for the delay (at most
    /// [`MAX_RETRY_HOLD`]). Then an unordered source queues a copy that
    /// counts it as failed behind the queue's other messages, and
    /// acknowledges the delivery: if this consumer dies before the copy is
    /// stored, the broker requeues the delivery itself, flagged as
    /// redelivered; if it dies between the two, both are delivered (the
    /// consumer's inbox removes the second, as for any duplicate). An
    /// ordered source requeues the delivery in its place, so it is the
    /// queue's next delivery; if this consumer dies first, the broker
    /// requeues it the same way.
    async fn nack(self, delay: Duration) -> Result<(), TransportError> {
        tokio::time::sleep(delay.min(MAX_RETRY_HOLD)).await;
        let copy = match &self.retry {
            Retry::Copy { name, channel } => Some(self.queue_copy(name, channel).await),
            Retry::InPlace { .. } => None,
        };
        match copy {
            Some(Ok(())) => self.acknowledge().await,
            Some(Err(error)) => {
                // Hand the delivery back as it is: redelivered, it still counts.
                let _ = self.requeue().await;
                Err(error)
            }
            None => {
                self.hand_back(Some(self.attempts));
                self.requeue().await
            }
        }
    }
}

fn amqp_value_to_string(value: &AMQPValue) -> String {
    match value {
        AMQPValue::LongString(s) => s.to_string(),
        AMQPValue::ShortString(s) => s.to_string(),
        other => format!("{other:?}"),
    }
}
