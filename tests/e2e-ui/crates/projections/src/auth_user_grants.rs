//! Auth user grants: the Zitadel grant facts + their projection into
//! `auth_user_grants`.

use distributed::mutation::Mutation;
use distributed::mutation_file;
use distributed::projection::lower::{EventualOnly, ProjectionDescriptor};
use e2e_readmodels::AuthUserGrants;
use serde::{Deserialize, Serialize};

/// One Zitadel user grant as the identity ingestor last saw it: the whole
/// `auth_user_grants` row.
///
/// An external fact on the grant's own stream (producer `zitadel`, stream the
/// `usergrant` aggregate id, key `user_grant`) at `source_position`. A grant
/// is its own Zitadel aggregate with its own sequence, so it never shares a
/// stream with its user's profile.
#[derive(
    Debug, Clone, PartialEq, Eq, Serialize, Deserialize, distributed::domain_event::DomainEvent,
)]
#[domain_event(name = "zitadel.user_grant", version = 1)]
pub struct ZitadelUserGrant {
    /// The Zitadel `usergrant` aggregate id.
    pub grant_id: String,
    pub user_id: String,
    pub project_id: String,
    pub role_keys: Vec<String>,
    /// `active` | `inactive`
    pub status: String,
    /// `2 × sequence` for a grant event at that grant-aggregate sequence,
    /// `2 × sequence + 1` for the state a listing showed after it.
    pub source_position: i64,
}

impl ZitadelUserGrant {
    /// Whether this grant differs from the `stored` row (or there is none).
    /// `source_position` is where a grant was seen, not part of it.
    pub fn differs_from(&self, stored: Option<&AuthUserGrants>) -> bool {
        stored.is_none_or(|stored| {
            (
                &stored.grant_id,
                &stored.user_id,
                &stored.project_id,
                &stored.role_keys,
                &stored.status,
            ) != (
                &self.grant_id,
                &self.user_id,
                &self.project_id,
                &self.role_keys,
                &self.status,
            )
        })
    }
}

/// A Zitadel user grant was removed: its row goes. On the grant's stream at
/// the removal event's position, so a late grant fact never brings it back.
#[derive(
    Debug, Clone, PartialEq, Eq, Serialize, Deserialize, distributed::domain_event::DomainEvent,
)]
#[domain_event(name = "zitadel.user_grant_removed", version = 1)]
pub struct ZitadelUserGrantRemoved {
    pub grant_id: String,
    pub source_position: i64,
}

/// Mutation: complete-row upsert of a user grant.
#[allow(non_snake_case)]
pub fn SaveAuthUserGrant() -> Mutation<()> {
    mutation_file!("src/mutations/save_auth_user_grant.mutation.graphql")
}

/// Mutation: delete a user grant by its id.
#[allow(non_snake_case)]
pub fn DeleteAuthUserGrant() -> Mutation<()> {
    mutation_file!("src/mutations/delete_auth_user_grant.mutation.graphql")
}

distributed::projection! {
    pub const AUTH_USER_GRANTS: ProjectionDescriptor<EventualOnly> = {
        name: "project_auth_user_grants",
        version: 1,
        model: AuthUserGrants,
        // Each fact is the whole row (or its removal), ordered by its
        // position on the grant's stream: a late one is superseded.
        source: external_snapshot,
        on {
            events: [ZitadelUserGrant],
            mutation: SaveAuthUserGrant,
            input: { grant: body },
        },
        on {
            events: [ZitadelUserGrantRemoved],
            mutation: DeleteAuthUserGrant,
            input: { grant: body },
        },
    };
}

#[cfg(test)]
mod tests {
    use distributed::domain_event::{DomainEventOccurrence, ExternalEventSource};
    use distributed::projection::MutationKind;
    use distributed::table::RowValue;

    use super::*;

    fn occurrence<E: distributed::domain_event::DomainEvent + Serialize>(
        position: u64,
        fact: &E,
    ) -> DomainEventOccurrence {
        DomainEventOccurrence::capture_external(
            ExternalEventSource {
                producer: "zitadel".into(),
                stream: "grant-1".into(),
                position,
                key: "user_grant".into(),
                variant: None,
            },
            std::time::SystemTime::UNIX_EPOCH,
            Default::default(),
            fact,
        )
        .unwrap()
    }

    #[test]
    fn a_grant_upserts_its_row_and_a_removal_deletes_it() {
        let grant = ZitadelUserGrant {
            grant_id: "grant-1".into(),
            user_id: "user-1".into(),
            project_id: "project-1".into(),
            role_keys: vec!["approved".into()],
            status: "active".into(),
            source_position: 2,
        };
        let executor = AUTH_USER_GRANTS.server_executor().unwrap();
        let saved = executor.plan(&occurrence(2, &grant)).unwrap();
        let [(resolved, record)] = saved.records().collect::<Vec<_>>()[..] else {
            panic!("expected one record");
        };
        assert_eq!(resolved.kind(), MutationKind::Upsert);
        assert_eq!(
            record.values().get("user_id"),
            Some(&RowValue::String("user-1".into()))
        );

        let removed = ZitadelUserGrantRemoved {
            grant_id: "grant-1".into(),
            source_position: 6,
        };
        let deleted = executor.plan(&occurrence(6, &removed)).unwrap();
        let [(resolved, _)] = deleted.records().collect::<Vec<_>>()[..] else {
            panic!("expected one record");
        };
        assert_eq!(resolved.kind(), MutationKind::Delete);
    }
}
