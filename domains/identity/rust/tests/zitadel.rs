//! Zitadel ingress mapping, secret checks, scrape reconciliation, AuthUsers projection.

use distributed::domain_event::{DomainEventContract, DomainEventOccurrence, ExternalEventSource};
use distributed::projection::MutationKind;
use distributed::table::RowValue;
use distributed_identity::projections::AUTH_USERS;
use distributed_identity::read_models::AuthUsers;
use distributed_identity::zitadel::{
    map_ingress, map_scraped, verify_shared_secret, IdentityUserProvisioned, ScrapedUser,
    ZitadelIngressInput, ZitadelUserProfile, HUMAN_CREATED, HUMAN_UPDATED, MACHINE_CREATED,
};

#[test]
fn ingress_requires_the_shared_secret() {
    assert!(verify_shared_secret(Some("secret"), Some("secret")).is_ok());
    assert!(verify_shared_secret(Some("wrong"), Some("secret")).is_err());
}

#[test]
fn ingress_and_scrape_distinguish_human_and_machine_users() {
    let human = map_ingress(&ZitadelIngressInput {
        event_type: HUMAN_CREATED.into(),
        user_id: "sub-1".into(),
        email: "ada@example.com".into(),
        display_name: "Ada".into(),
        sequence: 1,
    })
    .unwrap();
    assert_eq!(human.user_kind, "human");

    let updated = map_ingress(&ZitadelIngressInput {
        event_type: HUMAN_UPDATED.into(),
        user_id: "sub-1".into(),
        email: "ada@example.com".into(),
        display_name: "Ada L.".into(),
        sequence: 2,
    })
    .unwrap();
    assert_eq!(updated.display_name, "Ada L.");

    let machine = map_ingress(&ZitadelIngressInput {
        event_type: MACHINE_CREATED.into(),
        user_id: "bot-1".into(),
        email: String::new(),
        display_name: "MCP".into(),
        sequence: 1,
    })
    .unwrap();
    let provisioned = IdentityUserProvisioned::from(&machine);
    assert_eq!(provisioned.user_kind, "machine");

    let scraped = map_scraped(&ScrapedUser {
        user_id: "sub-1".into(),
        email: "ada@example.com".into(),
        display_name: "Ada L.".into(),
        user_kind: "human".into(),
        status: "active".into(),
        sequence: 2,
    })
    .unwrap();
    assert!(scraped.source_position > updated.source_position);
}

#[test]
fn auth_users_projector_upserts_the_imported_profile() {
    let profile = ZitadelUserProfile {
        user_id: "sub-1".into(),
        email: "ada@example.com".into(),
        display_name: "Ada".into(),
        user_kind: "human".into(),
        status: "active".into(),
        source_position: 2,
    };
    let occurrence = DomainEventOccurrence::capture_external(
        ExternalEventSource {
            producer: "zitadel".into(),
            stream: "sub-1".into(),
            position: 2,
            key: "user_profile".into(),
            variant: None,
        },
        std::time::SystemTime::UNIX_EPOCH,
        Default::default(),
        &profile,
    )
    .unwrap();
    let lowered = AUTH_USERS
        .server_executor()
        .unwrap()
        .plan(&occurrence)
        .unwrap();
    let [(resolved, record)] = lowered.records().collect::<Vec<_>>()[..] else {
        panic!("expected one record");
    };
    assert_eq!(resolved.kind(), MutationKind::Upsert);
    assert_eq!(
        record.values().get("user_kind"),
        Some(&RowValue::String("human".into()))
    );
    assert_eq!(AuthUsers::from(&profile).display_name, "Ada");
    let _ = <ZitadelUserProfile as DomainEventContract>::descriptor();
}
