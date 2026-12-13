use super::*;
use crate::foundation::workflow_binary_v0_adapter::BinaryDbServerWorkflowV0Store;

const MAX_ZSTD_BULK_MUTATIONS: usize = 100_000;

fn ensure_zstd_bulk_mutation_capacity(
    requested_mutation_count: usize,
) -> Result<(), NativeRepositoryError> {
    if requested_mutation_count > MAX_ZSTD_BULK_MUTATIONS {
        return Err(NativeRepositoryError::bad_request(format!(
            "zstd bulk write set has {requested_mutation_count} mutations, maximum is {MAX_ZSTD_BULK_MUTATIONS}"
        )));
    }
    Ok(())
}

impl<D> BinaryDbNativeRepositoryService<D>
where
    D: ServerRemoteBinaryDb + Clone,
{
    pub fn new(db: D) -> Self {
        Self {
            db,
            default_branch: default_main_branch(),
            id_namespace_prefix: "BIN".to_string(),
            commit_capture_authority: None,
            created_at: now_rfc3339(),
            pull_catalog_cache: Arc::new(BinaryZstdPullCatalogCache::default()),
        }
    }

    pub fn with_default_branch(mut self, default_branch: impl Into<String>) -> Self {
        self.default_branch = default_branch.into();
        self
    }

    /// Supplied by numeric Repository routing, never by an HTTP payload.
    pub fn with_commit_capture_authority(mut self, index: u32, namespace: String) -> Self {
        self.commit_capture_authority = Some((index, namespace));
        self
    }

    pub fn db(&self) -> &D {
        &self.db
    }

    pub fn invalidate_zstd_pull_catalog(&self) -> Result<(), NativeRepositoryError> {
        let mut current = self.pull_catalog_cache.current.lock().map_err(|_| {
            NativeRepositoryError::internal("Binary DB pull catalog cache lock is poisoned")
        })?;
        *current = None;
        Ok(())
    }

    #[cfg(test)]
    pub fn zstd_pull_catalog_build_count_for_test(&self) -> u64 {
        self.pull_catalog_cache
            .build_count
            .load(std::sync::atomic::Ordering::Relaxed)
    }

    pub(super) fn repo_name(&self) -> &str {
        self.db.repo_name().as_str()
    }

    pub(super) fn repo_id(&self) -> &str {
        self.db.repo_id().as_str()
    }

    pub(super) fn content_branches(
        &self,
    ) -> ServerBinaryDbLineStore<D, SERVER_CONTENT_BINARY_LAYOUT_ID>
    where
        D: Clone,
    {
        ServerBinaryDbLineStore::new(self.db.clone())
    }

    pub(super) fn content_commits(
        &self,
    ) -> ServerBinaryDbSnapshotStore<D, SERVER_CONTENT_BINARY_LAYOUT_ID>
    where
        D: Clone,
    {
        ServerBinaryDbSnapshotStore::new(self.db.clone())
    }

    pub(super) fn repository_content(&self) -> ServerBinaryRepositoryContentStore<D>
    where
        D: Clone,
    {
        ServerBinaryRepositoryContentStore::new(self.db.clone())
    }

    pub(super) fn ensure_repository(&self, repo_name: &str) -> Result<(), NativeRepositoryError> {
        let repo_name = normalize_required_text(repo_name, "repo_name")?;
        if repo_name == self.repo_name() {
            Ok(())
        } else {
            Err(NativeRepositoryError::not_found(format!(
                "Unknown repository: {repo_name}"
            )))
        }
    }

    #[cfg(test)]
    pub(super) fn ensure_test_fixture_authority(&self) -> Result<(), NativeRepositoryError> {
        if self.db.authority_mode().is_test_fixture() {
            Ok(())
        } else {
            Err(NativeRepositoryError::conflict(
                "Binary DB fixture seeding requires test-fixture authority",
            ))
        }
    }

    pub(super) fn repository_payload(&self) -> Result<JsonValue, NativeRepositoryError> {
        let row = RepositoryRow {
            repo_name: self.repo_name().to_string(),
            repo_id: self.repo_id().to_string(),
            default_branch: self.default_branch.clone(),
            lifecycle_state: "active".to_string(),
            id_namespace_prefix: self.id_namespace_prefix.clone(),
            policy_json: "{}".to_string(),
            created_at: self.created_at.clone(),
            updated_at: self.created_at.clone(),
        };
        let mut payload = repository_json(row);
        if self.commit_capture_authority.is_some() {
            payload["snapshot_capture_binding_contract"] = json!("ait.snapshot_capture_binding.v2");
        }
        let object = payload.as_object_mut().ok_or_else(|| {
            NativeRepositoryError::internal("repository payload must be a JSON object")
        })?;
        object.insert(
            REPOSITORY_PACK_STORAGE_PAYLOAD_FIELD.to_string(),
            binary_repository_pack_storage_payload_json(&self.db)?,
        );
        Ok(payload)
    }

    pub(super) fn unsupported(operation: &str) -> NativeRepositoryError {
        NativeRepositoryError::internal(format!(
            "Binary DB native repository service does not implement {operation} yet"
        ))
    }
}

impl<D> NativeRepositoryService for BinaryDbNativeRepositoryService<D>
where
    D: ServerRemoteBinaryDb + BinaryDbIndexAppender + Clone + Send + Sync + 'static,
{
    fn create_repository(
        &self,
        request: RepositoryCreateRequest,
    ) -> Result<JsonValue, NativeRepositoryError> {
        let repo_name = normalize_required_text(&request.repo_name, "repo_name")?;
        if repo_name != self.repo_name() {
            return Err(NativeRepositoryError::conflict(format!(
                "Binary DB native repository service is configured for repository {}, not {repo_name}",
                self.repo_name()
            )));
        }
        let default_branch = normalize_required_text(&request.default_branch, "default_line")?;
        if default_branch != self.default_branch {
            return Err(NativeRepositoryError::bad_request(format!(
                "Binary DB native repository service default line is {}, not {default_branch}",
                self.default_branch
            )));
        }
        self.ensure_default_branch()?;
        self.repository_payload()
    }

    fn list_repositories(&self) -> Result<JsonValue, NativeRepositoryError> {
        Ok(JsonValue::Array(vec![self.repository_payload()?]))
    }

    fn get_repository(&self, repo_name: &str) -> Result<JsonValue, NativeRepositoryError> {
        self.ensure_repository(repo_name)?;
        self.repository_payload()
    }

    fn get_repository_by_id(&self, repo_id: &str) -> Result<JsonValue, NativeRepositoryError> {
        let repo_id = normalize_required_text(repo_id, "repo_id")?;
        if repo_id != self.repo_id() {
            return Err(NativeRepositoryError::not_found(format!(
                "Unknown repository id: {repo_id}"
            )));
        }
        self.repository_payload()
    }

    fn list_branches(&self, repo_name: &str) -> Result<JsonValue, NativeRepositoryError> {
        self.ensure_repository(repo_name)?;
        let branches = self
            .latest_branches_by_name(repo_name)?
            .into_iter()
            .map(|(branch_name, value)| {
                binary_branch_response(&value, self.repo_id(), &branch_name)
            })
            .collect::<Result<Vec<_>, _>>()?;
        Ok(JsonValue::Array(branches))
    }

    fn get_branch(
        &self,
        repo_name: &str,
        branch_name: &str,
    ) -> Result<JsonValue, NativeRepositoryError> {
        self.ensure_repository(repo_name)?;
        let branch_name = normalize_required_text(branch_name, "line_name")?;
        let value = self.latest_branch_value(repo_name, &branch_name)?;
        binary_branch_response(&value, self.repo_id(), &branch_name)
    }

    fn update_branch(
        &self,
        repo_name: &str,
        branch_name: &str,
        request: BranchUpdateRequest,
    ) -> Result<JsonValue, NativeRepositoryError> {
        self.ensure_repository(repo_name)?;
        let branch_name = normalize_required_text(branch_name, "line_name")?;
        crate::foundation::workflow_package::require_ordinary_remote_branch(&branch_name)
            .map_err(NativeRepositoryError::bad_request)?;
        let head_commit_id = normalize_optional_text(request.head_commit_id);
        let expected_head_commit_id = normalize_optional_text(request.expected_head_commit_id);

        let read = BinaryDbReadTxn::new_bounded_for_scope(&self.db, BinaryDbReadScope::CONTENT);
        let head_snapshot_index_plus1 = match head_commit_id.as_deref() {
            Some(commit_id) => self
                .content_commits()
                .snapshot_by_id(&read, commit_id)
                .map_err(binary_native_repository_store_error)?
                .map(|(index, _)| index.saturating_add(1))
                .ok_or_else(|| {
                    NativeRepositoryError::not_found(format!("Unknown Commit: {commit_id}"))
                })?,
            None => 0,
        };
        let current = self
            .content_branches()
            .line_by_name(&read, &branch_name)
            .map_err(binary_native_repository_store_error)?;
        let current_value = match current.as_ref() {
            Some((index, record)) => {
                Some(self.native_branch_value(&read, *index, &branch_name, record)?)
            }
            None => None,
        };
        let current_head = current_value.as_ref().and_then(binary_branch_head);
        if let Some(expected) = expected_head_commit_id.as_deref() {
            if current_head.as_deref() != Some(expected) {
                return Err(NativeRepositoryError::bad_request(format!(
                    "Branch {branch_name} head advanced before update: expected {expected:?}, got {:?}",
                    current_head
                )));
            }
        }
        if current
            .as_ref()
            .is_some_and(|(_, record)| record.is_archived())
        {
            return Err(NativeRepositoryError::bad_request(format!(
                "Branch {branch_name} is archived and cannot move"
            )));
        }

        require_remote_sync_branch_update_authority(
            &self.default_branch,
            &branch_name,
            current_head.as_deref(),
            head_commit_id.as_deref(),
        )?;
        if current.is_some() && current_head == head_commit_id {
            drop(read);
            return self.get_branch(repo_name, &branch_name);
        }

        drop(read);
        let timestamp_s = now_timestamp_s();
        match current {
            Some((_, record)) => {
                self.content_branches()
                    .set_line_head_if_current(
                        &branch_name,
                        &record,
                        head_snapshot_index_plus1,
                        timestamp_s,
                    )
                    .map_err(binary_native_repository_store_error)?;
            }
            None => {
                self.content_branches()
                    .create_line(&branch_name, head_snapshot_index_plus1, timestamp_s)
                    .map_err(binary_native_repository_store_error)?;
            }
        }
        self.get_branch(repo_name, &branch_name)
    }

    fn close_branch(
        &self,
        repo_name: &str,
        branch_name: &str,
        request: BranchCloseRequest,
    ) -> Result<JsonValue, NativeRepositoryError> {
        self.ensure_repository(repo_name)?;
        if request.status.trim() != "archived" {
            return Err(NativeRepositoryError::bad_request(format!(
                "Unsupported line status: {:?}",
                request.status
            )));
        }
        let branch_name = normalize_required_text(branch_name, "line_name")?;
        crate::foundation::workflow_package::require_ordinary_remote_branch(&branch_name)
            .map_err(NativeRepositoryError::bad_request)?;
        if branch_name == self.default_branch {
            return Err(NativeRepositoryError::bad_request(format!(
                "Default line {branch_name} cannot be archived"
            )));
        }
        let read = BinaryDbReadTxn::new_bounded_for_scope(&self.db, BinaryDbReadScope::CONTENT);
        let (_, current) = self
            .content_branches()
            .line_by_name(&read, &branch_name)
            .map_err(binary_native_repository_store_error)?
            .ok_or_else(|| {
                NativeRepositoryError::not_found(format!(
                    "Unknown Branch {branch_name} for repository {repo_name}"
                ))
            })?;
        if current.is_archived() {
            return self.get_branch(repo_name, &branch_name);
        }
        drop(read);
        self.content_branches()
            .archive_line_if_current(&branch_name, &current, now_timestamp_s())
            .map_err(binary_native_repository_store_error)?;
        self.get_branch(repo_name, &branch_name)
    }

    fn retire_repository(
        &self,
        _repo_name: &str,
        _request: RetireRepositoryRequest,
    ) -> Result<JsonValue, NativeRepositoryError> {
        Err(Self::unsupported("retire_repository"))
    }

    fn commit_existence(
        &self,
        repo_name: &str,
        request: CommitExistsRequest,
    ) -> Result<JsonValue, NativeRepositoryError> {
        self.ensure_repository(repo_name)?;
        let normalized = request
            .commit_ids
            .into_iter()
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty())
            .collect::<Vec<_>>();
        let read = BinaryDbReadTxn::new_bounded_for_scope(&self.db, BinaryDbReadScope::CONTENT);
        let mut present_set = BTreeSet::new();
        for commit_id in &normalized {
            if self
                .content_commits()
                .snapshot_by_id(&read, commit_id)
                .map_err(binary_native_repository_store_error)?
                .is_some()
            {
                present_set.insert(commit_id.clone());
            }
        }
        let present = normalized
            .iter()
            .filter(|value| present_set.contains(value.as_str()))
            .cloned()
            .collect::<Vec<_>>();
        let missing = normalized
            .iter()
            .filter(|value| !present_set.contains(value.as_str()))
            .cloned()
            .collect::<Vec<_>>();
        Ok(json!({
            "repo_name": repo_name,
            "checked_snapshots": normalized.len(),
            "present": present,
            "missing": missing,
        }))
    }

    fn zstd_bulk_plan(
        &self,
        repo_name: &str,
        request: JsonValue,
    ) -> Result<JsonValue, NativeRepositoryError> {
        self.ensure_repository(repo_name)?;
        let contract = RemoteSyncPlanJson::stateless();
        let plan_request = contract.zstd_bulk_plan_request(&request)?;
        let mut present_commit_ids = BTreeSet::new();
        {
            let read = BinaryDbReadTxn::new_bounded_for_scope(&self.db, BinaryDbReadScope::CONTENT);
            for commit_id in &plan_request.commit_ids {
                if self
                    .content_commits()
                    .snapshot_by_id(&read, commit_id)
                    .map_err(binary_native_repository_store_error)?
                    .is_some()
                {
                    present_commit_ids.insert(commit_id.clone());
                }
            }
        }
        let mut present_object_pack_ids = BTreeSet::new();
        let mut present_tree_pack_ids = BTreeSet::new();
        {
            let content = self.repository_content();
            for pack_id in &plan_request.object_pack_ids {
                let ready = content
                    .object_pack(pack_id)
                    .map_err(binary_native_repository_store_error)?
                    .is_some();
                if ready {
                    present_object_pack_ids.insert(pack_id.clone());
                }
            }
            for pack_id in &plan_request.tree_pack_ids {
                let ready = content
                    .tree_pack(pack_id)
                    .map_err(binary_native_repository_store_error)?
                    .is_some();
                if ready {
                    present_tree_pack_ids.insert(pack_id.clone());
                }
            }
        }
        Ok(contract.zstd_bulk_plan_response(
            repo_name,
            &plan_request,
            &RemoteSyncZstdBulkPlanPresence {
                present_commit_ids,
                present_object_pack_ids,
                present_tree_pack_ids,
            },
        ))
    }

    fn put_zstd_bulk_object_pack(
        &self,
        repo_name: &str,
        pack_id: &str,
        pack_bytes: Vec<u8>,
    ) -> Result<JsonValue, NativeRepositoryError> {
        self.ensure_repository(repo_name)?;
        self.put_binary_zstd_pack(repo_name, pack_id, pack_bytes, false)
    }

    fn begin_zstd_bulk_pack_upload(
        &self,
        repo_name: &str,
        pack_id: &str,
        kind: NativeZstdPackKind,
    ) -> Result<NativeZstdPackUpload, NativeRepositoryError> {
        self.begin_binary_zstd_pack_upload(repo_name, pack_id, kind)
    }

    fn finish_zstd_bulk_pack_upload(
        &self,
        repo_name: &str,
        upload: NativeZstdPackUpload,
        payload_bytes: u64,
        payload_sha256: &str,
    ) -> Result<JsonValue, NativeRepositoryError> {
        self.finish_binary_zstd_pack_upload(repo_name, upload, payload_bytes, payload_sha256)
    }

    fn get_zstd_bulk_object_pack(
        &self,
        repo_name: &str,
        pack_id: &str,
    ) -> Result<Vec<u8>, NativeRepositoryError> {
        self.ensure_repository(repo_name)?;
        validate_pack_id_segment(pack_id)?;
        let value = self.latest_binary_zstd_record(
            repo_name,
            BINARY_ZSTD_OBJECT_PACK_KIND,
            "pack_id",
            pack_id,
            "object pack",
        )?;
        if binary_json_text(&value, "pack_format").as_deref()
            != Some(REMOTE_SYNC_ZSTD_OBJECT_PACK_FORMAT_V1)
        {
            return Err(NativeRepositoryError::bad_request(format!(
                "Object pack {pack_id} has unsupported pack_format {:?}",
                binary_json_text(&value, "pack_format").unwrap_or_default()
            )));
        }
        let bytes = self.read_zstd_pack_payload(&value, false, pack_id)?;
        let (index, detected_checksum) = zstd_pack_index_from_bytes(&bytes, pack_id, false)?;
        let metadata = binary_zstd_pack_metadata_object(&value, false);
        validate_remote_sync_uploaded_zstd_pack_index_metadata(
            &index,
            &metadata,
            pack_id,
            false,
            detected_checksum.as_deref(),
        )?;
        Ok(bytes)
    }

    fn put_zstd_bulk_tree_pack(
        &self,
        repo_name: &str,
        pack_id: &str,
        pack_bytes: Vec<u8>,
    ) -> Result<JsonValue, NativeRepositoryError> {
        self.ensure_repository(repo_name)?;
        self.put_binary_zstd_pack(repo_name, pack_id, pack_bytes, true)
    }

    fn get_zstd_bulk_tree_pack(
        &self,
        repo_name: &str,
        pack_id: &str,
    ) -> Result<Vec<u8>, NativeRepositoryError> {
        self.ensure_repository(repo_name)?;
        validate_pack_id_segment(pack_id)?;
        let value = self.latest_binary_zstd_record(
            repo_name,
            BINARY_ZSTD_TREE_PACK_KIND,
            "pack_id",
            pack_id,
            "tree pack",
        )?;
        if binary_json_text(&value, "pack_format").as_deref()
            != Some(REMOTE_SYNC_ZSTD_TREE_PACK_FORMAT_V1)
        {
            return Err(NativeRepositoryError::bad_request(format!(
                "Tree pack {pack_id} has unsupported pack_format {:?}",
                binary_json_text(&value, "pack_format").unwrap_or_default()
            )));
        }
        let bytes = self.read_zstd_pack_payload(&value, true, pack_id)?;
        let (index, detected_checksum) = zstd_pack_index_from_bytes(&bytes, pack_id, true)?;
        let metadata = binary_zstd_pack_metadata_object(&value, true);
        validate_remote_sync_uploaded_zstd_pack_index_metadata(
            &index,
            &metadata,
            pack_id,
            true,
            detected_checksum.as_deref(),
        )?;
        Ok(bytes)
    }

    fn get_zstd_import_manifest(
        &self,
        repo_name: &str,
        commit_id: &str,
    ) -> Result<JsonValue, NativeRepositoryError> {
        self.ensure_repository(repo_name)?;
        let commit_id = normalize_required_text(commit_id, "snapshot_id")?;
        let commit = self.latest_commit_value(repo_name, &commit_id)?;
        let commit_row = binary_zstd_import_manifest_commit_row(&commit)?;
        let content = self.binary_zstd_import_manifest_content(repo_name, &commit)?;
        Ok(
            RemoteSyncZstdImportManifestJson::stateless().zstd_import_manifest_response(
                repo_name,
                &commit_id,
                commit_row,
                content.object_packs,
                content.tree_packs,
                content.blob_locators,
                content.tree_locators,
            ),
        )
    }

    fn get_zstd_pull_manifest(
        &self,
        repo_name: &str,
        request: JsonValue,
    ) -> Result<JsonValue, NativeRepositoryError> {
        self.ensure_repository(repo_name)?;
        let request = RemoteSyncPlanJson::stateless().zstd_pull_manifest_request(&request)?;
        let (commits, boundary_commit_ids, content) = self.binary_zstd_pull_manifest_parts(
            repo_name,
            &request.head_commit_id,
            &request.have_commit_ids,
        )?;
        let commit_rows = commits
            .iter()
            .map(binary_zstd_import_manifest_commit_row)
            .collect::<Result<Vec<_>, _>>()?;
        Ok(
            RemoteSyncZstdImportManifestJson::stateless().zstd_pull_manifest_response(
                repo_name,
                &request.head_commit_id,
                boundary_commit_ids,
                commit_rows,
                content.object_packs,
                content.tree_packs,
                content.blob_locators,
                content.tree_locators,
            ),
        )
    }

    fn commit_zstd_bulk(
        &self,
        repo_name: &str,
        request: JsonValue,
    ) -> Result<JsonValue, NativeRepositoryError> {
        #[cfg(feature = "perfetto-tracing")]
        let _trace =
            crate::perfetto_trace::PerfettoRange::new("ait.server.remote_sync.zstd_commit");
        let started = std::time::Instant::now();
        let commit_once = || -> Result<JsonValue, NativeRepositoryError> {
            let contract = RemoteSyncCommitJson::stateless();
            let request_object = contract.zstd_bulk_commit_object(&request)?;
            let workflow = if self.commit_capture_authority.is_some() {
                self.commit_capture_workflow_store()?
            } else {
                BinaryDbServerWorkflowV0Store::new_frozen(self.db.clone())
            };
            workflow
                .request_actor(request_object)
                .map_err(NativeRepositoryError::bad_request)?;
            #[cfg(feature = "perfetto-tracing")]
            let ensure_repository_trace = crate::perfetto_trace::PerfettoRange::new(
                "ait.server.remote_sync.zstd_commit.ensure_repository",
            );
            self.ensure_repository(repo_name)?;
            #[cfg(feature = "perfetto-tracing")]
            drop(ensure_repository_trace);

            #[cfg(feature = "perfetto-tracing")]
            let decode_validate_trace = crate::perfetto_trace::PerfettoRange::new(
                "ait.server.remote_sync.zstd_commit.decode_validate",
            );
            let capture_binding = request_object.get("capture_binding");
            if request_object.get("contract").and_then(JsonValue::as_str)
                == Some("ait.remote_sync.zstd_bulk.capture.v1")
                && capture_binding.is_none()
            {
                return Err(NativeRepositoryError::bad_request(
                    "Capture contract requires capture_binding",
                ));
            }
            if capture_binding.is_some()
                && (request_object.get("contract").and_then(JsonValue::as_str)
                    != Some("ait.remote_sync.zstd_bulk.capture.v1")
                    || self.commit_capture_authority.is_none())
            {
                return Err(NativeRepositoryError::bad_request(
                    "Unsupported Commit capture authority contract",
                ));
            }
            let object_pack_values =
                contract.zstd_bulk_commit_values(request_object, "object_packs")?;
            let tree_pack_values =
                contract.zstd_bulk_commit_values(request_object, "tree_packs")?;
            let blob_locator_values =
                contract.zstd_bulk_commit_values(request_object, "blob_locators")?;
            let tree_locator_values =
                contract.zstd_bulk_commit_values(request_object, "tree_locators")?;
            let commit_values = contract.zstd_bulk_commit_values(request_object, "snapshots")?;
            if let Some(binding) = capture_binding {
                let id = binding["snapshot_id"].as_str().ok_or_else(|| {
                    NativeRepositoryError::bad_request("Capture Commit ID is required")
                })?;
                if commit_values
                    .iter()
                    .filter(|row| row["snapshot_id"].as_str() == Some(id))
                    .count()
                    != 1
                    || request_object
                        .get("line_update")
                        .is_some_and(|v| !v.is_null())
                {
                    return Err(NativeRepositoryError::bad_request("Capture must name exactly one supplied Commit and cannot update a remote Branch"));
                }
            }
            let requested_mutation_count = object_pack_values
                .len()
                .saturating_add(tree_pack_values.len())
                .saturating_add(blob_locator_values.len())
                .saturating_add(tree_locator_values.len())
                .saturating_add(commit_values.len())
                .saturating_add(usize::from(request_object.contains_key("line_update")));
            ensure_zstd_bulk_mutation_capacity(requested_mutation_count)?;
            let branch_update = contract.branch_update_request(request_object)?;
            if let Some((branch_name, request)) = branch_update.as_ref() {
                let current_branch = self.latest_branch_value_optional(repo_name, branch_name)?;
                require_remote_sync_branch_update_authority(
                    &self.default_branch,
                    branch_name,
                    current_branch
                        .as_ref()
                        .and_then(binary_branch_head)
                        .as_deref(),
                    request.head_commit_id.as_deref(),
                )?;
            }
            #[cfg(feature = "perfetto-tracing")]
            drop(decode_validate_trace);

            #[cfg(feature = "perfetto-tracing")]
            let prefetch_trace = crate::perfetto_trace::PerfettoRange::new(
                "ait.server.remote_sync.zstd_commit.prefetch_read_set",
            );
            let read_set = self.prefetch_binary_zstd_commit_read_set(
                repo_name,
                &object_pack_values,
                &tree_pack_values,
                &blob_locator_values,
                &tree_locator_values,
                &commit_values,
                branch_update.as_ref(),
            )?;
            #[cfg(feature = "perfetto-tracing")]
            drop(prefetch_trace);

            #[cfg(feature = "perfetto-tracing")]
            let prepare_trace = crate::perfetto_trace::PerfettoRange::new(
                "ait.server.remote_sync.zstd_commit.prepare",
            );
            let mut object_pack_indexes = BTreeMap::new();
            let mut tree_pack_indexes = BTreeMap::new();
            let mut request_identities = BTreeSet::new();
            let mut metadata_mutations = Vec::new();
            let mut commit_mutations = Vec::new();
            let mut upserted_object_packs = 0_i64;
            let mut skipped_object_packs = 0_i64;
            #[cfg(feature = "perfetto-tracing")]
            let prepare_object_packs_trace = crate::perfetto_trace::PerfettoRange::new(
                "ait.server.remote_sync.zstd_commit.prepare.object_packs",
            );
            for value in object_pack_values {
                let object = json_object(value, "object_packs[]")?;
                let pack_id = required_json_text(object, "pack_id")
                    .map_err(NativeRepositoryError::bad_request)?;
                if !request_identities.insert(format!("{BINARY_ZSTD_OBJECT_PACK_KIND}:{pack_id}")) {
                    return Err(NativeRepositoryError::bad_request(format!(
                        "duplicate object pack {pack_id} in zstd bulk request"
                    )));
                }
                let (index, mutation) =
                    self.prepare_binary_zstd_pack_from_commit(repo_name, object, false, &read_set)?;
                object_pack_indexes.insert(pack_id, index);
                if let Some(mutation) = mutation {
                    metadata_mutations.push(mutation);
                    upserted_object_packs += 1;
                } else {
                    skipped_object_packs += 1;
                }
            }
            #[cfg(feature = "perfetto-tracing")]
            drop(prepare_object_packs_trace);

            let mut upserted_tree_packs = 0_i64;
            let mut skipped_tree_packs = 0_i64;
            #[cfg(feature = "perfetto-tracing")]
            let prepare_tree_packs_trace = crate::perfetto_trace::PerfettoRange::new(
                "ait.server.remote_sync.zstd_commit.prepare.tree_packs",
            );
            for value in tree_pack_values {
                let object = json_object(value, "tree_packs[]")?;
                let pack_id = required_json_text(object, "pack_id")
                    .map_err(NativeRepositoryError::bad_request)?;
                if !request_identities.insert(format!("{BINARY_ZSTD_TREE_PACK_KIND}:{pack_id}")) {
                    return Err(NativeRepositoryError::bad_request(format!(
                        "duplicate tree pack {pack_id} in zstd bulk request"
                    )));
                }
                let (index, mutation) =
                    self.prepare_binary_zstd_pack_from_commit(repo_name, object, true, &read_set)?;
                tree_pack_indexes.insert(pack_id, index);
                if let Some(mutation) = mutation {
                    metadata_mutations.push(mutation);
                    upserted_tree_packs += 1;
                } else {
                    skipped_tree_packs += 1;
                }
            }
            #[cfg(feature = "perfetto-tracing")]
            drop(prepare_tree_packs_trace);

            let mut upserted_blobs = 0_i64;
            #[cfg(feature = "perfetto-tracing")]
            let prepare_blob_locators_trace = crate::perfetto_trace::PerfettoRange::new(
                "ait.server.remote_sync.zstd_commit.prepare.blob_locators",
            );
            for value in blob_locator_values {
                let object = json_object(value, "blob_locators[]")?;
                let blob_id = required_json_text(object, "blob_id")
                    .map_err(NativeRepositoryError::bad_request)?;
                if !request_identities.insert(format!("{BINARY_ZSTD_BLOB_LOCATOR_KIND}:{blob_id}"))
                {
                    return Err(NativeRepositoryError::bad_request(format!(
                        "duplicate blob locator {blob_id} in zstd bulk request"
                    )));
                }
                if let Some(mutation) = self.prepare_binary_zstd_blob_locator(
                    repo_name,
                    object,
                    &mut object_pack_indexes,
                    &read_set,
                )? {
                    metadata_mutations.push(mutation);
                    upserted_blobs += 1;
                }
            }
            #[cfg(feature = "perfetto-tracing")]
            drop(prepare_blob_locators_trace);

            let mut upserted_trees = 0_i64;
            #[cfg(feature = "perfetto-tracing")]
            let prepare_tree_locators_trace = crate::perfetto_trace::PerfettoRange::new(
                "ait.server.remote_sync.zstd_commit.prepare.tree_locators",
            );
            for value in tree_locator_values {
                let object = json_object(value, "tree_locators[]")?;
                let tree_id = required_json_text(object, "tree_id")
                    .map_err(NativeRepositoryError::bad_request)?;
                if !request_identities.insert(format!("{BINARY_ZSTD_TREE_LOCATOR_KIND}:{tree_id}"))
                {
                    return Err(NativeRepositoryError::bad_request(format!(
                        "duplicate tree locator {tree_id} in zstd bulk request"
                    )));
                }
                if let Some(mutation) = self.prepare_binary_zstd_tree_locator(
                    repo_name,
                    object,
                    &mut tree_pack_indexes,
                    &read_set,
                )? {
                    metadata_mutations.push(mutation);
                    upserted_trees += 1;
                }
            }
            #[cfg(feature = "perfetto-tracing")]
            drop(prepare_tree_locators_trace);

            let mut incoming_seen = BTreeSet::new();
            let mut upserted_commits = 0_i64;
            let mut skipped_commits = 0_i64;
            #[cfg(feature = "perfetto-tracing")]
            let prepare_commits_trace = crate::perfetto_trace::PerfettoRange::new(
                "ait.server.remote_sync.zstd_commit.prepare.snapshots",
            );
            for value in commit_values {
                let object = json_object(value, "snapshots[]")?;
                let commit_id = required_json_text(object, "snapshot_id")
                    .map_err(NativeRepositoryError::bad_request)?;
                if !request_identities.insert(format!("snapshot:{commit_id}")) {
                    return Err(NativeRepositoryError::bad_request(format!(
                        "duplicate snapshot {commit_id} in zstd bulk request"
                    )));
                }
                if let Some(mutation) = self.prepare_binary_zstd_commit(
                    repo_name,
                    object,
                    &mut tree_pack_indexes,
                    &incoming_seen,
                    &read_set,
                )? {
                    commit_mutations.push(mutation);
                    upserted_commits += 1;
                } else {
                    skipped_commits += 1;
                }
                incoming_seen.insert(commit_id);
            }
            #[cfg(feature = "perfetto-tracing")]
            drop(prepare_commits_trace);

            #[cfg(feature = "perfetto-tracing")]
            let prepare_branch_guard_trace = crate::perfetto_trace::PerfettoRange::new(
                "ait.server.remote_sync.zstd_commit.prepare.line_guard",
            );
            let branch_write = match branch_update.as_ref() {
                Some((branch_name, branch_request)) => {
                    let target = normalize_optional_text(branch_request.head_commit_id.clone())
                        .ok_or_else(|| {
                            NativeRepositoryError::bad_request(
                                "zstd bulk Branch update requires head_snapshot_id",
                            )
                        })?;
                    if !incoming_seen.contains(&target) && read_set.commit(&target)?.is_none() {
                        return Err(NativeRepositoryError::not_found(format!(
                            "Unknown Commit: {target}"
                        )));
                    }
                    let current_branch = read_set.branch(branch_name)?;
                    let current_head = current_branch.and_then(binary_branch_head);
                    require_remote_sync_branch_update_authority(
                        &self.default_branch,
                        branch_name,
                        current_head.as_deref(),
                        Some(&target),
                    )?;
                    if current_head.as_deref() == Some(target.as_str()) {
                        None
                    } else {
                        if let Some(expected) =
                            normalize_optional_text(branch_request.expected_head_commit_id.clone())
                        {
                            if current_head.as_deref() != Some(expected.as_str()) {
                                return Err(NativeRepositoryError::conflict(format!(
                                    "STALE_REMOTE_SYNC_LINE: {branch_name} expected {expected:?}, current {current_head:?}"
                                )));
                            }
                        }
                        Some(if current_branch.is_some() {
                            ServerBinaryRemoteSyncLineWrite::Update
                        } else {
                            ServerBinaryRemoteSyncLineWrite::Create
                        })
                    }
                }
                None => None,
            };
            #[cfg(feature = "perfetto-tracing")]
            drop(prepare_branch_guard_trace);
            #[cfg(feature = "perfetto-tracing")]
            drop(prepare_trace);

            #[cfg(feature = "perfetto-tracing")]
            let writer_admission_trace = crate::perfetto_trace::PerfettoRange::new(
                "ait.server.remote_sync.zstd_commit.writer_admission",
            );
            let mut tx = BinaryDbWriteTxn::begin_serving(
                &self.db,
                BinaryDbCommandScope::ServerSnapshotCapture,
            )
            .map_err(binary_native_repository_store_error)?;
            let actor_index_plus1 = workflow
                .request_actor_in_write(&tx, request_object)
                .map_err(NativeRepositoryError::bad_request)?;
            if let Some((branch_name, request)) = &branch_update {
                self.require_public_branch_update_in_write(&tx, branch_name, request)?;
            }
            let capture_was_existing = match capture_binding {
                Some(binding) => self
                    .content_commits()
                    .snapshot_by_id_in_write(
                        &tx,
                        binding["snapshot_id"].as_str().ok_or_else(|| {
                            NativeRepositoryError::bad_request("Capture Commit ID is required")
                        })?,
                    )
                    .map_err(binary_native_repository_store_error)?
                    .is_some(),
                None => false,
            };
            for mutation in &commit_mutations {
                workflow
                    .require_fresh_task_capture_binding(
                        &tx,
                        &mutation.commit_id,
                        mutation.value["line_name"].as_str().unwrap_or("main"),
                        capture_binding.and_then(|binding| binding["snapshot_id"].as_str()),
                    )
                    .map_err(NativeRepositoryError::bad_request)?;
            }
            #[cfg(feature = "perfetto-tracing")]
            drop(writer_admission_trace);

            #[cfg(feature = "perfetto-tracing")]
            let transaction_mutation_trace = crate::perfetto_trace::PerfettoRange::new(
                "ait.server.remote_sync.zstd_commit.transaction_mutation",
            );
            let mut object_packs = Vec::new();
            let mut tree_packs = Vec::new();
            let mut blob_locators = Vec::new();
            let mut tree_locators = Vec::new();
            for mutation in metadata_mutations {
                match mutation.kind {
                    BINARY_ZSTD_OBJECT_PACK_KIND => object_packs.push(mutation.value),
                    BINARY_ZSTD_TREE_PACK_KIND => tree_packs.push(mutation.value),
                    BINARY_ZSTD_BLOB_LOCATOR_KIND => blob_locators.push(mutation.value),
                    BINARY_ZSTD_TREE_LOCATOR_KIND => tree_locators.push(mutation.value),
                    other => {
                        return Err(NativeRepositoryError::internal(format!(
                            "unsupported typed Binary DB content mutation {other}"
                        )))
                    }
                }
            }
            let content = self.repository_content();
            #[cfg(feature = "perfetto-tracing")]
            let prepare_write_set_trace = crate::perfetto_trace::PerfettoRange::new(
                "ait.server.remote_sync.zstd_commit.transaction_prepare_write_set",
            );
            content
                .prepare_remote_sync_write_set(
                    &mut tx,
                    !object_packs.is_empty(),
                    !tree_packs.is_empty(),
                    !commit_mutations.is_empty(),
                    branch_write,
                )
                .map_err(binary_native_repository_store_error)?;
            #[cfg(feature = "perfetto-tracing")]
            drop(prepare_write_set_trace);

            #[cfg(feature = "perfetto-tracing")]
            let content_append_trace = crate::perfetto_trace::PerfettoRange::new(
                "ait.server.remote_sync.zstd_commit.transaction_mutation.content_append",
            );
            let object_pack_groups = object_packs
                .iter()
                .map(|pack| {
                    let pack_id = binary_json_text(pack, "pack_id").ok_or_else(|| {
                        NativeRepositoryError::internal("object pack mutation is missing pack_id")
                    })?;
                    let locators = blob_locators
                        .iter()
                        .filter(|locator| {
                            binary_json_text(locator, "pack_id").as_deref()
                                == Some(pack_id.as_str())
                        })
                        .cloned()
                        .collect::<Vec<_>>();
                    Ok((pack, locators))
                })
                .collect::<Result<Vec<_>, NativeRepositoryError>>()?;
            let object_pack_batch = object_pack_groups
                .iter()
                .map(|(pack, locators)| (*pack, locators.as_slice()))
                .collect::<Vec<_>>();
            content
                .append_object_packs_in_tx(&mut tx, &object_pack_batch)
                .map_err(binary_native_repository_store_error)?;
            let tree_pack_groups = tree_packs
                .iter()
                .map(|pack| {
                    let pack_id = binary_json_text(pack, "pack_id").ok_or_else(|| {
                        NativeRepositoryError::internal("tree pack mutation is missing pack_id")
                    })?;
                    let locators = tree_locators
                        .iter()
                        .filter(|locator| {
                            binary_json_text(locator, "tree_pack_id").as_deref()
                                == Some(pack_id.as_str())
                        })
                        .cloned()
                        .collect::<Vec<_>>();
                    Ok((pack, locators))
                })
                .collect::<Result<Vec<_>, NativeRepositoryError>>()?;
            let tree_pack_batch = tree_pack_groups
                .iter()
                .map(|(pack, locators)| (*pack, locators.as_slice()))
                .collect::<Vec<_>>();
            content
                .append_tree_packs_in_tx(&mut tx, &tree_pack_batch)
                .map_err(binary_native_repository_store_error)?;
            #[cfg(feature = "perfetto-tracing")]
            drop(content_append_trace);

            #[cfg(feature = "perfetto-tracing")]
            let commit_append_trace = crate::perfetto_trace::PerfettoRange::new(
                "ait.server.remote_sync.zstd_commit.transaction_mutation.snapshot_append",
            );
            for mutation in commit_mutations {
                self.upsert_commit_value_in_tx(
                    &mut tx,
                    repo_name,
                    &mutation.commit_id,
                    &mutation.value,
                    if capture_binding.and_then(|binding| binding["snapshot_id"].as_str())
                        == Some(mutation.commit_id.as_str())
                    {
                        actor_index_plus1
                    } else {
                        0
                    },
                )?;
            }
            if let Some(binding) = capture_binding {
                self.commit_capture_workflow_store()?
                    .record_commit_capture_in_write(
                        &mut tx,
                        binding,
                        capture_was_existing,
                        actor_index_plus1,
                    )
                    .map_err(NativeRepositoryError::bad_request)?;
            }
            #[cfg(feature = "perfetto-tracing")]
            drop(commit_append_trace);

            #[cfg(feature = "perfetto-tracing")]
            let branch_update_trace = crate::perfetto_trace::PerfettoRange::new(
                "ait.server.remote_sync.zstd_commit.transaction_mutation.line_update",
            );
            let branch_head_updated_after_ingest = match branch_update.as_ref() {
                Some((branch_name, branch_request)) => {
                    self.update_branch_in_tx(&mut tx, repo_name, branch_name, branch_request)?
                }
                None => false,
            };
            #[cfg(feature = "perfetto-tracing")]
            drop(branch_update_trace);
            #[cfg(feature = "perfetto-tracing")]
            drop(transaction_mutation_trace);

            #[cfg(feature = "perfetto-tracing")]
            let transaction_commit_trace = crate::perfetto_trace::PerfettoRange::new(
                "ait.server.remote_sync.zstd_commit.transaction_commit",
            );
            // Clear before the durable commit point while the Content writer
            // still excludes new readers. Existing readers retain a complete
            // immutable old catalog; the first later reader builds the new one.
            self.invalidate_zstd_pull_catalog()?;
            tx.commit().map_err(binary_native_repository_store_error)?;
            #[cfg(feature = "perfetto-tracing")]
            drop(transaction_commit_trace);

            #[cfg(feature = "perfetto-tracing")]
            let response_branch_read_trace = crate::perfetto_trace::PerfettoRange::new(
                "ait.server.remote_sync.zstd_commit.response_line_read",
            );
            let remote_branch = match branch_update {
                Some((branch_name, _)) => self.get_branch(repo_name, &branch_name)?,
                None => JsonValue::Null,
            };
            #[cfg(feature = "perfetto-tracing")]
            drop(response_branch_read_trace);
            Ok(
                contract.zstd_bulk_commit_response(RemoteSyncZstdBulkCommitResponse {
                    repo_name: repo_name.to_string(),
                    repo_id: self.repo_id().to_string(),
                    upserted_object_packs,
                    skipped_object_packs,
                    upserted_tree_packs,
                    skipped_tree_packs,
                    upserted_blobs,
                    upserted_trees,
                    upserted_commits,
                    skipped_commits,
                    remote_branch,
                    branch_head_updated_after_ingest,
                }),
            )
        };
        loop {
            match commit_once() {
                Err(error)
                    if error.kind == NativeRepositoryErrorKind::ServiceUnavailable
                        && error.message.contains("Binary DB writer is active")
                        && started.elapsed() < std::time::Duration::from_secs(30) =>
                {
                    #[cfg(feature = "perfetto-tracing")]
                    let _retry_sleep_trace = crate::perfetto_trace::PerfettoRange::new(
                        "ait.server.remote_sync.zstd_commit.retry_sleep",
                    );
                    std::thread::sleep(std::time::Duration::from_millis(10));
                }
                result => return result,
            }
        }
    }

    fn export_commit(
        &self,
        repo_name: &str,
        commit_id: &str,
        query: CommitExportQuery,
    ) -> Result<JsonValue, NativeRepositoryError> {
        self.ensure_repository(repo_name)?;
        let commit_id = normalize_required_text(commit_id, "snapshot_id")?;
        let value = self.latest_commit_value(repo_name, &commit_id)?;
        let files = self.commit_files_for_value(&value)?;
        binary_commit_export_json(&value, files, &query)
    }

    fn materialize_commit(
        &self,
        repo_name: &str,
        commit_id: &str,
        destination: &Path,
    ) -> Result<JsonValue, NativeRepositoryError> {
        self.ensure_repository(repo_name)?;
        let commit_id = normalize_required_text(commit_id, "snapshot_id")?;
        self.materialize_native_commit(repo_name, &commit_id, destination, None)
    }

    fn materialize_commit_paths(
        &self,
        repo_name: &str,
        commit_id: &str,
        destination: &Path,
        relative_paths: &[PathBuf],
    ) -> Result<JsonValue, NativeRepositoryError> {
        self.ensure_repository(repo_name)?;
        let commit_id = normalize_required_text(commit_id, "snapshot_id")?;
        self.materialize_native_commit(repo_name, &commit_id, destination, Some(relative_paths))
    }

    fn materialize_commit_manifest_entries(
        &self,
        repo_name: &str,
        commit_id: &str,
        destination: &Path,
        entries: &[CommitManifestFileEntry],
    ) -> Result<JsonValue, NativeRepositoryError> {
        self.ensure_repository(repo_name)?;
        let commit_id = normalize_required_text(commit_id, "snapshot_id")?;
        self.materialize_canonical_manifest_entries(repo_name, &commit_id, destination, entries)
    }
}

#[cfg(test)]
mod capacity_tests {
    use super::*;

    #[test]
    fn zstd_bulk_capacity_admits_release_history_and_retains_upper_bound() {
        assert!(ensure_zstd_bulk_mutation_capacity(22_016).is_ok());
        assert!(ensure_zstd_bulk_mutation_capacity(MAX_ZSTD_BULK_MUTATIONS).is_ok());

        let error = ensure_zstd_bulk_mutation_capacity(MAX_ZSTD_BULK_MUTATIONS + 1)
            .expect_err("a write set above the bounded maximum must fail closed");
        assert_eq!(error.kind, NativeRepositoryErrorKind::BadRequest);
        assert_eq!(
            error.message,
            "zstd bulk write set has 100001 mutations, maximum is 100000"
        );
    }
}
