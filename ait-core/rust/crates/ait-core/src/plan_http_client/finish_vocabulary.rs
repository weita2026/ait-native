//! Task Finish selects its own capability; versioned package exchanges stay opaque.
use super::vcs_vocabulary::{self as vcs, Vocabulary};
use super::{PlanHttpClientError, PlanHttpClientResult, PlanHttpRequestSpec};
use crate::commit_identity::{native_commit_id, public_commit_id};
use crate::finish_json::FinishReadModel;
use crate::json_support::{JsonMap, JsonValue as Value};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct PeerVocabulary {
    pub vcs: Vocabulary,
    pub finish: Vocabulary,
}

impl PeerVocabulary {
    pub fn from_handshake(value: &Value) -> PlanHttpClientResult<Self> {
        Ok(Self {
            vcs: vcs::from_handshake(value)?,
            finish: vcs::capability(value, "task_finish_vocabulary_v1", "Task Finish")?,
        })
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Surface {
    Task,
    Receipt,
    Apply,
    PackageApply,
}

pub(super) fn surface(spec: &PlanHttpRequestSpec) -> Option<Surface> {
    let tail = spec
        .path
        .strip_prefix("/v1/native/repository-authorities/")?;
    let mut parts = tail.split('/');
    parts.next()?;
    match parts.next()? {
        "tasks" | "task-start" => Some(Surface::Task),
        "lands" | "finishes"
            if spec.method == "GET" && parts.next().is_some() && parts.next().is_none() =>
        {
            Some(Surface::Receipt)
        }
        "task-land" | "task-finish" if spec.method == "POST" && parts.next().is_none() => Some(
            if spec
                .body
                .as_ref()
                .and_then(|body| body["contract"].as_str())
                == Some("task-land-package-guarded/v1")
            {
                Surface::PackageApply
            } else {
                Surface::Apply
            },
        ),
        _ => None,
    }
}

/// The same ordinary route families mounted by the native Server. Package
/// exchanges are excluded by their exact contract at the transport boundary.
pub(super) fn read_model(spec: &PlanHttpRequestSpec) -> Option<FinishReadModel> {
    let tail = spec
        .path
        .strip_prefix("/v1/native/repository-authorities/")?;
    let (_, tail) = tail.split_once('/')?;
    let parts = tail.split('/').collect::<Vec<_>>();
    match (spec.method.as_str(), parts.as_slice()) {
        ("GET", ["tasks"]) => Some(FinishReadModel::Tasks),
        ("GET" | "POST", ["tasks", task]) if !task.is_empty() => Some(FinishReadModel::Task),
        ("POST", ["tasks" | "task-start"]) => Some(FinishReadModel::Task),
        ("GET", ["changes"]) => Some(FinishReadModel::Changes),
        ("GET" | "POST", ["changes", change]) if !change.is_empty() => {
            Some(FinishReadModel::Change)
        }
        ("POST", ["changes"]) => Some(FinishReadModel::Change),
        ("GET", ["read", "tasks", task, "audit"]) if !task.is_empty() => {
            Some(FinishReadModel::Audit)
        }
        ("GET", ["read", "task-queue"]) => Some(FinishReadModel::Queue),
        ("GET", ["read", "queue-summary"]) => Some(FinishReadModel::QueueSummary),
        ("GET", ["read", "reviewer-inbox"]) => Some(FinishReadModel::Inbox),
        ("GET", ["lands" | "finishes", receipt]) if !receipt.is_empty() => {
            Some(FinishReadModel::Receipt)
        }
        ("POST", ["task-land" | "task-finish"]) => Some(FinishReadModel::Atomic),
        _ => None,
    }
}

pub(super) fn adapt_route(
    mut spec: PlanHttpRequestSpec,
    shape: Option<Surface>,
    vocabulary: Vocabulary,
) -> PlanHttpClientResult<PlanHttpRequestSpec> {
    let canonical = vocabulary == Vocabulary::Canonical;
    if let Some(operation) = spec.path.split('/').nth(5) {
        let next = match shape {
            Some(Surface::Receipt) => Some(if canonical { "finishes" } else { "lands" }),
            Some(Surface::Apply | Surface::PackageApply) => Some(if canonical {
                "task-finish"
            } else {
                "task-land"
            }),
            _ => None,
        };
        if let Some(next) = next {
            let mut parts = spec.path.split('/').map(str::to_string).collect::<Vec<_>>();
            debug_assert_eq!(parts[5], operation);
            parts[5] = next.into();
            spec.path = parts.join("/");
            vcs::rebuild_url(&mut spec)?;
        }
    }
    Ok(spec)
}

pub(super) fn dedicated(shape: Option<Surface>, vocabulary: Vocabulary) -> bool {
    vocabulary == Vocabulary::Canonical && matches!(shape, Some(Surface::Apply | Surface::Receipt))
}

/// Only declared Finish aliases are rewritten. Expected identities, source
/// mappings, user metadata and versioned Worker data retain their contracts.
pub(super) fn translate(
    value: Value,
    canonical_keys: bool,
    public_ids: bool,
    strict_canonical_reply: bool,
) -> PlanHttpClientResult<Value> {
    if vcs::frozen(&value) {
        return Ok(value);
    }
    match value {
        Value::Array(values) => values
            .into_iter()
            .map(|value| translate(value, canonical_keys, public_ids, strict_canonical_reply))
            .collect(),
        Value::Object(values) => {
            let mut result = JsonMap::new();
            for (key, mut value) in values {
                if vcs::opaque(&key) {
                    result.insert(key, value);
                    continue;
                }
                let pair = KEYS.iter().find(|(old, new)| *old == key || *new == key);
                if strict_canonical_reply && pair.is_some_and(|(old, _)| *old == key) {
                    return Err(PlanHttpClientError::Invalid(format!(
                        "Legacy Finish field {key:?} in canonical Server response"
                    )));
                }
                let current = pair.map(|(_, new)| *new).unwrap_or(&key);
                let next = pair
                    .map(|(old, new)| if canonical_keys { *new } else { *old })
                    .unwrap_or(&key)
                    .to_string();
                if matches!(current, "result_commit_id" | "pre_finish_target_commit_id") {
                    if !value.is_null() && !value.is_string() {
                        return Err(PlanHttpClientError::Invalid(format!(
                            "Finish field {key:?} must be a nullable commit ID"
                        )));
                    }
                    if let Some(id) = value.as_str() {
                        let native = native_commit_id(id).map_err(PlanHttpClientError::Invalid)?;
                        value = Value::String(if public_ids {
                            public_commit_id(&native).into_owned()
                        } else {
                            native
                        });
                    }
                } else if key == "execution_status" {
                    value = match (value.as_str(), canonical_keys) {
                        (Some("already_landed"), true) => Value::String("already_finished".into()),
                        (Some("already_finished"), false) => Value::String("already_landed".into()),
                        _ => value,
                    };
                }
                let value = translate(value, canonical_keys, public_ids, strict_canonical_reply)?;
                if result.insert(next.clone(), value).is_some() {
                    return Err(PlanHttpClientError::Invalid(format!(
                        "Conflicting Finish fields resolve to {next:?}"
                    )));
                }
            }
            Ok(Value::Object(result))
        }
        value => Ok(value),
    }
}

const KEYS: &[(&str, &str)] = &[
    ("land", "finish"),
    ("lands", "finishes"),
    ("successful_land", "successful_finish"),
    ("landed_snapshot_id", "result_commit_id"),
    ("pre_land_target_snapshot_id", "pre_finish_target_commit_id"),
    ("already_landed", "already_finished"),
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::json_support::json;

    #[test]
    fn receipt_aliases_preserve_result_previous_head_and_opaque_identity() {
        let legacy = json!({"successful_land":{"landed_snapshot_id":"SNP-000000000002", "pre_land_target_snapshot_id":null},
            "land":{"landed_snapshot_id":"SNP-000000000002"},
            "expected_identity":{"revision_snapshot_id":"SNP-000000000003"},
            "metadata":{"successful_land":"user bytes"}, "result_json":"{\"land\":1}"});
        let canonical = translate(legacy.clone(), true, true, false).unwrap();
        assert_eq!(
            canonical["successful_finish"]["result_commit_id"],
            "CMT-000000000002"
        );
        assert!(canonical["successful_finish"]["pre_finish_target_commit_id"].is_null());
        assert_eq!(canonical["finish"]["result_commit_id"], "CMT-000000000002");
        assert_eq!(canonical["expected_identity"], legacy["expected_identity"]);
        assert_eq!(canonical["metadata"], legacy["metadata"]);
        assert_eq!(canonical["result_json"], legacy["result_json"]);
        assert_eq!(translate(canonical, false, false, true).unwrap(), legacy);
        assert!(translate(json!({"successful_land":null}), false, false, true).is_err());
        assert!(translate(json!({"result_commit_id":7}), true, true, false).is_err());
        assert!(translate(json!({"land":null, "finish":null}), true, true, false).is_err());
    }
}
