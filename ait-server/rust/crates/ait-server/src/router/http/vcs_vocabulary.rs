//! The negotiated HTTP vocabulary adapts to unchanged native/storage formats.
use super::*;
use serde::de::{MapAccess, SeqAccess, Visitor};
use std::collections::BTreeSet;
use std::fmt;

mod finish_read_model;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(super) enum Vocabulary {
    #[default]
    Legacy,
    Canonical,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Surface {
    Repository,
    Branch,
    Commit,
    Existence,
    Bulk,
    Workflow,
    Finish,
}

const KEYS: &[(&str, &str)] = &[
    ("successful_land", "successful_finish"),
    ("landed_snapshot_id", "result_commit_id"),
    ("pre_land_target_snapshot_id", "pre_finish_target_commit_id"),
    ("land", "finish"),
    ("lands", "finishes"),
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
    ("target_line", "target_branch"),
    ("target_line_id", "target_branch_id"),
    ("expected_target_line_id", "expected_target_branch_id"),
    ("target_line_head", "target_branch_head"),
    (
        "target_line_head_snapshot_id",
        "target_branch_head_commit_id",
    ),
    ("repo_line_name", "repo_branch_name"),
    ("base_line", "base_branch"),
    ("base_line_id", "base_branch_id"),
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

fn surface(path: &str) -> Option<(Surface, bool)> {
    let tail = path.strip_prefix("/v1/native/repository-authorities")?;
    if tail.is_empty() || tail == "/" {
        return Some((Surface::Repository, false));
    }
    let mut segments = tail.strip_prefix('/')?.split('/');
    segments.next()?;
    let Some(operation) = segments.next() else {
        return Some((Surface::Repository, false));
    };
    match operation {
        "task-finish" | "finishes" => Some((Surface::Finish, true)),
        "branches" => Some((Surface::Branch, true)),
        "lines" => Some((Surface::Branch, false)),
        "commits:exists" => Some((Surface::Existence, true)),
        "snapshots:exists" => Some((Surface::Existence, false)),
        "commits" => Some((Surface::Commit, true)),
        "snapshots" => Some((Surface::Commit, false)),
        "remote-sync" if segments.next() == Some("zstd-bulk") => match segments.next()? {
            "plan" | "commit" | "pull-manifests" | "import-manifests" => {
                Some((Surface::Bulk, false))
            }
            _ => None,
        },
        "tasks"
        | "task-start"
        | "changes"
        | "patchsets"
        | "attestations"
        | "reviews"
        | "lands"
        | "task-land"
        | "history-promotion:prepare" => Some((Surface::Workflow, false)),
        "read" if segments.next() != Some("plans") => Some((Surface::Workflow, false)),
        _ => None,
    }
}

// These are either caller-owned data or separately versioned evidence. In
// particular, a sealed identity and Worker Job are not a new HTTP schema.
fn opaque_field(key: &str) -> bool {
    matches!(
        key,
        "policy"
            | "metadata"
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

fn frozen_value(value: &JsonValue) -> bool {
    value
        .get("contract")
        .and_then(JsonValue::as_str)
        .is_some_and(|contract| {
            contract.starts_with("ait.runner.")
                || contract.starts_with("ait.server.worker-job.")
                || contract.starts_with("ait.workflow.package.")
        })
}

/// Match Core commit_identity; historical non-projected IDs retain their bytes.
pub(super) fn native_commit_id(value: &str) -> Result<String, ApiError> {
    if let Some(suffix) = value.strip_prefix("CMT-") {
        if suffix.len() != 12 || !suffix.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Err(ApiError::bad_request(
                "Invalid commit ID: CMT- requires exactly 12 hexadecimal digits",
            ));
        }
        return Ok(format!("SNP-{suffix}"));
    }
    Ok(value.to_string())
}

fn public_commit_id(value: &str) -> String {
    value
        .strip_prefix("SNP-")
        .filter(|suffix| suffix.len() == 12 && suffix.bytes().all(|byte| byte.is_ascii_hexdigit()))
        .map(|suffix| format!("CMT-{suffix}"))
        .unwrap_or_else(|| value.to_string())
}

pub(super) fn request_commit_id(
    value: &str,
    vocabulary: Option<axum::Extension<Vocabulary>>,
) -> Result<String, ApiError> {
    if vocabulary.is_some_and(|axum::Extension(value)| value == Vocabulary::Canonical) {
        native_commit_id(value)
    } else {
        Ok(value.to_string())
    }
}

fn identity_field(key: &str) -> bool {
    key == "target_branch_head"
        || key == "commit_id"
        || key.ends_with("_commit_id")
        || key == "commit_ids"
        || key.ends_with("_commit_ids")
}

fn validate_ids(value: &JsonValue, plural: bool) -> Result<(), ApiError> {
    match value {
        JsonValue::Null => Ok(()),
        JsonValue::String(_) if !plural => Ok(()),
        JsonValue::Array(values) if plural && values.iter().all(JsonValue::is_string) => Ok(()),
        _ => Err(ApiError::bad_request(
            "Commit identity has an invalid scalar or array type",
        )),
    }
}

fn convert_ids(value: JsonValue, incoming: bool) -> Result<JsonValue, ApiError> {
    match value {
        JsonValue::String(value) => Ok(JsonValue::String(if incoming {
            native_commit_id(&value)?
        } else {
            public_commit_id(&value)
        })),
        JsonValue::Null => Ok(JsonValue::Null),
        JsonValue::Array(values) => values
            .into_iter()
            .map(|value| match value {
                JsonValue::String(_) => convert_ids(value, incoming),
                _ => Err(ApiError::bad_request(
                    "Commit ID arrays must contain strings",
                )),
            })
            .collect(),
        _ => Err(ApiError::bad_request(
            "Commit identity must be a string or null",
        )),
    }
}

fn translate(
    value: JsonValue,
    incoming: bool,
    vocabulary: Vocabulary,
    shape: Surface,
) -> Result<JsonValue, ApiError> {
    if !incoming && frozen_value(&value) {
        return Ok(value);
    }
    match value {
        JsonValue::Array(values) => values
            .into_iter()
            .map(|value| translate(value, incoming, vocabulary, shape))
            .collect(),
        JsonValue::Object(values) => {
            let mut result = serde_json::Map::new();
            for (key, value) in values {
                if opaque_field(&key) {
                    result.insert(key, value);
                    continue;
                }
                let legacy = KEYS.iter().find(|(legacy, _)| *legacy == key);
                let canonical = KEYS.iter().find(|(_, canonical)| *canonical == key);
                if incoming
                    && key.starts_with("expected_")
                    && value.as_str().is_some_and(|value| value.trim().is_empty())
                    && (identity_field(&key)
                        || legacy.is_some_and(|(_, canonical)| identity_field(canonical)))
                {
                    return Err(ApiError::bad_request(
                        "Expected commit identity must not be empty",
                    ));
                }
                let (next, value) = if incoming {
                    match vocabulary {
                        Vocabulary::Canonical => {
                            if legacy.is_some() {
                                return Err(ApiError::bad_request(format!(
                                    "Legacy VCS field {key:?} is not valid in canonical vocabulary"
                                )));
                            }
                            let value = if identity_field(&key) {
                                validate_ids(&value, key.ends_with("commit_ids"))?;
                                convert_ids(value, true)?
                            } else {
                                value
                            };
                            (
                                canonical
                                    .map(|(legacy, _)| *legacy)
                                    .unwrap_or(&key)
                                    .to_string(),
                                value,
                            )
                        }
                        Vocabulary::Legacy => {
                            if canonical.is_some() {
                                return Err(ApiError::bad_request(format!(
                                    "Canonical VCS field {key:?} requires canonical vocabulary"
                                )));
                            }
                            // Bulk optional text decoding must not silently erase
                            // a malformed conditional and then perform a write.
                            if legacy.is_some_and(|(_, canonical)| identity_field(canonical)) {
                                validate_ids(&value, key.ends_with("snapshot_ids"))?;
                            }
                            (key, value)
                        }
                    }
                } else {
                    let next = legacy.map(|(_, canonical)| *canonical).unwrap_or(&key);
                    let value = if identity_field(next)
                        || (shape == Surface::Existence && matches!(next, "present" | "missing"))
                    {
                        convert_ids(value, false)?
                    } else {
                        value
                    };
                    (next.to_string(), value)
                };
                let value = translate(value, incoming, vocabulary, shape)?;
                if result.insert(next.clone(), value).is_some() {
                    return Err(ApiError::bad_request(format!(
                        "Conflicting VCS fields resolve to {next:?}"
                    )));
                }
            }
            Ok(JsonValue::Object(result))
        }
        value => Ok(value),
    }
}

struct UniqueJson(JsonValue);

impl<'de> Deserialize<'de> for UniqueJson {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct JsonVisitor;
        impl<'de> Visitor<'de> for JsonVisitor {
            type Value = UniqueJson;
            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("JSON with unambiguous object fields")
            }
            fn visit_bool<E: serde::de::Error>(self, value: bool) -> Result<Self::Value, E> {
                Ok(UniqueJson(json!(value)))
            }
            fn visit_i64<E: serde::de::Error>(self, value: i64) -> Result<Self::Value, E> {
                Ok(UniqueJson(json!(value)))
            }
            fn visit_u64<E: serde::de::Error>(self, value: u64) -> Result<Self::Value, E> {
                Ok(UniqueJson(json!(value)))
            }
            fn visit_f64<E: serde::de::Error>(self, value: f64) -> Result<Self::Value, E> {
                serde_json::Number::from_f64(value)
                    .map(|value| UniqueJson(JsonValue::Number(value)))
                    .ok_or_else(|| E::custom("JSON number must be finite"))
            }
            fn visit_str<E: serde::de::Error>(self, value: &str) -> Result<Self::Value, E> {
                Ok(UniqueJson(json!(value)))
            }
            fn visit_string<E: serde::de::Error>(self, value: String) -> Result<Self::Value, E> {
                Ok(UniqueJson(JsonValue::String(value)))
            }
            fn visit_unit<E: serde::de::Error>(self) -> Result<Self::Value, E> {
                Ok(UniqueJson(JsonValue::Null))
            }
            fn visit_none<E: serde::de::Error>(self) -> Result<Self::Value, E> {
                self.visit_unit()
            }
            fn visit_seq<A: SeqAccess<'de>>(self, mut values: A) -> Result<Self::Value, A::Error> {
                let mut result = Vec::new();
                while let Some(UniqueJson(value)) = values.next_element()? {
                    result.push(value);
                }
                Ok(UniqueJson(JsonValue::Array(result)))
            }
            fn visit_map<A: MapAccess<'de>>(self, mut values: A) -> Result<Self::Value, A::Error> {
                let mut result = serde_json::Map::new();
                while let Some((key, UniqueJson(value))) =
                    values.next_entry::<String, UniqueJson>()?
                {
                    if result.insert(key.clone(), value).is_some() {
                        return Err(serde::de::Error::custom(format!(
                            "Duplicate JSON field {key:?}"
                        )));
                    }
                }
                Ok(UniqueJson(JsonValue::Object(result)))
            }
        }
        deserializer.deserialize_any(JsonVisitor)
    }
}

async fn bytes<B>(mut body: B, limit: usize) -> Result<Vec<u8>, ApiError>
where
    B: HttpBody<Data = Bytes> + Unpin,
    B::Error: fmt::Display,
{
    let mut result = Vec::new();
    while let Some(chunk) = body.data().await {
        let chunk =
            chunk.map_err(|error| ApiError::bad_request(format!("Read VCS JSON: {error}")))?;
        if chunk.len() > limit.saturating_sub(result.len()) {
            return Err(ApiError::payload_too_large(
                "VCS JSON exceeds its existing body limit",
            ));
        }
        result.extend_from_slice(&chunk);
    }
    Ok(result)
}

fn matches_post_route<B>(request: &Request<B>, route: &str) -> bool {
    request.method() == Method::POST
        && request
            .extensions()
            .get::<axum::extract::MatchedPath>()
            .is_some_and(|matched| matched.as_str() == route)
}

pub(super) async fn normalize(mut request: Request<AxumBody>, next: Next<AxumBody>) -> Response {
    let Some((shape, dedicated)) = surface(request.uri().path()) else {
        return next.run(request).await;
    };
    let selected = match Query::<Vec<(String, String)>>::try_from_uri(request.uri()) {
        Ok(Query(values)) => values,
        Err(error) => return ApiError::bad_request(error.to_string()).into_response(),
    };
    let selectors = selected
        .iter()
        .filter(|(key, _)| key == "vocabulary")
        .collect::<Vec<_>>();
    if selectors.len() > 1
        || selectors
            .first()
            .is_some_and(|(_, value)| value != "canonical")
    {
        return ApiError::bad_request("Use one vocabulary=canonical selector").into_response();
    }
    let vocabulary = if dedicated || !selectors.is_empty() {
        Vocabulary::Canonical
    } else {
        Vocabulary::Legacy
    };
    request.extensions_mut().insert(vocabulary);
    let finish_view = finish_read_model::mounted_view(&request);

    let opaque = matches_post_route(&request, NATIVE_ZSTD_BULK_COMMIT_ROUTE) && request
        .headers()
        .get(CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.split(';').next())
        .is_some_and(|value| {
            ait_server_core::foundation::workflow_package_contract::PackageFormat::from_media_type(
                value,
            )
            .is_some()
        });
    if opaque {
        return next.run(request).await;
    }

    {
        let mut query = Vec::new();
        let mut seen_vcs_keys = BTreeSet::new();
        for (key, value) in selected {
            if key == "vocabulary" {
                query.push((key, value));
                continue;
            }
            let legacy = KEYS.iter().find(|(legacy, _)| *legacy == key);
            let canonical = KEYS.iter().find(|(_, canonical)| *canonical == key);
            if (legacy.is_some() || canonical.is_some()) && !seen_vcs_keys.insert(key.clone()) {
                return ApiError::bad_request("Duplicate VCS query field").into_response();
            }
            if vocabulary == Vocabulary::Canonical && legacy.is_some() {
                return ApiError::bad_request("Legacy VCS query field in canonical vocabulary")
                    .into_response();
            }
            if vocabulary == Vocabulary::Legacy && canonical.is_some() {
                return ApiError::bad_request(
                    "Canonical VCS query field requires canonical vocabulary",
                )
                .into_response();
            }
            let value = if vocabulary == Vocabulary::Canonical && identity_field(&key) {
                match native_commit_id(&value) {
                    Ok(value) => value,
                    Err(error) => return error.into_response(),
                }
            } else {
                value
            };
            query.push((
                canonical
                    .filter(|_| vocabulary == Vocabulary::Canonical)
                    .map(|(legacy, _)| *legacy)
                    .unwrap_or(&key)
                    .to_string(),
                value,
            ));
        }
        if vocabulary == Vocabulary::Canonical {
            let query = match serde_urlencoded::to_string(query) {
                Ok(query) => query,
                Err(error) => return ApiError::bad_request(error.to_string()).into_response(),
            };
            let mut uri = request.uri().clone().into_parts();
            let path = request.uri().path();
            uri.path_and_query = match format!("{path}?{query}").parse() {
                Ok(value) => Some(value),
                Err(error) => {
                    return ApiError::bad_request(format!("VCS query: {error}")).into_response()
                }
            };
            *request.uri_mut() = match axum::http::Uri::from_parts(uri) {
                Ok(value) => value,
                Err(error) => return ApiError::bad_request(error.to_string()).into_response(),
            };
        }
    }

    if matches!(
        *request.method(),
        Method::POST | Method::PUT | Method::PATCH
    ) {
        let package_finish_path = matches_post_route(&request, LEGACY_TASK_LAND_ROUTE)
            || matches_post_route(&request, NATIVE_TASK_FINISH_ROUTE);
        let limit = if shape == Surface::Bulk {
            NATIVE_ZSTD_BULK_BODY_LIMIT_BYTES
        } else {
            ait_server_core::foundation::request_json::CONTROL_JSON_MAX_BYTES
        };
        let (mut parts, body) = request.into_parts();
        let original = match bytes(body, limit).await {
            Ok(value) => value,
            Err(error) => return error.into_response(),
        };
        let body = if original.is_empty() {
            original
        } else {
            let parsed = match serde_json::from_slice::<UniqueJson>(&original) {
                Ok(UniqueJson(value)) => value,
                Err(error) => return ApiError::bad_request(error.to_string()).into_response(),
            };
            // This mounted route already selects a separately versioned strict
            // decoder. The same contract text on another route grants no bypass.
            if package_finish_path
                && parsed.get("contract").and_then(JsonValue::as_str)
                    == Some(ait_server_core::foundation::workflow_package_contract::PACKAGE_FINISH_CONTRACT)
            {
                return next.run(Request::from_parts(parts, AxumBody::from(original))).await;
            }
            let normalized = match translate(parsed, true, vocabulary, shape) {
                Ok(value) => value,
                Err(error) => return error.into_response(),
            };
            if vocabulary == Vocabulary::Canonical {
                match serde_json::to_vec(&normalized) {
                    Ok(value) => value,
                    Err(error) => return ApiError::internal(error.to_string()).into_response(),
                }
            } else {
                original
            }
        };
        parts
            .headers
            .insert(CONTENT_LENGTH, HeaderValue::from(body.len()));
        request = Request::from_parts(parts, AxumBody::from(body));
    }
    let response = next.run(request).await;
    if vocabulary == Vocabulary::Legacy
        || !response
            .headers()
            .get(CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .is_some_and(|value| value.starts_with("application/json"))
    {
        return response;
    }
    let (mut parts, body) = response.into_parts();
    let body = match bytes(body, NATIVE_ZSTD_BULK_BODY_LIMIT_BYTES).await {
        Ok(value) => value,
        Err(error) => return error.into_response(),
    };
    let mut value = match serde_json::from_slice(&body) {
        Ok(value) => value,
        Err(error) => return ApiError::internal(error.to_string()).into_response(),
    };
    if let Some(view) = finish_view {
        if let Err(error) = finish_read_model::project(&mut value, view) {
            return error.into_response();
        }
    }
    let value = match translate(value, false, vocabulary, shape) {
        Ok(value) => value,
        Err(_) => {
            return ApiError::internal("Native VCS response has conflicting fields").into_response()
        }
    };
    let body = match serde_json::to_vec(&value) {
        Ok(value) => value,
        Err(error) => return ApiError::internal(error.to_string()).into_response(),
    };
    parts.headers.remove(CONTENT_LENGTH);
    Response::from_parts(parts, axum::body::boxed(AxumBody::from(body)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finish_projection_keeps_result_candidate_previous_head_and_identity_distinct() {
        let value = translate(
            json!({"successful_land": {"submission_id":"RT-0001/L-01", "status":"succeeded",
                "revision_snapshot_id":"SNP-0000000000A1", "landed_snapshot_id":"SNP-0000000000A2",
                "pre_land_target_snapshot_id":"SNP-0000000000A3", "updated_at":null,
                "result_json":"{\"landed_snapshot_id\":\"SNP-0000000000A2\"}"}}),
            false,
            Vocabulary::Canonical,
            Surface::Workflow,
        )
        .unwrap();
        assert!(value.get("successful_land").is_none());
        let finish = &value["successful_finish"];
        assert_eq!(finish["submission_id"], "RT-0001/L-01");
        assert_eq!(finish["status"], "succeeded");
        assert_eq!(finish["revision_commit_id"], "CMT-0000000000A1");
        assert_eq!(finish["result_commit_id"], "CMT-0000000000A2");
        assert_eq!(finish["pre_finish_target_commit_id"], "CMT-0000000000A3");
        assert!(finish["updated_at"].is_null());
        // Stored result text is original evidence, not a newly encoded receipt.
        assert_eq!(
            finish["result_json"],
            "{\"landed_snapshot_id\":\"SNP-0000000000A2\"}"
        );
        assert!(translate(
            json!({"landed_snapshot_id":"SNP-0000000000A1",
            "result_commit_id":"CMT-0000000000A2"}),
            false,
            Vocabulary::Canonical,
            Surface::Finish
        )
        .is_err());
        assert!(translate(
            json!({"successful_land":null}),
            true,
            Vocabulary::Canonical,
            Surface::Finish
        )
        .is_err());
        assert!(translate(
            json!({"successful_finish":null}),
            true,
            Vocabulary::Legacy,
            Surface::Workflow
        )
        .is_err());
    }

    #[test]
    fn declared_ids_translate_without_changing_branch_names_or_opaque_data() {
        let request = json!({"branch_update":{"branch_name":"CMT-0123456789AB",
            "head_commit_id":"CMT-0123456789AB","expected_head_commit_id":null},
            "metadata":{"snapshot_id":"caller-owned"}});
        let native = translate(request, true, Vocabulary::Canonical, Surface::Bulk).unwrap();
        assert_eq!(native["line_update"]["line_name"], "CMT-0123456789AB");
        assert_eq!(
            native["line_update"]["head_snapshot_id"],
            "SNP-0123456789AB"
        );
        assert!(native["line_update"]["expected_head_snapshot_id"].is_null());
        assert_eq!(native["metadata"]["snapshot_id"], "caller-owned");
        let public = translate(
            json!({"checked_snapshots":1,
            "present":["SNP-0123456789AB"],"missing":[]}),
            false,
            Vocabulary::Canonical,
            Surface::Existence,
        )
        .unwrap();
        assert_eq!(
            public,
            json!({"checked_commits":1,
            "present":["CMT-0123456789AB"],"missing":[]})
        );
    }

    #[test]
    fn malformed_or_mixed_conditionals_are_rejected_without_erasing_presence() {
        for request in [
            json!({"head_commit_id":"CMT-invalid"}),
            json!({"expected_head_commit_id":7}),
            json!({"expected_head_commit_id":[]}),
            json!({"expected_head_commit_id":null,"expected_head_snapshot_id":null}),
        ] {
            assert!(translate(request, true, Vocabulary::Canonical, Surface::Branch).is_err());
        }
        assert!(translate(
            json!({"line_update":{"expected_head_snapshot_id":7}}),
            true,
            Vocabulary::Legacy,
            Surface::Bulk
        )
        .is_err());
        assert!(serde_json::from_slice::<UniqueJson>(
            br#"{"expected_head_commit_id":null,"expected_head_commit_id":"CMT-0123456789AB"}"#
        )
        .is_err());
        let absent = translate(json!({}), true, Vocabulary::Canonical, Surface::Branch).unwrap();
        let null = translate(
            json!({"expected_head_commit_id":null}),
            true,
            Vocabulary::Canonical,
            Surface::Branch,
        )
        .unwrap();
        assert!(absent.get("expected_head_snapshot_id").is_none());
        assert!(null.get("expected_head_snapshot_id").unwrap().is_null());
    }
}
