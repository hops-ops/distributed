//! Identity aggregate lifecycle through the in-memory repository.

use distributed::{AggregateBuilder, InMemoryRepository};
use distributed_identity::entitlements::EntitlementSubjectKind;
use distributed_identity::identity::ApiKeyPrincipalKind;
use distributed_identity::principal::Principal;
use distributed_identity::rbac::OrgRole;
use distributed_identity::{
    accept_invitation_and_join, ApiKey, ApiKeyIssue, Entitlement, Invitation, MachineUser,
    Organization, UserAccount,
};

#[tokio::test]
async fn user_provisioning_is_idempotent_through_the_repository() {
    let repo = InMemoryRepository::new().aggregate::<UserAccount>();
    let mut account = UserAccount::default();
    account
        .provision("https://issuer.example", "sub-1", "ada@example.com", "Ada")
        .unwrap();
    let id = account.user_id.clone();
    repo.publish_events().commit(&mut account).await.unwrap();

    let mut loaded = repo.get(&id).await.unwrap().unwrap();
    loaded
        .provision("https://issuer.example", "sub-1", "ada@example.com", "Ada")
        .unwrap();
    repo.publish_events().commit(&mut loaded).await.unwrap();
    let again = repo.get(&id).await.unwrap().unwrap();
    assert_eq!(again.entity.version(), 1);
}

#[tokio::test]
async fn machine_user_api_key_org_invite_and_entitlement_round_trip() {
    let machines = InMemoryRepository::new().aggregate::<MachineUser>();
    let mut machine = MachineUser::default();
    machine
        .create("mcp-1", "MCP", vec![], vec!["todos.read".into()])
        .unwrap();
    machines
        .publish_events()
        .commit(&mut machine)
        .await
        .unwrap();
    assert!(machines
        .get("mcp-1")
        .await
        .unwrap()
        .unwrap()
        .can("todos.read"));

    let keys = InMemoryRepository::new().aggregate::<ApiKey>();
    let mut key = ApiKey::default();
    key.issue(ApiKeyIssue {
        key_id: "k1".into(),
        principal_kind: ApiKeyPrincipalKind::Machine,
        principal_id: "mcp-1".into(),
        prefix: "pref".into(),
        secret: "secret".into(),
        scopes: vec!["todos.read".into()],
        expires_at_ms: None,
    })
    .unwrap();
    key.rotate("mcp-1", "pref2", "secret-2", 10).unwrap();
    keys.publish_events().commit(&mut key).await.unwrap();
    assert!(keys.get("k1").await.unwrap().unwrap().verify("secret-2", 0));

    let orgs = InMemoryRepository::new().aggregate::<Organization>();
    let mut org = Organization::default();
    org.create("org-1", "Acme", "alice").unwrap();
    org.add_member("alice", "bob", OrgRole::Member).unwrap();
    orgs.publish_events().commit(&mut org).await.unwrap();

    let invites = InMemoryRepository::new().aggregate::<Invitation>();
    let mut invite = Invitation::default();
    invite
        .create(
            "inv-1",
            "org-1",
            "cara@example.com",
            OrgRole::Member,
            "tok",
            9_999,
        )
        .unwrap();
    invite.accept("tok", "cara", 1).unwrap();
    invites.publish_events().commit(&mut invite).await.unwrap();

    let grants = InMemoryRepository::new().aggregate::<Entitlement>();
    let mut grant = Entitlement::default();
    grant
        .grant(
            "e1",
            EntitlementSubjectKind::Machine,
            "mcp-1",
            "pro",
            None,
            None,
        )
        .unwrap();
    grants.publish_events().commit(&mut grant).await.unwrap();
}

#[tokio::test]
async fn invitation_join_survives_a_crash_between_the_two_commits() {
    let orgs = InMemoryRepository::new().aggregate::<Organization>();
    let invites = InMemoryRepository::new().aggregate::<Invitation>();

    let mut org = Organization::default();
    org.create("org-1", "Acme", "alice").unwrap();
    orgs.publish_events().commit(&mut org).await.unwrap();

    let mut invite = Invitation::default();
    invite
        .create(
            "inv-1",
            "org-1",
            "cara@example.com",
            OrgRole::Member,
            "tok",
            9_999,
        )
        .unwrap();
    invites.publish_events().commit(&mut invite).await.unwrap();

    // Crash window: invitation accepted and committed, membership not yet written.
    let mut invite = invites.get("inv-1").await.unwrap().unwrap();
    invite.accept("tok", "cara", 1).unwrap();
    invites.publish_events().commit(&mut invite).await.unwrap();

    let mut invite = invites.get("inv-1").await.unwrap().unwrap();
    let mut org = orgs.get("org-1").await.unwrap().unwrap();
    accept_invitation_and_join(&mut invite, &mut org, "tok", "cara", 2).unwrap();
    orgs.publish_events().commit(&mut org).await.unwrap();

    let mut invite = invites.get("inv-1").await.unwrap().unwrap();
    let mut org = orgs.get("org-1").await.unwrap().unwrap();
    accept_invitation_and_join(&mut invite, &mut org, "tok", "cara", 3).unwrap();
    orgs.publish_events().commit(&mut org).await.unwrap();

    let org = orgs.get("org-1").await.unwrap().unwrap();
    assert_eq!(org.role_of("cara"), Some(OrgRole::Member));
    assert_eq!(org.members.len(), 2);
}
