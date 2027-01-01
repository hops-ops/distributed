//! The subscribers of a seed behind the native gateway, which shares the live
//! reads of those with the same claims and document: what each of them gets
//! came from one subscription at the origin.

use axum::extract::Request as HttpRequest;
use axum::middleware::{from_fn, Next};
use base64::{engine::general_purpose::URL_SAFE, Engine as _};
use distributed::gateway::delivery::LiveLimits;
use distributed::gateway::native::{NativeDelivery, NativeDeliveryOptions};
use distributed::graphql::delivery::GatewayVersionStore;
use distributed::graphql::http::graphql_router_composed;
use distributed::microsvc::Session;
use futures_util::{stream::BoxStream, SinkExt, Stream};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use tokio_tungstenite::tungstenite::{client::IntoClientRequest, Message};

use super::live::Operate;
use super::*;
use crate::graphql_query_protocol::{serve, tenants::gateway, Server};

/// The origin and the gateway before it.
pub struct Gateway {
    pub engine: Arc<GraphqlEngine>,
    pub delivery: Arc<NativeDelivery>,
    address: String,
    _servers: [Server; 2],
}

/// The versions by which the gateway knows whether two subscribers join at the
/// same state.
pub async fn versions(db: &Db, state: &State) -> GatewayVersionStore {
    let tables = state.tables.iter();
    let tables = tables.map(|table| table.schema.table_name.clone());
    GatewayVersionStore::install(&db.graphql_pool(), SERVICE, tables)
        .await
        .expect("versions")
}

impl Gateway {
    pub async fn before(engine: GraphqlEngine) -> Self {
        let engine = Arc::new(engine);
        // The proxy that the origin trusts. A subscriber's token is its claims.
        let authenticate = async |mut request: HttpRequest, next: Next| {
            let headers = request.headers_mut();
            let token = headers.remove("authorization").expect("a token");
            let token = token.to_str().unwrap().trim_start_matches("Bearer ");
            let claims: HashMap<String, String> =
                serde_json::from_slice(&URL_SAFE.decode(token).unwrap()).unwrap();
            for (name, value) in claims {
                let name: axum::http::HeaderName = name.parse().unwrap();
                headers.insert(name, value.parse().unwrap());
            }
            headers.insert(PROXY.0, PROXY.1.parse().unwrap());
            next.run(request).await
        };
        let router = graphql_router_composed(engine.clone(), None, None);
        let origin = serve(router.layer(from_fn(authenticate))).await;
        let live = Some(LiveLimits::default());
        let options = NativeDeliveryOptions {
            live,
            ..Default::default()
        };
        let (server, delivery) = gateway(&origin, options).await;
        Self {
            engine,
            delivery,
            address: format!("{}/graphql", server.origin),
            _servers: [origin, server],
        }
    }

    /// A live query has a socket of its own, as each client has. One-shot
    /// queries are posted, as the replica does, on connections that are kept:
    /// a crowd asks more of them than the machine has ports for new ones.
    pub fn operate(&self) -> Operate {
        let address = self.address.clone();
        let client = reqwest::Client::new();
        Box::new(move |session, _person, request| {
            let query = request["query"].as_str().expect("a document");
            if query.starts_with("subscription") {
                return on_a_socket(&address, session, request);
            }
            let post = client
                .post(&address)
                .header("authorization", token(session));
            let answer = post.json(&request).send();
            stream::once(async {
                let answer = answer.await.and_then(|answer| answer.error_for_status());
                answer.unwrap().json().await.unwrap()
            })
            .boxed()
        })
    }

    /// A client may also send a query on its socket. It is answered as the
    /// posted one was.
    pub async fn assert_same_on_a_socket(&self, view: &View<'_>) {
        let request = json!({ "query": format!("query {}", view.document) });
        let mut answers = on_a_socket(&self.address, &view.session, request);
        let answer = within(&format!("the query {}", view.document), answers.next()).await;
        let answer = answer.expect("a query is answered");
        let (answer, _) = Answer::of(answer).unwrap();
        assert_eq!(Some(&answer), view.answers.last(), "{}", view.document);
    }
}

/// The token by which the origin knows the claims of `session`.
fn token(session: &Session) -> String {
    let claims = serde_json::to_vec(session.variables()).unwrap();
    format!("Bearer {}", URL_SAFE.encode(claims))
}

fn on_a_socket(address: &str, session: &Session, request: Json) -> BoxStream<'static, Json> {
    let address = format!("{}/ws", address.replace("http:", "ws:"));
    let payloads = payloads(address, token(session), request);
    stream::once(payloads).flatten().boxed()
}

/// What a client on a socket of its own is sent for `request`, until that is
/// complete. Anything else it is told is an answer with errors.
async fn payloads(address: String, token: String, request: Json) -> impl Stream<Item = Json> {
    let mut upgrade = address.into_client_request().unwrap();
    for (name, value) in [
        ("sec-websocket-protocol", "graphql-transport-ws"),
        ("authorization", &token),
    ] {
        upgrade.headers_mut().insert(name, value.parse().unwrap());
    }
    let (mut socket, _) = tokio_tungstenite::connect_async(upgrade).await.unwrap();
    for message in [
        json!({"type": "connection_init"}),
        json!({"id": "1", "type": "subscribe", "payload": request}),
    ] {
        let message = Message::Text(message.to_string().into());
        socket.send(message).await.unwrap();
    }
    stream::unfold(socket, |mut socket| async {
        loop {
            let mut message = match socket.next().await {
                Some(Ok(Message::Text(text))) => serde_json::from_str::<Json>(&text).unwrap(),
                Some(Ok(Message::Ping(_))) => continue,
                end => json!({ "type": format!("{end:?}") }),
            };
            match message["type"].as_str().unwrap() {
                "connection_ack" => {}
                "next" => return Some((message["payload"].take(), socket)),
                "complete" => return None,
                _ => return Some((json!({ "errors": message }), socket)),
            }
        }
    })
}

/// Whoever may share does: there are fewer reads than subscribers, whatever
/// these ask for, and one subscription at the origin for each.
pub fn assert_shared(gateway: &Gateway, views: &[View<'_>]) {
    let reads: BTreeSet<_> = views
        .iter()
        .map(|view| {
            (
                BTreeMap::from_iter(view.session.variables()),
                &view.document,
            )
        })
        .collect();
    let (groups, consumers, ..) = gateway.delivery.live_counts();
    assert_eq!(consumers, views.len());
    assert!(groups <= reads.len(), "{groups} groups for {reads:?}");
    assert_eq!(gateway.engine.live_subscriber_count(), groups);
}

#[tokio::test(flavor = "multi_thread")]
async fn sqlite() {
    check_sqlite(Front::Gateway, "gateway::sqlite").await;
}

#[cfg(feature = "postgres")]
#[tokio::test(flavor = "multi_thread")]
async fn postgres() {
    check_postgres(Front::Gateway, "gateway::postgres").await;
}
