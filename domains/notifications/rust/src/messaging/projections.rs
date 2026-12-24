//! Projection descriptors and mutations for the messaging feature.

use distributed::mutation::Mutation;
use distributed::mutation_file;
use distributed::projection::lower::{EventualOnly, ProjectionDescriptor};

macro_rules! save_mutation {
    ($fn_name:ident, $file:literal) => {
        #[allow(non_snake_case)]
        pub fn $fn_name() -> Mutation<()> {
            mutation_file!($file)
        }
    };
}

use crate::messaging::read_models::{ToolkitNotificationPreferences, ToolkitNotifications};
use crate::notifications::{
    NotificationDeliveredDomainEvent, NotificationFailedDomainEvent,
    NotificationPreferenceSetDomainEvent, NotificationQueuedDomainEvent,
    NotificationReadDomainEvent, NotificationSentDomainEvent,
};

save_mutation!(
    SaveNotification,
    "src/mutations/save_notification.mutation.graphql"
);
save_mutation!(
    SaveNotificationPreference,
    "src/mutations/save_notification_preference.mutation.graphql"
);

distributed::projection! {
    pub const NOTIFICATIONS: ProjectionDescriptor<EventualOnly> = {
        name: "project_toolkit_notifications",
        version: 1,
        model: ToolkitNotifications,
        source: aggregate_snapshot,
        on {
            events: [
                NotificationQueuedDomainEvent,
                NotificationSentDomainEvent,
                NotificationDeliveredDomainEvent,
                NotificationFailedDomainEvent,
                NotificationReadDomainEvent,
            ],
            mutation: SaveNotification,
            input: { notification: body },
        },
    };
}

distributed::projection! {
    pub const NOTIFICATION_PREFERENCES: ProjectionDescriptor<EventualOnly> = {
        name: "project_toolkit_notification_preferences",
        version: 1,
        model: ToolkitNotificationPreferences,
        source: aggregate_snapshot,
        on {
            events: [NotificationPreferenceSetDomainEvent],
            mutation: SaveNotificationPreference,
            input: { preference: body },
        },
    };
}
