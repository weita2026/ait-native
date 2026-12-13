use super::local_completion::{
    workflow_completed_local_entry_if_present, workflow_history_prepare_entries,
    workflow_initialize_null_remote_base_with_task_remote, workflow_null_remote_base_from_entry,
    workflow_remote_line_head, workflow_sync_history_plan_artifacts,
};
use super::*;
use crate::primitives::remote_sync::{
    build_zstd_bulk_local_plan, ordered_object_pack_metadata, ordered_tree_pack_metadata,
};
use ait_core::commit_rebase::CommitFileMap;
use ait_core::local_commit::LocalCommitTreeReadStore;
use ait_core::plan_http_client::PlanHttpClientManager;
use ait_core::repository_pack_json::ZstdBulkCommitRequest;
use ait_core::workflow_binary_db::SnapshotWorkflowBinding;
use ait_core::workflow_expected_identity::{
    PackageWorkflowExpectedIdentity, WorkflowProcessPackageExpectedIdentity, WorkflowTargetIdentity,
};
use ait_core::workflow_package::{
    EncodedWorkflowPackage, PackageChangeMappingExpectation, PackageMappingExpectation,
    PackageSnapshotOwnerExpectation, WorkflowPackageManifest, WorkflowPackageSideHistory,
};

mod source;
use source::{recover_source_history, source_history_unavailable};
mod ancestry;
use ancestry::PackageAncestry;
mod authority;
mod content;
mod dependencies;
use authority::verify_published_source_authority;
mod apply;
mod preview;
mod replay;
mod retry;
mod target;
pub use apply::{
    workflow_package_abandon, workflow_package_finish, workflow_package_ready,
    workflow_package_task_review, PackageReadyOptions,
};
pub(crate) use preview::{read_preview_identity, workflow_package_preview_ready};
pub(crate) use retry::workflow_package_accepted_retry;
pub use retry::workflow_package_accepted_retry_with_target;
pub use target::{
    workflow_package_abandon_with_target, workflow_package_finish_with_target,
    workflow_package_ready_with_target, workflow_package_task_review_with_target,
};

pub fn workflow_package_source_requested(
    repo: &RepoRuntime,
    reference: &str,
) -> Result<bool, String> {
    let namespace = ait_core::workflow_primitives::workflow_origin_namespace_prefix(
        "L",
        Some(&repo.id_namespace_prefix()),
    )?;
    Ok(reference
        .split('/')
        .next()
        .is_some_and(|task| task.starts_with(&format!("{namespace}T-"))))
}

#[cfg(test)]
mod tests;

struct PreparedSource {
    manifest: WorkflowPackageManifest,
    package: EncodedWorkflowPackage,
    mappings: Vec<PackageMappingExpectation>,
    remote_target: Option<WorkflowTargetIdentity>,
    plan_inputs_hash: Option<String>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PreparationMode {
    Publish,
    Preview,
}

fn package_client(
    repo: &RepoRuntime,
    remote: &RemoteRow,
    repo_name: &str,
) -> Result<PlanHttpClientManager, String> {
    require_package_origin(remote)?;
    let mut client =
        PlanHttpClientManager::new(http_config(repo, remote)).map_err(|error| error.to_string())?;
    client.set_actor_registration(
        repo_name,
        repo.remote_actor_identity(),
        Some(&repo.id_namespace_prefix()),
    );
    Ok(client)
}

fn require_package_origin(remote: &RemoteRow) -> Result<(), String> {
    if remote.name != "origin" {
        return Err("Package publication supports only the established contextual origin authority; aliases or multi-authority publication cannot be recorded locally".into());
    }
    Ok(())
}

fn preflight_source_entries(
    repo: &RepoRuntime,
    entries: &[JsonValue],
    allow_mapped_branch: bool,
) -> Result<(), String> {
    ait_core::workflow_package::validate_package_source_count(entries.len())?;
    if !allow_mapped_branch
        && entries
            .iter()
            .all(|entry| string_field(&entry["task"], "published_task_id").is_some())
    {
        return Err("An already published whole batch requires exact original result readback, not a new publication Job".into());
    }
    let remote_prefix = ait_core::workflow_primitives::workflow_origin_namespace_prefix(
        "R",
        Some(&repo.id_namespace_prefix()),
    )?;
    let projection_prefix_len = format!("import/{remote_prefix}T-{}/base/", u32::MAX).len();
    let mut local_ids = BTreeSet::new();
    let mut remote_ids = BTreeSet::new();
    for entry in entries {
        let task = &entry["task"];
        let task_id = required_string_field(entry, "local_task_id")?;
        if !local_ids.insert(task_id.clone())
            || string_field(task, "published_task_id").is_some_and(|id| !remote_ids.insert(id))
        {
            return Err("Source Tasks repeat or alias one Remote Task identity".into());
        }
        let title = required_string_field(task, "title")?;
        let intent = required_string_field(task, "intent")?;
        if title.len().saturating_add(intent.len()).saturating_add(2) > usize::from(u16::MAX) {
            return Err(format!(
                "Source Task {task_id} payload exceeds u16 UTF-8 bytes"
            ));
        }
        let changes = repo
            .task_store()?
            .changes_for_task(&task_id)
            .map_err(|e| e.to_string())?;
        if changes.len() > 64 {
            return Err(format!("Source Task {task_id} exceeds 64 Changes"));
        }
        for change in changes {
            let title = required_string_field(&change, "title")?;
            let base = required_string_field(&change, "base_line")?;
            if title.len() > usize::from(u16::MAX)
                || projection_prefix_len.saturating_add(base.trim().len().saturating_mul(2))
                    > usize::from(u16::MAX)
            {
                return Err(format!("Source Change in {task_id} exceeds publication UTF-8 payload/projected Branch bounds"));
            }
        }
    }
    Ok(())
}

fn pure_noop_entry(entry: &JsonValue) -> bool {
    let receipt = &entry["local_finish"];
    let Some(anchor) = receipt["landed_snapshot_id"].as_str() else {
        return false;
    };
    receipt["status"].as_str() == Some("succeeded")
        && receipt["pre_land_target_snapshot_id"].as_str() == Some(anchor)
        && entry["pre_land_target_snapshot_id"].as_str() == Some(anchor)
        && entry["landed_snapshot_id"].as_str() == Some(anchor)
        && entry["change"].is_null()
        && entry["snapshots"].as_array().is_some_and(Vec::is_empty)
}

fn intermediate_noop(entry: &JsonValue, next: Option<&JsonValue>) -> bool {
    pure_noop_entry(entry) && next.is_some()
}

fn source_files(repo: &RepoRuntime, id: &str) -> Result<CommitFileMap, String> {
    let store = repo.local_snapshot_operation_store::<SNAPSHOT_BINARY_DB_WRITE_LAYOUT>(
        &repo.workspace_root(),
    )?;
    Ok(store
        .snapshot_tree_file_rows(Some(id))?
        .into_iter()
        .map(|row| (row.path.clone(), row))
        .collect())
}

fn commit_seconds(value: &str) -> Result<u64, String> {
    value.parse().or_else(|_| {
        let time = DateTime::parse_from_rfc3339(value).map_err(|error| error.to_string())?;
        u64::try_from(time.timestamp()).map_err(|_| "Commit time precedes the epoch".into())
    })
}

fn prepare_source_history(
    repo: &RepoRuntime,
    remote: &RemoteRow,
    reference: &str,
    author_mode: Option<&str>,
    summary: Option<&str>,
) -> Result<PreparedSource, String> {
    prepare_source_history_with_mode(
        repo,
        remote,
        reference,
        author_mode,
        summary,
        PreparationMode::Publish,
    )
}

fn prepare_source_history_with_mode(
    repo: &RepoRuntime,
    remote: &RemoteRow,
    reference: &str,
    author_mode: Option<&str>,
    summary: Option<&str>,
    mode: PreparationMode,
) -> Result<PreparedSource, String> {
    ait_core::patchset_summary::require_aggregate_summary(summary)?;
    require_package_origin(remote)?;
    let entry = workflow_completed_local_entry_if_present(repo, reference, Some(&remote.name))?
        .ok_or(
            "Unfinished Local Task history cannot be packaged without a real successful receipt",
        )?;
    let receipt = &entry["state"]["local_finish"];
    let target_line = required_string_field(receipt, "target_line")?;
    let original_revision = required_string_field(receipt, "landed_snapshot_id")?;
    let local_head = local_branch_head_commit_id(repo, &target_line)?
        .ok_or("Fresh package target has no Local head")?;
    if commit_distance_if_ancestor(repo, Some(&original_revision), Some(&local_head))?.is_none() {
        return Err(
            "Fresh package ready requires the completed Task in the current Local target history"
                .into(),
        );
    }
    let repo_name = remote.repo_name.clone().unwrap_or_else(|| repo.repo_name());
    let mut task_remote = http_task_remote(repo, remote)?;
    if mode == PreparationMode::Preview {
        preview::verify_repository(repo, remote, &repo_name)?;
    }
    let line = task_remote
        .get_line(&repo_name, &target_line)
        .map_err(|error| error.to_string())?;
    let remote_target = target::remote_target(&line, &repo_name, &target_line)?;
    let base = if let Some(base) = workflow_remote_line_head(&line, &target_line)? {
        base
    } else {
        if mode == PreparationMode::Preview {
            return Err("TARGET_BINDING_UNAVAILABLE: read-only package preparation requires an existing target with a non-null head; initialize it explicitly first".into());
        }
        let (base, _) = workflow_null_remote_base_from_entry(repo, &entry)?;
        workflow_initialize_null_remote_base_with_task_remote(
            repo,
            remote,
            &mut task_remote,
            &repo_name,
            &target_line,
            &base,
        )?;
        let confirmed = task_remote
            .get_line(&repo_name, &target_line)
            .map_err(|error| error.to_string())?;
        if workflow_remote_line_head(&confirmed, &target_line)?.as_deref() != Some(base.as_str()) {
            return Err("Remote default Branch changed after null-head initialization".into());
        }
        if target::remote_target(&confirmed, &repo_name, &target_line)? != remote_target {
            return Err("Remote target identity changed during null-head initialization".into());
        }
        base
    };
    if !remote_sync_commit_content_complete_for_repo(repo, &base)? {
        if mode == PreparationMode::Preview {
            return Err("Read-only package preparation requires the exact target base content locally; fetch it explicitly first".into());
        }
        hydrate_remote_commit_boundary_for_repo(
            repo,
            &remote.name,
            repo.require_repository_index()?,
            &repo_name,
            &base,
        )?;
    }
    let ancestry = PackageAncestry::load(
        repo,
        &mut task_remote,
        &repo_name,
        &original_revision,
        &base,
    )?;
    let mut prepared = prepare_source_history_at_base_with_mode(
        repo,
        remote,
        &entry,
        &base,
        author_mode,
        summary,
        Some(&ancestry),
        mode,
    )?;
    prepared.remote_target = Some(remote_target);
    Ok(prepared)
}

#[cfg(test)]
fn prepare_source_history_at_base(
    repo: &RepoRuntime,
    remote: &RemoteRow,
    entry: &JsonValue,
    base: &str,
    author_mode: Option<&str>,
    summary: Option<&str>,
) -> Result<PreparedSource, String> {
    prepare_source_history_at_base_with_ancestry(
        repo,
        remote,
        entry,
        base,
        author_mode,
        summary,
        None,
    )
}

#[cfg(test)]
fn prepare_source_history_at_base_with_ancestry(
    repo: &RepoRuntime,
    remote: &RemoteRow,
    entry: &JsonValue,
    base: &str,
    author_mode: Option<&str>,
    summary: Option<&str>,
    ancestry: Option<&PackageAncestry>,
) -> Result<PreparedSource, String> {
    prepare_source_history_at_base_with_mode(
        repo,
        remote,
        entry,
        base,
        author_mode,
        summary,
        ancestry,
        PreparationMode::Publish,
    )
}

#[expect(
    clippy::too_many_arguments,
    reason = "the existing producer has an explicit read-only preparation boundary"
)]
fn prepare_source_history_at_base_with_mode(
    repo: &RepoRuntime,
    remote: &RemoteRow,
    entry: &JsonValue,
    base: &str,
    author_mode: Option<&str>,
    summary: Option<&str>,
    ancestry: Option<&PackageAncestry>,
    mode: PreparationMode,
) -> Result<PreparedSource, String> {
    ait_core::patchset_summary::require_aggregate_summary(summary)?;
    let reference = required_string_field(&entry["state"]["task"], "task_id")?;
    let receipt = &entry["state"]["local_finish"];
    let target_line = required_string_field(receipt, "target_line")?;
    let original_revision = required_string_field(receipt, "landed_snapshot_id")?;
    let common = match ancestry {
        Some(ancestry) => ancestry.common.clone(),
        None => latest_common_commit(repo, &original_revision, Some(base))?
            .ok_or("Local history has no common Commit with its target Branch")?,
    };
    if mode == PreparationMode::Preview && common != base {
        return Err("BASE_STALE: read-only package preparation cannot replay Local history; integrate the exact target base locally and finish before previewing".into());
    }
    let (main_entries, _) = local_completion::workflow_local_history_entries(
        repo,
        &reference,
        &target_line,
        &common,
        &original_revision,
    )?;
    let (mut side_history, mixed_interval) = source::side_sources(
        repo,
        &target_line,
        &common,
        &original_revision,
        &main_entries,
    )?;
    if !side_history.is_empty() && common != base {
        return Err("The origin main advanced beyond the mixed candidate's base. Integrate that exact head locally and seal a new main receipt before preparing a mixed package.".into());
    }
    let mut entries = side_history
        .iter()
        .flat_map(|group| group.history_entries.iter().cloned())
        .collect::<Vec<_>>();
    let side_count = entries.len();
    entries.extend(main_entries);
    let allow_mapped_branch = if target_line != "main"
        && common == base
        && ancestry.is_some()
        && entries
            .iter()
            .all(|entry| string_field(&entry["task"], "published_task_id").is_some())
    {
        let task = &entry["state"]["task"];
        let id = required_string_field(task, "published_task_id")?;
        let name = remote.repo_name.clone().unwrap_or_else(|| repo.repo_name());
        let mut client = package_client(repo, remote, &name)?;
        let response = client
            .get_task(&id, Some(&name))
            .map_err(|error| error.to_string())?;
        task["published_remote_name"].as_str() == Some(remote.name.as_str())
            && authority::unlanded_mapping(
                &response,
                &id,
                repo.require_repository_index()?.get(),
                &name,
            )?
    } else {
        false
    };
    preflight_source_entries(repo, &entries, allow_mapped_branch)?;
    let tasks = repo.task_store()?;
    let snapshot_store = repo.local_snapshot_operation_store::<SNAPSHOT_BINARY_DB_WRITE_LAYOUT>(
        &repo.workspace_root(),
    )?;
    let mut source_tasks = BTreeSet::new();
    for entry in &entries {
        let task_id = required_string_field(entry, "local_task_id")?;
        let mut previous = required_string_field(entry, "pre_land_target_snapshot_id")?;
        for snapshot in entry["snapshots"]
            .as_array()
            .ok_or("Completed history Commit inventory missing")?
        {
            let id = required_string_field(snapshot, "snapshot_id")?;
            let owners = tasks
                .snapshot_ownership_rows(std::slice::from_ref(&id))
                .map_err(|error| error.to_string())?;
            let Some(owner) = owners.first().filter(|_| owners.len() == 1) else {
                continue;
            };
            if owner["ownership_source"].as_str() != Some("durable_snapshot_binding") {
                return Err(
                    "Package selection requires exact fixed source Commit ownership".into(),
                );
            }
            if owner["task_id"].as_str() != Some(task_id.as_str()) {
                return Err("Completed history Commit belongs to another Task".into());
            }
            if commit_distance_if_ancestor(repo, Some(&previous), Some(&id))?.is_none() {
                return Err("Independent source branches require an explicit combined candidate before package selection".into());
            }
            let source = commit_by_id_with_commit_store(&snapshot_store, &id)?
                .ok_or("Source Commit disappeared during package selection")?;
            if source.parent_snapshot_ids.is_empty() {
                return Err("Package source Commit has no receipt primary parent".into());
            }
            source_tasks.insert(task_id.clone());
            previous = id;
        }
    }
    let mut original_sources = BTreeMap::new();
    // Freeze the original successful-receipt cutoff before deriving any replay.
    for (position, entry) in entries.iter().enumerate() {
        let task_id = required_string_field(entry, "local_task_id")?;
        let original = tasks
            .completed_task_source_snapshots(&task_id)
            .map_err(|error| error.to_string())?;
        if !(source_tasks.contains(&task_id)
            || original.is_empty() && intermediate_noop(entry, entries.get(position + 1)))
        {
            return Err(format!(
                "Source Task {task_id} has no exactly owned Commit boundary"
            ));
        }
        for change in tasks
            .changes_for_task(&task_id)
            .map_err(|error| error.to_string())?
        {
            let id = required_string_field(&change, "change_id")?;
            if string_field(&change, "published_change_id").is_none()
                && !original.iter().any(|(_, owner)| owner.change_id == id)
            {
                return Err(format!("Source Change {task_id}/{id} has no Commit or explicit mapping; publication requires a recoverable source"));
            }
        }
        original_sources.insert(task_id, original);
    }
    let mut dependency_remote = http_task_remote(repo, remote)?;
    let dependency_rows = dependencies::verify(
        repo,
        remote,
        &mut dependency_remote,
        &entries,
        &original_sources,
        &common,
        &original_revision,
    )?;
    verify_published_source_authority(repo, remote, &entries, &original_sources)?;
    let (entries, final_revision) = if common != base {
        replay::prepare_fresh_suffix(
            repo,
            remote,
            &target_line,
            base,
            &common,
            entries,
            &mut original_sources,
            ancestry,
        )?
    } else {
        (entries, original_revision)
    };
    let candidate = json!({"history_entries":entries});
    let plan_inputs_hash = if mode == PreparationMode::Preview {
        Some(preview::plan_inputs_hash(repo, remote, &candidate)?)
    } else {
        workflow_sync_history_plan_artifacts(repo, &remote.name, &candidate)?;
        None
    };
    let legacy = workflow_history_prepare_entries(repo, &candidate)?;
    let mut wire = Vec::new();
    let mut mappings = Vec::new();
    let mut content_ids = BTreeSet::from([base.to_string(), common.clone()]);
    if side_count != 0 {
        content_ids.extend(mixed_interval);
        content_ids.extend(dependency_rows.keys().cloned());
    }
    if ancestry.is_none() {
        content_ids.extend(local_commit_chain_segment(
            repo,
            &common,
            base,
            "workflow package target ancestry",
        )?);
    }
    for (position, (entry, old)) in entries.iter().zip(legacy).enumerate() {
        let task_id = required_string_field(entry, "local_task_id")?;
        let changes = tasks
            .changes_for_task(&task_id)
            .map_err(|error| error.to_string())?;
        let mut change_rows = Vec::new();
        let mut expected_changes = Vec::new();
        let mut snapshots = Vec::new();
        let mut anchors = Vec::new();
        // Receipt endpoints and adopted ancestry are content dependencies. Only
        // exact governed owners are enumerated in this entry's Snapshot list.
        for snapshot in entry["snapshots"]
            .as_array()
            .ok_or("Original Commit inventory missing")?
        {
            content_ids.insert(required_string_field(snapshot, "snapshot_id")?);
        }
        for (id, owner) in &original_sources[&task_id] {
            let record = commit_by_id_with_commit_store(&snapshot_store, id)?
                .ok_or("Original governed Commit is missing")?;
            let local_change_ref =
                (!owner.change_id.is_empty()).then(|| format!("{task_id}/{}", owner.change_id));
            content_ids.insert(id.clone());
            snapshots.push(json!({"snapshot_id":id,"created_at_s":commit_seconds(&record.created_at)?,"local_change_ref":local_change_ref}));
            anchors.push(PackageSnapshotOwnerExpectation {
                snapshot_id: id.clone(),
                local_change_ref,
            });
        }
        if snapshots.is_empty() && !intermediate_noop(entry, entries.get(position + 1)) {
            return Err(format!(
                "Source Task {task_id} has no exactly owned Commit boundary"
            ));
        }
        anchors.sort_by(|left, right| left.snapshot_id.cmp(&right.snapshot_id));
        for change in changes {
            let id = required_string_field(&change, "change_id")?;
            let reference = format!("{task_id}/{id}");
            let mapped = string_field(&change, "published_change_id");
            if mapped.is_none()
                && !anchors
                    .iter()
                    .any(|anchor| anchor.local_change_ref.as_deref() == Some(reference.as_str()))
            {
                return Err(format!("Source Change {reference} has no Commit or explicit mapping; publication requires a recoverable source"));
            }
            let fork = required_string_field(&change, "fork_snapshot_id")?;
            content_ids.insert(fork.clone());
            change_rows.push(json!({"local_change_id":id,"local_change_ref":reference,"expected_remote_change_ref":mapped,
                "change":{"title":required_string_field(&change,"title")?,"base_line":required_string_field(&change,"base_line")?,"fork_snapshot_id":fork}}));
            expected_changes.push(PackageChangeMappingExpectation {
                local_change_ref: reference,
                remote_change_ref: mapped,
            });
        }
        let original = &entry["local_finish"];
        let original_base = required_string_field(original, "pre_land_target_snapshot_id")?;
        let original_landed = required_string_field(original, "landed_snapshot_id")?;
        content_ids.extend([original_base.clone(), original_landed.clone()]);
        wire.push(json!({"local_task_id":task_id,"expected_remote_task_id":old["expected_remote_task_id"],"task":old["task"],"changes":change_rows,
            "pre_land_target_snapshot_id":original_base,"landed_snapshot_id":original_landed,"landed_at_s":entry["landed_at_s"],"snapshots":snapshots}));
        mappings.push(PackageMappingExpectation {
            local_task_id: task_id,
            remote_task_id: old["expected_remote_task_id"].as_str().map(str::to_string),
            changes: expected_changes,
            snapshots: anchors,
        });
    }
    // Local-only ancestor metadata must resolve before dependent Snapshot FKs.
    // Existing Remote ancestry is already authoritative and is not recopied.
    let mut remote_ancestors = ancestry
        .map(|value| value.remote_ids.clone())
        .unwrap_or_default();
    let mut pending = if ancestry.is_some() {
        Vec::new()
    } else {
        vec![base.to_string()]
    };
    while let Some(id) = pending.pop() {
        if !remote_ancestors.insert(id.clone()) {
            continue;
        }
        if remote_ancestors.len() > 65536 {
            return Err("Remote ancestry exceeds the bounded package dependency walk".into());
        }
        if let Some(row) = commit_by_id_with_commit_store(&snapshot_store, &id)? {
            pending.extend(row.parent_snapshot_ids);
        }
    }
    let mut pending = content_ids.iter().cloned().collect::<Vec<_>>();
    while let Some(id) = pending.pop() {
        let row = commit_by_id_with_commit_store(&snapshot_store, &id)?
            .ok_or("Package Commit FK dependency is missing")?;
        for parent in row.parent_snapshot_ids {
            if !remote_ancestors.contains(&parent) && content_ids.insert(parent.clone()) {
                pending.push(parent);
            }
        }
        if content_ids.len() > 65536 {
            return Err("Package Commit dependencies exceed the bounded inventory".into());
        }
    }
    let ids = content_ids.into_iter().collect::<Vec<_>>();
    let mut plan = build_zstd_bulk_local_plan(repo, &ids, &BTreeSet::new())?;
    let mut retained_rows = ancestry
        .map(|value| value.remote_rows.clone())
        .unwrap_or_default();
    retained_rows.extend(dependency_rows);
    if ancestry.is_some() {
        ancestry::read_retained_content_rows(
            repo,
            &mut dependency_remote,
            remote,
            &plan,
            &remote_ancestors,
            &mut retained_rows,
        )?;
    }
    let retained = remote_ancestors
        .union(&retained_rows.keys().cloned().collect())
        .cloned()
        .collect();
    let (objects, trees) = content::export(repo, &mut plan, &retained)?;
    let mut body = ZstdBulkCommitRequest::from_json_rows(
        None,
        None,
        ordered_object_pack_metadata(&plan)?,
        ordered_tree_pack_metadata(&plan)?,
        plan.blob_locators.values().cloned().collect(),
        plan.tree_locators.values().cloned().collect(),
        plan.snapshots.values().cloned().collect(),
        None,
    )?;
    for snapshot in &mut body.snapshots {
        if let Some(actual) = retained_rows.get(&snapshot.snapshot_id) {
            *snapshot = actual.clone();
        }
    }
    let history_entries = wire.split_off(side_count);
    let mut side_entries = wire.into_iter();
    for group in &mut side_history {
        group.history_entries = side_entries
            .by_ref()
            .take(group.history_entries.len())
            .collect();
    }
    let manifest = WorkflowPackageManifest {
        repository_index: repo.require_repository_index()?.get(),
        target_line,
        base_snapshot_id: base.to_string(),
        revision_snapshot_id: final_revision,
        author_mode: repo.effective_author_mode(author_mode),
        summary: summary.map(str::to_string),
        history_entries,
        side_history,
        content: body,
    };
    let package = manifest.encode(&objects, &trees)?;
    Ok(PreparedSource {
        manifest,
        package,
        mappings,
        remote_target: None,
        plan_inputs_hash,
    })
}
