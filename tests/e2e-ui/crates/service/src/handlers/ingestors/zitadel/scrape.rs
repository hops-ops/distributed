//! Zitadel Management API scrape: configuration, listing users and user
//! grants, mapping them to facts, and the background loop that dispatches
//! `zitadel.scrape.v1`.
//!
//! Actions cover the happy path. Scrape reconciles users and grants we never
//! got whole rows for: Action downtime, misconfig, historical backfill, and
//! every event that changed only part of a row.

use std::env;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use distributed::microsvc::Service;
use serde::Deserialize;
use serde_json::{json, Value};

use e2e_projections::ZitadelUserGrant;

use super::map::{
    fingerprint, listed_position, provider_time, user_profile, MappedDelivery, HUMAN_DEACTIVATED,
    HUMAN_UPDATED, MACHINE_CREATED,
};

/// Env: Management API base (no trailing slash). Falls back to `OIDC_ISSUER`.
pub const API_URL_ENV: &str = "ZITADEL_API_URL";
/// Env: PAT / service user token (same as Login V2 `ZITADEL_SERVICE_USER_TOKEN`).
pub const TOKEN_ENV: &str = "ZITADEL_SERVICE_USER_TOKEN";
/// Env: scrape interval seconds. `0` or unset with no token → disabled.
/// Default when token present: `60`.
pub const INTERVAL_ENV: &str = "ZITADEL_SCRAPE_INTERVAL_SECS";
/// Env: run one scrape immediately on process start (`1`/`true`). Default on when configured.
pub const ON_START_ENV: &str = "ZITADEL_SCRAPE_ON_START";

#[derive(Debug, Clone)]
pub struct ZitadelScrapeConfig {
    pub api_base: String,
    pub token: String,
    pub interval: Duration,
    pub on_start: bool,
    pub page_size: u32,
}

impl ZitadelScrapeConfig {
    /// Load from env. Returns `None` when token or API base is missing, or interval is 0
    /// with scrape explicitly disabled.
    pub fn from_env() -> Option<Self> {
        let token = env::var(TOKEN_ENV)
            .or_else(|_| env::var("ZITADEL_MANAGEMENT_PAT"))
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())?;

        let api_base = env::var(API_URL_ENV)
            .or_else(|_| env::var("OIDC_ISSUER"))
            .ok()
            .map(|s| s.trim().trim_end_matches('/').to_string())
            .filter(|s| !s.is_empty())?;

        let interval_secs: u64 = env::var(INTERVAL_ENV)
            .ok()
            .and_then(|s| s.trim().parse().ok())
            .unwrap_or(60);
        if interval_secs == 0 {
            // Allow on-demand command only; no background loop.
            return Some(Self {
                api_base,
                token,
                interval: Duration::ZERO,
                on_start: false,
                page_size: 100,
            });
        }

        let on_start = !matches!(
            env::var(ON_START_ENV).ok().as_deref().map(str::trim),
            Some("0") | Some("false") | Some("FALSE") | Some("off")
        );

        Some(Self {
            api_base,
            token,
            interval: Duration::from_secs(interval_secs),
            on_start,
            page_size: 100,
        })
    }

    pub fn background_enabled(&self) -> bool {
        !self.interval.is_zero()
    }
}

/// List users from the Zitadel Management API as provider deliveries:
/// how many were listed, and the ones with a usable id and sequence.
pub async fn list_mapped_users(
    cfg: &ZitadelScrapeConfig,
) -> Result<(usize, Vec<MappedDelivery>), String> {
    let body = json!({ "sortingColumn": "USER_FIELD_NAME_USER_NAME", "queries": [] });
    let users = search(cfg, "/management/v1/users/_search", body).await?;
    Ok((
        users.len(),
        users.iter().filter_map(map_management_user).collect(),
    ))
}

/// List user grants (of `user_id` alone, when given) from the Management API:
/// how many were listed, and the ones with a usable id and sequence.
pub async fn list_grants(
    cfg: &ZitadelScrapeConfig,
    user_id: Option<&str>,
) -> Result<(usize, Vec<ListedGrant>), String> {
    let queries = match user_id {
        Some(user_id) => json!([{ "userIdQuery": { "userId": user_id } }]),
        None => json!([]),
    };
    let grants = search(
        cfg,
        "/management/v1/users/grants/_search",
        json!({ "queries": queries }),
    )
    .await?;
    Ok((
        grants.len(),
        grants.iter().filter_map(map_management_grant).collect(),
    ))
}

/// A grant's whole row as listed, and when Zitadel last changed it.
#[derive(Debug, Clone)]
pub struct ListedGrant {
    pub grant: ZitadelUserGrant,
    pub occurred_at: SystemTime,
}

#[derive(Debug, Clone, Deserialize)]
struct SearchResponse {
    #[serde(default)]
    result: Vec<Value>,
}

#[derive(Debug, Clone, Deserialize)]
struct MgmtUser {
    id: Option<String>,
    #[serde(default, rename = "userName")]
    user_name: Option<String>,
    #[serde(default)]
    state: Option<String>,
    #[serde(default)]
    human: Option<MgmtHuman>,
    #[serde(default)]
    machine: Option<MgmtMachine>,
    #[serde(default, rename = "changeDate")]
    change_date: Option<String>,
    #[serde(default, rename = "details")]
    details: Option<MgmtDetails>,
}

/// `zitadel.v1.ObjectDetails`. On read, `sequence` is the sequence of the
/// last event the projection reduced: the user's (or the grant's) own
/// aggregate sequence, rendered by the gRPC gateway as a decimal string.
#[derive(Debug, Clone, Deserialize)]
struct MgmtDetails {
    #[serde(default)]
    sequence: Option<Value>,
    #[serde(default, rename = "changeDate")]
    change_date: Option<String>,
}

impl MgmtDetails {
    fn sequence(&self) -> Option<u64> {
        match self.sequence.as_ref()? {
            Value::Number(n) => n.as_u64(),
            Value::String(s) => s.trim().parse().ok(),
            _ => None,
        }
        .filter(|sequence| *sequence > 0)
    }
}

#[derive(Debug, Clone, Deserialize)]
struct MgmtHuman {
    #[serde(default)]
    profile: Option<MgmtProfile>,
    #[serde(default)]
    email: Option<MgmtEmail>,
}

#[derive(Debug, Clone, Deserialize)]
struct MgmtProfile {
    #[serde(default, rename = "displayName")]
    display_name: Option<String>,
    #[serde(default, rename = "firstName")]
    first_name: Option<String>,
    #[serde(default, rename = "lastName")]
    last_name: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
struct MgmtEmail {
    #[serde(default)]
    email: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
struct MgmtMachine {
    #[serde(default)]
    name: Option<String>,
}

/// Every page of one Management API search: `body` with the page `query`.
async fn search(cfg: &ZitadelScrapeConfig, path: &str, body: Value) -> Result<Vec<Value>, String> {
    let client = reqwest::Client::new();
    let mut offset: u64 = 0;
    let mut all = Vec::new();

    loop {
        let mut body = body.clone();
        body["query"] = json!({
            "offset": offset.to_string(),
            "limit": cfg.page_size,
            "asc": true
        });
        let url = format!("{}{path}", cfg.api_base);
        let resp = client
            .post(&url)
            .header("Authorization", format!("Bearer {}", cfg.token))
            .header("Content-Type", "application/json")
            .json(&body)
            .send()
            .await
            .map_err(|e| format!("zitadel search request: {e}"))?;

        let status = resp.status();
        let text = resp
            .text()
            .await
            .map_err(|e| format!("zitadel search body: {e}"))?;
        if !status.is_success() {
            return Err(format!("zitadel search HTTP {status}: {text}"));
        }
        let page: SearchResponse = serde_json::from_str(&text)
            .map_err(|e| format!("zitadel search json: {e}; body={text}"))?;
        let n = page.result.len();
        all.extend(page.result);
        if n < cfg.page_size as usize {
            break;
        }
        offset += n as u64;
        if offset > 10_000 {
            break; // safety
        }
    }
    Ok(all)
}

/// Map one Management API user row → provider bus delivery, or `None` when
/// it has no id or no `details.sequence` (no place in the user's stream).
pub fn map_management_user(raw: &Value) -> Option<MappedDelivery> {
    let user: MgmtUser = serde_json::from_value(raw.clone()).ok()?;
    map_mgmt_user(&user)
}

fn map_mgmt_user(user: &MgmtUser) -> Option<MappedDelivery> {
    let id = user.id.as_deref()?.trim();
    if id.is_empty() {
        return None;
    }
    // The listed state follows the event at its sequence. A user listed
    // without one is not given an invented position.
    let position = user
        .details
        .as_ref()
        .and_then(MgmtDetails::sequence)
        .and_then(listed_position)?;
    let state = user.state.as_deref().unwrap_or("USER_STATE_ACTIVE");
    let is_machine = user.machine.is_some() && user.human.is_none();
    let deactivated = state.contains("INACTIVE")
        || state.contains("LOCKED")
        || state.contains("SUSPEND")
        || state.contains("DELETED");

    let (email, display_name, user_kind) = if is_machine {
        let name = user
            .machine
            .as_ref()
            .and_then(|m| m.name.clone())
            .or_else(|| user.user_name.clone())
            .unwrap_or_else(|| id.to_string());
        (String::new(), name, "machine".to_string())
    } else {
        let human = user.human.as_ref();
        let email = human
            .and_then(|h| h.email.as_ref())
            .and_then(|e| e.email.clone())
            .unwrap_or_default();
        let display = human
            .and_then(|h| h.profile.as_ref())
            .and_then(|p| {
                p.display_name
                    .clone()
                    .or_else(|| match (&p.first_name, &p.last_name) {
                        (Some(f), Some(l)) => Some(format!("{f} {l}")),
                        (Some(f), None) => Some(f.clone()),
                        _ => None,
                    })
            })
            .or_else(|| user.user_name.clone())
            .unwrap_or_else(|| {
                if email.is_empty() {
                    id.to_string()
                } else {
                    email.clone()
                }
            });
        (email, display, "human".to_string())
    };

    let message_name = if is_machine {
        MACHINE_CREATED
    } else if deactivated {
        HUMAN_DEACTIVATED
    } else {
        // Reconcile as update — projector upserts; works for create + change.
        HUMAN_UPDATED
    };

    let change = user
        .details
        .as_ref()
        .and_then(|d| d.change_date.clone())
        .or_else(|| user.change_date.clone());
    // Stable while the profile is unchanged: consumers can tell a repeat.
    let fingerprint = fingerprint(&[
        &email,
        &display_name,
        state,
        &user_kind,
        change.as_deref().unwrap_or("0"),
    ]);
    let delivery_id = format!("zitadel-scrape:{id}:{fingerprint}");

    let profile = user_profile(
        message_name,
        id,
        position,
        user_kind,
        email,
        Some(display_name),
    );

    Some(MappedDelivery {
        message_name: message_name.to_string(),
        delivery_id,
        profile,
        occurred_at: provider_time(change.as_deref()),
    })
}

/// `management.v1` `UserGrant`, as listed.
#[derive(Debug, Clone, Deserialize)]
struct MgmtGrant {
    id: Option<String>,
    #[serde(default, rename = "userId")]
    user_id: Option<String>,
    #[serde(default, rename = "projectId")]
    project_id: Option<String>,
    #[serde(default, rename = "roleKeys")]
    role_keys: Vec<String>,
    #[serde(default)]
    state: Option<String>,
    #[serde(default)]
    details: Option<MgmtDetails>,
}

/// Map one listed user grant to its whole row at the listed position, or
/// `None` when it has no id, user or `details.sequence`.
pub fn map_management_grant(raw: &Value) -> Option<ListedGrant> {
    let grant: MgmtGrant = serde_json::from_value(raw.clone()).ok()?;
    let grant_id = grant.id.filter(|id| !id.trim().is_empty())?;
    let user_id = grant.user_id.filter(|id| !id.trim().is_empty())?;
    let source_position = grant
        .details
        .as_ref()
        .and_then(MgmtDetails::sequence)
        .and_then(listed_position)?;
    let inactive = grant
        .state
        .as_deref()
        .is_some_and(|state| state.contains("INACTIVE"));
    let occurred_at = provider_time(
        grant
            .details
            .as_ref()
            .and_then(|d| d.change_date.as_deref()),
    );
    Some(ListedGrant {
        grant: ZitadelUserGrant {
            grant_id,
            user_id,
            project_id: grant.project_id.unwrap_or_default(),
            role_keys: grant.role_keys,
            status: if inactive { "inactive" } else { "active" }.into(),
            source_position,
        },
        occurred_at,
    })
}

/// Background loop: optional immediate scrape, then every `cfg.interval`.
/// Each scrape is one `zitadel.scrape.v1` command on `service`.
pub fn spawn_scrape_loop(service: Arc<Service>, cfg: ZitadelScrapeConfig) {
    if !cfg.background_enabled() && !cfg.on_start {
        return;
    }
    tokio::spawn(async move {
        if cfg.on_start {
            scrape_once(&service, "start").await;
        }
        if !cfg.background_enabled() {
            return;
        }
        loop {
            tokio::time::sleep(cfg.interval).await;
            scrape_once(&service, "interval").await;
        }
    });
}

/// The scrape loop configured from the environment, or a note saying why
/// there is none. Every host of this application starts it the same way.
pub fn spawn_scrape_from_env(service: Arc<Service>) {
    match ZitadelScrapeConfig::from_env() {
        Some(cfg) if cfg.background_enabled() || cfg.on_start => {
            eprintln!(
                "zitadel scrape: enabled (api={}, interval={}s, on_start={})",
                cfg.api_base,
                cfg.interval.as_secs(),
                cfg.on_start
            );
            spawn_scrape_loop(service, cfg);
        }
        Some(_) => {
            eprintln!(
                "zitadel scrape: credentials present, background off (interval=0); use POST /zitadel.scrape.v1"
            );
        }
        None => {
            eprintln!(
                "zitadel scrape: disabled (set ZITADEL_SERVICE_USER_TOKEN + OIDC_ISSUER/ZITADEL_API_URL)"
            );
        }
    }
}

async fn scrape_once(service: &Service, trigger: &str) {
    match crate::handlers::ingestors::zitadel_scrape::scrape(service, trigger).await {
        Ok(report) => eprintln!("zitadel scrape ({trigger}): {report}"),
        // The operator's log: the full cause, not the client-facing message.
        Err(error) => eprintln!("zitadel scrape ({trigger}) failed: {error:?}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn maps_active_human() {
        let raw = json!({
            "id": "user-1",
            "userName": "alice",
            "state": "USER_STATE_ACTIVE",
            "human": {
                "profile": { "displayName": "Alice" },
                "email": { "email": "alice@e2e.local", "isEmailVerified": true }
            },
            "details": { "sequence": "4", "changeDate": "2026-01-01T00:00:00Z" }
        });
        let m = map_management_user(&raw).expect("mapped");
        assert_eq!(m.profile.source_position, 9, "the state after event 4");
        assert_eq!(m.message_name, HUMAN_UPDATED);
        assert_eq!(m.profile.user_id, "user-1");
        assert_eq!(m.profile.display_name, "Alice");
        assert_eq!(m.profile.email, "alice@e2e.local");
        assert!(m.delivery_id.starts_with("zitadel-scrape:user-1:"));
        assert_eq!(
            m.occurred_at,
            std::time::UNIX_EPOCH + Duration::from_secs(1_767_225_600),
            "dated by the row's change date"
        );
    }

    #[test]
    fn maps_inactive_as_deactivated() {
        let raw = json!({
            "id": "user-2",
            "details": { "sequence": 2 },
            "state": "USER_STATE_INACTIVE",
            "human": {
                "profile": { "displayName": "Bob" },
                "email": { "email": "bob@e2e.local" }
            }
        });
        let m = map_management_user(&raw).unwrap();
        assert_eq!(m.message_name, HUMAN_DEACTIVATED);
        assert_eq!(m.profile.status, "deactivated");
    }

    #[test]
    fn maps_machine() {
        let raw = json!({
            "id": "svc-1",
            "details": { "sequence": "1" },
            "state": "USER_STATE_ACTIVE",
            "machine": { "name": "bot" }
        });
        let m = map_management_user(&raw).unwrap();
        assert_eq!(m.message_name, MACHINE_CREATED);
        assert_eq!(m.profile.user_kind, "machine");
    }

    #[test]
    fn same_profile_same_fingerprint() {
        let raw = json!({
            "id": "user-1",
            "state": "USER_STATE_ACTIVE",
            "human": {
                "profile": { "displayName": "Alice" },
                "email": { "email": "a@x.com" }
            },
            "details": { "sequence": "3", "changeDate": "t1" }
        });
        let a = map_management_user(&raw).unwrap();
        let b = map_management_user(&raw).unwrap();
        assert_eq!(a.delivery_id, b.delivery_id);
    }

    #[test]
    fn maps_a_listed_grant_at_the_state_after_its_sequence() {
        let raw = json!({
            "id": "grant-1",
            "userId": "user-1",
            "projectId": "p-1",
            "roleKeys": ["user", "approved"],
            "state": "USER_GRANT_STATE_ACTIVE",
            "details": { "sequence": "3" }
        });
        let listed = map_management_grant(&raw).unwrap();
        assert_eq!(
            listed.occurred_at,
            std::time::UNIX_EPOCH,
            "listed without a date"
        );
        let grant = listed.grant;
        assert_eq!(grant.source_position, 7);
        assert_eq!(grant.status, "active");
        assert_eq!(grant.role_keys, ["user", "approved"]);
        let inactive = json!({
            "id": "grant-1",
            "userId": "user-1",
            "state": "USER_GRANT_STATE_INACTIVE",
            "details": { "sequence": 4 }
        });
        assert_eq!(
            map_management_grant(&inactive).unwrap().grant.status,
            "inactive"
        );
        assert!(map_management_grant(&json!({ "id": "grant-1", "userId": "u" })).is_none());
    }

    #[test]
    fn a_user_listed_without_a_sequence_is_not_mapped() {
        let raw = json!({
            "id": "user-3",
            "state": "USER_STATE_ACTIVE",
            "human": { "profile": { "displayName": "Cy" } },
            "details": { "changeDate": "2026-01-01T00:00:00Z" }
        });
        assert!(map_management_user(&raw).is_none());
        let zero = json!({ "id": "user-3", "details": { "sequence": "0" } });
        assert!(map_management_user(&zero).is_none());
    }
}
