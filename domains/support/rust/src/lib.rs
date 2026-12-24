//! Shared helpers. Business events and read models live in the domain crates.

pub mod clock;
pub mod error;
#[cfg(feature = "graphql")]
pub mod preview;
pub mod roles;
pub mod time;
pub mod validation;

/// Select one reference role for the document compiler. Hosts build their own
/// surface from the same authorized read models and verified session roles.
#[cfg(feature = "graphql")]
pub fn client_surface(
    application: &str,
    role: &str,
    models: &distributed::graphql::ReadModels,
) -> distributed::graphql::DistributedClientSurfaceExport {
    use distributed::graphql::{
        build_surface, surface_for_application, DistributedClientSurfaceExport, SurfaceOptions,
    };
    let roles = [role.to_owned()];
    let surface = build_surface(&models.catalog().tables, &SurfaceOptions::sqlite())
        .expect("valid domain catalog");
    let selected = surface_for_application(&surface, application, &roles, &roles, &models.grants())
        .expect("valid domain permissions");
    DistributedClientSurfaceExport::from_selected(application, selected)
        .expect("valid domain client surface")
}
