//! Zitadel Action/HTTP ingress + Management API scrape → user profiles and
//! user grants.
//!
//! Teaching fixture (simplified from gitkb domain-service):
//! 1. Authenticity (`auth`) — shared secret header, checked by the command's
//!    HTTP edge; it vouches for the ingestor identity the commands run as
//! 2. Map (`map`) — Action payload → the fact it carries: a user's whole
//!    [`ZitadelUserProfile`](e2e_projections::ZitadelUserProfile), a whole
//!    [`ZitadelUserGrant`](e2e_projections::ZitadelUserGrant) or its removal;
//!    an event that changed part of a row carries none, and waits for the
//!    scrape
//! 3. Publish — `publish_external`: the fact on its Zitadel aggregate's own
//!    stream (the user's, the grant's), at its Zitadel sequence, committed
//!    with the command's ledger receipt (no aggregate)
//! 4. Projections (`e2e_projections::AUTH_USERS`, `AUTH_USER_GRANTS`) —
//!    upsert `auth_users` for GraphQL joins and `auth_user_grants`, from
//!    which a user's approval follows (`e2e_readmodels::approval_status`)
//! 5. Scrape (`scrape`) — periodic Management API reconcile for missed events
//!
//! See `docs/zitadel-ingestor.md`.

mod auth;
mod handle;
mod map;
pub mod scrape;

pub use auth::{
    allow_action_events, configured_secret, ingestor_principal, ingestor_session,
    verify_authenticity, ALLOW_ACTION_EVENTS_ENV, INGESTOR_ROLE, INGESTOR_USER_ID, SECRET_ENV,
    SECRET_HEADER,
};
pub use handle::{command, handle, http_edge, ingress_command_id, ZitadelIngressPayload, COMMAND};
pub use map::{
    event_position, grant_source, ingress_fact, listed_position, listed_source,
    looks_like_action_event, normalize_ingress_body, profile_source, provider_time, user_profile,
    IngressFact, MappedDelivery, ZitadelIngressEmail, ZitadelIngressInput, GRANT_KEY,
    HUMAN_CREATED, HUMAN_DEACTIVATED, HUMAN_REACTIVATED, HUMAN_UPDATED, MACHINE_CREATED, PRODUCER,
    PROFILE_KEY,
};
pub use scrape::{
    spawn_scrape_from_env, spawn_scrape_loop, ZitadelScrapeConfig, API_URL_ENV, INTERVAL_ENV,
    ON_START_ENV, TOKEN_ENV,
};
