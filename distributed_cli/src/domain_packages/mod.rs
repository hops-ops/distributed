//! Domain packages are explicit inputs. Normal host builds do not scan the workspace.

pub(crate) mod add;
mod build;
pub(crate) mod host;
mod manifest;
mod pack;
mod preview;
#[cfg(test)]
mod tests;

use std::path::PathBuf;

pub use manifest::{resolve_domain, Domain, Member};

#[derive(clap::Subcommand, Debug)]
pub enum PackageCommand {
    /// Build trusted native members and compile the reference client offline
    Build(build::PackageArgs),
    /// Check trusted native members and the reference contract offline
    Check(build::PackageArgs),
    /// Run native tests and declared browser stories, then pack and verify
    Test(build::PackageArgs),
    /// Run the local stories or browse the GraphQL contract of a trusted package
    Preview {
        #[arg(default_value = ".")]
        path: PathBuf,
    },
    /// Produce a verified native release directory without publishing
    Pack(build::PackageArgs),
    /// Recheck archive digests against a recorded inventory
    Verify {
        path: PathBuf,
        #[arg(long)]
        expect: String,
    },
    /// Resolve and validate a distributed.toml without executing package code
    Inspect {
        #[arg(default_value = ".")]
        path: PathBuf,
    },
}

impl PackageCommand {
    pub(crate) fn run(&self) -> Result<(), Box<dyn std::error::Error>> {
        match self {
            Self::Build(args) => args.run(build::Action::Build)?,
            Self::Check(args) => args.run(build::Action::Check)?,
            Self::Test(args) => args.run(build::Action::Test)?,
            Self::Preview { path } => preview::run(path)?,
            Self::Pack(args) => args.run(build::Action::Pack)?,
            Self::Verify { path, expect } => pack::verify(path, expect)?,
            Self::Inspect { path } => {
                println!("{}", serde_json::to_string_pretty(&resolve_domain(path)?)?);
            }
        }
        Ok(())
    }
}
