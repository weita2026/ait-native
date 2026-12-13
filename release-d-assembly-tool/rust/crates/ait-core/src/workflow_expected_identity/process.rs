use super::*;

/// The remote authority's original target pair. This disposable process seal
/// is separate from the native four/five-field HTTP response identities.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorkflowTargetIdentity {
    pub target_line: String,
    pub target_line_id: String,
}

impl WorkflowTargetIdentity {
    pub fn from_native_index(target_line: String, line_index: u32) -> Result<Self, String> {
        let ordinal = line_index
            .checked_add(1)
            .ok_or("Native Line index exceeds stable Line ID bounds")?;
        let target = Self {
            target_line,
            target_line_id: format!("LNE-{ordinal:08X}"),
        };
        target.validate()?;
        Ok(target)
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.target_line.is_empty() || self.target_line.trim() != self.target_line {
            return Err("Expected target_line must be exact nonempty text".into());
        }
        let index = self
            .target_line_id
            .strip_prefix("LNE-")
            .filter(|digits| digits.len() == 8)
            .and_then(|digits| u32::from_str_radix(digits, 16).ok())
            .filter(|index| *index != 0);
        if index.is_none_or(|index| self.target_line_id != format!("LNE-{index:08X}")) {
            return Err("Expected target_line_id must use stable native Line ID syntax".into());
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorkflowProcessPatchsetExpectedIdentity {
    pub repository_index: u32,
    pub patchset_id: String,
    pub base_snapshot_id: String,
    pub revision_snapshot_id: String,
    pub target_line: String,
    pub target_line_id: String,
}

impl WorkflowProcessPatchsetExpectedIdentity {
    pub fn bind(
        native: WorkflowExpectedIdentity,
        target: WorkflowTargetIdentity,
    ) -> Result<Self, String> {
        native.validate()?;
        target.validate()?;
        Ok(Self {
            repository_index: native.repository_index,
            patchset_id: native.patchset_id,
            base_snapshot_id: native.base_snapshot_id,
            revision_snapshot_id: native.revision_snapshot_id,
            target_line: target.target_line,
            target_line_id: target.target_line_id,
        })
    }

    pub fn native_identity(&self) -> WorkflowExpectedIdentity {
        WorkflowExpectedIdentity {
            repository_index: self.repository_index,
            patchset_id: self.patchset_id.clone(),
            base_snapshot_id: self.base_snapshot_id.clone(),
            revision_snapshot_id: self.revision_snapshot_id.clone(),
        }
    }

    pub fn target_identity(&self) -> WorkflowTargetIdentity {
        WorkflowTargetIdentity {
            target_line: self.target_line.clone(),
            target_line_id: self.target_line_id.clone(),
        }
    }

    pub fn validate(&self) -> Result<(), String> {
        self.native_identity().validate()?;
        self.target_identity().validate()
    }

    /// Direct formal Task admission is main-only. This projection cannot
    /// authorize the separate Local-Task/package branch route.
    pub fn main_only_native_identity(&self) -> Result<WorkflowExpectedIdentity, String> {
        self.validate()?;
        if self.target_line != "main" {
            return Err("TARGET_IDENTITY_REQUIRED: direct formal Task workflow is main-only; use the Local Task/package route for a non-main target".into());
        }
        Ok(self.native_identity())
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorkflowProcessPackageExpectedIdentity {
    pub repository_index: u32,
    pub package_hash: String,
    pub worker_job_index: u32,
    pub base_snapshot_id: String,
    pub revision_snapshot_id: String,
    pub target_line: String,
    pub target_line_id: String,
}

impl WorkflowProcessPackageExpectedIdentity {
    pub fn bind(
        native: PackageWorkflowExpectedIdentity,
        target: WorkflowTargetIdentity,
    ) -> Result<Self, String> {
        native.validate()?;
        target.validate()?;
        Ok(Self {
            repository_index: native.repository_index,
            package_hash: native.package_hash,
            worker_job_index: native.worker_job_index,
            base_snapshot_id: native.base_snapshot_id,
            revision_snapshot_id: native.revision_snapshot_id,
            target_line: target.target_line,
            target_line_id: target.target_line_id,
        })
    }

    pub fn native_identity(&self) -> PackageWorkflowExpectedIdentity {
        PackageWorkflowExpectedIdentity {
            repository_index: self.repository_index,
            package_hash: self.package_hash.clone(),
            worker_job_index: self.worker_job_index,
            base_snapshot_id: self.base_snapshot_id.clone(),
            revision_snapshot_id: self.revision_snapshot_id.clone(),
        }
    }

    pub fn target_identity(&self) -> WorkflowTargetIdentity {
        WorkflowTargetIdentity {
            target_line: self.target_line.clone(),
            target_line_id: self.target_line_id.clone(),
        }
    }

    pub fn validate(&self) -> Result<(), String> {
        self.native_identity().validate()?;
        self.target_identity().validate()
    }
}

/// Strict process input accepts the original legacy identities and the two
/// complete target-bound forms. No partial target pair or mixed shape can
/// downgrade to a legacy input, including while parsing duplicate JSON keys.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum WorkflowProcessExpectedIdentityInput {
    PackageBound(WorkflowProcessPackageExpectedIdentity),
    PatchsetBound(WorkflowProcessPatchsetExpectedIdentity),
    Package(PackageWorkflowExpectedIdentity),
    Patchset(WorkflowExpectedIdentity),
}

impl WorkflowProcessExpectedIdentityInput {
    pub fn from_value(value: &Value) -> Result<Self, String> {
        let identity: Self = serde_json::from_value(value.clone())
            .map_err(|error| format!("Invalid expected process identity: {error}"))?;
        identity.validate()?;
        Ok(identity)
    }

    pub fn from_slice(bytes: &[u8]) -> Result<Self, String> {
        let identity: Self = serde_json::from_slice(bytes)
            .map_err(|error| format!("Invalid expected process identity JSON: {error}"))?;
        identity.validate()?;
        Ok(identity)
    }

    pub fn validate(&self) -> Result<(), String> {
        match self {
            Self::PackageBound(identity) => identity.validate(),
            Self::PatchsetBound(identity) => identity.validate(),
            Self::Package(identity) => identity.validate(),
            Self::Patchset(identity) => identity.validate(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn native_target_index_keeps_zero_and_rejects_plus_one_overflow() {
        assert_eq!(
            WorkflowTargetIdentity::from_native_index("main".into(), 0)
                .unwrap()
                .target_line_id,
            "LNE-00000001"
        );
        assert_eq!(
            WorkflowTargetIdentity::from_native_index("A".into(), u32::MAX - 1)
                .unwrap()
                .target_line_id,
            "LNE-FFFFFFFF"
        );
        assert!(WorkflowTargetIdentity::from_native_index("main".into(), u32::MAX).is_err());
    }

    fn package() -> Value {
        json!({"repository_index":0,"package_hash":"ab".repeat(32),"worker_job_index":0,
            "base_snapshot_id":"SNP-000000000001","revision_snapshot_id":"SNP-000000000002",
            "target_line":"A","target_line_id":"LNE-00000001"})
    }

    #[test]
    fn process_seal_keeps_legacy_and_bound_shapes_disjoint_with_exact_zero_indexes() {
        let package = package();
        let mut patchset = package.clone();
        patchset.as_object_mut().unwrap().remove("package_hash");
        patchset.as_object_mut().unwrap().remove("worker_job_index");
        patchset["patchset_id"] = json!("RT-1/P-01");
        assert!(
            matches!(WorkflowProcessExpectedIdentityInput::from_value(&package).unwrap(),
            WorkflowProcessExpectedIdentityInput::PackageBound(identity) if identity.worker_job_index == 0 && identity.repository_index == 0)
        );
        assert!(matches!(
            WorkflowProcessExpectedIdentityInput::from_value(&patchset).unwrap(),
            WorkflowProcessExpectedIdentityInput::PatchsetBound(_)
        ));
        assert!(PackageWorkflowExpectedIdentity::from_value(&package).is_err());
        assert!(WorkflowExpectedIdentity::from_value(&patchset).is_err());
        for mut legacy in [package, patchset] {
            legacy.as_object_mut().unwrap().remove("target_line");
            legacy.as_object_mut().unwrap().remove("target_line_id");
            assert!(matches!(
                WorkflowProcessExpectedIdentityInput::from_value(&legacy).unwrap(),
                WorkflowProcessExpectedIdentityInput::Package(_)
                    | WorkflowProcessExpectedIdentityInput::Patchset(_)
            ));
        }
    }

    #[test]
    fn process_seal_rejects_partial_null_mixed_unknown_and_duplicate_target_pins() {
        let valid = package();
        for (field, replacement) in [
            ("target_line", json!(null)),
            ("target_line", json!(" A")),
            ("target_line_id", json!(null)),
            ("target_line_id", json!("LNE-00000000")),
            ("target_line_id", json!("LNE-0000000a")),
            ("target_line_id", json!("LNE-000000001")),
            ("patchset_id", json!("RT-1/P-01")),
            ("unknown", json!(true)),
        ] {
            let mut malformed = valid.clone();
            malformed[field] = replacement;
            assert!(
                WorkflowProcessExpectedIdentityInput::from_value(&malformed).is_err(),
                "{field}"
            );
        }
        for field in ["target_line", "target_line_id"] {
            let mut partial = valid.clone();
            partial.as_object_mut().unwrap().remove(field);
            assert!(WorkflowProcessExpectedIdentityInput::from_value(&partial).is_err());
            let mut duplicate = serde_json::to_string(&valid).unwrap();
            duplicate.pop();
            duplicate.push_str(&format!(",\"{field}\":{}}}", valid[field]));
            assert!(
                WorkflowProcessExpectedIdentityInput::from_slice(duplicate.as_bytes()).is_err()
            );
        }
    }

    #[test]
    fn process_seal_formal_projection_refuses_non_main_without_extending_http_identity() {
        let native = WorkflowExpectedIdentity {
            repository_index: 0,
            patchset_id: "RT-1/P-01".into(),
            base_snapshot_id: "SNP-000000000001".into(),
            revision_snapshot_id: "SNP-000000000002".into(),
        };
        let mut bound = WorkflowProcessPatchsetExpectedIdentity::bind(
            native.clone(),
            WorkflowTargetIdentity {
                target_line: "A".into(),
                target_line_id: "LNE-00000001".into(),
            },
        )
        .unwrap();
        assert!(bound.main_only_native_identity().is_err());
        bound.target_line = "main".into();
        assert_eq!(bound.main_only_native_identity().unwrap(), native);
        assert_eq!(
            serde_json::to_value(bound.main_only_native_identity().unwrap())
                .unwrap()
                .as_object()
                .unwrap()
                .len(),
            4
        );
    }
}
