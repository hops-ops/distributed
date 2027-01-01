//! A `graphql-transport-ws` client, and the reader of difference frames. The
//! reader is written from docs/live-query-delivery.md, "Differences".

use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Map, Value};
use std::time::{Duration, Instant};
use tokio::sync::mpsc;
use tokio_tungstenite::tungstenite::{client::IntoClientRequest, Message};

pub type Failure = Box<dyn std::error::Error + Send + Sync>;

/// A message of one subscription, as it arrived.
#[derive(Debug)]
pub struct Arrival {
    pub subscriber: usize,
    pub at: Instant,
    pub kind: String,
    pub payload: Value,
    pub text: String,
}

/// One connection, which carries any number of subscriptions. It closes when
/// this is dropped.
pub struct Connection {
    send: mpsc::UnboundedSender<Message>,
    tasks: [tokio::task::JoinHandle<()>; 2],
}

impl Drop for Connection {
    fn drop(&mut self) {
        self.tasks.iter().for_each(|task| task.abort());
    }
}

impl Connection {
    /// Connect to the GraphQL server at `origin` (`http://…`) as the bearer of
    /// `token`. What its subscriptions are sent goes to `arrivals`.
    pub async fn open(
        origin: &str,
        token: &str,
        arrivals: mpsc::UnboundedSender<Arrival>,
    ) -> Result<Self, Failure> {
        let url = origin.replacen("http", "ws", 1) + "/graphql/ws";
        let mut last = None;
        for attempt in 0..5 {
            tokio::time::sleep(Duration::from_millis(200 * attempt)).await;
            match Self::dial(&url, token, arrivals.clone()).await {
                Ok(connection) => return Ok(connection),
                Err(error) => last = Some(error),
            }
        }
        Err(last.expect("five attempts"))
    }

    async fn dial(
        url: &str,
        token: &str,
        arrivals: mpsc::UnboundedSender<Arrival>,
    ) -> Result<Self, Failure> {
        let mut request = url.into_client_request()?;
        let protocol = "graphql-transport-ws".parse()?;
        request
            .headers_mut()
            .insert("sec-websocket-protocol", protocol);
        let (socket, _) = tokio_tungstenite::connect_async(request).await?;
        let (mut sink, mut stream) = socket.split();
        let init = json!({ "type": "connection_init",
            "payload": { "authorization": format!("Bearer {token}") } });
        sink.send(Message::text(init.to_string())).await?;
        let wait = async {
            while let Some(message) = stream.next().await {
                let message = message?;
                if message
                    .to_text()
                    .is_ok_and(|text| text.contains("connection_ack"))
                {
                    return Ok::<_, Failure>(());
                }
                if message.is_close() {
                    return Err(format!("closed before the acknowledgement: {message:?}").into());
                }
            }
            Err("closed before the acknowledgement".into())
        };
        tokio::time::timeout(Duration::from_secs(20), wait).await??;
        let (send, mut outbox) = mpsc::unbounded_channel::<Message>();
        let writer = tokio::spawn(async move {
            while let Some(message) = outbox.recv().await {
                if sink.send(message).await.is_err() {
                    return;
                }
            }
        });
        let pong = send.clone();
        let reader = tokio::spawn(async move {
            while let Some(message) = stream.next().await {
                let at = Instant::now();
                let text = match message {
                    Ok(Message::Text(text)) => text.to_string(),
                    Ok(Message::Close(frame)) => {
                        let _ = arrivals.send(closed(at, format!("{frame:?}")));
                        return;
                    }
                    Ok(_) => continue,
                    Err(error) => {
                        let _ = arrivals.send(closed(at, error.to_string()));
                        return;
                    }
                };
                let message: Value = serde_json::from_str(&text).unwrap_or_default();
                let kind = message["type"].as_str().unwrap_or("?").to_owned();
                if kind == "ping" {
                    // A Worker gateway counts what comes back with each.
                    let mut answer = json!({ "type": "pong" });
                    if let Some(payload) = message.get("payload") {
                        answer["payload"] = payload.clone();
                    }
                    let _ = pong.send(Message::text(answer.to_string()));
                    continue;
                }
                let id = message["id"].as_str().and_then(|id| id.parse().ok());
                let _ = arrivals.send(Arrival {
                    subscriber: id.unwrap_or(usize::MAX),
                    at,
                    kind,
                    payload: message.get("payload").cloned().unwrap_or_default(),
                    text,
                });
            }
        });
        Ok(Self {
            send,
            tasks: [writer, reader],
        })
    }

    pub fn subscribe(&self, subscriber: usize, query: &str, variables: &Value, differences: bool) {
        let mut payload = json!({ "query": query, "variables": variables });
        if differences {
            payload["extensions"] = json!({ "distributed": { "differences": true } });
        }
        let id = subscriber.to_string();
        let message = json!({ "id": id, "type": "subscribe", "payload": payload });
        let _ = self.send.send(Message::text(message.to_string()));
    }
}

impl Connection {
    /// End a subscription.
    pub fn complete(&self, subscriber: usize) {
        let message = json!({ "id": subscriber.to_string(), "type": "complete" });
        let _ = self.send.send(Message::text(message.to_string()));
    }
}

fn closed(at: Instant, text: String) -> Arrival {
    Arrival {
        subscriber: usize::MAX,
        at,
        kind: "closed".into(),
        payload: Value::Null,
        text,
    }
}

/// What a subscriber holds: the last answer, and with differences the number
/// of its frame.
#[derive(Default, Debug)]
pub struct Held {
    pub data: Option<Value>,
    pub frames: u64,
    pub differences: u64,
    /// Rows that differences changed in place.
    pub patched: u64,
    /// The live mode of the last frame, if it named one.
    pub mode: Option<String>,
}

impl Held {
    /// Take the next frame of a subscription. An error names what the rules of
    /// the protocol do not allow.
    pub fn take(&mut self, payload: &Value, asked: bool) -> Result<(), String> {
        self.frames += 1;
        let envelope = &payload["extensions"]["distributed"];
        self.mode = envelope["live"]["mode"].as_str().map(str::to_owned);
        let Some(difference) = envelope.get("difference") else {
            if asked {
                let number = envelope["live"]["frame"].as_u64();
                if number != Some(self.frames) {
                    return Err(format!("frame {} is numbered {number:?}", self.frames));
                }
            }
            self.data = Some(payload["data"].clone());
            return Ok(());
        };
        self.differences += 1;
        if !asked {
            return Err("a difference that nobody asked for".into());
        }
        if !payload["data"].is_null() || payload.get("errors").is_some() {
            return Err("a difference with data or errors".into());
        }
        let others = envelope.as_object().expect("an envelope").keys();
        for member in others {
            if member != "difference" && member != "protocolVersion" {
                return Err(format!("a difference beside `{member}`"));
            }
        }
        if difference["frame"].as_u64() != Some(self.frames) {
            return Err(format!(
                "difference {} is numbered {}",
                self.frames, difference["frame"]
            ));
        }
        let Some(change) = difference.get("change") else {
            return Ok(());
        };
        let held = self.data.as_mut().and_then(Value::as_object_mut);
        let root = held
            .filter(|data| data.len() == 1)
            .and_then(|data| data.values_mut().next())
            .ok_or("a difference to nothing")?;
        *root = apply(root, change, &mut self.patched)?;
        Ok(())
    }
}

fn apply(last: &Value, change: &Value, patched: &mut u64) -> Result<Value, String> {
    let change = change.as_object().ok_or("a change that is no object")?;
    if let Some(value) = change.get("value") {
        return Ok(value.clone());
    }
    if let Some(items) = change.get("items") {
        let last = last.as_array().ok_or("items of what is no list")?;
        let mut taken = vec![false; last.len()];
        let mut take = |place: &Value| -> Result<usize, String> {
            let place = place.as_u64().ok_or("a place that is no number")? as usize;
            if taken.get(place) != Some(&false) {
                return Err(format!("place {place} is not there or was taken"));
            }
            taken[place] = true;
            Ok(place)
        };
        let mut list = Vec::new();
        for item in items.as_array().ok_or("items that are no list")? {
            match item {
                Value::Array(pair) if pair.len() == 2 && pair[1].is_u64() => {
                    let first = pair[0].as_u64().ok_or("a place that is no number")?;
                    for place in first..first + pair[1].as_u64().expect("a count") {
                        list.push(last[take(&json!(place))?].clone());
                    }
                }
                Value::Array(pair) if pair.len() == 2 => {
                    let place = take(&pair[0])?;
                    *patched += 1;
                    list.push(apply(&last[place], &pair[1], patched)?);
                }
                Value::Object(new) if new.contains_key("value") => list.push(new["value"].clone()),
                _ => return Err(format!("an unknown item {item}")),
            }
        }
        return Ok(Value::Array(list));
    }
    let mut object = match last {
        Value::Object(object) => object.clone(),
        _ => return Err("fields of what is no object".into()),
    };
    if let Some(fields) = change.get("fields") {
        for (name, change) in fields.as_object().unwrap_or(&Map::new()) {
            let value = object
                .get_mut(name)
                .ok_or_else(|| format!("no member `{name}`"))?;
            *value = apply(value, change, patched)?;
        }
    } else if !change.contains_key("revision") {
        return Err(format!("an unknown change {change:?}"));
    }
    Ok(Value::Object(object))
}
