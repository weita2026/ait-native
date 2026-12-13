//! One negotiated JSON boundary around retained native and package contracts.
use super::{PlanHttpClientError, PlanHttpClientResult, PlanHttpRequestSpec};
use crate::commit_identity::{native_commit_id, public_commit_id};
use crate::json_support::{JsonMap, JsonValue as Value};
use reqwest::Url;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Vocabulary {
    Legacy,
    Canonical,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Surface {
    Repository,
    Branch,
    Commit,
    Existence,
    Bulk,
    Workflow,
}

const AUTHORITY_ROOT: &str = "/v1/native/repository-authorities";

fn invalid(message: impl Into<String>) -> PlanHttpClientError {
    PlanHttpClientError::Invalid(message.into())
}

pub(super) fn from_handshake(value: &Value) -> PlanHttpClientResult<Vocabulary> {
    capability(value, "vcs_vocabulary_v1", "VCS")
}

pub(super) fn capability(
    value: &Value,
    name: &str,
    label: &str,
) -> PlanHttpClientResult<Vocabulary> {
    if value.get("ready").and_then(Value::as_bool) != Some(true)
        || value.get("authority_backend").and_then(Value::as_str) != Some("binary_v0")
        || value.get("repository_identity").and_then(Value::as_str) != Some("repository_index")
        || value.get("contract_version").and_then(Value::as_str)
            != Some("ait.agent_server_protocol.v2")
        || value
            .get("package_version")
            .and_then(Value::as_str)
            .is_none_or(|version| version.trim().is_empty())
    {
        return Err(invalid(format!(
            "{label} vocabulary requires a valid ready native Server handshake"
        )));
    }
    let Some(capabilities) = value.get("operational_capabilities") else {
        return Ok(Vocabulary::Legacy);
    };
    let capabilities = capabilities
        .as_object()
        .ok_or_else(|| invalid("Server operational_capabilities must be an object"))?;
    if capabilities.get("contract").is_some_and(|contract| {
        contract.as_str() != Some(crate::server_operational::SERVER_OPERATIONAL_CAPABILITY_CONTRACT)
    }) {
        return Err(invalid(
            "Server operational capability contract is malformed or unsupported",
        ));
    }
    match capabilities.get(name) {
        None | Some(Value::Bool(false)) => Ok(Vocabulary::Legacy),
        Some(Value::Bool(true))
            if capabilities.get("contract").and_then(Value::as_str)
                == Some(crate::server_operational::SERVER_OPERATIONAL_CAPABILITY_CONTRACT) =>
        {
            Ok(Vocabulary::Canonical)
        }
        Some(Value::Bool(true)) => Err(invalid(format!(
            "Canonical {label} vocabulary requires the supported operational capability contract"
        ))),
        _ => Err(invalid(format!(
            "Server {name} capability must be a boolean"
        ))),
    }
}

pub(super) fn surface(spec: &PlanHttpRequestSpec) -> Option<Surface> {
    if spec.method == "POST"
        && (spec.path.ends_with("/task-land") || spec.path.ends_with("/task-finish"))
        && spec
            .body
            .as_ref()
            .and_then(|body| body.get("contract"))
            .and_then(Value::as_str)
            == Some("task-land-package-guarded/v1")
    {
        return None;
    }
    let tail = spec.path.strip_prefix(AUTHORITY_ROOT)?;
    if tail.is_empty() || tail == "/" {
        return Some(Surface::Repository);
    }
    let mut segments = tail.strip_prefix('/')?.split('/');
    segments.next()?;
    let Some(operation) = segments.next() else {
        return Some(Surface::Repository);
    };
    match operation {
        "lines" | "branches" => (!spec.path.ends_with(":rename")
            && !spec.path.ends_with(":delete"))
        .then_some(Surface::Branch),
        "snapshots" | "commits" => Some(Surface::Commit),
        "snapshots:exists" | "commits:exists" => Some(Surface::Existence),
        "remote-sync" if segments.next() == Some("zstd-bulk") => match segments.next()? {
            "plan" | "commit" | "pull-manifests" | "import-manifests" => Some(Surface::Bulk),
            _ => None,
        },
        "tasks"
        | "task-start"
        | "changes"
        | "patchsets"
        | "attestations"
        | "reviews"
        | "lands"
        | "finishes"
        | "task-land"
        | "task-finish"
        | "history-promotion:prepare" => Some(Surface::Workflow),
        "read" if segments.next() != Some("plans") => Some(Surface::Workflow),
        _ => None,
    }
}

pub(super) fn opaque(key: &str) -> bool {
    matches!(
        key,
        "policy"
            | "metadata"
            | "permissions"
            | "authorization"
            | "capabilities"
            | "auth"
            | "land_requests"
            | "result_json"
            | "files"
            | "entries"
            | "artifacts"
            | "object_packs"
            | "tree_packs"
            | "blob_locators"
            | "tree_locators"
            | "expected_identity"
            | "runtime_request"
            | "sealed_selection"
            | "job"
            | "claimed_job"
            | "worker_job"
            | "latest_job"
            | "recent_jobs"
    )
}

pub(super) fn frozen(value: &Value) -> bool {
    value
        .get("contract")
        .and_then(Value::as_str)
        .is_some_and(|contract| {
            contract.starts_with("ait.runner.")
                || contract.starts_with("ait.server.worker-job.")
                || contract.starts_with("ait.workflow.package.")
        })
}

fn identity_field(canonical: &str) -> bool {
    canonical == "target_branch_head"
        || canonical == "commit_id"
        || canonical.ends_with("_commit_id")
        || canonical == "commit_ids"
        || canonical.ends_with("_commit_ids")
}

fn identity(value: Value, canonical: bool, plural: bool) -> PlanHttpClientResult<Value> {
    match value {
        Value::Null => Ok(Value::Null),
        Value::String(value) if !plural => {
            let native = native_commit_id(&value).map_err(invalid)?;
            Ok(Value::String(if canonical {
                public_commit_id(&native).into_owned()
            } else {
                native
            }))
        }
        Value::Array(values) if plural => values
            .into_iter()
            .map(|value| match value {
                Value::String(_) => identity(value, canonical, false),
                _ => Err(invalid("VCS commit ID arrays must contain strings")),
            })
            .collect(),
        _ => Err(invalid(
            "VCS commit identity has an invalid scalar or array type",
        )),
    }
}

pub(super) fn translate(
    value: Value,
    shape: Surface,
    canonical: bool,
    reply: bool,
) -> PlanHttpClientResult<Value> {
    if frozen(&value) {
        return Ok(value);
    }
    match value {
        Value::Array(values) => values
            .into_iter()
            .map(|value| translate(value, shape, canonical, reply))
            .collect(),
        Value::Object(values) => {
            let mut result = JsonMap::new();
            for (key, value) in values {
                if opaque(&key) {
                    result.insert(key, value);
                    continue;
                }
                let pair = KEYS
                    .iter()
                    .find(|(legacy, current)| *legacy == key || *current == key);
                if reply && pair.is_some_and(|(legacy, _)| *legacy == key) {
                    return Err(invalid(format!(
                        "Legacy VCS field {key:?} in canonical Server response"
                    )));
                }
                let current = pair.map(|(_, current)| *current).unwrap_or(&key);
                let next = pair
                    .map(|(legacy, current)| if canonical { *current } else { *legacy })
                    .unwrap_or(&key)
                    .to_string();
                let value = if identity_field(current)
                    || (shape == Surface::Existence && matches!(current, "present" | "missing"))
                {
                    if key.starts_with("expected_")
                        && value.as_str().is_some_and(|value| value.trim().is_empty())
                    {
                        return Err(invalid("Expected commit identity must not be empty"));
                    }
                    identity(
                        value,
                        canonical,
                        current.ends_with("commit_ids") || matches!(current, "present" | "missing"),
                    )?
                } else {
                    value
                };
                let value = translate(value, shape, canonical, reply)?;
                if result.insert(next.clone(), value).is_some() {
                    return Err(invalid(format!(
                        "Conflicting VCS fields resolve to {next:?}"
                    )));
                }
            }
            Ok(Value::Object(result))
        }
        value => Ok(value),
    }
}

pub(super) fn adapt_request(
    mut spec: PlanHttpRequestSpec,
    shape: Surface,
    vocabulary: Vocabulary,
) -> PlanHttpClientResult<PlanHttpRequestSpec> {
    let canonical = vocabulary == Vocabulary::Canonical;
    let mut parts = spec.path.split('/').map(str::to_string).collect::<Vec<_>>();
    let mut dedicated = false;
    if let Some(operation) = parts.get_mut(5) {
        let names = match shape {
            Surface::Branch => Some(("lines", "branches")),
            Surface::Commit => Some(("snapshots", "commits")),
            Surface::Existence => Some(("snapshots:exists", "commits:exists")),
            _ => None,
        };
        if let Some((legacy, current)) = names {
            *operation = if canonical { current } else { legacy }.to_string();
            dedicated = canonical;
        }
    }
    if shape == Surface::Commit {
        if let Some(id) = parts.get_mut(6) {
            let native = native_commit_id(id).map_err(invalid)?;
            *id = if canonical {
                public_commit_id(&native).into_owned()
            } else {
                native
            };
        }
    }
    if shape == Surface::Bulk
        && parts
            .get(7)
            .is_some_and(|value| value == "import-manifests")
    {
        if let Some(id) = parts.get_mut(8) {
            let native = native_commit_id(id).map_err(invalid)?;
            *id = if canonical {
                public_commit_id(&native).into_owned()
            } else {
                native
            };
        }
    }
    spec.path = parts.join("/");
    let mut query = Vec::new();
    let mut supplied_selector = false;
    for (key, value) in spec.query_pairs {
        if key == "vocabulary" {
            if supplied_selector || value != "canonical" || !canonical {
                return Err(invalid(
                    "Use one supported VCS vocabulary selector after a verified handshake",
                ));
            }
            supplied_selector = true;
            continue;
        }
        let pair = KEYS
            .iter()
            .find(|(legacy, current)| *legacy == key || *current == key);
        let current = pair.map(|(_, current)| *current).unwrap_or(&key);
        let value = if identity_field(current) {
            let native = native_commit_id(&value).map_err(invalid)?;
            if canonical {
                public_commit_id(&native).into_owned()
            } else {
                native
            }
        } else {
            value
        };
        let next = pair
            .map(|(legacy, current)| if canonical { *current } else { *legacy })
            .unwrap_or(&key)
            .to_string();
        if pair.is_some() && query.iter().any(|(existing, _)| existing == &next) {
            return Err(invalid(format!("Duplicate VCS query field {next:?}")));
        }
        query.push((next, value));
    }
    if canonical && !dedicated {
        query.push(("vocabulary".into(), "canonical".into()));
    }
    if let Some(body) = spec.body.take() {
        spec.body = Some(translate(body, shape, canonical, false)?);
    }
    spec.query_pairs = query;
    rebuild_url(&mut spec)?;
    Ok(spec)
}

pub(super) fn rebuild_url(spec: &mut PlanHttpRequestSpec) -> PlanHttpClientResult<()> {
    let mut url = Url::parse(&spec.url).map_err(|error| invalid(error.to_string()))?;
    let path_start = url
        .path()
        .find(AUTHORITY_ROOT)
        .ok_or_else(|| invalid("VCS request URL does not match its authority path"))?;
    let prefix = url.path()[..path_start].to_string();
    url.set_path(&format!("{prefix}{}", spec.path));
    url.set_query(None);
    if !spec.query_pairs.is_empty() {
        let mut pairs = url.query_pairs_mut();
        for (key, value) in &spec.query_pairs {
            pairs.append_pair(key, value);
        }
    }
    spec.url = url.to_string();
    Ok(())
}

pub(super) fn native_response(
    value: Value,
    shape: Surface,
    vocabulary: Vocabulary,
) -> PlanHttpClientResult<Value> {
    if vocabulary == Vocabulary::Legacy {
        return Ok(value);
    }
    translate(value, shape, false, true)
}

// Declared VCS JSON fields only. Caller data and versioned evidence are opaque.
const KEYS: &[(&str, &str)] = &[
    ("snapshot_id", "commit_id"),
    ("snapshot_ids", "commit_ids"),
    ("snapshots", "commits"),
    ("snapshot", "commit"),
    ("snapshot_kind", "commit_kind"),
    ("head_snapshot_id", "head_commit_id"),
    ("expected_head_snapshot_id", "expected_head_commit_id"),
    ("base_snapshot_id", "base_commit_id"),
    ("expected_base_snapshot_id", "expected_base_commit_id"),
    ("revision_snapshot_id", "revision_commit_id"),
    ("fork_snapshot_id", "fork_commit_id"),
    ("source_snapshot_id", "source_commit_id"),
    ("source_head_snapshot_id", "source_head_commit_id"),
    ("target_snapshot_id", "target_commit_id"),
    ("current_snapshot_id", "current_commit_id"),
    ("parent_snapshot_id", "parent_commit_id"),
    ("parent_snapshot_ids", "parent_commit_ids"),
    ("primary_parent_snapshot_id", "primary_parent_commit_id"),
    ("boundary_snapshot_ids", "boundary_commit_ids"),
    ("have_snapshot_ids", "have_commit_ids"),
    ("checked_snapshot_ids", "checked_commit_ids"),
    ("present_snapshot_ids", "present_commit_ids"),
    ("missing_snapshot_ids", "missing_commit_ids"),
    ("committed_snapshot_ids", "committed_commit_ids"),
    ("head_snapshot_workflow_owner", "head_commit_workflow_owner"),
    ("checked_snapshots", "checked_commits"),
    ("upserted_snapshots", "upserted_commits"),
    ("skipped_snapshots", "skipped_commits"),
    ("uploaded_snapshots", "uploaded_commits"),
    ("imported_snapshots", "imported_commits"),
    ("line", "branch"),
    ("lines", "branches"),
    ("line_id", "branch_id"),
    ("line_name", "branch_name"),
    ("default_line", "default_branch"),
    ("base_line", "base_branch"),
    ("base_line_id", "base_branch_id"),
    ("target_line", "target_branch"),
    ("target_line_id", "target_branch_id"),
    ("expected_target_line_id", "expected_target_branch_id"),
    ("target_line_head", "target_branch_head"),
    (
        "target_line_head_snapshot_id",
        "target_branch_head_commit_id",
    ),
    ("repo_line_name", "repo_branch_name"),
    ("line_update", "branch_update"),
    ("line_updates", "branch_updates"),
    ("remote_line", "remote_branch"),
    (
        "line_head_updated_after_ingest",
        "branch_head_updated_after_ingest",
    ),
    (
        "snapshot_capture_binding_contract",
        "commit_capture_binding_contract",
    ),
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::json_support::json;
    use crate::plan_http_client::{
        build_get_remote_snapshot_request_spec, build_get_remote_snapshots_existence_request_spec,
        build_update_remote_line_request_spec, PlanHttpClientConfig,
    };
    use crate::server_operational::RepositoryIndex;

    fn config() -> PlanHttpClientConfig {
        PlanHttpClientConfig {
            base_url: "https://example.test".into(),
            repository_index: Some(RepositoryIndex::new(7)),
            ..PlanHttpClientConfig::default()
        }
    }

    fn handshake() -> Value {
        json!({"ready":true,"contract_version":"ait.agent_server_protocol.v2","package_version":"1.2.3",
            "authority_backend":"binary_v0","repository_identity":"repository_index",
            "operational_capabilities":{"contract":crate::server_operational::SERVER_OPERATIONAL_CAPABILITY_CONTRACT,"vcs_vocabulary_v1":true}})
    }

    #[test]
    fn handshake_failure_or_malformed_capability_never_selects_legacy() {
        let original = handshake();
        assert_eq!(from_handshake(&original).unwrap(), Vocabulary::Canonical);
        let mut legacy = original.clone();
        legacy["operational_capabilities"]
            .as_object_mut()
            .unwrap()
            .remove("vcs_vocabulary_v1");
        assert_eq!(from_handshake(&legacy).unwrap(), Vocabulary::Legacy);
        for (key, wrong) in [
            ("ready", json!(false)),
            ("contract_version", Value::Null),
            ("contract_version", json!("unknown")),
            ("package_version", json!(" ")),
            ("authority_backend", json!("other")),
            ("repository_identity", json!("other")),
            ("operational_capabilities", Value::Null),
        ] {
            let mut malformed = original.clone();
            malformed[key] = wrong;
            assert!(from_handshake(&malformed).is_err(), "{key}");
        }
        for wrong in [Value::Null, json!("true"), json!(1)] {
            let mut malformed = original.clone();
            malformed["operational_capabilities"]["vcs_vocabulary_v1"] = wrong;
            assert!(from_handshake(&malformed).is_err());
        }
        let mut missing_contract = original;
        missing_contract["operational_capabilities"]
            .as_object_mut()
            .unwrap()
            .remove("contract");
        assert!(from_handshake(&missing_contract).is_err());
    }

    #[test]
    fn dedicated_commit_and_branch_routes_preserve_null_and_omission() {
        let spec = build_get_remote_snapshot_request_spec(
            &config(),
            "fixture",
            "SNP-0123456789ab",
            false,
            None,
        )
        .unwrap();
        let canonical = adapt_request(spec, Surface::Commit, Vocabulary::Canonical).unwrap();
        assert!(canonical.path.ends_with("/commits/CMT-0123456789ab"));
        assert!(!canonical
            .query_pairs
            .iter()
            .any(|(key, _)| key == "vocabulary"));
        let spec = build_get_remote_snapshots_existence_request_spec(
            &config(),
            "fixture",
            &["SNP-0123456789ab".into()],
        )
        .unwrap();
        let canonical = adapt_request(spec, Surface::Existence, Vocabulary::Canonical).unwrap();
        assert!(canonical.path.ends_with("/commits:exists"));
        assert_eq!(
            canonical.body.unwrap(),
            json!({"commit_ids":["CMT-0123456789ab"]})
        );
        let spec = build_update_remote_line_request_spec(
            &config(),
            "fixture",
            "SNP-0123456789ab",
            None,
            None,
        )
        .unwrap();
        let canonical = adapt_request(spec, Surface::Branch, Vocabulary::Canonical).unwrap();
        assert!(canonical.path.ends_with("/branches/SNP-0123456789ab"));
        assert_eq!(
            canonical.body.as_ref().unwrap()["head_commit_id"],
            Value::Null
        );
        assert!(canonical
            .body
            .as_ref()
            .unwrap()
            .get("expected_head_commit_id")
            .is_none());
        let mut explicit_null = canonical;
        explicit_null.body.as_mut().unwrap()["expected_head_commit_id"] = Value::Null;
        let legacy = adapt_request(explicit_null, Surface::Branch, Vocabulary::Legacy).unwrap();
        assert_eq!(
            legacy.body.unwrap(),
            json!({"head_snapshot_id":null,"expected_head_snapshot_id":null})
        );
    }

    #[test]
    fn shared_json_keeps_opaque_evidence_and_rejects_conflicting_conditions() {
        let opaque = json!({"snapshot_id":"literal snapshot", "line":"literal line"});
        let body = json!({"snapshots":[{"snapshot_id":"SNP-0123456789ab"}],
            "line_update":{"line_name":"CMT-not-an-id", "head_snapshot_id":"SNP-0123456789ab", "expected_head_snapshot_id":null},
            "metadata":opaque,"files":opaque,"expected_identity":opaque,
            "recent_jobs":[opaque]});
        let spec = super::super::transport::build_request_spec(
            &config(),
            reqwest::Method::POST,
            "/v1/native/repository-authorities/7/remote-sync/zstd-bulk/commit",
            Vec::new(),
            Some(body.clone()),
        )
        .unwrap();
        let canonical = adapt_request(spec, Surface::Bulk, Vocabulary::Canonical).unwrap();
        assert_eq!(
            canonical.query_pairs,
            vec![("vocabulary".into(), "canonical".into())]
        );
        let expected = canonical.body.as_ref().unwrap();
        assert_eq!(expected["commits"][0]["commit_id"], "CMT-0123456789ab");
        assert_eq!(expected["branch_update"]["branch_name"], "CMT-not-an-id");
        for key in ["metadata", "files", "expected_identity", "recent_jobs"] {
            assert_eq!(expected[key], body[key]);
        }
        assert_eq!(
            native_response(expected.clone(), Surface::Bulk, Vocabulary::Canonical).unwrap(),
            body
        );
        let mut conflicting = canonical;
        conflicting.query_pairs.clear();
        conflicting.body.as_mut().unwrap()["branch_update"]["expected_head_snapshot_id"] =
            Value::Null;
        let error = adapt_request(conflicting, Surface::Bulk, Vocabulary::Canonical).unwrap_err();
        assert!(
            error.to_string().contains("Conflicting VCS fields"),
            "{error}"
        );
    }

    #[test]
    fn frozen_finish_and_unmounted_operations_are_outside_the_json_adapter() {
        let mut spec =
            build_update_remote_line_request_spec(&config(), "fixture", "topic", None, None)
                .unwrap();
        spec.method = "POST".into();
        spec.path = "/v1/native/repository-authorities/7/task-land".into();
        spec.body = Some(json!({"contract":"task-land-package-guarded/v1", "target_line":"topic"}));
        assert_eq!(surface(&spec), None);
        spec.path = "/v1/native/repository-authorities/7/lines/topic:rename".into();
        assert_eq!(surface(&spec), None);
        spec.path = "/v1/native/repository-authorities/7/worker-jobs/0".into();
        assert_eq!(surface(&spec), None);
    }
}
