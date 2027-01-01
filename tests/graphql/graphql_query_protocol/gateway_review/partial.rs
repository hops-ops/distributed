//! An answer in which a field failed. It has data and errors, and the live query
//! goes on (`docs/live-query-delivery.md`): it is no failure of the read.
use super::*;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, ReadModel)]
#[readmodel(table = "cells", primary_key = ["id"])]
struct Cell {
    id: String,
    #[readmodel(jsonb)]
    doc: Value,
}

const CELLS: &str = "{ cells { id doc } }";
const CLIENTS: usize = 4;

/// What an answer says, but for where in its document a field failed.
fn answer(payload: &Value) -> Value {
    let mut errors = payload["errors"].clone();
    for error in errors.as_array_mut().into_iter().flatten() {
        error["locations"].take();
    }
    json!({"data": payload["data"], "errors": errors})
}

async fn ask(origin: &str) -> Value {
    let request = reqwest::Client::new()
        .post(format!("{origin}/graphql"))
        .bearer_auth(token(&reader()))
        .json(&json!({"query": format!("query {CELLS}")}));
    answer(&request.send().await.unwrap().json().await.unwrap())
}

/// A client of the live query, which subscribes again when it is told to.
struct Client {
    peer: Peer,
    differences: bool,
    subscribed: bool,
    shown: Option<Value>,
    frames: usize,
    resets: u32,
}

impl Client {
    async fn of(address: &str, differences: bool) -> Self {
        let mut client = Self {
            peer: Peer::connect(address, reader()).await,
            differences,
            subscribed: false,
            shown: None,
            frames: 0,
            resets: 0,
        };
        client.subscribe().await;
        client
    }

    async fn subscribe(&mut self) {
        self.shown = None;
        self.subscribed = true;
        let mut payload = json!({"query": format!("subscription {CELLS}")});
        if self.differences {
            payload["extensions"]["distributed"]["differences"] = json!(true);
        }
        let id = self.resets.to_string();
        let subscribe = json!({"id": id, "type": "subscribe", "payload": payload});
        self.peer.say(subscribe).await;
    }

    /// Read until `until`, or for as long as `goes_on`. It comes back after
    /// `pause(n)` when it is reset for the `n`th time without a frame.
    async fn read(
        &mut self,
        until: tokio::time::Instant,
        pause: impl Fn(u32) -> Duration,
        goes_on: impl Fn(&Self) -> bool,
    ) {
        let mut without_a_frame = 0;
        if !self.subscribed {
            self.subscribe().await;
        }
        while goes_on(self) {
            let message = tokio::time::timeout_at(until, self.peer.messages.recv());
            let Ok(message) = message.await else { return };
            let message = message.expect("a message");
            match message["type"].as_str().unwrap() {
                "ping" => {
                    let pong = json!({"type": "pong", "payload": message["payload"]});
                    self.peer.say(pong).await;
                }
                "next" => {
                    let payload = message["payload"].clone();
                    let shown = follow(self.shown.as_ref(), payload);
                    self.shown = Some(shown.expect("the next frame"));
                    self.frames += 1;
                    without_a_frame = 0;
                }
                "error" => {
                    let code = &message["payload"][0]["message"];
                    assert_eq!(code, "LIVE_RESET_REQUIRED", "{message}");
                    self.resets += 1;
                    self.subscribed = false;
                    let pause = pause(without_a_frame);
                    without_a_frame += 1;
                    if tokio::time::Instant::now() + pause > until {
                        return;
                    }
                    tokio::time::sleep(pause).await;
                    self.subscribe().await;
                }
                _ => panic!("{message}"),
            }
        }
    }
}

/// Four clients of one read, in which a row gets a value that no query can
/// show. Each of them is sent what the origin sends its own clients, and none is
/// reset. `GATEWAY_REVIEW_SECONDS` says for how long that is looked at, and
/// `GATEWAY_REVIEW_PAUSES` lets them come back as the replica does, after 1 s,
/// then twice as long and at most 30 s, each less up to a half.
pub async fn an_answer_with_errors_is_handed_on(db: Db) {
    let seconds = std::env::var("GATEWAY_REVIEW_SECONDS").map_or(3, |it| it.parse().unwrap());
    let pauses = std::env::var("GATEWAY_REVIEW_PAUSES").is_ok();
    db.seed([Cell {
        id: "a".into(),
        doc: json!(1),
    }])
    .await;
    let tables = ["cells".into()];
    let versions = GatewayVersionStore::install(&db.graphql_pool(), "gateway-review", tables)
        .await
        .unwrap();
    let engine = GraphqlEngine::builder(db.pool())
        .identity(IdentityConfig::gateway("x-proxy-secret", "secret").unwrap())
        .service_id(SERVICE_ID)
        .protocol_token_key(TEST_PROTOCOL_TOKEN_KEY)
        .roles(&["reader"])
        .model::<Cell>(ModelPermissions::new().grant("reader", read().all_columns()))
        .change_stream(db.read_model_changes())
        .gateway_versions(versions)
        .statement_timeout(HUNG)
        .build()
        .unwrap();
    let origin = behind_a_proxy(Arc::new(engine)).await;
    let relay = Relay::before(&origin).await;
    let gateway = Gateway::before(&relay.server, limits()).await;
    let set = async |doc: &str| {
        db.execute(format!("UPDATE cells SET doc = '{doc}'")).await;
        db.publish_read_model_change(distributed::read_model::ReadModelChange::new(["cells"]));
    };
    let rng = std::cell::RefCell::new(Rng::new(unix_time()));
    let pause = |times: u32| {
        let longest = 1000 * 2_usize.pow(times.min(5)).min(30);
        let less = rng.borrow_mut().below(longest / 2);
        Duration::from_millis(if pauses { (longest - less) as u64 } else { 0 })
    };
    let all = [true; CLIENTS];
    let mut wrong = Vec::new();
    for asks in [all.map(|_| false), all, [true, false, true, false]] {
        set("1").await;
        let soon = || tokio::time::Instant::now() + HUNG;
        let mut clients = Vec::new();
        for differences in asks {
            clients.push(Client::of(&gateway.origin, differences).await);
        }
        let mut direct = Client::of(&origin.origin, asks[0]).await;
        for client in clients.iter_mut().chain([&mut direct]) {
            client.read(soon(), pause, |it| it.frames == 0).await;
        }
        let counts = gateway.counts().await;
        assert_eq!((counts.0, counts.1), (1, CLIENTS), "they share one read");
        let opened = relay.opened();

        set("null").await;
        direct.read(soon(), pause, |it| it.frames < 2).await;
        let sent = answer(direct.shown.as_ref().unwrap());
        assert!(
            !sent["data"].is_null() && sent["errors"].is_array(),
            "{sent}"
        );
        assert_eq!(sent, ask(&origin.origin).await, "a query at the origin");
        assert_eq!(sent, ask(&gateway.origin).await, "a query at the gateway");
        let until = tokio::time::Instant::now() + Duration::from_secs(seconds);
        let reads = clients.iter_mut().map(|it| it.read(until, pause, |_| true));
        futures_util::future::join_all(reads).await;
        let resets: Vec<_> = clients.iter().map(|client| client.resets).collect();
        let shown = clients
            .iter()
            .map(|client| client.shown.as_ref().map(answer));
        let show = shown.filter(|shown| shown.as_ref() == Some(&sent)).count();
        println!(
            "asks {asks:?}: resets {resets:?} in {seconds} s, {show} of {CLIENTS} show it, {} upstreams; the origin sends {sent}",
            relay.opened() - opened
        );
        if show < CLIENTS || resets.iter().any(|resets| *resets > 0) {
            wrong.push((asks, resets, show));
        }

        // It goes on when the value is one that can be shown.
        set("2").await;
        let now = ask(&origin.origin).await;
        for client in clients.iter_mut().chain([&mut direct]) {
            let goes_on = |it: &Client| it.shown.as_ref().map(answer).as_ref() != Some(&now);
            client.read(soon(), |_| Duration::ZERO, goes_on).await;
            assert!(!goes_on(client), "after it: {:?}", client.shown);
        }
        drop((clients, direct));
        let end = soon();
        while gateway.counts().await.0 > 0 {
            assert!(tokio::time::Instant::now() < end, "nobody reads");
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }
    assert!(
        wrong.is_empty(),
        "who asks, resets, who shows it: {wrong:?}"
    );
}
