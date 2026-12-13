use super::*;
use crate::repository_retirement::REMOTE_AUTHORITY_FILE_MEDIA_TYPE;
use ait_server_core::foundation::remote_binary_db::{BinaryDbError, BinaryDbErrorKind};
use ait_server_core::foundation::workflow_binary_v0_adapter::UserActorIdentity;
use axum::http::{header, HeaderName};

#[derive(Debug, Deserialize)]
pub(super) struct OperationalWorkerJobsQuery {
    state_kind: Option<u8>,
    limit: Option<usize>,
}

#[derive(Debug, Deserialize)]
pub(super) struct OperationalRepositoriesQuery {
    repository_name: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct OperationalRepositoryRegistration {
    repository_name: String,
    namespace: String,
    policy_flags: u8,
    #[serde(default, deserialize_with = "registration_present_value")]
    repository_index: Option<u32>,
    #[serde(default, deserialize_with = "registration_present_value")]
    user_name: Option<String>,
    #[serde(default, deserialize_with = "registration_present_value")]
    user_email: Option<String>,
}

fn registration_present_value<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: serde::Deserialize<'de>,
{
    T::deserialize(deserializer).map(Some)
}

pub(super) async fn native_operational_capabilities(
    State(state): State<ServerState>,
) -> Result<impl IntoResponse, ApiError> {
    let runtime = require_operational_runtime(&state)?;
    Ok(ok_json(runtime.capabilities()))
}

pub(super) async fn native_operational_repository_authority(
    State(state): State<ServerState>,
    Path(repository_index): Path<String>,
) -> Result<impl IntoResponse, ApiError> {
    let repository_index = parse_canonical_index(&repository_index, "repository_index")?;
    let runtime = require_operational_runtime(&state)?;
    let result = task::spawn_blocking(move || runtime.repository_authority(repository_index))
        .await
        .map_err(|error| {
            ApiError::internal(format!(
                "Binary Repository authority worker failed: {error}"
            ))
        })?;
    map_operational_result(result)
}

pub(super) async fn native_operational_repository_authorities(
    State(state): State<ServerState>,
    Query(query): Query<OperationalRepositoriesQuery>,
) -> Result<impl IntoResponse, ApiError> {
    let runtime = require_operational_runtime(&state)?;
    let result = task::spawn_blocking(move || {
        runtime.repository_authorities(query.repository_name.as_deref())
    })
    .await
    .map_err(|error| {
        ApiError::internal(format!(
            "Binary Repository discovery worker failed: {error}"
        ))
    })?;
    map_operational_result(result)
}

pub(super) async fn native_register_operational_repository_authority(
    State(state): State<ServerState>,
    Json(request): Json<OperationalRepositoryRegistration>,
) -> Result<impl IntoResponse, ApiError> {
    let namespace_ascii = parse_namespace_ascii(&request.namespace)?;
    let identity = match (&request.user_name, &request.user_email) {
        (None, None) => None,
        (Some(name), Some(email)) => {
            Some(UserActorIdentity::new(name, email).map_err(ApiError::bad_request)?)
        }
        _ => {
            return Err(ApiError::bad_request(
                "user_name and user_email must be provided together",
            ))
        }
    };
    let runtime = require_operational_runtime(&state)?;
    let result = task::spawn_blocking(move || {
        runtime.register_repository_with_actor(
            &request.repository_name,
            namespace_ascii,
            request.policy_flags,
            request.repository_index,
            identity.as_ref(),
        )
    })
    .await
    .map_err(|error| {
        ApiError::internal(format!(
            "Binary Repository registration worker failed: {error}"
        ))
    })?;
    match result {
        Ok(payload) => {
            let status = if payload["created"].as_bool() == Some(true) {
                StatusCode::CREATED
            } else {
                StatusCode::OK
            };
            Ok((status, Json(payload)))
        }
        Err(error)
            if error.kind() == BinaryDbErrorKind::InvalidDomainData
                && (error.contains("already owned")
                    || error.contains("registration metadata conflict")) =>
        {
            Err(ApiError::conflict(error.to_string()))
        }
        Err(error) => Err(map_operational_error(error)),
    }
}

pub(super) async fn native_begin_repository_retirement(
    State(state): State<ServerState>,
    Path(repository_index): Path<String>,
) -> Result<impl IntoResponse, ApiError> {
    let repository_index = parse_canonical_index(&repository_index, "repository_index")?;
    let runtime = require_operational_runtime(&state)?;
    let result =
        task::spawn_blocking(move || runtime.begin_repository_retirement(repository_index))
            .await
            .map_err(|error| {
                ApiError::internal(format!(
                    "Binary Repository retirement worker failed: {error}"
                ))
            })?;
    map_lifecycle_result(result)
}

pub(super) async fn native_repository_retirement(
    State(state): State<ServerState>,
    Path(repository_index): Path<String>,
) -> Result<impl IntoResponse, ApiError> {
    let repository_index = parse_canonical_index(&repository_index, "repository_index")?;
    let runtime = require_operational_runtime(&state)?;
    let result = task::spawn_blocking(move || runtime.repository_retirement(repository_index))
        .await
        .map_err(|error| {
            ApiError::internal(format!(
                "Binary Repository retirement status worker failed: {error}"
            ))
        })?;
    map_lifecycle_result(result)
}

pub(super) async fn native_abort_repository_retirement(
    State(state): State<ServerState>,
    Path(repository_index): Path<String>,
) -> Result<impl IntoResponse, ApiError> {
    let repository_index = parse_canonical_index(&repository_index, "repository_index")?;
    let runtime = require_operational_runtime(&state)?;
    let result =
        task::spawn_blocking(move || runtime.abort_repository_retirement(repository_index))
            .await
            .map_err(|error| {
                ApiError::internal(format!(
                    "Binary Repository retirement abort worker failed: {error}"
                ))
            })?;
    map_lifecycle_result(result)
}

pub(super) async fn native_repository_retirement_file(
    State(state): State<ServerState>,
    Path((repository_index, file_path)): Path<(String, String)>,
) -> Result<Response, ApiError> {
    let repository_index = parse_canonical_index(&repository_index, "repository_index")?;
    let runtime = require_operational_runtime(&state)?;
    let result = task::spawn_blocking(move || {
        runtime.repository_retirement_file(repository_index, &file_path)
    })
    .await
    .map_err(|error| {
        ApiError::internal(format!(
            "Binary Repository retirement file worker failed: {error}"
        ))
    })?;
    let bytes = result.map_err(map_lifecycle_error)?;
    let mut response = (StatusCode::OK, Bytes::from(bytes)).into_response();
    response.headers_mut().insert(
        CONTENT_TYPE,
        HeaderValue::from_static(REMOTE_AUTHORITY_FILE_MEDIA_TYPE),
    );
    Ok(response)
}

pub(super) async fn native_purge_retired_repository(
    State(state): State<ServerState>,
    Path(repository_index): Path<String>,
    Json(payload): Json<JsonValue>,
) -> Result<impl IntoResponse, ApiError> {
    let repository_index = parse_canonical_index(&repository_index, "repository_index")?;
    let runtime = require_operational_runtime(&state)?;
    let result =
        task::spawn_blocking(move || runtime.purge_retired_repository(repository_index, &payload))
            .await
            .map_err(|error| {
                ApiError::internal(format!("Binary Repository purge worker failed: {error}"))
            })?;
    map_lifecycle_result(result)
}

pub(super) async fn native_begin_repository_restore(
    State(state): State<ServerState>,
    Json(payload): Json<JsonValue>,
) -> Result<impl IntoResponse, ApiError> {
    let runtime = require_operational_runtime(&state)?;
    let result = task::spawn_blocking(move || runtime.begin_repository_restore(&payload))
        .await
        .map_err(|error| {
            ApiError::internal(format!(
                "Binary Repository restore session worker failed: {error}"
            ))
        })?;
    match result {
        Ok(payload) => Ok((StatusCode::CREATED, Json(payload))),
        Err(error) => Err(map_lifecycle_error(error)),
    }
}

pub(super) async fn native_upload_repository_restore_file(
    State(state): State<ServerState>,
    Path((restore_token, file_path)): Path<(String, String)>,
    headers: HeaderMap,
    bytes: Bytes,
) -> Result<impl IntoResponse, ApiError> {
    if headers
        .get(CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        != Some(REMOTE_AUTHORITY_FILE_MEDIA_TYPE)
    {
        return Err(ApiError::bad_request(format!(
            "Repository restore file Content-Type must be {REMOTE_AUTHORITY_FILE_MEDIA_TYPE}"
        )));
    }
    let runtime = require_operational_runtime(&state)?;
    let result = task::spawn_blocking(move || {
        runtime.upload_repository_restore_file(&restore_token, &file_path, &bytes)
    })
    .await
    .map_err(|error| {
        ApiError::internal(format!(
            "Binary Repository restore upload worker failed: {error}"
        ))
    })?;
    map_lifecycle_result(result)
}

pub(super) async fn native_commit_repository_restore(
    State(state): State<ServerState>,
    Path(restore_token): Path<String>,
) -> Result<impl IntoResponse, ApiError> {
    let runtime = require_operational_runtime(&state)?;
    let result = task::spawn_blocking(move || runtime.commit_repository_restore(&restore_token))
        .await
        .map_err(|error| {
            ApiError::internal(format!("Binary Repository restore worker failed: {error}"))
        })?;
    map_lifecycle_result(result)
}

pub(super) async fn native_abort_repository_restore(
    State(state): State<ServerState>,
    Path(restore_token): Path<String>,
) -> Result<impl IntoResponse, ApiError> {
    let runtime = require_operational_runtime(&state)?;
    let result = task::spawn_blocking(move || runtime.abort_repository_restore(&restore_token))
        .await
        .map_err(|error| {
            ApiError::internal(format!(
                "Binary Repository restore abort worker failed: {error}"
            ))
        })?;
    map_lifecycle_result(result)
}

pub(super) async fn native_operational_worker_jobs(
    State(state): State<ServerState>,
    Path(repository_index): Path<String>,
    Query(query): Query<OperationalWorkerJobsQuery>,
) -> Result<impl IntoResponse, ApiError> {
    let repository_index = parse_canonical_index(&repository_index, "repository_index")?;
    let runtime = require_operational_runtime(&state)?;
    let result = task::spawn_blocking(move || {
        runtime.list_worker_jobs(
            repository_index,
            query.state_kind,
            query.limit.unwrap_or(50),
        )
    })
    .await
    .map_err(|error| {
        ApiError::internal(format!("Binary Worker Job list worker failed: {error}"))
    })?;
    map_operational_result(result)
}

pub(super) async fn native_operational_worker_job(
    State(state): State<ServerState>,
    Path((repository_index, worker_job_index)): Path<(String, String)>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    let repository_index = parse_canonical_index(&repository_index, "repository_index")?;
    let worker_job_index = parse_canonical_index(&worker_job_index, "worker_job_index")?;
    let runtime = require_operational_runtime(&state)?;
    use ait_server_core::foundation::workflow_package_contract::{
        parse_package_hash, PackageFormat,
    };
    if let Some(format) = headers
        .get(header::ACCEPT)
        .and_then(|value| value.to_str().ok())
        .and_then(PackageFormat::from_media_type)
    {
        if format == PackageFormat::V2
            && (headers.get_all(header::ACCEPT).iter().count() != 1
                || headers.get_all("x-ait-package-sha256").iter().count() != 1)
        {
            return Err(ApiError::bad_request(
                "Mixed package download requires one Accept and one X-Ait-Package-Sha256 header",
            ));
        }
        let hash_text = headers
            .get("x-ait-package-sha256")
            .and_then(|value| value.to_str().ok())
            .ok_or_else(|| ApiError::bad_request("Package download requires X-Ait-Package-Sha256"))?
            .to_string();
        let hash = parse_package_hash(&hash_text).map_err(ApiError::bad_request)?;
        let attempt_text = package_download_header(&headers, "x-ait-worker-attempt-count")?;
        let attempt_count = attempt_text
            .parse::<u16>()
            .ok()
            .filter(|value| *value > 0 && value.to_string() == attempt_text)
            .ok_or_else(|| {
                ApiError::bad_request(
                    "Package download requires a canonical positive u16 worker attempt count",
                )
            })?;
        let token = ait_server_core::foundation::server_operational_runtime_leases::RuntimeLeaseToken::parse_hex(
            package_download_header(&headers, "x-ait-worker-lease-token")?,
        ).map_err(map_operational_error)?;
        let bytes = task::spawn_blocking(move || {
            runtime.worker_job_package(repository_index, worker_job_index, hash, attempt_count, token, format)
        })
        .await
        .map_err(|error| ApiError::internal(format!("Package download worker failed: {error}")))?
        .map_err(|error| {
            use ait_server_core::foundation::server_operational_runtime_leases::RuntimePackageDownloadError;
            match error {
                RuntimePackageDownloadError::Ownership(error) => map_operational_error(error),
                RuntimePackageDownloadError::Source(error) if error.kind() == BinaryDbErrorKind::InvalidDomainData => ApiError::conflict(error.to_string()),
                RuntimePackageDownloadError::Source(error) => map_operational_error(error),
            }
        })?
        .ok_or_else(|| ApiError::not_found("The original managed package source is unavailable"))?;
        return Ok((
            [
                (header::CONTENT_TYPE, format.media_type().to_string()),
                (HeaderName::from_static("x-ait-package-sha256"), hash_text),
            ],
            bytes,
        )
            .into_response());
    }
    let mut selection_headers = headers.get_all("x-ait-sealed-selection").iter();
    let include_sealed_selection = match selection_headers.next() {
        None => false,
        Some(value) if value == "v1" && selection_headers.next().is_none() => true,
        Some(_) => {
            return Err(ApiError::bad_request(
                "Sealed selection read requires one X-Ait-Sealed-Selection: v1 header",
            ))
        }
    };
    let result = task::spawn_blocking(move || {
        runtime.worker_job(repository_index, worker_job_index, include_sealed_selection)
    })
    .await
    .map_err(|error| {
        ApiError::internal(format!("Binary Worker Job read worker failed: {error}"))
    })?;
    let mut response = map_operational_result(result)?.into_response();
    response.headers_mut().append(
        header::VARY,
        axum::http::HeaderValue::from_static("X-Ait-Sealed-Selection"),
    );
    Ok(response)
}

fn package_download_header<'a>(
    headers: &'a HeaderMap,
    name: &'static str,
) -> Result<&'a str, ApiError> {
    let mut values = headers.get_all(name).iter();
    let value = values
        .next()
        .ok_or_else(|| ApiError::bad_request(format!("Package download requires {name}")))?;
    if values.next().is_some() {
        return Err(ApiError::bad_request(format!(
            "Package download rejects duplicate {name}"
        )));
    }
    value
        .to_str()
        .map_err(|_| ApiError::bad_request(format!("Package download requires a valid {name}")))
}

pub(super) async fn native_operational_worker_job_action(
    State(state): State<ServerState>,
    Path((repository_index, worker_job_action)): Path<(String, String)>,
    Json(payload): Json<JsonValue>,
) -> Result<impl IntoResponse, ApiError> {
    let repository_index = parse_canonical_index(&repository_index, "repository_index")?;
    if !worker_job_action.contains(':') {
        let worker_job_index = parse_canonical_index(&worker_job_action, "worker_job_index")?;
        if payload.get("contract").and_then(JsonValue::as_str)
            == Some(
                ait_server_core::foundation::workflow_package_contract::PACKAGE_ABANDON_CONTRACT,
            )
        {
            ait_server_core::foundation::workflow_package_contract::PackageAbandonRequest::parse(
                &payload,
            )
            .map_err(ApiError::bad_request)?;
            let runtime = require_operational_runtime(&state)?;
            let (value, done) = task::spawn_blocking(move || {
                runtime.abandon_workflow_package(repository_index, worker_job_index, &payload)
            })
            .await
            .map_err(|error| {
                ApiError::internal(format!("Package abandonment worker failed: {error}"))
            })?
            .map_err(|error| {
                if error.kind() == BinaryDbErrorKind::InvalidDomainData {
                    ApiError::conflict(error.to_string())
                } else {
                    map_operational_error(error)
                }
            })?;
            return Ok((
                if done {
                    StatusCode::OK
                } else {
                    StatusCode::ACCEPTED
                },
                Json(value),
            ));
        }
        ait_server_core::foundation::workflow_package_contract::PackageEvidenceRequest::parse(
            &payload,
        )
        .map_err(ApiError::bad_request)?;
        let runtime = require_operational_runtime(&state)?;
        let result = task::spawn_blocking(move || {
            runtime.accept_workflow_package_evidence(repository_index, worker_job_index, &payload)
        })
        .await
        .map_err(|error| ApiError::internal(format!("Package evidence worker failed: {error}")))?;
        return result.map(ok_json).map_err(|error| {
            if error.kind() == BinaryDbErrorKind::InvalidDomainData {
                ApiError::conflict(error.to_string())
            } else {
                map_operational_error(error)
            }
        });
    }
    let (worker_job_index, operation) = parse_worker_job_action(&worker_job_action)?;
    let runtime = require_operational_runtime(&state)?;
    let result = task::spawn_blocking(move || match operation.as_str() {
        "claim" => runtime.claim_worker_job(repository_index, worker_job_index, &payload),
        "heartbeat" => runtime.heartbeat_worker_job(repository_index, worker_job_index, &payload),
        "complete" => runtime.complete_worker_job(repository_index, worker_job_index, &payload),
        "fail" => runtime.fail_worker_job(repository_index, worker_job_index, &payload),
        _ => unreachable!("Worker Job operation was parsed from a fixed set"),
    })
    .await
    .map_err(|error| {
        ApiError::internal(format!(
            "Binary Worker Job operation worker failed: {error}"
        ))
    })?;
    map_operational_result(result)
}

pub(super) async fn native_claim_next_worker_job(
    State(state): State<ServerState>,
    Json(payload): Json<JsonValue>,
) -> Result<impl IntoResponse, ApiError> {
    let runtime = require_operational_runtime(&state)?;
    let result = task::spawn_blocking(move || runtime.claim_next_worker_job(&payload))
        .await
        .map_err(|error| {
            ApiError::internal(format!("Binary Worker Job claim worker failed: {error}"))
        })?;
    map_operational_result(result)
}

fn require_operational_runtime(
    state: &ServerState,
) -> Result<Arc<OperationalBinaryRuntime>, ApiError> {
    Ok(state.operational_binary.clone())
}

fn parse_worker_job_action(value: &str) -> Result<(u32, String), ApiError> {
    for operation in ["claim", "heartbeat", "complete", "fail"] {
        let suffix = format!(":{operation}");
        if let Some(index) = value.strip_suffix(&suffix) {
            return Ok((
                parse_canonical_index(index, "worker_job_index")?,
                operation.to_string(),
            ));
        }
    }
    Err(ApiError::not_found("unknown Binary Worker Job operation"))
}

pub(super) fn parse_canonical_index(value: &str, field: &str) -> Result<u32, ApiError> {
    if value.is_empty()
        || value.bytes().any(|byte| !byte.is_ascii_digit())
        || (value.len() > 1 && value.starts_with('0'))
    {
        return Err(ApiError::bad_request(format!(
            "{field} must be canonical unsigned base-10 without leading zeroes"
        )));
    }
    value
        .parse::<u32>()
        .map_err(|_| ApiError::bad_request(format!("{field} must fit an unsigned 32-bit integer")))
}

fn parse_namespace_ascii(value: &str) -> Result<[u8; 2], ApiError> {
    let bytes = value.as_bytes();
    if bytes.len() > 2 || !value.is_ascii() {
        return Err(ApiError::bad_request(
            "namespace must contain zero, one, or two ASCII bytes",
        ));
    }
    let mut namespace = [0_u8; 2];
    namespace[..bytes.len()].copy_from_slice(bytes);
    ait_server_core::foundation::operational_binary_v0::validate_namespace(namespace)
        .map_err(|error| ApiError::bad_request(error.to_string()))?;
    Ok(namespace)
}

fn map_operational_result(
    result: Result<JsonValue, BinaryDbError>,
) -> Result<(StatusCode, Json<JsonValue>), ApiError> {
    result.map(ok_json).map_err(map_operational_error)
}

pub(super) fn map_operational_error(error: BinaryDbError) -> ApiError {
    match error.kind() {
        BinaryDbErrorKind::RetryableBusy => ApiError::service_unavailable(error.to_string()),
        BinaryDbErrorKind::MissingData => ApiError::not_found(error.to_string()),
        BinaryDbErrorKind::InvalidDomainData => ApiError::bad_request(error.to_string()),
        BinaryDbErrorKind::Corruption
        | BinaryDbErrorKind::LayoutMismatch
        | BinaryDbErrorKind::Io
        | BinaryDbErrorKind::Unsupported
        | BinaryDbErrorKind::Other => ApiError::internal(error.to_string()),
    }
}

fn map_lifecycle_result(
    result: Result<JsonValue, BinaryDbError>,
) -> Result<(StatusCode, Json<JsonValue>), ApiError> {
    result.map(ok_json).map_err(map_lifecycle_error)
}

pub(super) fn map_lifecycle_error(error: BinaryDbError) -> ApiError {
    if error.kind() == BinaryDbErrorKind::InvalidDomainData
        && (error.contains("retiring")
            || error.contains("purged")
            || error.contains("drain")
            || error.contains("already owned")
            || error.contains("acknowledgement")
            || error.contains("tombstoned"))
    {
        ApiError::conflict(error.to_string())
    } else {
        map_operational_error(error)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numeric_authority_segments_are_canonical() {
        assert_eq!(parse_canonical_index("0", "repository_index").unwrap(), 0);
        assert_eq!(
            parse_worker_job_action("19:heartbeat").unwrap(),
            (19, "heartbeat".to_string())
        );
        assert!(parse_canonical_index("01", "repository_index").is_err());
        assert!(parse_worker_job_action("19:delete").is_err());
    }

    #[test]
    fn repository_namespace_input_uses_exact_zero_padded_ascii() {
        assert_eq!(parse_namespace_ascii("").unwrap(), [0, 0]);
        assert_eq!(parse_namespace_ascii("R").unwrap(), [b'R', 0]);
        assert_eq!(parse_namespace_ascii("RT").unwrap(), *b"RT");
        assert!(parse_namespace_ascii("R!").is_err());
        assert!(parse_namespace_ascii("RUN").is_err());
        assert!(parse_namespace_ascii(include_str!(
            "tests/fixtures/unicode/invalid-namespace.txt"
        ))
        .is_err());
    }
}
