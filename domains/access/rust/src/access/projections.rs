//! Projection descriptors and mutations for the access feature.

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

use crate::access::read_models::ToolkitFeatureFlags;
use crate::entitlements::{
    FeatureFlagCreatedDomainEvent, FeatureFlagEnabledSetDomainEvent,
    FeatureFlagRolloutSetDomainEvent,
};

save_mutation!(
    SaveFeatureFlag,
    "src/mutations/save_feature_flag.mutation.graphql"
);

distributed::projection! {
    pub const FEATURE_FLAGS: ProjectionDescriptor<EventualOnly> = {
        name: "project_toolkit_feature_flags",
        version: 1,
        model: ToolkitFeatureFlags,
        source: aggregate_snapshot,
        on {
            events: [
                FeatureFlagCreatedDomainEvent,
                FeatureFlagEnabledSetDomainEvent,
                FeatureFlagRolloutSetDomainEvent,
            ],
            mutation: SaveFeatureFlag,
            input: { flag: body },
        },
    };
}
