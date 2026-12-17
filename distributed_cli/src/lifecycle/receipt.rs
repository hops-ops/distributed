use crate::contracts::ContractArtifactKind;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

use super::{
    digest_bytes, validate_content_identity, validate_stable_value, LifecycleError,
    LifecycleProjectPlan, LifecycleStep,
};

pub const NODE_RECEIPT_SCHEMA_VERSION: u32 = 1;
pub const GENERATION_MANIFEST_SCHEMA_VERSION: u32 = 1;
const MAX_RECEIPT_IDENTITIES: usize = 8192;

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ArtifactNodeReceipt {
    pub schema_version: u32,
    pub node_id: String,
    pub kind: ContractArtifactKind,
    pub executor_identity: String,
    pub input_identities: BTreeMap<String, String>,
    pub dependency_receipts: BTreeMap<String, String>,
    pub output_identities: BTreeMap<String, String>,
    pub ready: bool,
    pub receipt_id: String,
}

impl ArtifactNodeReceipt {
    pub fn new(
        id: &str,
        kind: ContractArtifactKind,
        step: &LifecycleStep,
        input_identities: BTreeMap<String, String>,
        dependency_receipts: BTreeMap<String, String>,
        output_identities: BTreeMap<String, String>,
    ) -> Result<Self, LifecycleError> {
        let mut receipt = Self {
            schema_version: NODE_RECEIPT_SCHEMA_VERSION,
            node_id: id.into(),
            kind,
            executor_identity: step.executor.identity.clone(),
            input_identities,
            dependency_receipts,
            output_identities,
            ready: true,
            receipt_id: String::new(),
        };
        receipt.receipt_id = receipt.expected_id()?;
        Ok(receipt)
    }

    fn validate_against(
        &self,
        id: &str,
        kind: ContractArtifactKind,
        step: &LifecycleStep,
    ) -> Result<(), LifecycleError> {
        if self.schema_version != NODE_RECEIPT_SCHEMA_VERSION {
            return Err(LifecycleError::new(
                "unsupported artifact receipt schema version",
            ));
        }
        if self.node_id != id || self.kind != kind {
            return Err(LifecycleError::new(format!(
                "receipt `{}` does not describe lifecycle node `{}`",
                self.node_id, id
            )));
        }
        validate_content_identity(&self.executor_identity, "receipt executor identity")?;
        validate_identity_map(&self.input_identities, "receipt input")?;
        validate_identity_map(&self.dependency_receipts, "dependency receipt")?;
        validate_identity_map(&self.output_identities, "receipt output")?;
        if self.input_identities.len()
            + self.dependency_receipts.len()
            + self.output_identities.len()
            > MAX_RECEIPT_IDENTITIES
        {
            return Err(LifecycleError::new(
                "artifact receipt exceeds identity bounds",
            ));
        }
        if self
            .dependency_receipts
            .keys()
            .map(String::as_str)
            .ne((id == super::project::CLIENT_NODE).then_some(super::project::APPLICATION_NODE))
        {
            return Err(LifecycleError::new(format!(
                "receipt `{}` dependency set differs from its lifecycle node",
                self.node_id
            )));
        }
        if self.output_identities.keys().ne(&step.outputs) {
            return Err(LifecycleError::new(format!(
                "receipt `{}` output set differs from its lifecycle node",
                self.node_id
            )));
        }
        if self.receipt_id != self.expected_id()? {
            return Err(LifecycleError::new(format!(
                "receipt `{}` identity is stale",
                self.node_id
            )));
        }
        Ok(())
    }

    fn expected_id(&self) -> Result<String, LifecycleError> {
        #[derive(Serialize)]
        struct IdentityView<'a> {
            schema_version: u32,
            node_id: &'a str,
            kind: ContractArtifactKind,
            executor_identity: &'a str,
            input_identities: &'a BTreeMap<String, String>,
            dependency_receipts: &'a BTreeMap<String, String>,
            output_identities: &'a BTreeMap<String, String>,
            ready: bool,
        }
        let bytes = serde_json::to_vec(&IdentityView {
            schema_version: self.schema_version,
            node_id: &self.node_id,
            kind: self.kind,
            executor_identity: &self.executor_identity,
            input_identities: &self.input_identities,
            dependency_receipts: &self.dependency_receipts,
            output_identities: &self.output_identities,
            ready: self.ready,
        })
        .map_err(|error| LifecycleError::new(error.to_string()))?;
        Ok(digest_bytes(&bytes))
    }
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct GenerationManifest {
    pub schema_version: u32,
    pub application: String,
    pub lifecycle_graph_id: String,
    pub source_identity: String,
    pub receipts: BTreeMap<String, ArtifactNodeReceipt>,
    pub generation_id: String,
}

impl GenerationManifest {
    pub fn new(
        project: &LifecycleProjectPlan,
        receipts: BTreeMap<String, ArtifactNodeReceipt>,
    ) -> Result<Self, LifecycleError> {
        let mut manifest = Self {
            schema_version: GENERATION_MANIFEST_SCHEMA_VERSION,
            application: project.application.clone(),
            lifecycle_graph_id: project.topology_id()?,
            source_identity: project.source.resolved()?.to_owned(),
            receipts,
            generation_id: String::new(),
        };
        manifest.generation_id = manifest.expected_id()?;
        manifest.validate_against(project)?;
        Ok(manifest)
    }

    pub fn validate_against(&self, project: &LifecycleProjectPlan) -> Result<(), LifecycleError> {
        if self.schema_version != GENERATION_MANIFEST_SCHEMA_VERSION {
            return Err(LifecycleError::new(
                "unsupported generation manifest schema version",
            ));
        }
        if self.application != project.application
            || self.lifecycle_graph_id != project.topology_id()?
            || self.source_identity != project.source.resolved()?
        {
            return Err(LifecycleError::new(
                "generation manifest does not match its lifecycle plan",
            ));
        }
        if self
            .receipts
            .keys()
            .map(String::as_str)
            .ne(project.steps().map(|(id, _, _)| id))
        {
            return Err(LifecycleError::new(
                "generation manifest receipt set is incomplete or contains unknown nodes",
            ));
        }
        for (id, kind, step) in project.steps() {
            let receipt = &self.receipts[id];
            receipt.validate_against(id, kind, step)?;
            if !receipt.ready {
                return Err(LifecycleError::new(format!(
                    "generation node `{id}` is not ready"
                )));
            }
            for (dependency, observed_receipt) in &receipt.dependency_receipts {
                let expected_receipt = &self.receipts[dependency].receipt_id;
                if observed_receipt != expected_receipt {
                    return Err(LifecycleError::new(format!(
                        "generation node `{id}` has stale dependency receipt `{dependency}`"
                    )));
                }
            }
        }
        if self.generation_id != self.expected_id()? {
            return Err(LifecycleError::new(
                "generation identity is stale relative to its receipts",
            ));
        }
        Ok(())
    }

    pub fn canonical_bytes(
        &self,
        project: &LifecycleProjectPlan,
    ) -> Result<Vec<u8>, LifecycleError> {
        self.validate_against(project)?;
        serde_json::to_vec(self).map_err(|error| LifecycleError::new(error.to_string()))
    }

    fn expected_id(&self) -> Result<String, LifecycleError> {
        #[derive(Serialize)]
        struct IdentityView<'a> {
            schema_version: u32,
            application: &'a str,
            lifecycle_graph_id: &'a str,
            source_identity: &'a str,
            receipts: &'a BTreeMap<String, ArtifactNodeReceipt>,
        }
        let bytes = serde_json::to_vec(&IdentityView {
            schema_version: self.schema_version,
            application: &self.application,
            lifecycle_graph_id: &self.lifecycle_graph_id,
            source_identity: &self.source_identity,
            receipts: &self.receipts,
        })
        .map_err(|error| LifecycleError::new(error.to_string()))?;
        Ok(digest_bytes(&bytes))
    }
}

fn validate_identity_map(
    identities: &BTreeMap<String, String>,
    label: &str,
) -> Result<(), LifecycleError> {
    for (name, identity) in identities {
        validate_stable_value(name, &format!("{label} name"))?;
        validate_content_identity(identity, &format!("{label} identity"))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::super::plan::test_plan;
    use super::*;

    fn receipt(
        project: &LifecycleProjectPlan,
        node_id: &str,
        dependencies: BTreeMap<String, String>,
        ready: bool,
    ) -> ArtifactNodeReceipt {
        let (id, kind, step) = project.steps().find(|(id, _, _)| *id == node_id).unwrap();
        let mut receipt = ArtifactNodeReceipt::new(
            id,
            kind,
            step,
            BTreeMap::new(),
            dependencies,
            step.outputs
                .iter()
                .map(|output| (output.clone(), digest_bytes(b"output")))
                .collect(),
        )
        .unwrap();
        receipt.ready = ready;
        receipt.receipt_id = receipt.expected_id().unwrap();
        receipt
    }

    fn generation<const N: usize>(
        project: &LifecycleProjectPlan,
        receipts: [ArtifactNodeReceipt; N],
    ) -> Result<GenerationManifest, LifecycleError> {
        GenerationManifest::new(
            project,
            receipts
                .into_iter()
                .map(|receipt| (receipt.node_id.clone(), receipt))
                .collect(),
        )
    }

    #[test]
    fn generation_is_byte_deterministic_and_links_exact_receipts() {
        let project = test_plan();
        let application = receipt(&project, "application", BTreeMap::new(), true);
        let plan = receipt(
            &project,
            "clients",
            [("application".into(), application.receipt_id.clone())]
                .into_iter()
                .collect(),
            true,
        );
        let first = generation(&project, [plan.clone(), application.clone()]).unwrap();
        let second = generation(&project, [application, plan]).unwrap();
        assert_eq!(first.generation_id, second.generation_id);
        assert_eq!(
            first.canonical_bytes(&project).unwrap(),
            second.canonical_bytes(&project).unwrap()
        );
    }

    #[test]
    fn incomplete_unready_and_stale_dependency_receipts_fail_closed() {
        let project = test_plan();
        let application = receipt(&project, "application", BTreeMap::new(), true);
        assert!(generation(&project, [application.clone()])
            .unwrap_err()
            .message()
            .contains("incomplete"));

        let unready = receipt(&project, "application", BTreeMap::new(), false);
        let plan = receipt(
            &project,
            "clients",
            [("application".into(), unready.receipt_id.clone())]
                .into_iter()
                .collect(),
            true,
        );
        assert!(generation(&project, [unready, plan])
            .unwrap_err()
            .message()
            .contains("not ready"));

        let stale_plan = receipt(
            &project,
            "clients",
            [("application".into(), digest_bytes(b"stale"))]
                .into_iter()
                .collect(),
            true,
        );
        assert!(generation(&project, [application, stale_plan])
            .unwrap_err()
            .message()
            .contains("stale dependency"));
    }
}
