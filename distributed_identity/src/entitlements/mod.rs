//! Entitlement grants.

mod entitlement;

pub use entitlement::{
    Entitlement, EntitlementGrantedDomainEvent, EntitlementRevokedDomainEvent, EntitlementState,
    EntitlementSubjectKind,
};
