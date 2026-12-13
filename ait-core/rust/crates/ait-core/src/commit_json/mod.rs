use crate::commit_identity::{native_commit_id, public_commit_id};
use crate::commit_store::CommitRecord;
use crate::json_support::{json, JsonMap, JsonValue};
use crate::local_snapshot::SnapshotFileRow as CommitFileRow;
use crate::object_diff::{self, BlobReader, CommitReader, ObjectReader};
use crate::plan_http_client::{
    build_plan_http_request_spec, configured_repository_authority_path_segment,
    encode_path_segment, PlanHttpClientConfig, PlanHttpClientError, PlanHttpClientResult,
    PlanHttpRequestSpec,
};
use reqwest::Method;
use std::collections::BTreeMap;

pub struct CommitJson<S> {
    store: S,
}

/// Public Rust compatibility spelling for the native commit codec.
pub type SnapshotJson<S> = CommitJson<S>;

impl<S> CommitJson<S> {
    pub fn new(store: S) -> Self {
        Self { store }
    }
}

impl CommitJson<()> {
    pub fn stateless() -> Self {
        Self::new(())
    }
}

impl<S> CommitJson<S> {
    /// Encode the unchanged native record shape used by storage and frozen packages.
    /// HTTP vocabulary projection belongs to the negotiated transport boundary.
    pub fn commit_record_payload(&self, commit: &CommitRecord) -> JsonValue {
        let _ = &self.store;
        json!({
            "snapshot_id": &commit.snapshot_id,
            "parent_snapshot_ids": &commit.parent_snapshot_ids,
            "primary_parent_snapshot_id": &commit.primary_parent_snapshot_id,
            "parent_snapshot_id": &commit.parent_snapshot_id,
            "root_tree_pack_id": &commit.root_tree_pack_id,
            "root_entry_ordinal": &commit.root_entry_ordinal,
            "manifest_hash": &commit.manifest_hash,
            "message": &commit.message,
            "line_name": &commit.line_name,
            "snapshot_kind": &commit.snapshot_kind,
            "file_count": commit.file_count,
            "total_bytes": commit.total_bytes,
            "created_at": &commit.created_at,
        })
    }

    pub fn commit_file_row_payload(&self, row: &CommitFileRow) -> JsonValue {
        let _ = &self.store;
        json!({
            "path": &row.path,
            "blob_id": &row.blob_id,
            "size_bytes": row.size_bytes,
            "mode": &row.mode,
            "sha256": &row.sha256,
        })
    }

    pub fn build_get_remote_commit_request_spec(
        &self,
        config: &PlanHttpClientConfig,
        _repo_name: &str,
        commit_id: &str,
        include_content: bool,
        path: Option<&str>,
    ) -> PlanHttpClientResult<PlanHttpRequestSpec> {
        let _ = &self.store;
        let repository_index = configured_repository_authority_path_segment(config)?;
        let commit_id = encode_path_segment(&canonical_http_commit_id(commit_id)?);
        build_plan_http_request_spec(
            config,
            Method::GET,
            &format!("/v1/native/repository-authorities/{repository_index}/commits/{commit_id}"),
            commit_query_pairs(include_content, path),
            None,
        )
    }

    pub fn build_get_remote_commits_existence_request_spec(
        &self,
        config: &PlanHttpClientConfig,
        _repo_name: &str,
        commit_ids: &[String],
    ) -> PlanHttpClientResult<PlanHttpRequestSpec> {
        let _ = &self.store;
        let repository_index = configured_repository_authority_path_segment(config)?;
        let commit_ids = commit_ids
            .iter()
            .filter_map(|value| normalize_optional_str(Some(value.as_str())))
            .map(|value| canonical_http_commit_id(&value).map(JsonValue::String))
            .collect::<PlanHttpClientResult<Vec<_>>>()?;
        let mut body = JsonMap::new();
        body.insert("commit_ids".to_string(), JsonValue::Array(commit_ids));
        build_plan_http_request_spec(
            config,
            Method::POST,
            &format!("/v1/native/repository-authorities/{repository_index}/commits:exists"),
            Vec::new(),
            Some(JsonValue::Object(body)),
        )
    }

    pub fn commit_manifest_from_object_reader<R: ObjectReader + ?Sized>(
        &self,
        object_reader: &R,
        commit_id: &str,
    ) -> Result<JsonValue, String> {
        let _ = &self.store;
        object_diff::commit_manifest_from_object_reader_impl(object_reader, commit_id)
    }

    pub fn commit_diff_from_readers<R: CommitReader + ?Sized, B: BlobReader + ?Sized>(
        &self,
        commit_reader: &R,
        blob_reader: Option<&B>,
        old_commit_id: Option<&str>,
        new_commit_id: Option<&str>,
        include_text: bool,
        max_bytes: usize,
    ) -> Result<JsonValue, String> {
        let _ = &self.store;
        object_diff::commit_diff_from_readers_impl(
            commit_reader,
            blob_reader,
            old_commit_id,
            new_commit_id,
            include_text,
            max_bytes,
        )
    }

    pub fn commit_diff_from_object_reader<O: ObjectReader + ?Sized, B: BlobReader + ?Sized>(
        &self,
        object_reader: &O,
        blob_reader: Option<&B>,
        old_commit_id: Option<&str>,
        new_commit_id: Option<&str>,
        include_text: bool,
        max_bytes: usize,
    ) -> Result<JsonValue, String> {
        let _ = &self.store;
        object_diff::commit_diff_from_object_reader_impl(
            object_reader,
            blob_reader,
            old_commit_id,
            new_commit_id,
            include_text,
            max_bytes,
        )
    }

    pub fn diff_commit_manifests(
        &self,
        old_files: &JsonValue,
        new_files: &JsonValue,
        old_commit_id: Option<&str>,
        new_commit_id: Option<&str>,
    ) -> Result<JsonValue, String> {
        let _ = &self.store;
        object_diff::diff_commit_manifests_impl(old_files, new_files, old_commit_id, new_commit_id)
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "arguments mirror the stable commit diff request surface"
    )]
    pub fn commit_diff_from_manifests(
        &self,
        old_files: &JsonValue,
        new_files: &JsonValue,
        blob_bytes_by_id: &BTreeMap<String, Vec<u8>>,
        old_commit_id: Option<&str>,
        new_commit_id: Option<&str>,
        include_text: bool,
        max_bytes: usize,
    ) -> Result<JsonValue, String> {
        let _ = &self.store;
        object_diff::commit_diff_from_manifests_impl(
            old_files,
            new_files,
            blob_bytes_by_id,
            old_commit_id,
            new_commit_id,
            include_text,
            max_bytes,
        )
    }
}

// Existing Rust methods retain their native payload and legacy HTTP encodings.
impl<S> CommitJson<S> {
    pub fn snapshot_record_payload(&self, commit: &CommitRecord) -> JsonValue {
        self.commit_record_payload(commit)
    }

    pub fn snapshot_file_row_payload(&self, row: &CommitFileRow) -> JsonValue {
        self.commit_file_row_payload(row)
    }

    pub fn build_get_remote_snapshot_request_spec(
        &self,
        config: &PlanHttpClientConfig,
        _repo_name: &str,
        commit_id: &str,
        include_content: bool,
        path: Option<&str>,
    ) -> PlanHttpClientResult<PlanHttpRequestSpec> {
        let _ = &self.store;
        let repository_index = configured_repository_authority_path_segment(config)?;
        let commit_id =
            encode_path_segment(&require_plan_http_non_empty_text(commit_id, "snapshot_id")?);
        build_plan_http_request_spec(
            config,
            Method::GET,
            &format!("/v1/native/repository-authorities/{repository_index}/snapshots/{commit_id}"),
            commit_query_pairs(include_content, path),
            None,
        )
    }

    pub fn build_get_remote_snapshots_existence_request_spec(
        &self,
        config: &PlanHttpClientConfig,
        _repo_name: &str,
        commit_ids: &[String],
    ) -> PlanHttpClientResult<PlanHttpRequestSpec> {
        let _ = &self.store;
        let repository_index = configured_repository_authority_path_segment(config)?;
        let mut body = JsonMap::new();
        body.insert(
            "snapshot_ids".to_string(),
            JsonValue::Array(
                commit_ids
                    .iter()
                    .filter_map(|value| normalize_optional_str(Some(value.as_str())))
                    .map(JsonValue::String)
                    .collect(),
            ),
        );
        build_plan_http_request_spec(
            config,
            Method::POST,
            &format!("/v1/native/repository-authorities/{repository_index}/snapshots:exists"),
            Vec::new(),
            Some(JsonValue::Object(body)),
        )
    }

    pub fn snapshot_manifest_from_object_reader<R: ObjectReader + ?Sized>(
        &self,
        object_reader: &R,
        commit_id: &str,
    ) -> Result<JsonValue, String> {
        self.commit_manifest_from_object_reader(object_reader, commit_id)
    }

    pub fn snapshot_diff_from_readers<R: CommitReader + ?Sized, B: BlobReader + ?Sized>(
        &self,
        commit_reader: &R,
        blob_reader: Option<&B>,
        old_commit_id: Option<&str>,
        new_commit_id: Option<&str>,
        include_text: bool,
        max_bytes: usize,
    ) -> Result<JsonValue, String> {
        self.commit_diff_from_readers(
            commit_reader,
            blob_reader,
            old_commit_id,
            new_commit_id,
            include_text,
            max_bytes,
        )
    }

    pub fn snapshot_diff_from_object_reader<O: ObjectReader + ?Sized, B: BlobReader + ?Sized>(
        &self,
        object_reader: &O,
        blob_reader: Option<&B>,
        old_commit_id: Option<&str>,
        new_commit_id: Option<&str>,
        include_text: bool,
        max_bytes: usize,
    ) -> Result<JsonValue, String> {
        self.commit_diff_from_object_reader(
            object_reader,
            blob_reader,
            old_commit_id,
            new_commit_id,
            include_text,
            max_bytes,
        )
    }

    pub fn diff_snapshot_manifests(
        &self,
        old_files: &JsonValue,
        new_files: &JsonValue,
        old_commit_id: Option<&str>,
        new_commit_id: Option<&str>,
    ) -> Result<JsonValue, String> {
        self.diff_commit_manifests(old_files, new_files, old_commit_id, new_commit_id)
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "arguments preserve the public Rust compatibility surface"
    )]
    pub fn snapshot_diff_from_manifests(
        &self,
        old_files: &JsonValue,
        new_files: &JsonValue,
        blob_bytes_by_id: &BTreeMap<String, Vec<u8>>,
        old_commit_id: Option<&str>,
        new_commit_id: Option<&str>,
        include_text: bool,
        max_bytes: usize,
    ) -> Result<JsonValue, String> {
        self.commit_diff_from_manifests(
            old_files,
            new_files,
            blob_bytes_by_id,
            old_commit_id,
            new_commit_id,
            include_text,
            max_bytes,
        )
    }
}

fn canonical_http_commit_id(value: &str) -> PlanHttpClientResult<String> {
    let value = require_plan_http_non_empty_text(value, "commit_id")?;
    let native = native_commit_id(&value).map_err(PlanHttpClientError::Invalid)?;
    Ok(public_commit_id(&native).into_owned())
}

fn commit_query_pairs(include_content: bool, path: Option<&str>) -> Vec<(String, String)> {
    let mut query_pairs = Vec::new();
    if !include_content {
        query_pairs.push(("include_content".to_string(), "false".to_string()));
    }
    if let Some(path_value) = normalize_optional_str(path) {
        query_pairs.push(("path".to_string(), path_value));
    }
    query_pairs
}

fn require_plan_http_non_empty_text(value: &str, field: &str) -> PlanHttpClientResult<String> {
    normalize_optional_str(Some(value)).ok_or_else(|| {
        PlanHttpClientError::Invalid(format!("Plan HTTP {field} must not be empty."))
    })
}

fn normalize_optional_str(value: Option<&str>) -> Option<String> {
    let text = value?.trim();
    if text.is_empty() {
        None
    } else {
        Some(text.to_string())
    }
}

#[cfg(test)]
mod tests;
