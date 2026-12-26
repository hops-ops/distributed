//! Client inventory validation and generated artifact kinds.

mod artifact;
mod catalog;
mod diagnostic;

#[cfg(test)]
mod tests;

pub use artifact::ContractArtifactKind;
pub(crate) use catalog::{read_bounded_file, validate_bounded_glob, validate_catalog_path};
pub use catalog::{ClientDeclaration, ClientInventory, ContractError, MAX_CATALOG_GLOB_MATCHES};
pub use diagnostic::ContractDiagnosticCode;
