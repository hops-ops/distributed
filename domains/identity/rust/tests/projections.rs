//! Projection lowering from identity domain events.

use distributed::projection::MutationKind;
use distributed::table::RowValue;
use distributed_identity::identity::{MachineUser, UserAccount};
use distributed_identity::projections::{MACHINE_USERS, USER_ACCOUNTS};

#[test]
fn user_account_provision_upserts_the_read_model_row() {
    let mut account = UserAccount::default();
    account
        .provision("https://issuer.example", "sub-1", "ada@example.com", "Ada")
        .unwrap();
    let occurrence = account.entity.pending_domain_events().last().unwrap();
    let lowered = USER_ACCOUNTS
        .server_executor()
        .unwrap()
        .plan(occurrence)
        .unwrap();
    let [(resolved, record)] = lowered.records().collect::<Vec<_>>()[..] else {
        panic!("expected one record");
    };
    assert_eq!(resolved.kind(), MutationKind::Upsert);
    assert_eq!(
        record.values().get("email"),
        Some(&RowValue::String("ada@example.com".into()))
    );
}

#[test]
fn machine_user_create_projects_permissions() {
    let mut machine = MachineUser::default();
    machine
        .create("mcp-1", "MCP", vec![], vec!["todos.read".into()])
        .unwrap();
    let occurrence = machine.entity.pending_domain_events().last().unwrap();
    let lowered = MACHINE_USERS
        .server_executor()
        .unwrap()
        .plan(occurrence)
        .unwrap();
    let [(_, record)] = lowered.records().collect::<Vec<_>>()[..] else {
        panic!("expected one record");
    };
    assert_eq!(
        record.values().get("machine_id"),
        Some(&RowValue::String("mcp-1".into()))
    );
}
