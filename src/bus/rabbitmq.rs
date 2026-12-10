//! RabbitMQ (AMQP 0-9-1) transport adapter.
//!
//! [`RabbitPublisher`] publishes a canonical [`Message`] to the default exchange
//! keyed by the message name, as a persistent message, waiting for the
//! **publisher confirm** (the durable publish threshold). [`RabbitSource`]
//! polls a queue with `basic_get`. An ack acknowledges the delivery; a nack
//! (a retry) queues a copy that counts the failed delivery and then
//! acknowledges the original, so the attempt count travels with the message.
//!
//! Requires the `rabbitmq` feature. Integration-tested in
//! `tests/transports/rabbitmq_transport` against a broker (see `compose.yaml`).

use std::time::Duration;

use lapin::message::Delivery;
use lapin::options::{
    BasicAckOptions, BasicGetOptions, BasicNackOptions, BasicPublishOptions, ConfirmSelectOptions,
    QueueDeclareOptions,
};
use lapin::types::{AMQPValue, FieldTable, ShortString};
use lapin::{BasicProperties, Channel, Connection, ConnectionProperties};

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

/// Polls one or more queues with `basic_get`, resolving the message name from
/// the delivery's routing key (stripping a configured prefix — used by
/// [`RabbitBus`](super::RabbitBus) for its `{ns}.cmd.` command queues).
///
/// Polling is *sticky*: each `recv` starts at the queue that last yielded a
/// message, so draining a busy queue costs one `basic_get` per message instead
/// of re-polling every just-empty queue each time. `recv` reports nothing
/// available after one empty cycle over all queues; an idle consumer then
/// waits [`POLL_INTERVAL`] before the next cycle.
/// How long an idle [`RabbitSource`] waits between polls.
pub const POLL_INTERVAL: Duration = Duration::from_millis(50);

pub struct RabbitSource {
    channel: Channel,
    queues: Vec<String>,
    strip_prefix: Option<String>,
    /// Index of the queue that most recently yielded a message.
    current: usize,
}

impl RabbitSource {
    /// Wrap an existing channel bound to `queue`. With the default exchange the
    /// routing key equals the queue name, so the delivered routing key is the
    /// message name consumers subscribe to. Enable publisher confirms on the
    /// channel: a retry queues a copy of the message on it and acknowledges
    /// the original once the copy is stored.
    pub fn new(channel: Channel, queue: impl Into<String>) -> Self {
        Self::multi(channel, vec![queue.into()], None)
    }

    /// Poll several queues on one channel, optionally stripping `strip_prefix`
    /// from each delivery's routing key when deriving the message name.
    pub(super) fn multi(
        channel: Channel,
        queues: Vec<String>,
        strip_prefix: Option<String>,
    ) -> Self {
        Self {
            channel,
            queues,
            strip_prefix,
            current: 0,
        }
    }

    /// Connect, declare a durable queue, and poll it. The default exchange routes
    /// a message published with routing key == `queue` into this queue, so the
    /// queue name is the message name consumers subscribe to.
    pub async fn connect(uri: &str, queue: &str) -> Result<Self, TransportError> {
        let channel = connect_channel(uri).await?;
        channel
            .queue_declare(
                ShortString::from(queue),
                QueueDeclareOptions {
                    durable: true,
                    ..Default::default()
                },
                FieldTable::default(),
            )
            .await
            .map_err(|err| retryable("amqp queue_declare", err))?;
        Ok(Self::new(channel, queue))
    }
}

impl MessageSource for RabbitSource {
    type Received = RabbitReceived;

    fn transport_name(&self) -> &'static str {
        "rabbitmq"
    }

    async fn recv(&mut self) -> Result<Option<Self::Received>, TransportError> {
        for offset in 0..self.queues.len() {
            let index = (self.current + offset) % self.queues.len();
            let got = self
                .channel
                .basic_get(
                    ShortString::from(self.queues[index].as_str()),
                    BasicGetOptions::default(),
                )
                .await
                .map_err(|err| retryable("amqp basic_get", err))?;
            if let Some(get) = got {
                self.current = index;
                let routing_key = get.delivery.routing_key.to_string();
                let name = strip_address_prefix(routing_key, self.strip_prefix.as_deref());
                return Ok(Some(RabbitReceived::from_delivery(
                    get.delivery,
                    name,
                    self.channel.clone(),
                    self.queues[index].clone(),
                )));
            }
        }
        Ok(None)
    }

    async fn ready(&mut self) {
        tokio::time::sleep(POLL_INTERVAL).await
    }
}

/// An AMQP delivery plus its settle handle.
pub struct RabbitReceived {
    delivery: Delivery,
    message: Message,
    decode_error: Option<TransportError>,
    attempts: u32,
    /// The name the delivery's address gave the message, for the copy a
    /// retry queues (its address is the queue, which does not name it).
    name: String,
    /// The channel and queue the delivery came from; a retry queues its copy
    /// there.
    channel: Channel,
    queue: String,
}

impl RabbitReceived {
    /// Build from a delivery whose address names the message `name`. Used by
    /// [`RabbitBus`](super::RabbitBus), which derives the name from the routing
    /// key (stripping its `{ns}.cmd.` prefix for commands) rather than the queue.
    ///
    /// The attempt is one more than the deliveries its
    /// [`FAILED_DELIVERIES`](WireEnvelope::FAILED_DELIVERIES) header counts,
    /// and one more again when the broker flags it as redelivered: a consumer
    /// that received it ended without settling it.
    fn from_delivery(delivery: Delivery, name: String, channel: Channel, queue: String) -> Self {
        let payload = delivery.data.clone();
        let headers: Vec<(String, String)> = delivery
            .properties
            .headers()
            .as_ref()
            .into_iter()
            .flat_map(|headers| headers.inner())
            .map(|(key, value)| (key.to_string(), amqp_value_to_string(value)))
            .collect();
        let failed = headers
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(WireEnvelope::FAILED_DELIVERIES))
            .and_then(|(_, value)| parse_failed_deliveries(value).ok())
            .unwrap_or(0);
        let attempts = failed
            .saturating_add(1)
            .saturating_add(u32::from(delivery.redelivered));
        let (message, decode_error) = WireEnvelope {
            name: name.clone(),
            headers,
            payload,
        }
        .decode();
        Self {
            delivery,
            message,
            decode_error,
            attempts,
            name,
            channel,
            queue,
        }
    }

    /// Queue a copy of this delivery on its own queue that counts it as
    /// failed, with every property and header it arrived with. The copy is
    /// addressed to the queue, so it names its message in a
    /// [`NAME`](WireEnvelope::NAME) header.
    async fn queue_retry(&self) -> Result<(), TransportError> {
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
                AMQPValue::LongString(self.name.clone().into()),
            );
        }
        let properties = self
            .delivery
            .properties
            .clone()
            .with_delivery_mode(PERSISTENT)
            .with_headers(FieldTable::from(headers));
        publish_raw(
            &self.channel,
            "",
            &self.queue,
            &self.delivery.data,
            properties,
        )
        .await
    }
}

impl ReceivedMessage for RabbitReceived {
    fn message(&self) -> &Message {
        &self.message
    }

    /// Carried by the message (see [`RabbitReceived::from_delivery`]), so a
    /// consumer that takes over continues the count.
    fn attempts(&self) -> u32 {
        self.attempts
    }

    fn decode_error(&self) -> Option<&TransportError> {
        self.decode_error.as_ref()
    }

    async fn ack(self) -> Result<(), TransportError> {
        let settled = self
            .delivery
            .ack(BasicAckOptions::default())
            .await
            .map_err(|err| retryable("amqp ack", err))?;
        settle_result("amqp ack", settled)
    }

    /// The delivery stays unacknowledged for the delay; then a copy that
    /// counts it as failed is queued behind the queue's other messages, and
    /// the delivery is acknowledged. If this consumer dies before the copy is
    /// stored, the broker requeues the delivery itself, flagged as
    /// redelivered; if it dies between the two, both are delivered (the
    /// consumer's inbox removes the second, as for any duplicate).
    async fn nack(self, delay: Duration) -> Result<(), TransportError> {
        tokio::time::sleep(delay).await;
        if let Err(error) = self.queue_retry().await {
            // Hand the delivery back as it is: redelivered, it still counts.
            let _ = self
                .delivery
                .nack(BasicNackOptions {
                    requeue: true,
                    ..Default::default()
                })
                .await;
            return Err(error);
        }
        let settled = self
            .delivery
            .ack(BasicAckOptions::default())
            .await
            .map_err(|err| retryable("amqp ack", err))?;
        settle_result("amqp ack", settled)
    }
}

fn amqp_value_to_string(value: &AMQPValue) -> String {
    match value {
        AMQPValue::LongString(s) => s.to_string(),
        AMQPValue::ShortString(s) => s.to_string(),
        other => format!("{other:?}"),
    }
}
