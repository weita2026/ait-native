use super::*;
#[path = "package_plan.rs"]
mod plan;
use crate::foundation::prepared_ci_runtime::PreparedPackageEvidence;
use crate::foundation::server_operational_job_domain::WorkerJobCompactCiEvidence;
use crate::foundation::server_operational_worker_jobs::PreparedCiPublication;
use crate::foundation::server_operational_worker_jobs::WorkerJobEntry;
use crate::foundation::workflow_package::{PackageHistoryEntry, WorkflowPackageManifest};
use crate::foundation::workflow_package_contract::PackageExpectedIdentity;
use crate::foundation::workflow_package_contract::PackageFinishRequest;

pub struct PreparedWorkflowPackageHistory {
    manifest: WorkflowPackageManifest,
    bindings: Vec<HistoryPromotionPlanBinding>,
    binding_errors: Vec<String>,
}

impl<D> BinaryDbServerWorkflowV0Store<D>
where
    D: ServerRemoteBinaryDb + BinaryDbIndexAppender + Clone + Send + Sync + 'static,
{
    /// Native acceptance survives source cleanup; packet identity and mappings do not.
    pub fn lookup_workflow_package_finish(
        &self,
        job: WorkerJobEntry,
        request: &PackageFinishRequest,
    ) -> Result<Option<JsonValue>, String> {
        self.lookup_workflow_package_finish_with_target(job, request, None)
    }

    pub fn lookup_workflow_package_finish_with_target(
        &self,
        job: WorkerJobEntry,
        request: &PackageFinishRequest,
        target: Option<&crate::foundation::workflow_package_contract::LineTargetPin>,
    ) -> Result<Option<JsonValue>, String> {
        if self.repository_index != Some(request.expected_identity.repository_index)
            || job.key.repository_index != request.expected_identity.repository_index
            || job.key.worker_job_index != request.expected_identity.worker_job_index
            || request.idempotency_key != request.expected_identity.idempotency_key()
        {
            return Err("Accepted package request identity differs".into());
        }
        let Some((patchset, land)) = self.native_package_acceptance(job)? else {
            return Ok(None);
        };
        let read = BinaryDbReadTxn::new(&self.db);
        if self.content_snapshot_id(&read, patchset.base_snapshot_index)?
            != request.expected_identity.base_snapshot_id
            || self.content_snapshot_id(&read, patchset.revision_snapshot_index)?
                != request.expected_identity.revision_snapshot_id
        {
            return Err("Accepted original Job/Patchset identity differs".into());
        }
        let mode = match request.mode.as_str() {
            "direct" => LAND_MODE_DIRECT,
            "merge" => LAND_MODE_MERGE,
            "ff-only" => LAND_MODE_FF_ONLY,
            _ => return Err("Unsupported package finish mode".into()),
        };
        let (line_index, _) = ServerBinaryDbLineStore::<D, 1>::new(self.db.clone())
            .line_by_name(&read, &request.target_line)
            .map_err(|error| error.to_string())?
            .ok_or("Accepted target Line is missing")?;
        if let Some(target) = target {
            target.require(&request.target_line, line_index)?;
        }
        if land.actor_index_plus1.checked_sub(1) != Some(request.actor_key_index)
            || land.target_line_index_plus1.checked_sub(1) != Some(line_index)
            || (land.land_meta & LAND_MODE_MASK) >> 5 != mode
        {
            return Err("Immutable package Land differs from requested acceptance".into());
        }
        let task_id = self.task_id(patchset.task_index);
        // The echoed pin has not re-established the deleted compressed packet.
        // Only the still-owned original response can supply complete mappings.
        Ok(Some(
            json!({"outcome":"incomplete","expected_identity":request.expected_identity,
            "patchset_id":self.patchset_public_id(patchset),
            "submission_id":self.land_id(&task_id,land.land_ordinal),"entries":[]}),
        ))
    }

    fn native_package_acceptance(
        &self,
        job: WorkerJobEntry,
    ) -> Result<Option<(V0PatchsetRecord, V0LandRecord)>, String> {
        use crate::foundation::operational_binary_v0::{
            WORKER_JOB_KIND_PATCHSET_CI, WORKER_JOB_OUTCOME_COMPLETED, WORKER_JOB_STATE_SUCCEEDED,
        };
        let Some(index) = job.record.patchset_index_plus1.checked_sub(1) else {
            return Ok(None);
        };
        if self.repository_index != Some(job.key.repository_index)
            || job.record.job_kind != WORKER_JOB_KIND_PATCHSET_CI
            || job.record.state_kind != WORKER_JOB_STATE_SUCCEEDED
            || job.record.outcome_kind != WORKER_JOB_OUTCOME_COMPLETED
            || job.record.is_tombstoned()
        {
            return Err("Original package Job is not accepted".into());
        }
        let read = BinaryDbReadTxn::new(&self.db);
        let patchset = self
            .read_patchset(&read, index)
            .map_err(|error| error.to_string())?;
        if patchset.ci_worker_job_index_plus1.checked_sub(1) != Some(job.key.worker_job_index) {
            return Err("Accepted original Job/Patchset identity differs".into());
        }
        let (_, land) = self
            .task_successful_receipt(&read, patchset.task_index)?
            .ok_or("Bound original Job has no successful Land")?;
        let task = self
            .read_task(&read, patchset.task_index)
            .map_err(|error| error.to_string())?;
        if task.task_meta & TASK_META_COMPLETED == 0
            || land.patchset_index != index
            || land.pre_land_target_snapshot_index_plus1.checked_sub(1)
                != Some(patchset.base_snapshot_index)
            || land.landed_snapshot_index_plus1.checked_sub(1)
                != Some(patchset.revision_snapshot_index)
        {
            return Err("Immutable package Land differs from its native candidate".into());
        }
        Ok(Some((patchset, land)))
    }

    /// A selected accepted Job proves native receipt facts, never a packet hash.
    pub fn selected_package_job_is_accepted(&self, job: WorkerJobEntry) -> Result<bool, String> {
        Ok(self.native_package_acceptance(job)?.is_some())
    }

    pub fn prepare_workflow_package_history(
        &self,
        manifest: &WorkflowPackageManifest,
        identity: &PackageExpectedIdentity,
    ) -> Result<PreparedWorkflowPackageHistory, String> {
        if self.patchset_codec != PatchsetCodecMode::Frozen {
            return Err("Package finish requires the admitted frozen Patchset codec".into());
        }
        manifest.validate()?;
        if manifest.repository_index != identity.repository_index
            || manifest.base_snapshot_id != identity.base_snapshot_id
            || manifest.revision_snapshot_id != identity.revision_snapshot_id
        {
            return Err("Package history differs from selected execution".into());
        }
        if manifest.publication_entries().count() > MAX_HISTORY_PROMOTION_ENTRIES {
            return Err("Package history exceeds the existing batch bound".into());
        }
        let mut binding_errors = Vec::new();
        let bindings = manifest
            .publication_entries()
            .map(
                |entry| match self.resolve_plan_binding_for_create(&entry.task) {
                    Ok(binding) => binding,
                    Err(error) => {
                        binding_errors.push(format!("{} Plan: {error}", entry.local_task_id));
                        (0, 0, 0)
                    }
                },
            )
            .collect();
        Ok(PreparedWorkflowPackageHistory {
            manifest: manifest.clone(),
            bindings,
            binding_errors,
        })
    }

    fn require_package_source_task<A: ReadV0>(
        &self,
        read: &A,
        entry: &PackageHistoryEntry,
        binding: HistoryPromotionPlanBinding,
        task_index: u32,
    ) -> Result<(), String> {
        let task_id = self.task_id(task_index);
        if entry.expected_remote_task_id.as_deref() != Some(task_id.as_str()) {
            return Err("SOURCE_MAPPING_UNAVAILABLE: existing source requires its exact Remote Task mapping".into());
        }
        let task = self
            .read_task(read, task_index)
            .map_err(|error| error.to_string())?;
        let payload = WorkflowBinaryV0Codec::decode_task_payload(
            &read
                .read_payload_v0(
                    WorkflowBinaryV0Codec::task_payload_file(),
                    task.payload_offset,
                    u32::from(task.payload_len),
                )
                .map_err(|error| error.to_string())?,
        )
        .map_err(|error| error.to_string())?;
        if task.origin_plan_revision_index_plus1 != binding.0
            || task.plan_item_index_plus1 != binding.1
            || payload.title != Self::required_text(&entry.task, "title")?
            || payload.intent != Self::required_text(&entry.task, "intent")?
        {
            return Err(
                "Package source conflicts with its immutable Remote Task/Plan mapping".into(),
            );
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    pub fn publish_workflow_package_in_write<F: BinaryDbFsyncPolicy>(
        &self,
        tx: &mut BinaryDbWriteTxn<'_, D, F>,
        prepared: PreparedWorkflowPackageHistory,
        identity: &PackageExpectedIdentity,
        actor_key_index: u32,
        ci: WorkerJobCompactCiEvidence,
        actions: &[PreparedPackageEvidence],
        mode: &str,
    ) -> Result<PreparedCiPublication<JsonValue>, String> {
        self.publish_workflow_package_with_target_in_write(
            tx,
            prepared,
            identity,
            actor_key_index,
            ci,
            actions,
            mode,
            None,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn publish_workflow_package_with_target_in_write<F: BinaryDbFsyncPolicy>(
        &self,
        tx: &mut BinaryDbWriteTxn<'_, D, F>,
        prepared: PreparedWorkflowPackageHistory,
        identity: &PackageExpectedIdentity,
        actor_key_index: u32,
        ci: WorkerJobCompactCiEvidence,
        actions: &[PreparedPackageEvidence],
        mode: &str,
        original_target_index: Option<u32>,
    ) -> Result<PreparedCiPublication<JsonValue>, String> {
        let actor = self.request_actor_in_write(
            tx,
            json!({"actor_key_index":actor_key_index})
                .as_object()
                .expect("Actor input"),
        )?;
        let package = &prepared.manifest;
        if package.repository_index != identity.repository_index
            || package.base_snapshot_id != identity.base_snapshot_id
            || package.revision_snapshot_id != identity.revision_snapshot_id
        {
            return Err("Publication package execution differs".into());
        }
        let summary = package
            .summary
            .as_deref()
            .ok_or("AGGREGATE_DESCRIPTION_REQUIRED: supply the original aggregate description")?;
        let now = Self::now_s()?;
        let (target_index, line) = ServerBinaryDbLineStore::<D, 1>::new(self.db.clone())
            .line_by_name_in_write(tx, &package.target_line)
            .map_err(|error| error.to_string())?
            .ok_or("Package target Line is missing")?;
        if line.is_archived() || line.is_tombstone() {
            return Err("TARGET_LINE_UNAVAILABLE: original package target is not active".into());
        }
        match original_target_index {
            Some(original) if original != target_index => {
                return Err(
                    "EXPECTED_TARGET_MISMATCH: original package target Line was replaced".into(),
                );
            }
            None if package.target_line != "main" => {
                return Err(
                    "TARGET_BINDING_UNAVAILABLE: package has no original target identity".into(),
                );
            }
            _ => {}
        }
        let tested_base = self.snapshot_index_in_history_write(
            tx,
            &package.base_snapshot_id,
            "tested package base",
        )?;
        let tested_revision = self.snapshot_index_in_history_write(
            tx,
            &package.revision_snapshot_id,
            "tested package revision",
        )?;
        if line.head_snapshot_index() != Some(tested_base) {
            return Err("STALE_TARGET_LINE: tested package base moved".into());
        }
        let conversion = self.convert_package(tx, &prepared)?;
        let attestations = actions.iter().filter(|a| a.request.operation == crate::foundation::workflow_package_contract::PackageEvidenceOperation::Attestation).count();
        if attestations > conversion.attestation_slots {
            return Err("Attestation64/Task capacity exhausted".into());
        }
        self.prepare_history_promotion_write_set(tx)?;
        tx.prepare_write_set(
            &[ServerBinaryLineCodec::<1>::record_file()],
            &[ServerBinaryLineCodec::<1>::payload_file()],
            &[ServerBinaryLineCodec::<1>::name_index()],
        )
        .map_err(|e| e.to_string())?;
        let lines = ServerBinaryDbLineStore::<D, 1>::new(self.db.clone());
        let mut mappings = Vec::new();
        let mut final_task = None;
        for ((entry, &binding), resolved) in package
            .publication_entries()
            .zip(&prepared.bindings)
            .zip(conversion.entries)
        {
            let task_index = if resolved.existing {
                resolved.task_index
            } else {
                let (index, _) = self.append_task_in_write(
                    tx,
                    &entry.task,
                    binding.0,
                    binding.1,
                    binding.2,
                    now,
                    PayloadSyncBoundary::TransactionCommit,
                    0,
                )?;
                if index != resolved.task_index {
                    return Err("Symbolic Task allocation changed under publication lock".into());
                }
                index
            };
            let mut changes = BTreeMap::new();
            let mut change_mappings = Vec::new();
            let mut newly_materialized = BTreeMap::new();
            for (change, resolved) in entry.changes.iter().zip(resolved.changes) {
                let owner = if let Some(owner) = resolved.existing {
                    owner
                } else {
                    let fork = self.snapshot_index_in_history_write(
                        tx,
                        &resolved.fork,
                        "projected Change fork",
                    )?;
                    if lines
                        .line_by_name_in_write(tx, &resolved.base)
                        .map_err(|e| e.to_string())?
                        .is_none()
                    {
                        lines
                            .create_line_in_tx(tx, &resolved.base, fork + 1, now)
                            .map_err(|e| e.to_string())?;
                    }
                    lines
                        .materialize_package_line_in_tx(tx, &resolved.base, fork, now, false)
                        .map_err(|e| e.to_string())?;
                    let mut payload = change.change.clone();
                    payload.insert("base_line".into(), json!(resolved.base));
                    let (index, _) = self.append_change_with_fork_in_write(
                        tx,
                        &payload,
                        task_index,
                        &self.task_id(task_index),
                        now,
                        Some(fork + 1),
                        PayloadSyncBoundary::PackageMaterialization,
                        0,
                    )?;
                    newly_materialized.insert(resolved.base, fork);
                    WorkflowOwner {
                        task_index,
                        change: Some((
                            index,
                            self.read_change(tx, index).map_err(|e| e.to_string())?,
                        )),
                    }
                };
                change_mappings.push(json!({"local_change_ref":change.local_change_ref,"remote_change_ref":self.owner_ref(owner)}));
                changes.insert(change.local_change_ref.as_str(), owner);
            }
            for (name, fork) in newly_materialized {
                lines
                    .materialize_package_line_in_tx(tx, &name, fork, now, true)
                    .map_err(|e| e.to_string())?;
            }
            for snapshot in &entry.snapshots {
                let index = self.snapshot_index_in_history_write(
                    tx,
                    &snapshot.snapshot_id,
                    "source owned Snapshot",
                )?;
                let owner = match snapshot.local_change_ref.as_deref() {
                    None => WorkflowOwner {
                        task_index,
                        change: None,
                    },
                    Some(r) => *changes.get(r).ok_or("Source Snapshot Change missing")?,
                };
                if let Some(existing) = conversion.owners.get(&snapshot.snapshot_id) {
                    if existing.task_index != owner.task_index
                        || existing.change.map(|(i, _)| i) != owner.change.map(|(i, _)| i)
                    {
                        return Err("Source Snapshot exact numeric owner conflicts".into());
                    }
                } else {
                    self.append_numeric_snapshot_link(tx, owner, index, 0)?;
                }
            }
            mappings.push(json!({"local_task_id":entry.local_task_id,"remote_task_id":self.task_id(task_index),"changes":change_mappings}));
            final_task = Some(WorkflowOwner {
                task_index,
                change: None,
            });
        }
        let owner = final_task.ok_or("Package has no final source Task")?;
        let index = self.append_candidate_in_write(
            tx,
            owner,
            tested_base,
            tested_revision,
            summary,
            &package.author_mode,
            now,
            actor,
        )?;
        let mut patchset = self
            .read_patchset(tx, index)
            .map_err(|error| error.to_string())?;
        let patchset_id = self.patchset_public_id(patchset);
        patchset.ci_worker_job_index_plus1 = identity
            .worker_job_index
            .checked_add(1)
            .ok_or("Worker Job index exceeds bounds")?;
        patchset.ci_completed_at_s = ci.ci_completed_at_s;
        patchset.ci_run_seq = ci.ci_run_seq;
        patchset.ci_selected_suite_count = ci.selected_suite_count;
        patchset.ci_suite_result_count = ci.suite_result_count;
        patchset.ci_blocking_failure_count = ci.blocking_failure_count;
        patchset.ci_status_bits = ci.status_bits().map_err(|error| error.to_string())?;
        tx.overwrite_record(
            WorkflowBinaryV0Codec::patchset_file(),
            index,
            &WorkflowBinaryV0Codec::encode_frozen_patchset(
                Self::frozen_patchset_from_logical(patchset, patchset.ci_worker_job_index_plus1)
                    .map_err(|error| error.to_string())?,
            )
            .map_err(|error| error.to_string())?,
        )
        .map_err(|error| error.to_string())?;
        let owner_ref = self.owner_ref(owner);
        self.transfer_package_evidence_in_write(
            tx,
            &owner_ref,
            &patchset_id,
            &package.author_mode,
            actions,
        )?;
        self.evaluate_policy_in_write(tx, &patchset_id, now)?;
        let formal = json!({"contract":"task-land-atomic-guarded/v2","actor_key_index":actor_key_index,"idempotency_key":identity.idempotency_key(),"task_or_change_ref":owner_ref,
            "target_line":package.target_line,"mode":mode,"patchset_id":patchset_id,"expected_head_snapshot_id":package.base_snapshot_id,
            "expected_identity":{"repository_index":identity.repository_index,"patchset_id":patchset_id,"base_snapshot_id":identity.base_snapshot_id,"revision_snapshot_id":identity.revision_snapshot_id}});
        let (_, land_index, _) = self.submit_land_in_write(tx, &owner_ref, &formal, true)?;
        let land = WorkflowBinaryV0Codec::decode_land(
            &tx.read_record(WorkflowBinaryV0Codec::land_file(), land_index)
                .map_err(|error| error.to_string())?,
        )
        .map_err(|error| error.to_string())?;
        Ok(PreparedCiPublication {
            result: json!({"outcome":"confirmed","expected_identity":identity,"patchset_id":patchset_id,"submission_id":self.land_id(&self.task_id(owner.task_index),land.land_ordinal),"entries":mappings}),
            patchset_index: index,
            land_index,
        })
    }
}
