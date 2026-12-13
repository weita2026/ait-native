use crate::foundation::request_json::validate_control_json;
use crate::foundation::server_content_binary_db::server_snapshot_hash48_from_id;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

pub const PACKAGE_CONTENT_TYPE: &str = "application/vnd.ait.workflow-package.v1+zstd";
pub const PACKAGE_MANIFEST_CONTRACT: &str = "workflow-package/v1";
pub const PACKAGE_V2_CONTENT_TYPE: &str = "application/vnd.ait.workflow-package.v2+zstd";
pub const PACKAGE_V2_MANIFEST_CONTRACT: &str = "workflow-package/v2";
pub const PACKAGE_V2_RUNNER_CONTRACT: &str = "ait.runner.workflow-package.v2";
pub const PACKAGE_FINISH_CONTRACT: &str = "task-land-package-guarded/v1";
pub const PACKAGE_EVIDENCE_CONTRACT: &str = "workflow-package-evidence/v1";
pub const PACKAGE_ABANDON_CONTRACT: &str = "workflow-package-abandon/v1";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PackageFormat {
    V1,
    V2,
}

impl PackageFormat {
    pub fn from_manifest_contract(contract: &str) -> Result<Self, String> {
        match contract {
            PACKAGE_MANIFEST_CONTRACT => Ok(Self::V1),
            PACKAGE_V2_MANIFEST_CONTRACT => Ok(Self::V2),
            _ => Err("Unsupported workflow package manifest contract".into()),
        }
    }

    pub fn from_media_type(media_type: &str) -> Option<Self> {
        match media_type {
            PACKAGE_CONTENT_TYPE => Some(Self::V1),
            PACKAGE_V2_CONTENT_TYPE => Some(Self::V2),
            _ => None,
        }
    }

    pub fn media_type(self) -> &'static str {
        match self {
            Self::V1 => PACKAGE_CONTENT_TYPE,
            Self::V2 => PACKAGE_V2_CONTENT_TYPE,
        }
    }

    pub fn source_kind(self) -> &'static str {
        match self {
            Self::V1 => "workflow_package",
            Self::V2 => "workflow_package_v2",
        }
    }

    pub fn supported_by_runner(self, contracts: &[String]) -> bool {
        self == Self::V1
            || contracts
                .iter()
                .any(|value| value == PACKAGE_V2_RUNNER_CONTRACT)
    }
}

/// Request-only target seal. Existing response identities remain unchanged.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BranchTargetPin {
    pub target_branch: String,
    pub branch_index: u32,
}

impl BranchTargetPin {
    pub fn from_expected_identity(value: &Value) -> Result<Option<Self>, String> {
        let object = value
            .as_object()
            .ok_or("expected_identity must be an object")?;
        match (object.get("target_line"), object.get("target_line_id")) {
            (None, None) => Ok(None),
            (Some(Value::String(name)), Some(Value::String(id)))
                if !name.is_empty() && name.trim() == name =>
            {
                let branch_index =
                    crate::foundation::server_content_binary_db::server_line_index_from_id(id)
                        .map_err(|error| error.to_string())?;
                Ok(Some(Self {
                    target_branch: name.clone(),
                    branch_index,
                }))
            }
            _ => Err(
                "Guarded target requires paired target_line and native target_line_id strings"
                    .into(),
            ),
        }
    }

    pub fn from_request(value: &Value) -> Result<Option<Self>, String> {
        Self::from_expected_identity(
            value
                .get("expected_identity")
                .ok_or("Missing expected_identity")?,
        )
    }

    pub fn require(&self, target_branch: &str, branch_index: u32) -> Result<(), String> {
        if self.target_branch != target_branch || self.branch_index != branch_index {
            return Err(
                "EXPECTED_TARGET_MISMATCH: original target Branch name or identity differs".into(),
            );
        }
        Ok(())
    }
}

fn package_request_with_original_identity(value: &Value) -> Result<Value, String> {
    validate_control_json(value)?;
    BranchTargetPin::from_request(value)?;
    let mut request = value.clone();
    let identity = request
        .get_mut("expected_identity")
        .and_then(Value::as_object_mut)
        .ok_or("expected_identity must be an object")?;
    identity.remove("target_line");
    identity.remove("target_line_id");
    // The original strict decoder still rejects foreign/extra candidate fields.
    PackageExpectedIdentity::parse(&Value::Object(identity.clone()))?;
    Ok(request)
}

#[derive(Clone, Debug, Deserialize, Serialize, Eq, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct PackageExpectedIdentity {
    pub repository_index: u32,
    pub package_hash: String,
    pub worker_job_index: u32,
    #[serde(rename = "base_snapshot_id")]
    pub base_commit_id: String,
    #[serde(rename = "revision_snapshot_id")]
    pub revision_commit_id: String,
}

impl PackageExpectedIdentity {
    pub fn parse(value: &Value) -> Result<Self, String> {
        validate_control_json(value)?;
        let identity: Self = serde_json::from_value(value.clone())
            .map_err(|error| format!("Invalid package expected_identity: {error}"))?;
        identity.validate()?;
        Ok(identity)
    }

    pub fn validate(&self) -> Result<(), String> {
        self.hash_bytes()?;
        for commit in [&self.base_commit_id, &self.revision_commit_id] {
            server_snapshot_hash48_from_id(commit).map_err(|error| error.to_string())?;
        }
        Ok(())
    }

    pub fn hash_bytes(&self) -> Result<[u8; 32], String> {
        parse_package_hash(&self.package_hash)
    }

    pub fn idempotency_key(&self) -> String {
        format!(
            "workflow-package:{}:{}",
            self.package_hash, self.worker_job_index
        )
    }
}

pub fn parse_package_hash(text: &str) -> Result<[u8; 32], String> {
    if text.len() != 64
        || !text
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
    {
        return Err("package_hash must be 64 lowercase SHA-256 hex characters".to_string());
    }
    let mut digest = [0; 32];
    for (index, byte) in digest.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&text[2 * index..2 * index + 2], 16)
            .map_err(|error| format!("Invalid package hash: {error}"))?;
    }
    Ok(digest)
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PackageFinishRequest {
    pub contract: String,
    pub idempotency_key: String,
    pub actor_key_index: u32,
    #[serde(rename = "target_line")]
    pub target_branch: String,
    pub mode: String,
    pub expected_identity: PackageExpectedIdentity,
}

impl PackageFinishRequest {
    pub fn parse(value: &Value) -> Result<Self, String> {
        let request: Self = serde_json::from_value(package_request_with_original_identity(value)?)
            .map_err(|error| format!("Invalid package finish request: {error}"))?;
        if let Some(pin) = BranchTargetPin::from_request(value)? {
            if pin.target_branch != request.target_branch {
                return Err("EXPECTED_TARGET_MISMATCH: finish target differs from its seal".into());
            }
        }
        request.expected_identity.validate()?;
        if request.contract != PACKAGE_FINISH_CONTRACT
            || request.idempotency_key != request.expected_identity.idempotency_key()
            || request.target_branch.trim().is_empty()
            || !matches!(request.mode.as_str(), "direct" | "merge" | "ff-only")
        {
            return Err(
                "Package finish contract, idempotency key, target or mode differs".to_string(),
            );
        }
        Ok(request)
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, Eq, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum PackageEvidenceOperation {
    Review,
    Attestation,
}

#[derive(Clone, Debug, Deserialize, Serialize, Eq, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct PackageAbandonRequest {
    pub contract: String,
    pub actor_key_index: u32,
    pub expected_identity: PackageExpectedIdentity,
    pub idempotency_key: String,
    #[serde(skip)]
    pub(crate) target_pin: Option<BranchTargetPin>,
}
impl PackageAbandonRequest {
    pub fn parse(value: &Value) -> Result<Self, String> {
        let mut request: Self =
            serde_json::from_value(package_request_with_original_identity(value)?)
                .map_err(|error| format!("Invalid package abandonment request: {error}"))?;
        request.target_pin = BranchTargetPin::from_request(value)?;
        request.expected_identity.validate()?;
        if request.contract != PACKAGE_ABANDON_CONTRACT
            || request.idempotency_key
                != format!(
                    "workflow-package-abandon:{}:{}",
                    request.expected_identity.package_hash,
                    request.expected_identity.worker_job_index
                )
        {
            return Err("Package abandonment contract or idempotency key differs".into());
        }
        Ok(request)
    }
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct PackageEvidenceRequest {
    pub contract: String,
    pub operation: PackageEvidenceOperation,
    pub idempotency_key: String,
    pub actor_key_index: u32,
    pub expected_identity: PackageExpectedIdentity,
    pub payload: Map<String, Value>,
}

impl PackageEvidenceRequest {
    pub fn parse(value: &Value) -> Result<Self, String> {
        let request: Self = serde_json::from_value(package_request_with_original_identity(value)?)
            .map_err(|error| format!("Invalid package evidence request: {error}"))?;
        request.expected_identity.validate()?;
        if request.contract != PACKAGE_EVIDENCE_CONTRACT
            || request.idempotency_key.trim().is_empty()
        {
            return Err(
                "Package evidence requires its contract and a stable nonempty idempotency key"
                    .to_string(),
            );
        }
        if request.payload.keys().any(|key| {
            key == "patchset_id"
                || key == "patchset_ci"
                || key.ends_with("_at")
                || key.ends_with("_at_s")
                || matches!(key.as_str(), "date" | "timestamp" | "timestamps")
        }) {
            return Err(
                "Package evidence cannot supply formal identity, CI result or event timestamps"
                    .to_string(),
            );
        }
        if request.operation == PackageEvidenceOperation::Review {
            const FIELDS: &[&str] = &["reviewer", "action", "reviewer_kind", "comment", "blocking"];
            if request
                .payload
                .keys()
                .any(|key| !FIELDS.contains(&key.as_str()))
            {
                return Err("Package review contains an undeclared field".to_string());
            }
            for field in ["reviewer", "action"] {
                if request
                    .payload
                    .get(field)
                    .and_then(Value::as_str)
                    .is_none_or(|value| value.trim().is_empty())
                {
                    return Err(format!("Package review requires {field}"));
                }
            }
        }
        if request
            .payload
            .get("detail")
            .and_then(Value::as_object)
            .is_some_and(|detail| detail.contains_key("patchset_ci"))
        {
            return Err("Package attestation cannot embed patchset_ci".to_string());
        }
        Ok(request)
    }
}

#[cfg(test)]
#[path = "workflow_package_contract/tests.rs"]
mod tests;
