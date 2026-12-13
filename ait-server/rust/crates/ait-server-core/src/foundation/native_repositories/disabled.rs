use super::api::{
    BranchCloseRequest, BranchUpdateRequest, CommitExistsRequest, CommitExportQuery,
    CommitManifestFileEntry, NativeRepositoryError, NativeRepositoryService,
    RepositoryCreateRequest, RetireRepositoryRequest,
};
use serde_json::Value as JsonValue;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub struct DisabledNativeRepositoryService {
    message: String,
}

impl DisabledNativeRepositoryService {
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }

    fn disabled(&self) -> NativeRepositoryError {
        NativeRepositoryError::internal(self.message.clone())
    }
}

impl NativeRepositoryService for DisabledNativeRepositoryService {
    fn create_repository(
        &self,
        _request: RepositoryCreateRequest,
    ) -> Result<JsonValue, NativeRepositoryError> {
        Err(self.disabled())
    }

    fn list_repositories(&self) -> Result<JsonValue, NativeRepositoryError> {
        Err(self.disabled())
    }

    fn get_repository(&self, _repo_name: &str) -> Result<JsonValue, NativeRepositoryError> {
        Err(self.disabled())
    }

    fn get_repository_by_id(&self, _repo_id: &str) -> Result<JsonValue, NativeRepositoryError> {
        Err(self.disabled())
    }

    fn list_branches(&self, _repo_name: &str) -> Result<JsonValue, NativeRepositoryError> {
        Err(self.disabled())
    }

    fn get_branch(
        &self,
        _repo_name: &str,
        _branch_name: &str,
    ) -> Result<JsonValue, NativeRepositoryError> {
        Err(self.disabled())
    }

    fn update_branch(
        &self,
        _repo_name: &str,
        _branch_name: &str,
        _request: BranchUpdateRequest,
    ) -> Result<JsonValue, NativeRepositoryError> {
        Err(self.disabled())
    }

    fn close_branch(
        &self,
        _repo_name: &str,
        _branch_name: &str,
        _request: BranchCloseRequest,
    ) -> Result<JsonValue, NativeRepositoryError> {
        Err(self.disabled())
    }

    fn retire_repository(
        &self,
        _repo_name: &str,
        _request: RetireRepositoryRequest,
    ) -> Result<JsonValue, NativeRepositoryError> {
        Err(self.disabled())
    }

    fn commit_existence(
        &self,
        _repo_name: &str,
        _request: CommitExistsRequest,
    ) -> Result<JsonValue, NativeRepositoryError> {
        Err(self.disabled())
    }

    fn zstd_bulk_plan(
        &self,
        _repo_name: &str,
        _request: JsonValue,
    ) -> Result<JsonValue, NativeRepositoryError> {
        Err(self.disabled())
    }

    fn put_zstd_bulk_object_pack(
        &self,
        _repo_name: &str,
        _pack_id: &str,
        _pack_bytes: Vec<u8>,
    ) -> Result<JsonValue, NativeRepositoryError> {
        Err(self.disabled())
    }

    fn get_zstd_bulk_object_pack(
        &self,
        _repo_name: &str,
        _pack_id: &str,
    ) -> Result<Vec<u8>, NativeRepositoryError> {
        Err(self.disabled())
    }

    fn put_zstd_bulk_tree_pack(
        &self,
        _repo_name: &str,
        _pack_id: &str,
        _pack_bytes: Vec<u8>,
    ) -> Result<JsonValue, NativeRepositoryError> {
        Err(self.disabled())
    }

    fn get_zstd_bulk_tree_pack(
        &self,
        _repo_name: &str,
        _pack_id: &str,
    ) -> Result<Vec<u8>, NativeRepositoryError> {
        Err(self.disabled())
    }

    fn get_zstd_import_manifest(
        &self,
        _repo_name: &str,
        _commit_id: &str,
    ) -> Result<JsonValue, NativeRepositoryError> {
        Err(self.disabled())
    }

    fn commit_zstd_bulk(
        &self,
        _repo_name: &str,
        _request: JsonValue,
    ) -> Result<JsonValue, NativeRepositoryError> {
        Err(self.disabled())
    }

    fn export_commit(
        &self,
        _repo_name: &str,
        _commit_id: &str,
        _query: CommitExportQuery,
    ) -> Result<JsonValue, NativeRepositoryError> {
        Err(self.disabled())
    }

    fn materialize_commit(
        &self,
        _repo_name: &str,
        _commit_id: &str,
        _destination: &Path,
    ) -> Result<JsonValue, NativeRepositoryError> {
        Err(self.disabled())
    }

    fn materialize_commit_paths(
        &self,
        _repo_name: &str,
        _commit_id: &str,
        _destination: &Path,
        _relative_paths: &[PathBuf],
    ) -> Result<JsonValue, NativeRepositoryError> {
        Err(self.disabled())
    }

    fn materialize_commit_manifest_entries(
        &self,
        _repo_name: &str,
        _commit_id: &str,
        _destination: &Path,
        _entries: &[CommitManifestFileEntry],
    ) -> Result<JsonValue, NativeRepositoryError> {
        Err(self.disabled())
    }
}
