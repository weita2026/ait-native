use super::task_change::PayloadSyncBoundary;
use super::*;

const HISTORY_PROMOTION_CONTRACT: &str = "history-promotion-prepare/v3";
const CORRECTION_PREPARE_CONTRACT: &str = "history-promotion-correction-prepare/v2";
const MAX_HISTORY_PROMOTION_ENTRIES: usize = 64;
type HistoryPromotionPlanBinding = (u32, u32, u64);

#[path = "history_promotion_package.rs"]
mod package;

#[derive(Clone, Debug)]
pub(super) struct HistorySnapshotDag {
    snapshot_count: u32,
    snapshot_records: BTreeMap<u32, ServerBinarySnapshotRecord>,
    parent_edges_by_child: BTreeMap<u32, Vec<(u16, u32)>>,
}

pub(super) fn patchset_governance_projection(summary: &str) -> (&'static str, bool) {
    // Legacy machine summaries are only a compatibility fence. Their parsed
    // contents never grant a native role, source mapping or governance right.
    if crate::foundation::patchset_summary::validate_patchset_summary(summary).is_ok() {
        ("remote_patchset", true)
    } else {
        ("legacy_summary_unknown", false)
    }
}

impl<D> BinaryDbServerWorkflowV0Store<D>
where
    D: ServerRemoteBinaryDb + BinaryDbIndexAppender + Clone + Send + Sync + 'static,
{
    fn read_candidate_description<A: ReadV0>(
        &self,
        read: &A,
        record: V0PatchsetRecord,
    ) -> Result<String, String> {
        let raw = read
            .read_payload_v0(
                WorkflowBinaryV0Codec::patchset_summary_file(),
                record.summary_offset,
                u32::from(record.summary_len),
            )
            .map_err(|error| Self::error("Patchset description read", error))?;
        WorkflowBinaryV0Codec::decode_single_text_payload(&raw, "Patchset summary")
            .map_err(|error| Self::error("Patchset description decode", error))
            .map(str::to_string)
    }

    pub(super) fn require_patchset_governance_authority<A: ReadV0>(
        &self,
        tx: &A,
        patchset_index: u32,
        patchset_id: &str,
        operation: &str,
    ) -> Result<(), String> {
        let record = self
            .read_patchset(tx, patchset_index)
            .map_err(|error| error.to_string())?;
        let summary = self.read_candidate_description(tx, record)?;
        if crate::foundation::patchset_summary::validate_patchset_summary(&summary).is_ok() {
            Ok(())
        } else {
            Err(format!(
                "LEGACY_PATCHSET_QUALIFICATION_UNAVAILABLE: Patchset {patchset_id} has an unsupported legacy description; {operation} requires explicit sourced package preparation."
            ))
        }
    }

    fn snapshot_index_in_history_write<F>(
        &self,
        tx: &BinaryDbWriteTxn<'_, D, F>,
        snapshot_id: &str,
        label: &str,
    ) -> Result<u32, String>
    where
        F: BinaryDbFsyncPolicy,
    {
        ServerBinaryDbSnapshotStore::<D, SERVER_CONTENT_BINARY_LAYOUT_ID>::new(self.db.clone())
            .snapshot_by_id_in_write(tx, snapshot_id)
            .map_err(|error| Self::error(label, error))?
            .map(|(index, _)| index)
            .ok_or_else(|| format!("Unknown {label} Snapshot {snapshot_id}."))
    }

    pub(super) fn load_history_snapshot_dag<A: ReadV0>(
        &self,
        tx: &A,
    ) -> Result<HistorySnapshotDag, String> {
        let snapshot_count = tx
            .record_count_v0(ServerBinarySnapshotCodec::<2>::record_file())
            .map_err(|error| Self::error("history Snapshot inventory", error))?;
        let parent_edges_by_child = self.load_history_parent_edges(tx, snapshot_count)?;
        let snapshot_file = ServerBinarySnapshotCodec::<2>::record_file();
        let mut snapshot_records = BTreeMap::new();
        for snapshot_index in 0..snapshot_count {
            snapshot_records.insert(
                snapshot_index,
                ServerBinarySnapshotCodec::<2>::decode_record(
                    &tx.read_record_v0(snapshot_file.clone(), snapshot_index)
                        .map_err(|error| Self::error("history Snapshot read", error))?,
                )
                .map_err(|error| Self::error("history Snapshot decode", error))?,
            );
        }
        Ok(HistorySnapshotDag {
            snapshot_count,
            snapshot_records,
            parent_edges_by_child,
        })
    }

    fn load_history_parent_edges<A: ReadV0>(
        &self,
        tx: &A,
        snapshot_count: u32,
    ) -> Result<BTreeMap<u32, Vec<(u16, u32)>>, String> {
        let edge_file =
            ServerBinarySnapshotParentEdgeCodec::<SERVER_CONTENT_BINARY_LAYOUT_ID>::record_file();
        let edge_count = tx
            .record_count_v0(edge_file.clone())
            .map_err(|error| Self::error("history Snapshot parent-edge inventory", error))?;
        let mut parent_edges_by_child = BTreeMap::<u32, Vec<(u16, u32)>>::new();
        for edge_index in 0..edge_count {
            let edge = ServerBinarySnapshotParentEdgeCodec::<
                SERVER_CONTENT_BINARY_LAYOUT_ID,
            >::decode_record(
                &tx.read_record_v0(edge_file.clone(), edge_index)
                    .map_err(|error| Self::error("history Snapshot parent-edge read", error))?,
            )
            .map_err(|error| Self::error("history Snapshot parent-edge decode", error))?;
            if edge.child_snapshot_index >= snapshot_count
                || edge.parent_snapshot_index >= snapshot_count
            {
                return Err(format!(
                    "History Snapshot parent edge {edge_index} references an out-of-range Snapshot."
                ));
            }
            parent_edges_by_child
                .entry(edge.child_snapshot_index)
                .or_default()
                .push((edge.parent_ordinal, edge.parent_snapshot_index));
        }
        for (child, rows) in &mut parent_edges_by_child {
            rows.sort_by_key(|(ordinal, _)| *ordinal);
            for (expected, (ordinal, _)) in rows.iter().enumerate() {
                if usize::from(*ordinal) != expected {
                    return Err(format!(
                        "History Snapshot {child} parent ordinals are not contiguous at {expected}."
                    ));
                }
            }
        }
        Ok(parent_edges_by_child)
    }

    fn history_snapshot_parents<A: ReadV0>(
        &self,
        _tx: &A,
        dag: &HistorySnapshotDag,
        snapshot_index: u32,
    ) -> Result<Vec<u32>, String> {
        if snapshot_index >= dag.snapshot_count {
            return Err(format!(
                "History Snapshot index {snapshot_index} is outside the canonical inventory."
            ));
        }
        let record = dag.snapshot_records.get(&snapshot_index).ok_or_else(|| {
            format!("History Snapshot index {snapshot_index} is missing from the loaded inventory.")
        })?;
        if record.is_tombstone() {
            return Err(format!(
                "History Snapshot index {snapshot_index} is tombstoned."
            ));
        }
        let parents = if record.has_parent_edges_authority() {
            dag.parent_edges_by_child
                .get(&snapshot_index)
                .cloned()
                .unwrap_or_default()
                .into_iter()
                .map(|(_, parent)| parent)
                .collect::<Vec<_>>()
        } else {
            if dag.parent_edges_by_child.contains_key(&snapshot_index) {
                return Err(format!(
                    "History Snapshot {snapshot_index} has parent edges without parent-edge authority."
                ));
            }
            record
                .parent_snapshot_index_plus1
                .checked_sub(1)
                .into_iter()
                .collect::<Vec<_>>()
        };
        if parents.first().copied() != record.parent_snapshot_index_plus1.checked_sub(1) {
            return Err(format!(
                "History Snapshot {snapshot_index} first-parent cache disagrees with ordered edges."
            ));
        }
        if record.is_remote_head_history_boundary() && !parents.is_empty() {
            return Err(format!(
                "History boundary Snapshot {snapshot_index} unexpectedly has local parents."
            ));
        }
        if parents.iter().any(|parent| *parent >= dag.snapshot_count) {
            return Err(format!(
                "History Snapshot {snapshot_index} references an out-of-range parent."
            ));
        }
        Ok(parents)
    }

    pub(super) fn history_snapshot_ancestor_closure<A: ReadV0>(
        &self,
        tx: &A,
        dag: &HistorySnapshotDag,
        snapshot_index: u32,
    ) -> Result<BTreeSet<u32>, String> {
        let mut closure = BTreeSet::new();
        let mut pending = vec![snapshot_index];
        while let Some(cursor) = pending.pop() {
            if !closure.insert(cursor) {
                continue;
            }
            pending.extend(self.history_snapshot_parents(tx, dag, cursor)?);
        }
        Ok(closure)
    }

    fn prepare_history_promotion_write_set<F>(
        &self,
        tx: &mut BinaryDbWriteTxn<'_, D, F>,
    ) -> Result<(), String>
    where
        F: BinaryDbFsyncPolicy,
    {
        let record_files = [
            WorkflowBinaryV0Codec::task_file(),
            WorkflowBinaryV0Codec::change_file(),
            WorkflowBinaryV0Codec::patchset_file(),
            WorkflowBinaryV0Codec::snapshot_link_file(),
            WorkflowBinaryV0Codec::chain_index_file("task_change_index.bin"),
            WorkflowBinaryV0Codec::chain_index_file("task_patchset_index.bin"),
            WorkflowBinaryV0Codec::chain_index_file("task_attest_index.bin"),
            WorkflowBinaryV0Codec::chain_index_file("task_review_index.bin"),
            WorkflowBinaryV0Codec::chain_index_file("task_policy_index.bin"),
            WorkflowBinaryV0Codec::chain_index_file("task_land_index.bin"),
            WorkflowBinaryV0Codec::chain_index_file("task_snapshot_index.bin"),
            WorkflowBinaryV0Codec::chain_index_file("task_waiver_index.bin"),
            WorkflowBinaryV0Codec::chain_index_file("change_patchset_index.bin"),
            WorkflowBinaryV0Codec::chain_index_file("change_land_index.bin"),
            WorkflowBinaryV0Codec::chain_index_file("change_snapshot_index.bin"),
            WorkflowBinaryV0Codec::chain_index_file("patchset_attest_index.bin"),
            WorkflowBinaryV0Codec::chain_index_file("patchset_review_index.bin"),
            WorkflowBinaryV0Codec::chain_index_file("patchset_policy_index.bin"),
            WorkflowBinaryV0Codec::chain_index_file("patchset_waiver_index.bin"),
        ];
        let payload_files = [
            WorkflowBinaryV0Codec::task_payload_file(),
            WorkflowBinaryV0Codec::change_payload_file(),
            WorkflowBinaryV0Codec::patchset_summary_file(),
        ];
        tx.prepare_write_set(&record_files, &payload_files, &[])
            .map_err(|error| Self::error("history promotion write-set preparation", error))
    }

    pub(super) fn task_has_legacy_summary<A: ReadV0>(
        &self,
        read: &A,
        task_index: u32,
    ) -> Result<bool, String> {
        let mut cursor = self
            .task_inventory(read, "task_patchset_index.bin", task_index)?
            .latest_index_plus1
            .checked_sub(1);
        let mut visited = BTreeSet::new();
        while let Some(index) = cursor {
            if !visited.insert(index) {
                return Err("Task Patchset lineage has a cycle".into());
            }
            let patchset = self
                .read_patchset(read, index)
                .map_err(|error| error.to_string())?;
            if patchset.task_index != task_index {
                return Err("Task Patchset lineage has a foreign owner".into());
            }
            let description = self.read_candidate_description(read, patchset)?;
            if crate::foundation::patchset_summary::validate_patchset_summary(&description).is_err()
            {
                return Ok(true);
            }
            cursor = patchset.previous_task_patchset_index_plus1.checked_sub(1);
        }
        Ok(false)
    }

    pub(super) fn prepare_history_promotion_from_payload(
        &self,
        repo_name: &str,
        payload: &JsonValue,
    ) -> Result<JsonValue, String> {
        self.repo_scope(
            "ServerWorkflowTaskStore::prepare_history_promotion",
            repo_name,
        )?;
        let payload = Self::required_object(payload, "history promotion payload")?;
        self.request_actor(payload)?;
        let contract = payload.get("contract").and_then(JsonValue::as_str);
        if !matches!(
            contract,
            Some(HISTORY_PROMOTION_CONTRACT | CORRECTION_PREPARE_CONTRACT)
        ) {
            return Err(format!(
                "Unsupported history promotion contract {contract:?}; require v3 or correction v2"
            ));
        }
        match payload.get("summary") {
            Some(JsonValue::String(summary)) => {
                crate::foundation::patchset_summary::validate_patchset_summary(summary)?;
            }
            None | Some(JsonValue::Null) if contract == Some(HISTORY_PROMOTION_CONTRACT) => {}
            _ => return Err("summary must be a non-empty description string".into()),
        }
        match contract {
            Some(CORRECTION_PREPARE_CONTRACT) => Err(
                "AGGREGATE_CORRECTION_SOURCE_UNAVAILABLE: the receipt digest does not bind the original source batch and cumulative correction; use explicitly selected new Local correction work with fresh package ready".into(),
            ),
            Some(HISTORY_PROMOTION_CONTRACT) if payload.contains_key("stage_ordinal") => Err(
                "HISTORY_PROMOTION_STAGE_SOURCE_UNAVAILABLE: the legacy stage chain requires source and predecessor Patchset identities; the managed package route accepts at most 64 source Tasks in one sealed publication".into(),
            ),
            _ => Err(
                "HISTORY_PROMOTION_SOURCE_UNAVAILABLE: this request has no managed source and CI Job association; use workflow package ready for completed Local history".into(),
            ),
        }
    }
}
