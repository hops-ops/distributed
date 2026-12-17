//! Opt-in, end-to-end Counter load test. See the testing guide.
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use distributed::bus::{
    Bus, BusConsumer, InMemoryBus, Message, MessageKind, MessageRouter, PostgresBus, RunOptions,
    Shutdown, SqliteBus, SubscriptionPlan, TransportError,
};
use distributed::lock::{PostgresLockManager, SqliteLockManager};
use distributed::microsvc::{
    self,
    grpc::{command_service_client::CommandServiceClient, GrpcRequest},
    CausalDispatchError, CausalRepositoryBackend, HasOutboxStore, Routes, Service,
};
use distributed::{
    AggregateBuilder, GetStream, InMemoryRepository, Queueable, SnapshotStore, SqliteRepository,
};
use futures_util::{future::BoxFuture, stream, StreamExt};
use serde_json::json;
use tokio::net::TcpListener;
use tokio::sync::oneshot;
use tokio_stream::wrappers::TcpListenerStream;

use super::handlers::{counter_create, counter_increment, user_session, USER_ROLE};
use super::models::counter::Counter;
use common::commands::{command_id, dispatch, dispatch_as};

// Correlate a delivery with its committed command. Waiting for acceptance
// alone would make a growing broker queue look like successful throughput.
struct Applied {
    service: Arc<Service>,
    pending: Mutex<HashMap<String, oneshot::Sender<()>>>,
}

impl MessageRouter for Applied {
    fn consumer_group(&self) -> Option<&str> {
        self.service.name()
    }
    fn handles(&self, kind: MessageKind, name: &str) -> bool {
        MessageRouter::handles(self.service.as_ref(), kind, name)
    }
    fn subscription_plan(&self) -> SubscriptionPlan {
        self.service.subscription_plan()
    }
    async fn dispatch(&self, message: &Message) -> Result<(), TransportError> {
        self.service.dispatch(message).await?;
        if let Some(tx) = self.pending.lock().unwrap().remove(message.id().unwrap()) {
            let _ = tx.send(());
        }
        Ok(())
    }
}

struct Listener {
    applied: Arc<Applied>,
    send: Box<dyn Fn(Message) -> BoxFuture<'static, Result<(), TransportError>> + Sync + Send>,
    shutdown: Shutdown,
    task: tokio::task::JoinHandle<Result<(), TransportError>>,
}

type ClientFactory = Box<dyn FnOnce() -> Client>;

fn bus_client(service: &Arc<Service>, bus: impl Bus + BusConsumer + 'static) -> ClientFactory {
    // Start one consumer at a time. An idle SQL listener can compete for
    // the same database as the direct and HTTP cases.
    let service = service.clone();
    Box::new(move || Client::Bus(Listener::start(service, bus)))
}

impl Listener {
    fn start(service: Arc<Service>, bus: impl Bus + BusConsumer + 'static) -> Self {
        let applied = Arc::new(Applied {
            service,
            pending: Mutex::default(),
        });
        let shutdown = Shutdown::new();
        let options = RunOptions::until_shutdown(shutdown.clone());
        let bus = Arc::new(bus);
        let task = {
            let bus = bus.clone();
            let router = applied.clone();
            tokio::spawn(async move { bus.listen(router, options).await })
        };
        let send = Box::new(move |message| {
            let bus = bus.clone();
            Box::pin(async move { bus.send_message(message).await }) as BoxFuture<'static, _>
        });
        Self {
            applied,
            send,
            shutdown,
            task,
        }
    }
    async fn stop(self) {
        self.shutdown.trigger();
        tokio::time::timeout(Duration::from_secs(30), self.task)
            .await
            .expect("listener stop")
            .unwrap()
            .unwrap();
    }
}

enum Client {
    Direct,
    Http(reqwest::Client, String),
    Grpc(CommandServiceClient<tonic::transport::Channel>),
    Bus(Listener),
}

// Only this rejection guarantees rollback. Reuse the same ID and include
// client backoff in measured latency. Never replay an ambiguous failure.
fn completed(status: u32, body: &[u8]) -> bool {
    if status == 200 {
        return true;
    }
    if status == 503
        && serde_json::from_slice::<serde_json::Value>(body).unwrap()["code"] == "CONCURRENT_WRITE"
    {
        return false;
    }
    panic!(
        "command returned {status}: {}",
        String::from_utf8_lossy(body)
    );
}

impl Client {
    async fn invoke(&self, svc: &Service, name: &str, input: serde_json::Value) -> usize {
        let id = command_id();
        for retries in 0..=10 {
            let done = match self {
                Self::Direct => {
                    match dispatch_as(svc, name, &id, input.clone(), user_session("load")).await {
                        Ok(_) => true,
                        Err(CausalDispatchError::ConcurrentWrite) => false,
                        Err(error) => panic!("{name} failed: {error}"),
                    }
                }
                Self::Http(client, base) => {
                    let response = client
                        .post(format!("{base}/{name}"))
                        .header("x-user-id", "load")
                        .header("x-roles", USER_ROLE)
                        .json(&json!({"commandId":id,"input":input}))
                        .send()
                        .await
                        .unwrap();
                    let status = response.status();
                    let body = response.bytes().await.unwrap();
                    completed(status.as_u16().into(), &body)
                }
                Self::Grpc(client) => {
                    let mut request = tonic::Request::new(GrpcRequest {
                        command: name.into(),
                        input: json!({"commandId":id,"input":input}).to_string(),
                        session_variables: Default::default(),
                    });
                    request
                        .metadata_mut()
                        .insert("x-user-id", "load".parse().unwrap());
                    request
                        .metadata_mut()
                        .insert("x-roles", USER_ROLE.parse().unwrap());
                    let response = client.clone().dispatch(request).await.unwrap().into_inner();
                    completed(response.status, response.body.as_bytes())
                }
                Self::Bus(listener) => {
                    let (tx, rx) = oneshot::channel();
                    listener
                        .applied
                        .pending
                        .lock()
                        .unwrap()
                        .insert(id.clone(), tx);
                    let message = Message::new(
                        name,
                        MessageKind::Command,
                        serde_json::to_vec(&input).unwrap(),
                    )
                    .with_id(id.clone());
                    (listener.send)(message).await.unwrap();
                    if !matches!(
                        tokio::time::timeout(Duration::from_secs(20), rx).await,
                        Ok(Ok(()))
                    ) {
                        listener.applied.pending.lock().unwrap().remove(&id);
                        panic!(
                            "no application confirmation for {name}, listener finished = {}",
                            listener.task.is_finished()
                        );
                    }
                    true
                }
            };
            if done {
                return retries;
            }
            assert!(retries < 10, "{name} still conflicted after ten retries");
            tokio::time::sleep(Duration::from_millis(1 << retries.min(6))).await;
        }
        unreachable!()
    }
}

fn positive(key: &str, default: usize) -> usize {
    let n = std::env::var(key)
        .map(|s| s.parse::<usize>().expect("expected integer"))
        .unwrap_or(default);
    assert!(n > 0, "{key} must be positive");
    n
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "opt-in load benchmark, run make load-suite"]
async fn counter_matrix() {
    let count = positive("LOAD_COUNT", 100);
    let concurrency = positive("LOAD_CONCURRENCY", 1);
    let durable = match std::env::var("LOAD_LOCKS").as_deref() {
        Err(_) | Ok("memory") => false,
        Ok("both") => true,
        _ => panic!("LOAD_LOCKS must be memory or both"),
    };
    let frequencies = std::env::var("LOAD_SNAPSHOTS").unwrap_or_else(|_| "0".into());
    for freq in frequencies
        .split(',')
        .map(|s| s.trim().parse::<u64>().expect("snapshot interval or 0"))
    {
        matrix(
            "memory",
            "memory",
            InMemoryRepository::new().queued(),
            InMemoryBus::new(),
            freq,
            count,
            concurrency,
        )
        .await;
        let db = common::sqlite::TempDb::new("load");
        let sqlite = SqliteRepository::new(db.pool().await);
        sqlite.migrate().await.unwrap();
        let bus = SqliteBus::new(sqlite.pool().clone());
        bus.ensure_tables().await.unwrap();
        matrix(
            "sqlite",
            "memory",
            sqlite.clone().queued(),
            bus,
            freq,
            count,
            concurrency,
        )
        .await;
        if durable {
            let bus = SqliteBus::new(sqlite.pool().clone());
            let lock = SqliteLockManager::new(sqlite.pool().clone());
            matrix(
                "sqlite",
                "sqlite",
                sqlite.queued_with(lock),
                bus,
                freq,
                count,
                concurrency,
            )
            .await;
        }
        if let Ok(url) = std::env::var("LOAD_POSTGRES_URL") {
            let schema = common::postgres::PostgresTestSchema::create(&url, "load")
                .await
                .unwrap();
            let pg = schema.repository().await;
            let bus = PostgresBus::new(pg.pool().clone());
            bus.ensure_tables().await.unwrap();
            matrix(
                "postgres",
                "memory",
                pg.clone().queued(),
                bus,
                freq,
                count,
                concurrency,
            )
            .await;
            if durable {
                let bus = PostgresBus::new(pg.pool().clone());
                let lock = PostgresLockManager::new(pg.pool().clone());
                matrix(
                    "postgres",
                    "postgres",
                    pg.queued_with(lock),
                    bus,
                    freq,
                    count,
                    concurrency,
                )
                .await;
            }
        }
    }
}

async fn matrix<R, B>(
    backend: &str,
    lock: &str,
    store: R,
    bus: B,
    frequency: u64,
    count: usize,
    concurrency: usize,
) where
    R: CausalRepositoryBackend + HasOutboxStore + GetStream + SnapshotStore,
    B: Bus + BusConsumer + 'static,
{
    let mut repo = store.clone().aggregate::<Counter>();
    if frequency > 0 {
        repo = repo.with_snapshots(frequency);
    }
    let svc = Arc::new(
        Service::new()
            .named("load")
            .with_http_command_routes()
            .routes(
                Routes::new()
                    .with_repo(repo)
                    .typed_command(counter_create::command())
                    .handle(counter_create::handle)
                    .typed_command(counter_increment::command())
                    .handle(counter_increment::handle),
            ),
    );
    let http = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", http.local_addr().unwrap());
    let app = microsvc::router(svc.clone());
    let http_task = tokio::spawn(async move { axum::serve(http, app).await.unwrap() });
    let grpc = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint = format!("http://{}", grpc.local_addr().unwrap());
    let server = microsvc::grpc::grpc_server(svc.clone());
    let grpc_task = tokio::spawn(async move {
        tonic::transport::Server::builder()
            .add_service(server)
            .serve_with_incoming(TcpListenerStream::new(grpc))
            .await
            .unwrap();
    });
    let grpc = CommandServiceClient::connect(endpoint).await.unwrap();
    let mut clients: Vec<(&str, ClientFactory)> = vec![
        ("direct", Box::new(|| Client::Direct)),
        (
            "http",
            Box::new(move || Client::Http(reqwest::Client::new(), url)),
        ),
        ("grpc", Box::new(move || Client::Grpc(grpc))),
        ("bus", bus_client(&svc, bus)),
    ];
    if backend == "memory" {
        let namespace = common::ids::unique("load").to_lowercase();
        if let Ok(url) = std::env::var("LOAD_NATS_URL") {
            let bus = distributed::bus::NatsBus::connect(&url)
                .namespace(&namespace)
                .await
                .unwrap();
            bus.ensure_stream().await.unwrap();
            clients.push(("nats", bus_client(&svc, bus)));
        }
        if let Ok(url) = std::env::var("LOAD_AMQP_URL") {
            let bus = distributed::bus::RabbitBus::connect(&url)
                .namespace(&namespace)
                .await
                .unwrap();
            clients.push(("rabbitmq", bus_client(&svc, bus)));
        }
        if let Ok(url) = std::env::var("LOAD_KAFKA_BROKERS") {
            common::kafka::create_bus_topics(&url, &namespace).await;
            let bus = distributed::bus::KafkaBus::connect(&url)
                .namespace(&namespace)
                .await
                .unwrap();
            clients.push(("kafka", bus_client(&svc, bus)));
        }
        if let Ok(url) = std::env::var("LOAD_REDIS_URL") {
            let bus = distributed::bus::RedisStreamBus::connect(&url)
                .unwrap()
                .namespace(&namespace);
            clients.push(("redis", bus_client(&svc, bus)));
        }
    }
    for (path, start) in clients {
        let client = start();
        for hot in [false, true] {
            eprintln!("running {backend} with {lock} locks / {path} hot={hot}");
            let scenario = if hot {
                "hot-increment"
            } else {
                "unique-create"
            };
            let name = if hot {
                counter_increment::COMMAND
            } else {
                counter_create::COMMAND
            };
            let prefix = format!("{lock}-{path}-{scenario}");
            if hot {
                dispatch(
                    &svc,
                    counter_create::COMMAND,
                    json!({"id":prefix}),
                    user_session("load"),
                )
                .await
                .unwrap();
            }
            // Wait for one applied command before starting the sample window.
            let run = |range: std::ops::RangeInclusive<usize>| async {
                let started = Instant::now();
                let samples = stream::iter(range)
                    .map(|i| {
                        let client = &client;
                        let svc = &svc;
                        let prefix = &prefix;
                        async move {
                            let input = if hot {
                                json!({"id":prefix,"amount":1})
                            } else {
                                json!({"id":format!("{prefix}-{i}")})
                            };
                            let start = Instant::now();
                            let retries = client.invoke(svc, name, input).await;
                            (start.elapsed().as_secs_f64() * 1000.0, retries)
                        }
                    })
                    .buffer_unordered(concurrency)
                    .collect::<Vec<_>>()
                    .await;
                (samples, started.elapsed())
            };
            tokio::time::timeout(Duration::from_secs(30), run(0..=0))
                .await
                .expect("warm-up timed out");
            let (results, elapsed) = tokio::time::timeout(Duration::from_secs(300), run(1..=count))
                .await
                .expect("load cell timed out");
            // Validate through fresh aggregate reads, outside the timing window.
            let read = store.clone().aggregate::<Counter>();
            if hot {
                assert_eq!(
                    read.get(&prefix).await.unwrap().unwrap().value,
                    count as i64 + 1
                );
            } else {
                for i in 1..=count {
                    assert!(read.get(&format!("{prefix}-{i}")).await.unwrap().is_some());
                }
            }
            let (mut samples, retries): (Vec<_>, Vec<_>) = results.into_iter().unzip();
            samples.sort_by(f64::total_cmp);
            let percentile = |p: usize| samples[(samples.len() * p).div_ceil(100) - 1];
            println!(
                "{}",
                json!({
                    "lock":lock,"repo":backend,"path":path,"scenario":scenario,"snapshot_every":frequency,
                    "count":count,"concurrency":concurrency,"client_conflict_retries":retries.iter().sum::<usize>(),"applied_per_second":count as f64/elapsed.as_secs_f64(),
                    "latency_boundary":if matches!(client,Client::Bus(_)){"applied"}else{"response"},
                    "latency_ms":{"p50":percentile(50),"p95":percentile(95),"p99":percentile(99),"max":samples.last()}
                })
            );
        }
        if let Client::Bus(listener) = client {
            listener.stop().await;
        }
    }
    http_task.abort();
    grpc_task.abort();
    let _ = tokio::join!(http_task, grpc_task);
}
