//! Redis Streams [`MessagePublisher`] and [`RedisStreamBus`].
//!
//! Each [`Message`] becomes one `XADD` entry laid out as a [`WireEnvelope`]:
//! the fields `name` and `payload` (raw bytes), then one `header:<key>` field
//! per envelope header (`header:x-distributed-id`, `header:x-distributed-kind`,
//! `header:x-distributed-content-type`, then the metadata in order). By default the stream key is `<prefix>:{<message name>}`;
//! [`RedisStreamPublisher::with_stream`] sends everything to one stream.
//!
//! # Dedupe
//!
//! Redis Streams do not deduplicate natively, so a message with a stable id
//! is published by a Lua script that first `SET NX EX`s a marker key
//! `<stream key>:dedupe:<id>` and only `XADD`s when the marker was new — both
//! in one atomic script, with the marker sharing the stream's hash tag so it
//! works on Redis Cluster. A retried outbox row inside the dedupe window
//! therefore resolves `Ok` without a second entry. Messages without an id are
//! appended unconditionally.
//!
//! # Publish threshold
//!
//! `publish` resolves `Ok` once Redis replies to the script, i.e. the entry is
//! in the primary's memory. Durability beyond that depends on the server's
//! AOF/replication configuration; any error or timeout is retryable so the
//! outbox row stays pending.
//!
//! # The bus
//!
//! [`RedisStreamBus`] sends every command to the stream `<prefix>:{<ns>}:cmd`
//! and every event to `<prefix>:{<ns>}:evt`, so each kind keeps publish order
//! across names. A consumer reads with a Redis consumer group: commands use
//! one group per consumer identity on the command stream (its listeners
//! compete), events one per identity on the event stream (every identity sees
//! every event, its subscribers compete). A new group starts at the beginning
//! of the stream.
//!
//! An entry stays pending in its group until it is acknowledged (`XACK`). A
//! nack hands it back by setting its idle time so it becomes claimable once
//! its delay has passed. A consumer that stops renewing an entry for the
//! lease (a crash) loses it the same way. A consumer renews, acknowledges
//! and hands back only an entry it still owns: one another consumer claimed
//! after this one stalled past the lease is that consumer's.
//!
//! How a consumer picks its next entry depends on its router:
//!
//! - **Unordered** (handlers, commands, snapshot projectors): the replicas
//!   of a group read side by side. A consumer claims an entry that has been
//!   idle for the lease (`XAUTOCLAIM`) before it reads new ones, so a
//!   handed-back entry is delivered once its delay has passed, and the
//!   entries behind it are not held up meanwhile. Each claim scans a few
//!   pending entries from where the consumer's last one stopped, wrapping
//!   at the end, so an idle entry behind many held ones is reached too.
//! - **[Ordered](super::MessageRouter::ordered)** (a stream-ordered
//!   projector): one consumer of the group reads at a time. It holds the
//!   group's reader key (`<stream>:reader:<group>`, renewed on every read
//!   and expiring a lease after its holder stops), and the other replicas
//!   wait for it. The reader delivers the group's oldest pending entry before
//!   any new one, waiting for it to become claimable: a handed-back or
//!   orphaned entry keeps its place, and nothing behind it is delivered
//!   first. So the group is delivered in stream order whatever the number of
//!   replicas.

use std::sync::Arc;
use std::time::Duration;

use redis::aio::{ConnectionManager, ConnectionManagerConfig};
use redis::{Client, Script, Value};

use super::source::{MessageSource, ReceivedMessage};
use super::{
    run_source, Bus, BusConsumer, BusTopologyConfig, Message, MessageKind, MessagePublisher,
    MessageRouter, PublishDeadLetters, RunOptions, TransportError, WireEnvelope,
};

/// Default stream key prefix.
pub const DEFAULT_REDIS_STREAM_PREFIX: &str = "distributed:stream";
/// Default dedupe window.
pub const DEFAULT_REDIS_DEDUPE_TTL: Duration = Duration::from_secs(24 * 60 * 60);

const PUBLISH_SCRIPT: &str = r#"
local ttl = tonumber(ARGV[1])
local maxlen = tonumber(ARGV[2])
if KEYS[2] ~= nil then
  if not redis.call('SET', KEYS[2], '1', 'NX', 'EX', ttl) then
    return 0
  end
end
local args = {'XADD', KEYS[1]}
if maxlen > 0 then
  table.insert(args, 'MAXLEN')
  table.insert(args, '~')
  table.insert(args, maxlen)
end
table.insert(args, '*')
for i = 3, #ARGV do
  table.insert(args, ARGV[i])
end
redis.call(unpack(args))
return 1
"#;

/// Take or keep the group's reader key: set it to this consumer, expiring
/// after `ARGV[2]` ms, unless another consumer holds it.
const LEAD_SCRIPT: &str = r#"
local holder = redis.call('GET', KEYS[1])
if holder == false or holder == ARGV[1] then
  redis.call('SET', KEYS[1], ARGV[1], 'PX', ARGV[2])
  return 1
end
return 0
"#;

/// Settle entry `ARGV[3]` of group `ARGV[1]` only if consumer `ARGV[2]`
/// still owns it: `ack` acknowledges it, `claim` resets its idle time to
/// `ARGV[5]` ms (and its delivery count to `ARGV[6]` unless empty). `1` when
/// it did, `0` when another consumer owns the entry or none does.
const SETTLE_SCRIPT: &str = r#"
local owned = redis.call('XPENDING', KEYS[1], ARGV[1], ARGV[3], ARGV[3], 1, ARGV[2])
if #owned == 0 then
  return 0
end
if ARGV[4] == 'ack' then
  redis.call('XACK', KEYS[1], ARGV[1], ARGV[3])
  return 1
end
local claim = {'XCLAIM', KEYS[1], ARGV[1], ARGV[2], 0, ARGV[3], 'IDLE', ARGV[5]}
if ARGV[6] ~= '' then
  table.insert(claim, 'RETRYCOUNT')
  table.insert(claim, ARGV[6])
end
table.insert(claim, 'JUSTID')
redis.call(unpack(claim))
return 1
"#;

/// Give up the group's reader key if this consumer holds it.
const RESIGN_SCRIPT: &str = r#"
if redis.call('GET', KEYS[1]) == ARGV[1] then
  redis.call('DEL', KEYS[1])
end
return 0
"#;

/// Publishes canonical messages to Redis Streams with `XADD`.
#[derive(Clone)]
pub struct RedisStreamPublisher {
    conn: ConnectionManager,
    prefix: String,
    stream: Option<String>,
    dedupe_ttl: Duration,
    max_len: u64,
    script: Script,
}

fn retryable(context: &str, err: impl std::fmt::Display) -> TransportError {
    TransportError::retryable(format!("redis {context}: {err}"))
}

/// A connection manager for `url` that connects on first use.
fn lazy_connection(
    url: &str,
    response_timeout: Duration,
) -> Result<ConnectionManager, TransportError> {
    let client =
        Client::open(url).map_err(|err| TransportError::permanent(format!("redis url: {err}")))?;
    let config = ConnectionManagerConfig::new()
        .set_connection_timeout(Some(Duration::from_secs(2)))
        .set_response_timeout(Some(response_timeout))
        .set_number_of_retries(1);
    client
        .get_connection_manager_lazy(config)
        .map_err(|err| retryable("connect", err))
}

impl RedisStreamPublisher {
    /// Connect lazily to `url`; construction never contacts Redis.
    pub fn connect(url: &str) -> Result<Self, TransportError> {
        Ok(Self::new(lazy_connection(url, Duration::from_secs(5))?))
    }

    /// Wrap an existing connection manager.
    pub fn new(conn: ConnectionManager) -> Self {
        Self {
            conn,
            prefix: DEFAULT_REDIS_STREAM_PREFIX.to_string(),
            stream: None,
            dedupe_ttl: DEFAULT_REDIS_DEDUPE_TTL,
            max_len: 0,
            script: Script::new(PUBLISH_SCRIPT),
        }
    }

    /// Key prefix for per-name streams (default [`DEFAULT_REDIS_STREAM_PREFIX`]).
    pub fn with_prefix(mut self, prefix: impl Into<String>) -> Self {
        self.prefix = prefix.into();
        self
    }

    /// Publish every message to this exact stream key instead of one stream
    /// per message name.
    pub fn with_stream(mut self, stream: impl Into<String>) -> Self {
        self.stream = Some(stream.into());
        self
    }

    /// How long a published id suppresses re-publication (minimum 1s).
    pub fn with_dedupe_ttl(mut self, ttl: Duration) -> Self {
        self.dedupe_ttl = ttl.max(Duration::from_secs(1));
        self
    }

    /// Approximate `MAXLEN ~` trim applied on every `XADD`; 0 disables.
    pub fn with_max_len(mut self, max_len: u64) -> Self {
        self.max_len = max_len;
        self
    }

    /// The stream key a message is published to.
    pub fn stream_key(&self, message: &Message) -> String {
        match &self.stream {
            Some(stream) => stream.clone(),
            None => format!("{}:{{{}}}", self.prefix, message.name()),
        }
    }

    /// The dedupe marker key for `id` on `stream`.
    pub fn dedupe_key(stream: &str, id: &str) -> String {
        format!("{stream}:dedupe:{id}")
    }

    /// Publish and report whether a new entry was appended (`false` means the
    /// id was already published within the dedupe window).
    pub async fn publish_entry(&self, message: Message) -> Result<bool, TransportError> {
        let stream = self.stream_key(&message);
        self.publish_to(&stream, message).await
    }

    /// Publish to the stream `stream`, whatever the message's name; `false`
    /// when the id was already published there within the dedupe window.
    pub async fn publish_to(&self, stream: &str, message: Message) -> Result<bool, TransportError> {
        let dedupe_key = message.id().map(|id| Self::dedupe_key(stream, id));
        let envelope = WireEnvelope::encode(message)?;
        let mut invocation = self.script.prepare_invoke();
        invocation.key(stream);
        if let Some(dedupe_key) = dedupe_key {
            invocation.key(dedupe_key);
        }
        invocation
            .arg(self.dedupe_ttl.as_secs())
            .arg(self.max_len)
            .arg("name")
            .arg(&envelope.name)
            .arg("payload")
            .arg(&envelope.payload);
        for (key, value) in &envelope.headers {
            invocation.arg(format!("header:{key}")).arg(value);
        }
        let mut conn = self.conn.clone();
        let reply: Value = invocation
            .invoke_async(&mut conn)
            .await
            .map_err(|err| retryable("XADD", err))?;
        Ok(matches!(reply, Value::Int(1)))
    }
}

impl MessagePublisher for RedisStreamPublisher {
    async fn publish(&self, message: Message) -> Result<(), TransportError> {
        self.publish_entry(message).await.map(|_| ())
    }
}

/// Default lease: how long a pending entry may go unrenewed before another
/// consumer of its group claims it.
pub const DEFAULT_REDIS_LEASE: Duration = Duration::from_secs(30);
/// Default time a consumer blocks waiting for a new entry.
pub const DEFAULT_REDIS_BLOCK: Duration = Duration::from_millis(500);

/// Redis Streams [`Bus`] + [`BusConsumer`]. Cheap to clone.
#[derive(Clone)]
pub struct RedisStreamBus {
    publisher: RedisStreamPublisher,
    /// Reads block, so they get their own connection: a blocked read must
    /// not hold up publishes and acknowledgements.
    url: String,
    topology: BusTopologyConfig,
    lease: Duration,
    block: Duration,
}

impl RedisStreamBus {
    /// Connect lazily to `url`; construction never contacts Redis.
    pub fn connect(url: &str) -> Result<Self, TransportError> {
        Ok(Self {
            publisher: RedisStreamPublisher::connect(url)?,
            url: url.to_string(),
            topology: BusTopologyConfig::default(),
            lease: DEFAULT_REDIS_LEASE,
            block: DEFAULT_REDIS_BLOCK,
        })
    }

    /// Set an explicit consumer group. Service consumers can usually omit
    /// this and use [`Service::named`](crate::microsvc::Service::named).
    pub fn group(mut self, group: impl Into<String>) -> Self {
        self.topology = self.topology.group(group);
        self
    }

    /// Set the namespace that scopes the streams.
    pub fn namespace(mut self, namespace: impl Into<String>) -> Self {
        self.topology = self.topology.namespace(namespace);
        self
    }

    /// Key prefix for the streams (default [`DEFAULT_REDIS_STREAM_PREFIX`]).
    pub fn with_prefix(mut self, prefix: impl Into<String>) -> Self {
        self.publisher = self.publisher.with_prefix(prefix);
        self
    }

    /// How long a pending entry may go unrenewed before another consumer of
    /// its group claims it, and how long an ordered group's reader key
    /// outlives a reader that stopped (default [`DEFAULT_REDIS_LEASE`]). It
    /// also caps a nack's delay.
    pub fn with_lease(mut self, lease: Duration) -> Self {
        self.lease = lease.max(Duration::from_millis(1));
        self
    }

    /// How long `recv` blocks waiting for a new entry (default
    /// [`DEFAULT_REDIS_BLOCK`]).
    pub fn with_block(mut self, block: Duration) -> Self {
        self.block = block.max(Duration::from_millis(1));
        self
    }

    /// The stream every message of `kind` goes to.
    pub fn stream(&self, kind: MessageKind) -> Result<String, TransportError> {
        let namespace = self.topology.namespace_for("redis")?;
        let suffix = match kind {
            MessageKind::Command => "cmd",
            MessageKind::Event => "evt",
        };
        Ok(format!(
            "{}:{{{namespace}}}:{suffix}",
            self.publisher.prefix
        ))
    }

    async fn consume<R: MessageRouter>(
        &self,
        router: Arc<R>,
        options: RunOptions,
        kind: MessageKind,
    ) -> Result<(), TransportError> {
        let plan = router.subscription_plan();
        let names = match kind {
            MessageKind::Command => plan.commands,
            MessageKind::Event => plan.events,
        };
        if names.is_empty() {
            return Ok(());
        }
        let stream = self.stream(kind)?;
        let group = self
            .topology
            .resolve_consumer_group(router.as_ref(), "redis")?;
        let mut conn = lazy_connection(&self.url, self.block + Duration::from_secs(5))?;
        let created: Result<Value, _> = redis::cmd("XGROUP")
            .arg("CREATE")
            .arg(&stream)
            .arg(&group)
            .arg("0")
            .arg("MKSTREAM")
            .query_async(&mut conn)
            .await;
        if let Err(err) = created {
            if err.code() != Some("BUSYGROUP") {
                return Err(retryable("XGROUP CREATE", err));
            }
        }
        let source = RedisStreamSource {
            reader: RedisReader {
                conn,
                reader: format!("{stream}:reader:{group}"),
                stream,
                group,
                consumer: uuid::Uuid::now_v7().to_string(),
                lease: self.lease,
                block: self.block,
                ordered: router.ordered(),
                claim_cursor: Default::default(),
            },
            read: None,
        };
        let options = options.or_dead_letters(|| Arc::new(PublishDeadLetters(self.clone())));
        run_source(router, source, options).await
    }
}

impl Bus for RedisStreamBus {
    super::bus::direct_producer!("redis");

    async fn send_outbox_message(&self, message: Message) -> Result<(), TransportError> {
        let stream = self.stream(MessageKind::Command)?;
        self.publisher
            .publish_to(&stream, message)
            .await
            .map(|_| ())
    }

    async fn publish_outbox_message(&self, message: Message) -> Result<(), TransportError> {
        let stream = self.stream(MessageKind::Event)?;
        self.publisher
            .publish_to(&stream, message)
            .await
            .map(|_| ())
    }
}

impl BusConsumer for RedisStreamBus {
    async fn listen<R: MessageRouter>(
        &self,
        router: Arc<R>,
        options: RunOptions,
    ) -> Result<(), TransportError> {
        self.consume(router, options, MessageKind::Command).await
    }

    async fn subscribe<R: MessageRouter>(
        &self,
        router: Arc<R>,
        options: RunOptions,
    ) -> Result<(), TransportError> {
        self.consume(router, options, MessageKind::Event).await
    }
}

/// One consumer of a Redis consumer group.
///
/// A read runs as its own task and outlives a `recv` the runner drops (at
/// shutdown): Redis assigns an entry to this consumer when it answers a read
/// or a claim, so a read abandoned mid-reply would leave an entry pending,
/// unrenewed, that nothing could deliver before the lease runs out. The next
/// `recv` takes the read's result; `finish` hands back an entry it got.
struct RedisStreamSource {
    reader: RedisReader,
    read: Option<tokio::task::JoinHandle<Result<Option<RedisStreamReceived>, TransportError>>>,
}

/// What a read of the group needs; cloned into each read task.
#[derive(Clone)]
struct RedisReader {
    conn: ConnectionManager,
    /// The group's reader key; it shares the stream's hash tag.
    reader: String,
    stream: String,
    group: String,
    consumer: String,
    lease: Duration,
    block: Duration,
    /// Read as the group's one reader, oldest pending entry first.
    ordered: bool,
    /// Where an unordered consumer's next `XAUTOCLAIM` starts (`None`: at
    /// the group's first pending entry). One call scans a bounded part of
    /// the pending entries, so each call goes on where the last one
    /// stopped, back at the start after the end: an idle entry behind many
    /// held ones is reached.
    claim_cursor: Arc<std::sync::Mutex<Option<String>>>,
}

impl RedisReader {
    fn received(&self, entry: Entry, attempts: u32) -> RedisStreamReceived {
        let (message, decode_error) = entry.envelope.decode();
        let held = Held {
            conn: self.conn.clone(),
            stream: self.stream.clone(),
            group: self.group.clone(),
            consumer: self.consumer.clone(),
            id: entry.id,
        };
        let renewal = {
            let held = held.clone();
            let every = (self.lease / 3).max(Duration::from_millis(10));
            tokio::spawn(async move {
                loop {
                    tokio::time::sleep(every).await;
                    // Claiming an entry it holds resets its idle time.
                    match held.claim(Duration::ZERO, None).await {
                        Ok(true) => {}
                        Ok(false) => {
                            tracing::warn!(
                                entry = %held.id,
                                "a redis stream entry was claimed by another consumer \
                                 while this one held it; it is no longer renewed"
                            );
                            return;
                        }
                        Err(error) => {
                            tracing::warn!(%error, "renewing a redis stream entry failed; retrying")
                        }
                    }
                }
            })
        };
        RedisStreamReceived {
            held,
            message,
            decode_error,
            attempts,
            lease: self.lease,
            renewal,
        }
    }

    /// An entry of the group that has been idle for the lease (handed back,
    /// or held by a consumer that stopped), with its attempt.
    async fn claim_stale(&mut self) -> Result<Option<(Entry, u32)>, TransportError> {
        let start = self.cursor().clone().unwrap_or_else(|| "0-0".to_owned());
        let reply: Value = redis::cmd("XAUTOCLAIM")
            .arg(&self.stream)
            .arg(&self.group)
            .arg(&self.consumer)
            .arg(millis(self.lease))
            .arg(&start)
            .arg("COUNT")
            .arg(1)
            .query_async(&mut self.conn)
            .await
            .map_err(|err| retryable("XAUTOCLAIM", err))?;
        // [next cursor, [entries], (Redis 7) [deleted ids]]; the next cursor
        // is `0-0` once the scan reached the end.
        let Value::Array(parts) = &reply else {
            return Err(unexpected("XAUTOCLAIM", &reply));
        };
        let Some(next) = parts.first().and_then(text) else {
            return Err(unexpected("XAUTOCLAIM", &reply));
        };
        *self.cursor() = (next != "0-0").then_some(next);
        let Some(entry) = (match parts.get(1) {
            Some(Value::Array(entries)) => entries.iter().find_map(Entry::parse),
            _ => None,
        }) else {
            return Ok(None);
        };
        // The claim counted this delivery.
        let reply: Value = redis::cmd("XPENDING")
            .arg(&self.stream)
            .arg(&self.group)
            .arg(&entry.id)
            .arg(&entry.id)
            .arg(1)
            .query_async(&mut self.conn)
            .await
            .map_err(|err| retryable("XPENDING", err))?;
        // [[id, consumer, idle, deliveries]]
        let deliveries = match &reply {
            Value::Array(rows) => match rows.first() {
                Some(Value::Array(row)) => match row.get(3) {
                    Some(Value::Int(count)) => *count,
                    _ => 1,
                },
                _ => 1,
            },
            _ => 1,
        };
        Ok(Some((
            entry,
            u32::try_from(deliveries.max(1)).unwrap_or(u32::MAX),
        )))
    }

    fn cursor(&self) -> std::sync::MutexGuard<'_, Option<String>> {
        self.claim_cursor
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Whether this consumer is the group's reader. It holds the key for
    /// the lease plus one blocking read past this call, so a read it starts
    /// now ends before another consumer can take over.
    async fn lead(&mut self) -> Result<bool, TransportError> {
        let held: i64 = Script::new(LEAD_SCRIPT)
            .key(&self.reader)
            .arg(&self.consumer)
            .arg(millis(self.lease + self.block))
            .invoke_async(&mut self.conn)
            .await
            .map_err(|err| retryable("reader key", err))?;
        Ok(held == 1)
    }

    /// The group's oldest pending entry, which goes before any new one:
    /// `Ok(Some)` once it is claimed, `Err(wait)` while it is not claimable
    /// yet (held by a consumer still renewing it, or handed back with a
    /// delay), `Ok(None)` when nothing is pending.
    async fn claim_oldest(
        &mut self,
    ) -> Result<Result<Option<(Entry, u32)>, Duration>, TransportError> {
        let reply: Value = redis::cmd("XPENDING")
            .arg(&self.stream)
            .arg(&self.group)
            .arg("-")
            .arg("+")
            .arg(1)
            .query_async(&mut self.conn)
            .await
            .map_err(|err| retryable("XPENDING", err))?;
        // [[id, consumer, idle, deliveries]]
        let row = match &reply {
            Value::Array(rows) => match rows.first() {
                Some(Value::Array(row)) => row,
                None => return Ok(Ok(None)),
                Some(_) => return Err(unexpected("XPENDING", &reply)),
            },
            _ => return Err(unexpected("XPENDING", &reply)),
        };
        let (Some(id), Some(Value::Int(idle)), Some(Value::Int(deliveries))) =
            (row.first().and_then(text), row.get(2), row.get(3))
        else {
            return Err(unexpected("XPENDING", &reply));
        };
        let idle = Duration::from_millis(u64::try_from(*idle).unwrap_or(0));
        if idle < self.lease {
            return Ok(Err(self.lease - idle));
        }
        let reply: Value = redis::cmd("XCLAIM")
            .arg(&self.stream)
            .arg(&self.group)
            .arg(&self.consumer)
            .arg(millis(self.lease))
            .arg(&id)
            .query_async(&mut self.conn)
            .await
            .map_err(|err| retryable("XCLAIM", err))?;
        let Value::Array(entries) = &reply else {
            return Err(unexpected("XCLAIM", &reply));
        };
        let attempts = u32::try_from(deliveries.saturating_add(1)).unwrap_or(u32::MAX);
        if let Some(entry) = entries.iter().find_map(Entry::parse) {
            return Ok(Ok(Some((entry, attempts))));
        }
        if !entries.is_empty() {
            // The entry was trimmed while pending: there is nothing left to
            // deliver, so it leaves the group.
            let _: Value = redis::cmd("XACK")
                .arg(&self.stream)
                .arg(&self.group)
                .arg(&id)
                .query_async(&mut self.conn)
                .await
                .map_err(|err| retryable("XACK", err))?;
        }
        // Trimmed, or claimed by another consumer first: look again.
        Ok(Err(Duration::ZERO))
    }

    async fn read_new(&mut self) -> Result<Option<Entry>, TransportError> {
        let reply: Value = redis::cmd("XREADGROUP")
            .arg("GROUP")
            .arg(&self.group)
            .arg(&self.consumer)
            .arg("COUNT")
            .arg(1)
            .arg("BLOCK")
            .arg(millis(self.block))
            .arg("STREAMS")
            .arg(&self.stream)
            .arg(">")
            .query_async(&mut self.conn)
            .await
            .map_err(|err| retryable("XREADGROUP", err))?;
        // [[stream, [[id, [field, value, ...]], ...]]], or nil on timeout.
        let streams = match reply {
            Value::Nil => return Ok(None),
            Value::Array(streams) => streams,
            Value::Map(pairs) => pairs.into_iter().map(|(_, entries)| entries).collect(),
            other => return Err(unexpected("XREADGROUP", &other)),
        };
        Ok(streams.iter().find_map(|stream| {
            let entries = match stream {
                Value::Array(parts) => parts.get(1)?,
                entries => entries,
            };
            match entries {
                Value::Array(entries) => entries.iter().find_map(Entry::parse),
                _ => None,
            }
        }))
    }
}

impl MessageSource for RedisStreamSource {
    type Received = RedisStreamReceived;

    fn transport_name(&self) -> &'static str {
        "redis"
    }

    async fn recv(&mut self) -> Result<Option<Self::Received>, TransportError> {
        let reader = &self.reader;
        let read = self
            .read
            .get_or_insert_with(|| tokio::spawn(reader.clone().read_one()));
        let result = read.await;
        self.read = None;
        result.map_err(|error| TransportError::retryable(format!("redis read task: {error}")))?
    }

    async fn finish(&mut self) -> Result<(), TransportError> {
        if let Some(read) = self.read.take() {
            if let Ok(Ok(Some(received))) = read.await {
                // Read for a recv that is gone: claimable again at once,
                // and no handler saw it, so the delivery is not counted.
                received.hand_back_unseen().await?;
            }
        }
        if self.reader.ordered {
            self.reader.resign().await?;
        }
        Ok(())
    }
}

impl RedisReader {
    /// The group's next entry for this consumer, `None` when there is none
    /// yet (or, for an ordered group, another consumer is the reader).
    async fn read_one(mut self) -> Result<Option<RedisStreamReceived>, TransportError> {
        if !self.ordered {
            if let Some((entry, attempts)) = self.claim_stale().await? {
                return Ok(Some(self.received(entry, attempts)));
            }
            return Ok(self.read_new().await?.map(|entry| self.received(entry, 1)));
        }
        loop {
            if !self.lead().await? {
                tokio::time::sleep(self.block).await;
                return Ok(None);
            }
            return match self.claim_oldest().await? {
                Ok(Some((entry, attempts))) => Ok(Some(self.received(entry, attempts))),
                Ok(None) => Ok(self.read_new().await?.map(|entry| self.received(entry, 1))),
                Err(Duration::ZERO) => continue,
                Err(wait) => {
                    tokio::time::sleep(wait.min(self.block)).await;
                    Ok(None)
                }
            };
        }
    }

    /// Give up the group's reader key if this consumer holds it.
    async fn resign(&mut self) -> Result<(), TransportError> {
        let _: i64 = Script::new(RESIGN_SCRIPT)
            .key(&self.reader)
            .arg(&self.consumer)
            .invoke_async(&mut self.conn)
            .await
            .map_err(|err| retryable("reader key", err))?;
        Ok(())
    }
}

/// One stream entry as a wire envelope.
struct Entry {
    id: String,
    envelope: WireEnvelope,
}

impl Entry {
    /// Read `[id, [field, value, ...]]`. Fields are `name`, `payload` and one
    /// `header:<key>` per envelope header, in order. `None` for an entry
    /// that was deleted while pending.
    fn parse(value: &Value) -> Option<Self> {
        let Value::Array(parts) = value else {
            return None;
        };
        let id = text(parts.first()?)?;
        let fields = match parts.get(1)? {
            Value::Array(fields) => fields.clone(),
            Value::Map(pairs) => pairs
                .iter()
                .flat_map(|(key, value)| [key.clone(), value.clone()])
                .collect(),
            _ => return None,
        };
        let mut envelope = WireEnvelope {
            name: String::new(),
            headers: Vec::new(),
            payload: Vec::new(),
        };
        for pair in fields.chunks(2) {
            let [field, value] = pair else { continue };
            let Some(field) = text(field) else { continue };
            match field.as_str() {
                "name" => envelope.name = text(value).unwrap_or_default(),
                "payload" => envelope.payload = bytes(value),
                header => {
                    if let Some(key) = header.strip_prefix("header:") {
                        envelope
                            .headers
                            .push((key.to_string(), text(value).unwrap_or_default()));
                    }
                }
            }
        }
        Some(Self { id, envelope })
    }
}

fn bytes(value: &Value) -> Vec<u8> {
    match value {
        Value::BulkString(bytes) => bytes.clone(),
        Value::SimpleString(text) => text.clone().into_bytes(),
        _ => Vec::new(),
    }
}

fn text(value: &Value) -> Option<String> {
    match value {
        Value::BulkString(bytes) => String::from_utf8(bytes.clone()).ok(),
        Value::SimpleString(text) => Some(text.clone()),
        _ => None,
    }
}

fn millis(duration: Duration) -> u64 {
    u64::try_from(duration.as_millis()).unwrap_or(u64::MAX)
}

fn unexpected(command: &str, reply: &Value) -> TransportError {
    TransportError::retryable(format!("redis {command}: unexpected reply {reply:?}"))
}

/// The pending entry a consumer holds, settled only while it owns it.
#[derive(Clone)]
struct Held {
    conn: ConnectionManager,
    stream: String,
    group: String,
    consumer: String,
    id: String,
}

impl Held {
    /// Run [`SETTLE_SCRIPT`]: `false` when this consumer no longer owns the
    /// entry.
    async fn settle(
        &self,
        action: &str,
        idle: Duration,
        deliveries: Option<u32>,
    ) -> Result<bool, TransportError> {
        let mut conn = self.conn.clone();
        let settled: i64 = Script::new(SETTLE_SCRIPT)
            .key(&self.stream)
            .arg(&self.group)
            .arg(&self.consumer)
            .arg(&self.id)
            .arg(action)
            .arg(millis(idle))
            .arg(
                deliveries
                    .map(|count| count.to_string())
                    .unwrap_or_default(),
            )
            .invoke_async(&mut conn)
            .await
            .map_err(|err| retryable(action, err))?;
        Ok(settled == 1)
    }

    /// Leave the entry `idle` already, and its delivery count at
    /// `deliveries` (unchanged when `None`).
    async fn claim(&self, idle: Duration, deliveries: Option<u32>) -> Result<bool, TransportError> {
        self.settle("claim", idle, deliveries).await
    }

    fn lost(&self, settling: &str) {
        tracing::warn!(
            entry = %self.id,
            "a redis stream entry was claimed by another consumer while this one held it \
             (it stalled past the lease); {settling} is left to that consumer"
        );
    }
}

/// A pending stream entry: `ack` acknowledges it; `nack` hands it back to
/// the group after the delay. Its idle time is reset while it is held.
pub struct RedisStreamReceived {
    held: Held,
    message: Message,
    decode_error: Option<TransportError>,
    attempts: u32,
    lease: Duration,
    renewal: tokio::task::JoinHandle<()>,
}

impl RedisStreamReceived {
    /// Stop renewing and wait until the renewal task is gone. A renewal
    /// already sent is then ahead of whatever this delivery sends next on the
    /// shared connection, so it cannot undo a nack.
    async fn stop_renewing(&mut self) {
        self.renewal.abort();
        let _ = (&mut self.renewal).await;
    }

    /// Hand back an entry no handler saw: claimable at once, and its
    /// delivery count put back to what it was before this delivery.
    async fn hand_back_unseen(mut self) -> Result<(), TransportError> {
        self.stop_renewing().await;
        let deliveries = self.attempts.saturating_sub(1);
        if !self.held.claim(self.lease, Some(deliveries)).await? {
            self.held.lost("handing it back");
        }
        Ok(())
    }
}

impl Drop for RedisStreamReceived {
    fn drop(&mut self) {
        self.renewal.abort();
    }
}

impl ReceivedMessage for RedisStreamReceived {
    fn message(&self) -> &Message {
        &self.message
    }

    fn attempts(&self) -> u32 {
        self.attempts
    }

    fn decode_error(&self) -> Option<&TransportError> {
        self.decode_error.as_ref()
    }

    /// Acknowledge the entry if this consumer still owns it. One another
    /// consumer claimed meanwhile is left pending: that consumer delivers it
    /// again (a duplicate the consumer's inbox removes), and an ordered
    /// group delivers nothing behind it before then.
    async fn ack(mut self) -> Result<(), TransportError> {
        self.stop_renewing().await;
        if !self.held.settle("ack", Duration::ZERO, None).await? {
            self.held.lost("acknowledging it");
        }
        Ok(())
    }

    async fn nack(mut self, delay: Duration) -> Result<(), TransportError> {
        self.stop_renewing().await;
        // Idle for `lease - delay` now, it is claimable once `delay` passes.
        if !self
            .held
            .claim(self.lease.saturating_sub(delay), None)
            .await?
        {
            self.held.lost("handing it back");
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::pin::pin;

    use super::*;

    /// The runner drops `recv` at shutdown. When Redis has already assigned
    /// an entry to the read it was waiting on, the entry is not orphaned
    /// until the lease runs out: `finish` hands it back, and the group's next
    /// consumer gets it at once.
    #[tokio::test]
    async fn an_entry_read_for_a_dropped_recv_is_handed_back() {
        let Some(url) = crate::test_env::require_service("REDIS_URL", "redis dropped recv test")
        else {
            return;
        };
        let stream = format!("test:dropped-recv-{}", uuid::Uuid::now_v7().simple());
        let group = "projector".to_string();
        let mut conn = lazy_connection(&url, Duration::from_secs(5)).unwrap();
        let _: Value = redis::cmd("XGROUP")
            .arg("CREATE")
            .arg(&stream)
            .arg(&group)
            .arg("0")
            .arg("MKSTREAM")
            .query_async(&mut conn)
            .await
            .unwrap();
        // A blocking read holds its connection, so each consumer has its own.
        let source = || RedisStreamSource {
            reader: RedisReader {
                conn: lazy_connection(&url, Duration::from_secs(5)).unwrap(),
                reader: format!("{stream}:reader:{group}"),
                stream: stream.clone(),
                group: group.clone(),
                consumer: uuid::Uuid::now_v7().to_string(),
                lease: Duration::from_secs(30),
                block: Duration::from_secs(2),
                ordered: true,
                claim_cursor: Default::default(),
            },
            read: None,
        };
        let pending = |mut conn: ConnectionManager| {
            let (stream, group) = (stream.clone(), group.clone());
            async move {
                let reply: Value = redis::cmd("XPENDING")
                    .arg(&stream)
                    .arg(&group)
                    .query_async(&mut conn)
                    .await
                    .unwrap();
                match reply {
                    Value::Array(summary) => match summary.first() {
                        Some(Value::Int(count)) => *count,
                        _ => panic!("XPENDING summary {summary:?}"),
                    },
                    other => panic!("XPENDING summary {other:?}"),
                }
            }
        };

        let mut first = source();
        {
            let mut recv = pin!(first.recv());
            // Poll the recv until its read blocks in XREADGROUP, then publish.
            let polled = tokio::time::timeout(Duration::from_millis(300), recv.as_mut()).await;
            assert!(polled.is_err(), "nothing to receive yet");
            let message = Message::new("sheet.renamed", MessageKind::Event, vec![]).with_id("m-1");
            RedisStreamPublisher::new(conn.clone())
                .with_stream(stream.clone())
                .publish_entry(message)
                .await
                .unwrap();
            // Redis assigns the entry to the read; the recv is not polled
            // again and is dropped, as at shutdown.
            let assigned = tokio::time::timeout(Duration::from_secs(5), async {
                while pending(conn.clone()).await == 0 {
                    tokio::time::sleep(Duration::from_millis(10)).await;
                }
            })
            .await;
            assert!(assigned.is_ok(), "the read takes the entry");
        }
        first.finish().await.unwrap();

        let mut second = source();
        let received = tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                if let Some(received) = second.recv().await.unwrap() {
                    return received;
                }
            }
        })
        .await
        .expect("the next consumer gets the entry before the lease runs out");
        assert_eq!(received.message().id(), Some("m-1"));
        assert_eq!(
            received.attempts(),
            1,
            "no handler saw the first delivery, so it is not counted"
        );
        received.ack().await.unwrap();
        second.finish().await.unwrap();
    }

    /// A consumer that stalled past the lease has lost its entries to the
    /// consumer that claimed them: its renewal, ack and nack leave them with
    /// that consumer, which delivers them next.
    #[tokio::test]
    async fn a_consumer_settles_only_entries_it_still_owns() {
        let Some(url) = crate::test_env::require_service("REDIS_URL", "redis ownership test")
        else {
            return;
        };
        let stream = format!("test:owned-{}", uuid::Uuid::now_v7().simple());
        let group = "handlers".to_string();
        let mut conn = lazy_connection(&url, Duration::from_secs(5)).unwrap();
        let _: Value = redis::cmd("XGROUP")
            .arg("CREATE")
            .arg(&stream)
            .arg(&group)
            .arg("0")
            .arg("MKSTREAM")
            .query_async(&mut conn)
            .await
            .unwrap();
        let publisher = RedisStreamPublisher::new(conn.clone()).with_stream(stream.clone());
        for id in ["m-1", "m-2"] {
            let message = Message::new("sheet.renamed", MessageKind::Event, vec![]).with_id(id);
            publisher.publish_entry(message).await.unwrap();
        }
        let lease = Duration::from_millis(300);
        let mut a = RedisStreamSource {
            reader: RedisReader {
                conn: lazy_connection(&url, Duration::from_secs(5)).unwrap(),
                reader: format!("{stream}:reader:{group}"),
                stream: stream.clone(),
                group: group.clone(),
                consumer: "a".to_string(),
                lease,
                block: Duration::from_millis(100),
                ordered: false,
                claim_cursor: Default::default(),
            },
            read: None,
        };
        let mut held = Vec::new();
        while held.len() < 2 {
            if let Some(received) = a.recv().await.unwrap() {
                held.push(received);
            }
        }
        let reads = conn.clone();
        let owner = |id: String| {
            let (mut conn, stream, group) = (reads.clone(), stream.clone(), group.clone());
            async move {
                let reply: Value = redis::cmd("XPENDING")
                    .arg(&stream)
                    .arg(&group)
                    .arg(&id)
                    .arg(&id)
                    .arg(1)
                    .query_async(&mut conn)
                    .await
                    .unwrap();
                match reply {
                    Value::Array(rows) => match rows.first() {
                        Some(Value::Array(row)) => row.get(1).and_then(text),
                        _ => None,
                    },
                    other => panic!("XPENDING {other:?}"),
                }
            }
        };
        // `a` stalls past the lease and `b` claims both entries.
        for received in &held {
            let _: Value = redis::cmd("XCLAIM")
                .arg(&stream)
                .arg(&group)
                .arg("b")
                .arg(0)
                .arg(&received.held.id)
                .arg("JUSTID")
                .query_async(&mut conn)
                .await
                .unwrap();
        }
        // `a`'s renewals run every third of the lease.
        tokio::time::sleep(lease * 2).await;
        for received in &held {
            assert_eq!(
                owner(received.held.id.clone()).await.as_deref(),
                Some("b"),
                "a renewal does not take an entry back"
            );
        }
        let mut held = held.into_iter();
        let (first, second) = (held.next().unwrap(), held.next().unwrap());
        let (first_id, second_id) = (first.held.id.clone(), second.held.id.clone());
        first.ack().await.unwrap();
        second.nack(Duration::ZERO).await.unwrap();
        assert_eq!(
            owner(first_id).await.as_deref(),
            Some("b"),
            "an ack leaves another consumer's entry pending"
        );
        assert_eq!(
            owner(second_id).await.as_deref(),
            Some("b"),
            "a nack leaves another consumer's entry with it"
        );
        a.finish().await.unwrap();
    }

    /// One `XAUTOCLAIM` scans at most ten pending entries per entry asked
    /// for. An unordered consumer goes on from where its last claim stopped,
    /// so an orphaned entry behind more than ten entries other consumers
    /// still hold (read recently, not idle) is claimed in a few reads.
    #[tokio::test]
    async fn an_orphan_behind_many_held_entries_is_claimed() {
        let Some(url) = crate::test_env::require_service("REDIS_URL", "redis claim cursor test")
        else {
            return;
        };
        let stream = format!("test:claim-cursor-{}", uuid::Uuid::now_v7().simple());
        let group = "handlers".to_string();
        let mut conn = lazy_connection(&url, Duration::from_secs(5)).unwrap();
        let _: Value = redis::cmd("XGROUP")
            .arg("CREATE")
            .arg(&stream)
            .arg(&group)
            .arg("0")
            .arg("MKSTREAM")
            .query_async(&mut conn)
            .await
            .unwrap();
        let publisher = RedisStreamPublisher::new(conn.clone()).with_stream(stream.clone());
        let held = 25;
        for index in 0..=held {
            let message = Message::new("sheet.renamed", MessageKind::Event, vec![])
                .with_id(format!("m-{index}"));
            publisher.publish_entry(message).await.unwrap();
        }
        // A live consumer holds the first entries, read just now; a stopped
        // one holds the last, idle for twice the lease.
        let lease = Duration::from_secs(60);
        let read = |consumer: &'static str, count: usize| {
            let (mut conn, stream, group) = (conn.clone(), stream.clone(), group.clone());
            async move {
                let _: Value = redis::cmd("XREADGROUP")
                    .arg("GROUP")
                    .arg(&group)
                    .arg(consumer)
                    .arg("COUNT")
                    .arg(count)
                    .arg("STREAMS")
                    .arg(&stream)
                    .arg(">")
                    .query_async(&mut conn)
                    .await
                    .unwrap();
            }
        };
        read("live", held).await;
        read("stopped", 1).await;
        let reply: Value = redis::cmd("XPENDING")
            .arg(&stream)
            .arg(&group)
            .arg("-")
            .arg("+")
            .arg(1)
            .arg("stopped")
            .query_async(&mut conn)
            .await
            .unwrap();
        let orphan = match &reply {
            Value::Array(rows) => match rows.first() {
                Some(Value::Array(row)) => row.first().and_then(text).unwrap(),
                _ => panic!("XPENDING {reply:?}"),
            },
            _ => panic!("XPENDING {reply:?}"),
        };
        let _: Value = redis::cmd("XCLAIM")
            .arg(&stream)
            .arg(&group)
            .arg("stopped")
            .arg(0)
            .arg(&orphan)
            .arg("IDLE")
            .arg(millis(lease * 2))
            .arg("JUSTID")
            .query_async(&mut conn)
            .await
            .unwrap();

        let mut source = RedisStreamSource {
            reader: RedisReader {
                conn: lazy_connection(&url, Duration::from_secs(5)).unwrap(),
                reader: format!("{stream}:reader:{group}"),
                stream: stream.clone(),
                group: group.clone(),
                consumer: "replica".to_string(),
                lease,
                block: Duration::from_millis(10),
                ordered: false,
                claim_cursor: Default::default(),
            },
            read: None,
        };
        // Each read scans ten entries; the orphan is the 26th.
        let mut claimed = None;
        for _ in 0..10 {
            if let Some(received) = source.recv().await.unwrap() {
                claimed = Some(received);
                break;
            }
        }
        let claimed = claimed.expect("the orphan is claimed");
        assert_eq!(claimed.message().id(), Some(format!("m-{held}").as_str()));
        claimed.ack().await.unwrap();
        source.finish().await.unwrap();
        let _: Value = redis::cmd("DEL")
            .arg(&stream)
            .query_async(&mut conn)
            .await
            .unwrap();
    }
}
