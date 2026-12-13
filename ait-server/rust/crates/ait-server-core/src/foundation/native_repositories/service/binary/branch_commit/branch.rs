use super::*;

impl<D> BinaryDbNativeRepositoryService<D>
where
    D: ServerRemoteBinaryDb + BinaryDbIndexAppender + Clone,
{
    pub fn ensure_default_branch(&self) -> Result<(), NativeRepositoryError> {
        crate::foundation::workflow_package::require_ordinary_remote_branch(&self.default_branch)
            .map_err(NativeRepositoryError::bad_request)?;
        if !self.default_branch_exists()? {
            self.content_branches()
                .create_line(&self.default_branch, 0, now_timestamp_s())
                .map_err(binary_native_repository_store_error)?;
        }
        Ok(())
    }

    pub(in super::super) fn current_branches(
        &self,
        repo_name: &str,
    ) -> Result<Vec<JsonValue>, NativeRepositoryError> {
        self.ensure_repository(repo_name)?;
        let read = BinaryDbReadTxn::new_bounded_for_scope(&self.db, BinaryDbReadScope::CONTENT);
        let mut values = Vec::new();
        for (index, branch_name, record) in self
            .content_branches()
            .all_lines(&read)
            .map_err(binary_native_repository_store_error)?
        {
            values.push(self.native_branch_value(&read, index, &branch_name, &record)?);
        }
        Ok(values)
    }

    pub(in super::super) fn latest_branches_by_name(
        &self,
        repo_name: &str,
    ) -> Result<BTreeMap<String, JsonValue>, NativeRepositoryError> {
        let mut latest = BTreeMap::new();
        for value in self.current_branches(repo_name)? {
            if let Some(branch_name) = binary_branch_name(&value, repo_name) {
                latest.insert(branch_name, value);
            }
        }
        Ok(latest)
    }

    pub(in super::super) fn latest_branch_value(
        &self,
        repo_name: &str,
        branch_name: &str,
    ) -> Result<JsonValue, NativeRepositoryError> {
        self.latest_branch_value_optional(repo_name, branch_name)?
            .ok_or_else(|| {
                NativeRepositoryError::not_found(format!(
                    "Unknown Branch {branch_name} for repository {repo_name}"
                ))
            })
    }

    pub(in super::super) fn latest_branch_value_optional(
        &self,
        repo_name: &str,
        branch_name: &str,
    ) -> Result<Option<JsonValue>, NativeRepositoryError> {
        self.ensure_repository(repo_name)?;
        let read = BinaryDbReadTxn::new_bounded_for_scope(&self.db, BinaryDbReadScope::CONTENT);
        self.latest_branch_value_optional_with_read(&read, repo_name, branch_name)
    }

    pub(in super::super) fn latest_branch_value_optional_with_read(
        &self,
        read: &BinaryDbReadTxn<'_, D>,
        repo_name: &str,
        branch_name: &str,
    ) -> Result<Option<JsonValue>, NativeRepositoryError> {
        self.ensure_repository(repo_name)?;
        let Some((index, record)) = self
            .content_branches()
            .line_by_name(read, branch_name)
            .map_err(binary_native_repository_store_error)?
        else {
            return Ok(None);
        };
        Ok(Some(self.native_branch_value(
            read,
            index,
            branch_name,
            &record,
        )?))
    }

    pub(in super::super) fn native_branch_value(
        &self,
        read: &BinaryDbReadTxn<'_, D>,
        branch_index: u32,
        branch_name: &str,
        record: &ServerBinaryLineRecord,
    ) -> Result<JsonValue, NativeRepositoryError> {
        let head_commit_id = match record.head_snapshot_index() {
            Some(index) => {
                let raw = read
                    .read_record(ServerBinarySnapshotCodec::<2>::record_file(), index)
                    .map_err(binary_native_repository_store_error)?;
                let commit = ServerBinarySnapshotCodec::<2>::decode_record(&raw)
                    .map_err(binary_native_repository_store_error)?;
                Some(server_snapshot_id_from_hash48(commit.snapshot_hash48))
            }
            None => None,
        };
        let archived_at = if record.is_archived() {
            JsonValue::String(timestamp_string(record.archived_at_s)?)
        } else {
            JsonValue::Null
        };
        Ok(binary_branch_payload(
            self.repo_name(),
            self.repo_id(),
            &crate::foundation::server_content_binary_db::server_line_id_from_index(branch_index)
                .map_err(binary_native_repository_store_error)?,
            branch_name,
            head_commit_id.as_deref(),
            if record.is_archived() {
                "archived"
            } else {
                "active"
            },
            archived_at,
            JsonValue::String(timestamp_string(record.created_at_s)?),
            timestamp_string(record.updated_at_s)?,
        ))
    }

    pub(in super::super) fn require_public_branch_update_in_write<F>(
        &self,
        tx: &BinaryDbWriteTxn<'_, D, F>,
        branch_name: &str,
        request: &BranchUpdateRequest,
    ) -> Result<(), NativeRepositoryError>
    where
        F: BinaryDbFsyncPolicy,
    {
        let current = self
            .content_branches()
            .line_by_name_in_write(tx, branch_name)
            .map_err(binary_native_repository_store_error)?;
        let current_head = current
            .and_then(|(_, branch)| branch.head_snapshot_index())
            .map(|index| {
                self.content_commits()
                    .snapshot_id_at_in_write(tx, index)
                    .map_err(binary_native_repository_store_error)
            })
            .transpose()?;
        require_remote_sync_branch_update_authority(
            &self.default_branch,
            branch_name,
            current_head.as_deref(),
            request.head_commit_id.as_deref(),
        )
    }

    pub(in super::super) fn update_branch_in_tx<F>(
        &self,
        tx: &mut BinaryDbWriteTxn<'_, D, F>,
        repo_name: &str,
        branch_name: &str,
        request: &BranchUpdateRequest,
    ) -> Result<bool, NativeRepositoryError>
    where
        F: BinaryDbFsyncPolicy,
    {
        self.ensure_repository(repo_name)?;
        let branch_name = normalize_required_text(branch_name, "line_name")?;
        crate::foundation::workflow_package::require_ordinary_remote_branch(&branch_name)
            .map_err(NativeRepositoryError::bad_request)?;
        self.require_public_branch_update_in_write(tx, &branch_name, request)?;
        let target_commit_id =
            normalize_optional_text(request.head_commit_id.clone()).ok_or_else(|| {
                NativeRepositoryError::bad_request(
                    "zstd bulk Branch update requires head_snapshot_id",
                )
            })?;
        let (target_commit_index, _) = self
            .content_commits()
            .snapshot_by_id_in_write(tx, &target_commit_id)
            .map_err(binary_native_repository_store_error)?
            .ok_or_else(|| {
                NativeRepositoryError::not_found(format!("Unknown Commit: {target_commit_id}"))
            })?;
        let current = self
            .content_branches()
            .line_by_name_in_write(tx, &branch_name)
            .map_err(binary_native_repository_store_error)?;
        let Some((_, current)) = current else {
            if let Some(expected) = normalize_optional_text(request.expected_head_commit_id.clone())
            {
                return Err(NativeRepositoryError::conflict(format!(
                    "STALE_REMOTE_SYNC_LINE: {branch_name} expected {expected:?}, current None"
                )));
            }
            let head_snapshot_index_plus1 =
                target_commit_index.checked_add(1).ok_or_else(|| {
                    NativeRepositoryError::internal("canonical Commit index exceeds u32")
                })?;
            self.content_branches()
                .create_line_in_tx(
                    tx,
                    &branch_name,
                    head_snapshot_index_plus1,
                    now_timestamp_s(),
                )
                .map_err(binary_native_repository_store_error)?;
            return Ok(true);
        };
        if current.head_snapshot_index() == Some(target_commit_index) {
            return Ok(false);
        }
        let current_head = current
            .head_snapshot_index()
            .map(|index| {
                self.content_commits()
                    .snapshot_id_at_in_write(tx, index)
                    .map_err(binary_native_repository_store_error)
            })
            .transpose()?;
        if let Some(expected) =
            normalize_optional_text(request.expected_head_commit_id.clone()).as_deref()
        {
            if current_head.as_deref() != Some(expected) {
                return Err(NativeRepositoryError::conflict(format!(
                    "STALE_REMOTE_SYNC_LINE: {branch_name} expected {expected:?}, current {current_head:?}"
                )));
            }
        }
        self.content_branches()
            .set_line_head_in_tx(
                tx,
                &branch_name,
                current.head_snapshot_index(),
                target_commit_index,
                now_timestamp_s(),
            )
            .map_err(binary_native_repository_store_error)?;
        Ok(true)
    }

    pub(in super::super) fn default_branch_exists(&self) -> Result<bool, NativeRepositoryError> {
        Ok(self
            .latest_branch_value_optional(self.repo_name(), &self.default_branch)?
            .is_some())
    }
}
