//! Domain packages are explicit inputs. Normal host builds do not scan the workspace.

pub(crate) mod add;
mod architecture;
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
    Test {
        #[command(flatten)]
        package: build::PackageArgs,
        /// Test the working directory in place and reuse its build cache
        #[arg(long, conflicts_with = "out")]
        quick: bool,
    },
    /// Run the local stories or browse the GraphQL contract of a trusted package
    Preview {
        #[command(flatten)]
        native: build::Native,
        #[arg(default_value = ".")]
        path: PathBuf,
    },
    /// Open the Storybook-style workbench for a package, or the sample inbox
    Workbench {
        #[command(flatten)]
        native: build::Native,
        /// Package directory. Defaults to the sample inbox when run from this repository
        path: Option<PathBuf>,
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
            Self::Test { package, quick } => {
                if *quick {
                    package.quick()?;
                } else {
                    package.run(build::Action::Test)?;
                }
            }
            Self::Preview { path, native } => preview::run(path, *native)?,
            Self::Workbench { path, native } => preview::workbench(path.as_deref(), *native)?,
            Self::Pack(args) => args.run(build::Action::Pack)?,
            Self::Verify { path, expect } => pack::verify(path, expect)?,
            Self::Inspect { path } => {
                println!("{}", serde_json::to_string_pretty(&resolve_domain(path)?)?);
            }
        }
        Ok(())
    }
}
