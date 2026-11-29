//! Public CLI pin names adapt to the unchanged native guarded wire identity.
use ait_core::json_support::JsonCodec;
use ait_core::workflow_expected_identity::{
    PackageWorkflowExpectedIdentity, WorkflowExpectedIdentity,
    WorkflowProcessExpectedIdentityInput, WorkflowProcessPackageExpectedIdentity,
    WorkflowProcessPatchsetExpectedIdentity,
};
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PackagePin {
    repository_index: u32,
    package_hash: String,
    worker_job_index: u32,
    base_commit_id: String,
    revision_commit_id: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PatchsetPin {
    repository_index: u32,
    patchset_id: String,
    base_commit_id: String,
    revision_commit_id: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct BoundPackagePin {
    repository_index: u32,
    package_hash: String,
    worker_job_index: u32,
    base_commit_id: String,
    revision_commit_id: String,
    target_branch: String,
    target_branch_id: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct BoundPatchsetPin {
    repository_index: u32,
    patchset_id: String,
    base_commit_id: String,
    revision_commit_id: String,
    target_branch: String,
    target_branch_id: String,
}
#[derive(Deserialize)]
#[serde(untagged)]
enum PublicPin {
    BoundPackage(BoundPackagePin),
    BoundPatchset(BoundPatchsetPin),
    Package(PackagePin),
    Patchset(PatchsetPin),
}

pub fn read_process_identity(bytes: &[u8]) -> Result<WorkflowProcessExpectedIdentityInput, String> {
    use WorkflowProcessExpectedIdentityInput as Expected;
    let text = std::str::from_utf8(bytes)
        .map_err(|error| format!("Expected CLI identity must be UTF-8: {error}"))?;
    // Decode the complete historical shape without native ID validation first.
    // Both input spellings must become SNP before that validation runs.
    if let Ok(identity) = JsonCodec::parse_deserializable_with_error_prefix::<
        WorkflowProcessExpectedIdentityInput,
    >(text, "Invalid expected candidate identity JSON")
    {
        return normalize_identity(identity);
    }
    let public: PublicPin =
        JsonCodec::parse_deserializable_with_error_prefix(text, "Invalid public expected identity")
            .map_err(|error| error.to_string())?;
    let identity = match public {
        PublicPin::BoundPackage(pin) => {
            Expected::PackageBound(WorkflowProcessPackageExpectedIdentity {
                repository_index: pin.repository_index,
                package_hash: pin.package_hash,
                worker_job_index: pin.worker_job_index,
                base_snapshot_id: pin.base_commit_id,
                revision_snapshot_id: pin.revision_commit_id,
                target_line: pin.target_branch,
                target_line_id: pin.target_branch_id,
            })
        }
        PublicPin::BoundPatchset(pin) => {
            Expected::PatchsetBound(WorkflowProcessPatchsetExpectedIdentity {
                repository_index: pin.repository_index,
                patchset_id: pin.patchset_id,
                base_snapshot_id: pin.base_commit_id,
                revision_snapshot_id: pin.revision_commit_id,
                target_line: pin.target_branch,
                target_line_id: pin.target_branch_id,
            })
        }
        PublicPin::Package(pin) => Expected::Package(PackageWorkflowExpectedIdentity {
            repository_index: pin.repository_index,
            package_hash: pin.package_hash,
            worker_job_index: pin.worker_job_index,
            base_snapshot_id: pin.base_commit_id,
            revision_snapshot_id: pin.revision_commit_id,
        }),
        PublicPin::Patchset(pin) => Expected::Patchset(WorkflowExpectedIdentity {
            repository_index: pin.repository_index,
            patchset_id: pin.patchset_id,
            base_snapshot_id: pin.base_commit_id,
            revision_snapshot_id: pin.revision_commit_id,
        }),
    };
    normalize_identity(identity)
}

fn normalize_identity(
    mut identity: WorkflowProcessExpectedIdentityInput,
) -> Result<WorkflowProcessExpectedIdentityInput, String> {
    use WorkflowProcessExpectedIdentityInput as Expected;
    let (base, revision) = match &mut identity {
        Expected::Package(pin) => (&mut pin.base_snapshot_id, &mut pin.revision_snapshot_id),
        Expected::Patchset(pin) => (&mut pin.base_snapshot_id, &mut pin.revision_snapshot_id),
        Expected::PackageBound(pin) => (&mut pin.base_snapshot_id, &mut pin.revision_snapshot_id),
        Expected::PatchsetBound(pin) => (&mut pin.base_snapshot_id, &mut pin.revision_snapshot_id),
    };
    *base = crate::commit_identity::native_commit_id(base)?;
    *revision = crate::commit_identity::native_commit_id(revision)?;
    identity.validate()?;
    Ok(identity)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn complete_target_seal_is_distinct_from_the_native_package_pin() {
        let public = format!(
            r#"{{"repository_index":0,"package_hash":"{}","worker_job_index":0,"base_commit_id":"CMT-000000000001","revision_commit_id":"SNP-000000000002","target_branch":"snapshot line","target_branch_id":"LNE-00000001"}}"#,
            "ab".repeat(32)
        );
        let expected = read_process_identity(public.as_bytes()).unwrap();
        let WorkflowProcessExpectedIdentityInput::PackageBound(pin) = &expected else {
            panic!("target pair lost");
        };
        assert_eq!(pin.target_line, "snapshot line");
        assert_eq!(pin.target_line_id, "LNE-00000001");
        assert_eq!(pin.native_identity().base_snapshot_id, "SNP-000000000001");
        assert_eq!(
            read_process_identity(&serde_json::to_vec(&expected).unwrap()).unwrap(),
            expected
        );
        for malformed in [
            public.replace(",\"target_branch_id\":\"LNE-00000001\"", ""),
            public.replace("\"LNE-00000001\"", "null"),
            public.replace("target_branch_id", "target_line_id"),
            public.replace(
                "\"target_branch\":\"snapshot line\"",
                "\"target_branch\":\"snapshot line\",\"target_branch\":\"other\"",
            ),
        ] {
            assert!(read_process_identity(malformed.as_bytes()).is_err());
        }
    }

    #[test]
    fn public_pins_keep_native_zero_ids_and_reject_mixed_or_duplicate_fields() {
        let valid = format!(
            r#"{{"repository_index":0,"package_hash":"{}","worker_job_index":0,"base_commit_id":"SNP-000000000001","revision_commit_id":"SNP-000000000002"}}"#,
            "ab".repeat(32)
        );
        let WorkflowProcessExpectedIdentityInput::Package(pin) =
            read_process_identity(valid.as_bytes()).unwrap()
        else {
            panic!("package pin required");
        };
        assert_eq!(pin.repository_index, 0);
        assert_eq!(pin.worker_job_index, 0);
        assert_eq!(pin.base_snapshot_id, "SNP-000000000001");
        assert!(pin.to_value().get("base_commit_id").is_none());
        assert!(read_process_identity(
            valid
                .replace("\"base_commit_id\":", "\"base_snapshot_id\":")
                .as_bytes()
        )
        .is_err());
        let duplicate = valid.replace(
            "\"worker_job_index\":0",
            "\"worker_job_index\":0,\"worker_job_index\":1",
        );
        assert!(read_process_identity(duplicate.as_bytes()).is_err());
        let mixed = valid.replace(
            "\"worker_job_index\":0",
            "\"worker_job_index\":0,\"patchset_id\":\"RT-1/P-01\"",
        );
        assert!(read_process_identity(mixed.as_bytes()).is_err());
        let old = valid
            .replace("base_commit_id", "base_snapshot_id")
            .replace("revision_commit_id", "revision_snapshot_id");
        assert!(read_process_identity(old.as_bytes()).is_ok());
        let current = valid.replace("SNP-", "CMT-");
        let expected = read_process_identity(current.as_bytes()).unwrap();
        let legacy = read_process_identity(valid.as_bytes()).unwrap();
        assert_eq!(expected, legacy);
        assert_eq!(
            read_process_identity(old.replace("SNP-", "CMT-").as_bytes()).unwrap(),
            legacy
        );
        assert!(read_process_identity(
            old.replace(
                "\"worker_job_index\":0",
                "\"worker_job_index\":0,\"worker_job_index\":1",
            )
            .as_bytes()
        )
        .is_err());
    }
}
