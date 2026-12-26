//! Bounded ecology inbox for one destination room. No event log or wake
//! alarm: a single SQL row stores the latest physical plate expiries and
//! ingress embers. Updates merge synchronously, so retries are idempotent.
use distributed::microsvc::cell_host::{
    CellWaitPathRequest, CELL_INTERNAL_SECRET_HEADER, CELL_PRINCIPAL_PARTITION_HEADER,
    CELL_SERVICE_ID_HEADER,
};
use distributed::microsvc::USER_ID_KEY;
use distributed_game::cell::{fact_session_from_headers, session_stamp};
use distributed_game::celld_zone::{authenticate, error_response, json_status, ZONE_HEADER};
use distributed_game::world::watch::{topic, WatchUpdate, PUSH_ROUTE};
use mobpit_rooms::seams::{SeamInput, SeamView, COMMAND, KIND};
use serde::Deserialize;
use serde_json::{json, Value};
use worker::*;

#[durable_object]
pub struct RoomEcologyCell {
    state: State,
    env: Env,
}

#[derive(Deserialize)]
struct Row {
    body: String,
}

fn now_ms() -> u64 {
    worker::js_sys::Date::now() as u64
}

impl RoomEcologyCell {
    fn load(&self) -> Result<Option<SeamView>> {
        let sql = self.state.storage().sql();
        // Ordinary room watches often read a destination that has never
        // received a disturbance. Do not allocate its schema on that read.
        // The cell repository also uses sqlite_master for schema discovery.
        let exists = sql
            .exec(
                "SELECT name FROM sqlite_master WHERE type='table' AND name='seam_state'",
                None,
            )?
            .next::<Value>()
            .next()
            .transpose()?
            .is_some();
        if !exists {
            return Ok(None);
        }
        let row = sql
            .exec("SELECT body FROM seam_state WHERE id=1", None)?
            .next::<Row>()
            .next()
            .transpose()?;
        row.map(|r| serde_json::from_str(&r.body).map_err(|e| Error::RustError(e.to_string())))
            .transpose()
    }

    fn save(&self, view: &SeamView, initialize: bool) -> Result<()> {
        let body = serde_json::to_string(view).map_err(|e| Error::RustError(e.to_string()))?;
        let sql = self.state.storage().sql();
        if initialize {
            sql.exec(
                "CREATE TABLE IF NOT EXISTS seam_state (id INTEGER PRIMARY KEY, body TEXT NOT NULL)",
                None,
            )?;
        }
        sql.exec(
            "INSERT INTO seam_state (id,body) VALUES (1,?) ON CONFLICT(id) DO UPDATE SET body=excluded.body",
            vec![body.into()]
        )?;
        Ok(())
    }

    async fn push(&self, destination: &str, view: &SeamView, secret: &str) -> Result<()> {
        // This cell has exactly one possible destination. Push even if a
        // restarted cell lost its memory-only watch lease: a 44s fracture
        // could expire before the usual watch reconciliation. The zone's
        // __world handler accepts sleeping targets without waking them.
        let body = serde_json::to_value(view).map_err(|e| Error::RustError(e.to_string()))?;
        let update = WatchUpdate {
            topic: topic(KIND, destination),
            version: view.version,
            view: body,
        };
        let data = serde_json::to_string(&update).map_err(|e| Error::RustError(e.to_string()))?;
        let headers = Headers::new();
        headers.set(CELL_INTERNAL_SECRET_HEADER, secret)?;
        headers.set(ZONE_HEADER, destination)?;
        headers.set("content-type", "application/json")?;
        let mut init = RequestInit::new();
        init.with_method(Method::Post)
            .with_headers(headers)
            .with_body(Some(data.into()));
        let stub = self
            .env
            .durable_object("PIT_ROOM")?
            .id_from_name(destination)?
            .get_stub()?;
        let response = stub
            .fetch_with_request(Request::new_with_init(
                &format!("https://zone/{destination}/{PUSH_ROUTE}"),
                &init,
            )?)
            .await?;
        if response.status_code() != 204 {
            return Err(Error::RustError(format!(
                "room ecology push HTTP {}",
                response.status_code()
            )));
        }
        Ok(())
    }
}

impl DurableObject for RoomEcologyCell {
    fn new(state: State, env: Env) -> Self {
        Self { state, env }
    }

    async fn fetch(&self, mut req: Request) -> Result<Response> {
        if let Err(error) = authenticate(&req, &self.env) {
            return error_response(error);
        }
        let url = req.url()?;
        let parts: Vec<_> = url.path().split('/').filter(|p| !p.is_empty()).collect();
        let [kind, destination, ..] = parts.as_slice() else {
            return Response::error("missing room", 400);
        };
        if *kind != KIND || mobpit_rooms::parse_room(destination).is_none() {
            return Response::error("invalid room", 400);
        }
        let now = (now_ms() / 1000) as u32;
        match (req.method(), parts.get(2).copied()) {
            (Method::Get, None) => {
                let mut view = self.load()?.unwrap_or_default();
                view.prune(now);
                Response::from_json(&view)
            }
            (Method::Post, Some(COMMAND)) => {
                let header = |name: &str| req.headers().get(name).ok().flatten();
                let Some(session) = fact_session_from_headers(header) else {
                    return Response::error("fact session required", 403);
                };
                let Some(stamp) = session_stamp(&session) else {
                    return Response::error("fact stamp required", 403);
                };
                if header(CELL_SERVICE_ID_HEADER).is_none()
                    || header(CELL_PRINCIPAL_PARTITION_HEADER) != header(USER_ID_KEY)
                    || header(USER_ID_KEY).as_deref() != Some(&format!("zone:{}", stamp.zone_id))
                {
                    return Response::error("zone fact required", 403);
                }
                let secret = header(CELL_INTERNAL_SECRET_HEADER).unwrap_or_default();
                let body: Value = req.json().await?;
                let Ok(request) = CellWaitPathRequest::parse(body) else {
                    return Response::error("invalid fact", 400);
                };
                let Ok(input) = serde_json::from_value::<SeamInput>(request.input) else {
                    return Response::error("invalid disturbance", 400);
                };
                let Ok(emitted) = u32::try_from(stamp.emitted_at_ms / 1000) else {
                    return Response::error("invalid fact time", 422);
                };
                if !input.valid(&stamp.zone_id, destination, emitted, now) {
                    return Response::error("invalid seam", 422);
                }
                // No await between read and write. One row is an atomic
                // SQL statement, covered by the Durable Object output gate.
                let stored = self.load()?;
                let initialize = stored.is_none();
                let mut view = stored.unwrap_or_default();
                let changed = view.apply(input.disturbance, now);
                if changed {
                    self.save(&view, initialize)?;
                }
                // Retry a transient push through the same fact outbox.
                // A replay still pushes the committed view, and the target
                // discards older versions. The source already has its own
                // local fracture, so it needn't push to itself.
                if stamp.zone_id != *destination {
                    self.push(destination, &view, &secret).await?;
                }
                json_status(
                    json!({"payload":{},"receipt":{"commandId":request.command_id,"causationId":request.command_id,"state":"succeeded","replayed":!changed},"events":[]}),
                    200,
                )
            }
            // The fact host falls back to individual requests after 404.
            _ => Response::error("not found", 404),
        }
    }
}
