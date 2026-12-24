//! Entitlement grants.

mod entitlement;

pub use entitlement::{
    Entitlement, EntitlementGrantedDomainEvent, EntitlementRenewedDomainEvent,
    EntitlementRevokedDomainEvent, EntitlementState, EntitlementSubjectKind,
};
