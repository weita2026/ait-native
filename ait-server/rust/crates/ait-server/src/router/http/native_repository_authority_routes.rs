use super::*;

pub(super) async fn run_repository_call<T, F>(callback: F) -> Result<T, ApiError>
where
    T: Send + 'static,
    F: FnOnce() -> Result<T, NativeRepositoryError> + Send + 'static,
{
    task::spawn_blocking(callback)
        .await
        .map_err(|error| ApiError::internal(format!("numeric Repository worker failed: {error}")))?
        .map_err(map_native_repository_error)
}

fn parse_json_body<T: DeserializeOwned>(bytes: &[u8], context: &str) -> Result<T, ApiError> {
    parse_json_body_with_limit(
        bytes,
        context,
        ait_server_core::foundation::request_json::CONTROL_JSON_MAX_BYTES,
    )
}

fn parse_json_body_with_limit<T: DeserializeOwned>(
    bytes: &[u8],
    context: &str,
    limit: usize,
) -> Result<T, ApiError> {
    if bytes.len() > limit {
        return Err(ApiError::bad_request(format!(
            "{context} exceeds its JSON body limit of {limit} bytes"
        )));
    }
    serde_json::from_slice(bytes)
        .map_err(|error| ApiError::bad_request(format!("{context} must be valid JSON: {error}")))
}

fn parse_branch_name(branch_tail: &str) -> Result<String, ApiError> {
    let branch_name = branch_tail.trim_matches('/');
    if branch_name.is_empty() {
        return Err(ApiError::bad_request(
            "Branch name path segment is required.",
        ));
    }
    Ok(branch_name.to_string())
}

fn parse_close_branch_name(branch_tail: &str) -> Result<String, ApiError> {
    let branch_name = branch_tail
        .strip_suffix(":close")
        .ok_or_else(|| ApiError::not_found("unknown Branch route"))?;
    parse_branch_name(branch_name)
}

fn parse_commit_tail(commit_tail: &str) -> Result<String, ApiError> {
    let commit_id = commit_tail.trim_matches('/');
    if commit_id.is_empty() {
        return Err(ApiError::bad_request("Commit ID path segment is required."));
    }
    Ok(commit_id.to_string())
}

pub(super) async fn native_list_repository_branches(
    State(state): State<ServerState>,
    Path(repository_index): Path<String>,
) -> Result<impl IntoResponse, ApiError> {
    let service = state.repository_service.clone();
    let payload = run_repository_call(move || service.list_branches(&repository_index)).await?;
    Ok(ok_json(payload))
}

pub(super) async fn native_get_repository_branch(
    State(state): State<ServerState>,
    Path((repository_index, branch_tail)): Path<(String, String)>,
) -> Result<impl IntoResponse, ApiError> {
    let branch_name = parse_branch_name(&branch_tail)?;
    let service = state.repository_service.clone();
    let payload =
        run_repository_call(move || service.get_branch(&repository_index, &branch_name)).await?;
    Ok(ok_json(payload))
}

pub(super) async fn native_put_repository_branch(
    State(state): State<ServerState>,
    Path((repository_index, branch_tail)): Path<(String, String)>,
    body: Bytes,
) -> Result<impl IntoResponse, ApiError> {
    let branch_name = parse_branch_name(&branch_tail)?;
    let request = parse_json_body::<BranchUpdateRequest>(&body, "Branch update payload")?;
    let service = state.repository_service.clone();
    let payload = run_repository_call(move || {
        service.update_branch(&repository_index, &branch_name, request)
    })
    .await?;
    Ok(ok_json(payload))
}

pub(super) async fn native_post_repository_branch(
    State(state): State<ServerState>,
    Path((repository_index, branch_tail)): Path<(String, String)>,
    body: Bytes,
) -> Result<impl IntoResponse, ApiError> {
    let branch_name = parse_close_branch_name(&branch_tail)?;
    let request = parse_json_body::<BranchCloseRequest>(&body, "Branch close payload")?;
    let service = state.repository_service.clone();
    let payload =
        run_repository_call(move || service.close_branch(&repository_index, &branch_name, request))
            .await?;
    Ok(ok_json(payload))
}

pub(super) async fn native_repository_authority_zstd_bulk_plan(
    State(state): State<ServerState>,
    Path(repository_index): Path<String>,
    Json(request): Json<JsonValue>,
) -> Result<impl IntoResponse, ApiError> {
    let runtime = state.runtime_service.clone();
    let result = task::spawn_blocking(move || {
        runtime.plan_repository_zstd_bulk(&repository_index, &request)
    })
    .await
    .map_err(|error| {
        ApiError::internal(format!(
            "numeric Repository zstd plan worker failed: {error}"
        ))
    })?;
    map_json_result(result)
}

pub(super) async fn native_repository_authority_zstd_bulk_commit(
    State(state): State<ServerState>,
    Path(repository_index): Path<String>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, ApiError> {
    use ait_server_core::foundation::workflow_package_contract::PackageFormat;
    if let Some(format) = headers
        .get(CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.split(';').next())
        .and_then(PackageFormat::from_media_type)
    {
        if format == PackageFormat::V2
            && (body.is_empty()
                || [
                    "content-type",
                    "x-ait-package-sha256",
                    "x-ait-actor-key-index",
                ]
                .into_iter()
                .any(|name| headers.get_all(name).iter().count() != 1)
                || headers.get_all("x-ait-worker-job-index").iter().count() > 1)
        {
            return Err(ApiError::bad_request("Mixed package upload requires a body and unambiguous media, Actor, hash and optional Job headers"));
        }
        if body.is_empty() {
            for name in [
                "content-type",
                "x-ait-package-sha256",
                "x-ait-actor-key-index",
                "x-ait-worker-job-index",
            ] {
                if headers.get_all(name).iter().count() != 1 {
                    return Err(ApiError::bad_request(format!(
                        "Retained package request requires one unambiguous {name} header"
                    )));
                }
            }
        }
        let repository_index = parse_canonical_index(&repository_index, "repository_index")?;
        let hash = headers
            .get("x-ait-package-sha256")
            .and_then(|value| value.to_str().ok())
            .ok_or_else(|| ApiError::bad_request("Package upload requires X-Ait-Package-Sha256"))?
            .to_string();
        let actor = headers
            .get("x-ait-actor-key-index")
            .and_then(|value| value.to_str().ok())
            .ok_or_else(|| {
                ApiError::bad_request("Package upload requires X-Ait-Actor-Key-Index")
            })?;
        let actor = parse_canonical_index(actor, "actor_key_index")?;
        let job = headers
            .get("x-ait-worker-job-index")
            .map(|value| {
                value
                    .to_str()
                    .map_err(|_| ApiError::bad_request("Worker Job header is not text"))
                    .and_then(|value| parse_canonical_index(value, "worker_job_index"))
            })
            .transpose()?;
        let runtime = state.operational_binary.clone();
        let request_format = (!body.is_empty()).then_some(format);
        let (payload, active) = task::spawn_blocking(move || runtime.prepare_workflow_package(repository_index, actor, &hash, job, (&body, request_format), NATIVE_ZSTD_BULK_BODY_LIMIT_BYTES))
            .await.map_err(|error| ApiError::internal(format!("Package preparation worker failed: {error}")))?
            .map_err(|error| if error.kind() == ait_server_core::foundation::remote_binary_db::BinaryDbErrorKind::InvalidDomainData
                && (job.is_some() || error.contains("differs") || error.contains("execution") || error.contains("unavailable")) {
                    ApiError::conflict(error.to_string())
                } else { map_operational_error(error) })?;
        return Ok((
            if active {
                StatusCode::ACCEPTED
            } else {
                StatusCode::OK
            },
            ok_json(payload).1,
        )
            .into_response());
    }
    let request = parse_json_body_with_limit::<JsonValue>(
        &body,
        "zstd bulk commit payload",
        NATIVE_ZSTD_BULK_BODY_LIMIT_BYTES,
    )?;
    let runtime = state.runtime_service.clone();
    let result = task::spawn_blocking(move || {
        runtime.commit_repository_zstd_bulk(&repository_index, &request)
    })
    .await
    .map_err(|error| {
        ApiError::internal(format!(
            "numeric Repository zstd commit worker failed: {error}"
        ))
    })?;
    map_json_result(result).map(IntoResponse::into_response)
}

pub(super) async fn native_repository_authority_get_zstd_import_manifest(
    State(state): State<ServerState>,
    Path((repository_index, commit_id)): Path<(String, String)>,
    vocabulary: Option<axum::Extension<vcs_vocabulary::Vocabulary>>,
) -> Result<impl IntoResponse, ApiError> {
    let commit_id = vcs_vocabulary::request_commit_id(&commit_id, vocabulary)?;
    let runtime = state.runtime_service.clone();
    let result = task::spawn_blocking(move || {
        runtime.get_repository_zstd_import_manifest(&repository_index, &commit_id)
    })
    .await
    .map_err(|error| {
        ApiError::internal(format!(
            "numeric Repository zstd manifest worker failed: {error}"
        ))
    })?;
    map_json_result(result)
}

pub(super) async fn native_repository_authority_get_zstd_pull_manifest(
    State(state): State<ServerState>,
    Path(repository_index): Path<String>,
    Json(request): Json<JsonValue>,
) -> Result<impl IntoResponse, ApiError> {
    let runtime = state.runtime_service.clone();
    let result = task::spawn_blocking(move || {
        runtime.get_repository_zstd_pull_manifest(&repository_index, &request)
    })
    .await
    .map_err(|error| {
        ApiError::internal(format!(
            "numeric Repository zstd pull-manifest worker failed: {error}"
        ))
    })?;
    map_json_result(result)
}

pub(super) async fn native_repository_authority_put_zstd_bulk_object_pack(
    State(state): State<ServerState>,
    Path((repository_index, pack_id)): Path<(String, String)>,
    headers: HeaderMap,
    RawBody(body): RawBody,
) -> Result<impl IntoResponse, ApiError> {
    let payload = stream_zstd_bulk_pack_upload(
        state,
        repository_index,
        pack_id,
        headers,
        body,
        NativeZstdPackKind::Object,
        ZSTD_BULK_OBJECT_PACK_MEDIA_TYPE,
    )
    .await?;
    Ok(ok_json(payload))
}

pub(super) async fn native_repository_authority_get_zstd_bulk_object_pack(
    State(state): State<ServerState>,
    Path((repository_index, pack_id)): Path<(String, String)>,
) -> Result<Response, ApiError> {
    let runtime = state.runtime_service.clone();
    let pack_bytes = task::spawn_blocking(move || {
        runtime.get_repository_zstd_object_pack(&repository_index, &pack_id)
    })
    .await
    .map_err(|error| {
        ApiError::internal(format!(
            "numeric Repository object-pack worker failed: {error}"
        ))
    })?
    .map_err(map_runtime_error)?;
    Ok((
        StatusCode::OK,
        [("content-type", ZSTD_BULK_OBJECT_PACK_MEDIA_TYPE)],
        pack_bytes,
    )
        .into_response())
}

pub(super) async fn native_repository_authority_put_zstd_bulk_tree_pack(
    State(state): State<ServerState>,
    Path((repository_index, pack_id)): Path<(String, String)>,
    headers: HeaderMap,
    RawBody(body): RawBody,
) -> Result<impl IntoResponse, ApiError> {
    let payload = stream_zstd_bulk_pack_upload(
        state,
        repository_index,
        pack_id,
        headers,
        body,
        NativeZstdPackKind::Tree,
        ZSTD_BULK_TREE_PACK_MEDIA_TYPE,
    )
    .await?;
    Ok(ok_json(payload))
}

pub(super) async fn native_repository_authority_get_zstd_bulk_tree_pack(
    State(state): State<ServerState>,
    Path((repository_index, pack_id)): Path<(String, String)>,
) -> Result<Response, ApiError> {
    let runtime = state.runtime_service.clone();
    let pack_bytes = task::spawn_blocking(move || {
        runtime.get_repository_zstd_tree_pack(&repository_index, &pack_id)
    })
    .await
    .map_err(|error| {
        ApiError::internal(format!(
            "numeric Repository tree-pack worker failed: {error}"
        ))
    })?
    .map_err(map_runtime_error)?;
    Ok((
        StatusCode::OK,
        [("content-type", ZSTD_BULK_TREE_PACK_MEDIA_TYPE)],
        pack_bytes,
    )
        .into_response())
}

fn validate_zstd_bulk_content_type(
    headers: &HeaderMap,
    expected: &str,
    label: &str,
) -> Result<(), ApiError> {
    let actual = headers
        .get(CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .map(|value| value.split(';').next().unwrap_or_default().trim())
        .unwrap_or("");
    if actual.eq_ignore_ascii_case(expected) {
        return Ok(());
    }
    let message = if actual.is_empty() {
        format!("{label} content type must be `{expected}`")
    } else {
        format!("{label} content type `{actual}` is unsupported; expected `{expected}`")
    };
    Err(ApiError::bad_request(message))
}

fn declared_zstd_pack_content_length(headers: &HeaderMap) -> Result<Option<u64>, ApiError> {
    let Some(value) = headers.get(CONTENT_LENGTH) else {
        return Ok(None);
    };
    let value = value
        .to_str()
        .map_err(|_| ApiError::bad_request("zstd Pack Content-Length is not valid ASCII"))?;
    let bytes = value
        .parse::<u64>()
        .map_err(|_| ApiError::bad_request("zstd Pack Content-Length is not a valid integer"))?;
    if bytes > NATIVE_ZSTD_BULK_BODY_LIMIT_BYTES as u64 {
        return Err(ApiError::payload_too_large(format!(
            "zstd Pack body exceeds the {} byte limit",
            NATIVE_ZSTD_BULK_BODY_LIMIT_BYTES
        )));
    }
    Ok(Some(bytes))
}

pub(super) async fn stream_zstd_pack_body(
    body: &mut AxumBody,
    file: &mut tokio::fs::File,
    limit_bytes: u64,
    label: &str,
) -> Result<(u64, String), ApiError> {
    let mut payload_bytes = 0_u64;
    let mut payload_sha256 = Sha256::new();
    while let Some(chunk) = body.data().await {
        let chunk = chunk.map_err(|error| {
            ApiError::bad_request(format!("failed to receive zstd {label} body: {error}"))
        })?;
        payload_bytes = payload_bytes
            .checked_add(chunk.len() as u64)
            .ok_or_else(|| ApiError::payload_too_large("zstd Pack body length overflow"))?;
        if payload_bytes > limit_bytes {
            return Err(ApiError::payload_too_large(format!(
                "zstd {label} body exceeds the {limit_bytes} byte limit"
            )));
        }
        file.write_all(&chunk).await.map_err(|error| {
            ApiError::internal(format!("failed to stage zstd {label} body: {error}"))
        })?;
        payload_sha256.update(&chunk);
    }
    Ok((payload_bytes, format!("{:x}", payload_sha256.finalize())))
}

async fn stream_zstd_bulk_pack_upload(
    state: ServerState,
    repository_index: String,
    pack_id: String,
    headers: HeaderMap,
    mut body: AxumBody,
    kind: NativeZstdPackKind,
    expected_media_type: &str,
) -> Result<JsonValue, ApiError> {
    let label = format!("{}-pack", kind.label());
    validate_zstd_bulk_content_type(
        &headers,
        expected_media_type,
        &format!("zstd {label} upload"),
    )?;
    let declared_bytes = declared_zstd_pack_content_length(&headers)?;
    if declared_bytes == Some(0) {
        return Err(ApiError::bad_request(format!("zstd {label} body is empty")));
    }
    let _permit = state
        .zstd_pack_upload_admission
        .clone()
        .try_acquire_owned()
        .map_err(|_| {
            ApiError::service_unavailable(
                "zstd Pack upload capacity is exhausted; retry the request",
            )
        })?;

    let service = state.repository_service.clone();
    let begin_repository_index = repository_index.clone();
    let begin_pack_id = pack_id.clone();
    let mut upload = run_repository_call(move || {
        service.begin_zstd_bulk_pack_upload(&begin_repository_index, &begin_pack_id, kind)
    })
    .await?;
    let staged_file = upload.take_file().map_err(map_native_repository_error)?;
    let mut staged_file = tokio::fs::File::from_std(staged_file);
    let (payload_bytes, payload_sha256) = stream_zstd_pack_body(
        &mut body,
        &mut staged_file,
        NATIVE_ZSTD_BULK_BODY_LIMIT_BYTES as u64,
        &label,
    )
    .await?;
    if payload_bytes == 0 {
        return Err(ApiError::bad_request(format!("zstd {label} body is empty")));
    }
    if declared_bytes.is_some_and(|expected| expected != payload_bytes) {
        return Err(ApiError::bad_request(format!(
            "zstd {label} body length does not match Content-Length"
        )));
    }
    staged_file.sync_all().await.map_err(|error| {
        ApiError::internal(format!("failed to sync staged zstd {label}: {error}"))
    })?;
    drop(staged_file);

    let service = state.repository_service.clone();
    run_repository_call(move || {
        service.finish_zstd_bulk_pack_upload(
            &repository_index,
            upload,
            payload_bytes,
            &payload_sha256,
        )
    })
    .await
}

pub(super) async fn native_get_commit_tail(
    State(state): State<ServerState>,
    Path((repository_index, commit_tail)): Path<(String, String)>,
    Query(query): Query<CommitExportQuery>,
    vocabulary: Option<axum::Extension<vcs_vocabulary::Vocabulary>>,
) -> Result<Response, ApiError> {
    let service = state.repository_service.clone();
    let commit_id =
        vcs_vocabulary::request_commit_id(&parse_commit_tail(&commit_tail)?, vocabulary)?;
    let owner_commit_id = commit_id.clone();
    let owner_repository_index = parse_canonical_index(&repository_index, "repository_index")?;
    let operational = state.operational_binary.clone();
    let payload =
        run_repository_call(move || service.export_commit(&repository_index, &commit_id, query))
            .await?;
    let owner = task::spawn_blocking(move || {
        operational.commit_workflow_owner(owner_repository_index, &owner_commit_id)
    })
    .await
    .map_err(|error| ApiError::internal(format!("Commit owner read worker failed: {error}")))?
    .map_err(|error| ApiError::internal(error.to_string()))?;
    let mut payload = payload;
    payload["workflow_owner"] = owner;
    Ok(ok_json(payload).into_response())
}

#[cfg(test)]
mod request_bounds_tests {
    use super::*;

    #[test]
    fn repository_control_decode_keeps_defaults_and_the_bulk_transport_budget() {
        let normal: BranchUpdateRequest =
            parse_json_body(br#"{"head_snapshot_id":null}"#, "Branch update payload").unwrap();
        assert!(normal.head_commit_id.is_none());
        assert!(normal.expected_head_commit_id.is_none());
        assert!(parse_json_body::<BranchUpdateRequest>(
            br#"{"head_snapshot_id":3}"#,
            "Branch update payload"
        )
        .is_err());
        let large = serde_json::to_vec(&json!({"head_snapshot_id":"x".repeat(
            ait_server_core::foundation::request_json::CONTROL_JSON_MAX_BYTES)}))
        .unwrap();
        assert!(parse_json_body::<BranchUpdateRequest>(&large, "Branch update payload").is_err());
        // The same valid JSON remains accepted under the pre-existing bulk
        // transport ceiling; archive/pack compatibility is not narrowed.
        let bulk: JsonValue = parse_json_body_with_limit(
            &large,
            "zstd bulk commit payload",
            NATIVE_ZSTD_BULK_BODY_LIMIT_BYTES,
        )
        .unwrap();
        assert_eq!(
            bulk["head_snapshot_id"].as_str().unwrap().len(),
            ait_server_core::foundation::request_json::CONTROL_JSON_MAX_BYTES
        );
    }
}
