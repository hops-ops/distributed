//! Auth users: the Zitadel profile fact + its projection into `auth_users`.

use distributed::mutation::Mutation;
use distributed::mutation_file;
use distributed::projection::lower::{EventualOnly, ProjectionDescriptor};
use e2e_readmodels::AuthUsers;
use serde::{Deserialize, Serialize};

/// One Zitadel user's profile as the identity ingestor last saw it.
///
/// An external fact: the ingestor publishes it with `publish_external` on the
/// user's own stream (producer `zitadel`, stream the user id, key
/// `user_profile`) at `source_position`, and [`AUTH_USERS`] writes it to
/// `auth_users` as it is (the row is the profile). The row keeps the newest
/// position: a fact older than the row is superseded, not applied.
///
/// It is the whole row and nothing else: the same state at the same position
/// is the same bytes, so a repeat is a duplicate. Approval is not part of
/// it: it follows from the user's grants (`ZitadelUserGrant`).
#[derive(
    Debug, Clone, PartialEq, Eq, Serialize, Deserialize, distributed::domain_event::DomainEvent,
)]
#[domain_event(name = "zitadel.user_profile", version = 1)]
pub struct ZitadelUserProfile {
    /// Zitadel subject (OIDC `sub`, session `x-user-id`).
    pub user_id: String,
    pub email: String,
    pub display_name: String,
    /// `human` | `machine`
    pub user_kind: String,
    /// `active` | `deactivated`
    pub status: String,
    /// The fact's position in the user's stream: `2 × sequence` for a
    /// Zitadel event at that user-aggregate sequence, `2 × sequence + 1` for
    /// the state a listing showed after it. Only grows for one user.
    pub source_position: i64,
}

impl ZitadelUserProfile {
    /// Whether this profile differs from the `stored` row (or there is none).
    /// `source_position` is where a profile was seen, not part of it.
    pub fn differs_from(&self, stored: Option<&AuthUsers>) -> bool {
        stored.is_none_or(|stored| {
            (
                &stored.user_id,
                &stored.email,
                &stored.display_name,
                &stored.user_kind,
                &stored.status,
            ) != (
                &self.user_id,
                &self.email,
                &self.display_name,
                &self.user_kind,
                &self.status,
            )
        })
    }
}

/// Mutation: complete-row upsert of an auth user.
///
/// The constructor name matches the document operation: `mutation SaveAuthUser`.
#[allow(non_snake_case)]
pub fn SaveAuthUser() -> Mutation<()> {
    mutation_file!("src/mutations/save_auth_user.mutation.graphql")
}

distributed::projection! {
    pub const AUTH_USERS: ProjectionDescriptor<EventualOnly> = {
        name: "project_auth_users",
        version: 1,
        model: AuthUsers,
        // Each fact is the whole row, ordered by its stream position: a late
        // one is superseded by the newer row, never applied over it.
        source: external_snapshot,
        on {
            events: [ZitadelUserProfile],
            mutation: SaveAuthUser,
            input: { user: body },
        },
    };
}

#[cfg(test)]
mod tests {
    use distributed::domain_event::{DomainEventOccurrence, ExternalEventSource};
    use distributed::projection::MutationKind;
    use distributed::table::RowValue;

    use super::*;

    fn ada() -> ZitadelUserProfile {
        ZitadelUserProfile {
            user_id: "user-99".into(),
            email: "ada@example.com".into(),
            display_name: "Ada".into(),
            user_kind: "human".into(),
            status: "deactivated".into(),
            source_position: 14,
        }
    }

    #[test]
    fn a_profile_upserts_its_row() {
        let occurrence = DomainEventOccurrence::capture_external(
            ExternalEventSource {
                producer: "zitadel".into(),
                stream: "user-99".into(),
                position: 14,
                key: "user_profile".into(),
                variant: None,
            },
            std::time::SystemTime::UNIX_EPOCH,
            Default::default(),
            &ada(),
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
        for (column, value) in [
            ("user_id", "user-99"),
            ("display_name", "Ada"),
            ("status", "deactivated"),
        ] {
            assert_eq!(
                record.values().get(column),
                Some(&RowValue::String(value.into())),
                "{column}"
            );
        }
    }

    #[test]
    fn only_a_changed_profile_differs() {
        let profile = ada();
        let row = AuthUsers {
            user_id: profile.user_id.clone(),
            email: profile.email.clone(),
            display_name: profile.display_name.clone(),
            user_kind: profile.user_kind.clone(),
            status: profile.status.clone(),
            source_position: 3,
        };
        assert!(profile.differs_from(None));
        assert!(
            !profile.differs_from(Some(&row)),
            "only source_position differs"
        );
        let renamed = AuthUsers {
            display_name: "Ada L.".into(),
            ..row.clone()
        };
        assert!(profile.differs_from(Some(&renamed)));
        let active = AuthUsers {
            status: "active".into(),
            ..row
        };
        assert!(profile.differs_from(Some(&active)));
    }
}
