use super::*;
use ait_core::task_store::TaskStore;

fn side_branch(task: &JsonValue) -> Result<(u32, WorkflowTargetIdentity), String> {
    let receipt = &task["local_finish"];
    let branch = WorkflowTargetIdentity {
        target_line: required_string_field(receipt, "target_line")?,
        target_line_id: required_string_field(receipt, "target_line_id")?,
    };
    branch.validate()?;
    let index = branch
        .target_line_id
        .strip_prefix("LNE-")
        .and_then(|ordinal| u32::from_str_radix(ordinal, 16).ok())
        .and_then(|ordinal| ordinal.checked_sub(1))
        .ok_or("Original Local Land has an invalid native branch index")?;
    Ok((index, branch))
}

/// Select side receipts from the tested DAG and the original Local Land
/// projection. A branch's current head does not participate in selection.
pub(super) fn side_sources(
    repo: &RepoRuntime,
    target: &str,
    base: &str,
    revision: &str,
    main: &[JsonValue],
) -> Result<(Vec<WorkflowPackageSideHistory>, Vec<String>), String> {
    if target != "main" {
        return Ok((Vec::new(), Vec::new()));
    }
    let tasks = repo.task_store()?;
    let completed = tasks
        .list_completed_tasks_with_landed_changes()
        .map_err(|error| error.to_string())?;
    let positions = completed
        .iter()
        .enumerate()
        .map(|(position, task)| Ok((required_string_field(task, "task_id")?, position)))
        .collect::<Result<BTreeMap<_, _>, String>>()?;
    let mut by_result = BTreeMap::<_, Vec<_>>::new();
    for task in &completed {
        let receipt = &task["local_finish"];
        if receipt["target_line"].as_str() == Some(target) {
            continue;
        }
        let landed = required_string_field(receipt, "landed_snapshot_id")?;
        by_result.entry(landed).or_default().push(task);
    }
    if by_result.is_empty() {
        return Ok((Vec::new(), Vec::new()));
    }
    let interval = local_snapshot_chain_segment(repo, base, revision, "workflow package sources")?;
    let results = interval
        .iter()
        .filter(|id| by_result.contains_key(*id))
        .cloned()
        .collect::<Vec<_>>();
    if results.is_empty() {
        return Ok((Vec::new(), Vec::new()));
    }
    let store = repo.local_snapshot_operation_store::<SNAPSHOT_BINARY_DB_WRITE_LAYOUT>(
        &repo.workspace_root(),
    )?;
    let rows = interval
        .iter()
        .map(|id| {
            let row = snapshot_by_id_with_snapshot_store(&store, id)?
                .ok_or("Mixed source ancestry Snapshot is unavailable")?;
            Ok((id.as_str(), row.parent_snapshot_ids))
        })
        .collect::<Result<BTreeMap<_, _>, String>>()?;
    let graph = rows
        .iter()
        .map(|(id, parents)| (*id, parents.as_slice()))
        .collect();
    let introduced =
        ait_core::workflow_package::mixed_side_snapshot_introductions(&graph, base, revision)?;
    // Freeze side no-op membership at the main receipt that first introduces
    // its anchor. A later no-op cannot join the original sealed source set.
    let mut introduction_bounds = BTreeMap::new();
    for entry in main {
        let position = positions[&required_string_field(entry, "local_task_id")?];
        let pre = required_string_field(entry, "pre_land_target_snapshot_id")?;
        let end = required_string_field(entry, "landed_snapshot_id")?;
        for (id, _) in
            ait_core::workflow_package::mixed_side_snapshot_introductions(&graph, &pre, &end)?
        {
            introduction_bounds
                .entry(id.to_string())
                .or_insert(position);
        }
    }
    let owners = tasks
        .snapshot_ownership_rows(&results)
        .map_err(|error| error.to_string())?;
    let owners_by_id = owners
        .iter()
        .fold(BTreeMap::<_, Vec<_>>::new(), |mut rows, owner| {
            rows.entry(owner["snapshot_id"].as_str())
                .or_default()
                .push(owner);
            rows
        });
    let mut groups = BTreeMap::<u32, WorkflowPackageSideHistory>::new();
    let append = |task: &JsonValue,
                  entry: JsonValue,
                  groups: &mut BTreeMap<u32, WorkflowPackageSideHistory>|
     -> Result<(), String> {
        let (index, branch) = side_branch(task)?;
        let group = groups
            .entry(index)
            .or_insert_with(|| WorkflowPackageSideHistory {
                local_line_index: index,
                local_line_name: branch.target_line.clone(),
                history_entries: Vec::new(),
            });
        if group.local_line_name != branch.target_line {
            return Err("Original Local Land branch identity is inconsistent".into());
        }
        group.history_entries.push(entry);
        Ok(())
    };
    for id in results {
        if id == base {
            continue;
        }
        let mut advancing = Vec::new();
        for task in &by_result[&id] {
            let receipt = &task["local_finish"];
            let task_id = required_string_field(task, "task_id")?;
            let noop = receipt["pre_land_target_snapshot_id"] == receipt["landed_snapshot_id"]
                && tasks
                    .completed_task_source_snapshots(&task_id)
                    .map_err(|error| error.to_string())?
                    .is_empty();
            if !noop {
                advancing.push(*task);
            }
        }
        if advancing.is_empty() {
            continue;
        }
        if introduced.get(id.as_str()) != Some(&1) || !introduction_bounds.contains_key(id.as_str())
        {
            if advancing.is_empty() {
                continue;
            }
            return Err(format!(
                "Mixed source {id} requires one introducing secondary parent"
            ));
        }
        let owner = owners_by_id.get(&Some(id.as_str())).map(Vec::as_slice);
        let Some([owner]) = owner else {
            return Err(format!("Mixed source {id} has no exact numeric author"));
        };
        if owner["ownership_source"].as_str() != Some("durable_snapshot_binding") {
            return Err(format!(
                "Mixed source {id} requires an exact numeric author"
            ));
        }
        if advancing.len() > 1 {
            return Err(format!(
                "Mixed source {id} has ambiguous advancing Local Land receipts"
            ));
        }
        if let Some(task) = advancing.first() {
            let receipt = &task["local_finish"];
            let task_id = required_string_field(task, "task_id")?;
            if receipt["status"].as_str() != Some("succeeded")
                || owner["task_id"].as_str() != Some(task_id.as_str())
            {
                return Err(format!("Mixed source {id} has a foreign receipt author"));
            }
            let mut pre = required_string_field(receipt, "pre_land_target_snapshot_id")?;
            if pre == id {
                pre =
                    local_completion::workflow_recover_task_receipt_boundary(repo, &task_id, &id)?;
            }
            let (entries, _) = local_completion::workflow_local_history_entries(
                repo,
                &task_id,
                &required_string_field(receipt, "target_line")?,
                &pre,
                &id,
            )?;
            if entries
                .iter()
                .filter(|entry| entry["local_task_id"].as_str() == Some(task_id.as_str()))
                .count()
                != 1
                || entries.iter().any(|entry| {
                    entry["local_task_id"].as_str() != Some(task_id.as_str())
                        && !pure_noop_entry(entry)
                })
            {
                return Err(format!(
                    "Mixed source {id} does not resolve to one original advancing receipt"
                ));
            }
            let entry = entries
                .into_iter()
                .find(|entry| entry["local_task_id"].as_str() == Some(task_id.as_str()))
                .expect("validated source");
            append(task, entry, &mut groups)?;
        }
    }
    for group in groups.values_mut() {
        group.history_entries.sort_by_key(|entry| {
            positions[entry["local_task_id"].as_str().expect("validated Task")]
        });
    }
    // A same-Snapshot no-op in an unrelated branch introduces no source.
    // Admit it only between that branch's own selected advancing receipts,
    // bounded by the main receipt introducing the relevant side advance.
    for task in &completed {
        let receipt = &task["local_finish"];
        if receipt["target_line"].as_str() == Some(target)
            || receipt["pre_land_target_snapshot_id"] != receipt["landed_snapshot_id"]
        {
            continue;
        }
        let (index, branch) = side_branch(task)?;
        let Some(group) = groups.get(&index) else {
            continue;
        };
        if group.local_line_name != branch.target_line {
            return Err("Original Local Land branch identity is inconsistent".into());
        }
        let task_id = required_string_field(task, "task_id")?;
        let position = positions[&task_id];
        let prior = group.history_entries.iter().rev().find(|entry| {
            !pure_noop_entry(entry)
                && positions[entry["local_task_id"].as_str().expect("source Task")] < position
        });
        let next = group.history_entries.iter().find(|entry| {
            !pure_noop_entry(entry)
                && positions[entry["local_task_id"].as_str().expect("source Task")] > position
        });
        let anchor = required_string_field(receipt, "landed_snapshot_id")?;
        if prior.is_some_and(|entry| entry["landed_snapshot_id"].as_str() != Some(anchor.as_str()))
            || next.is_some_and(|entry| {
                entry["pre_land_target_snapshot_id"].as_str() != Some(anchor.as_str())
            })
        {
            continue;
        }
        let Some(advance) = next.or(prior) else {
            continue;
        };
        let introduced_id = required_string_field(advance, "landed_snapshot_id")?;
        let bound = introduction_bounds
            .get(introduced_id.as_str())
            .ok_or("Side advance has no unique main introduction")?;
        if position >= *bound
            || !tasks
                .completed_task_source_snapshots(&task_id)
                .map_err(|error| error.to_string())?
                .is_empty()
        {
            continue;
        }
        append(
            task,
            local_completion::workflow_noop_history_entry(task)?,
            &mut groups,
        )?;
    }
    for group in groups.values_mut() {
        group
            .history_entries
            .sort_by_key(|entry| positions[entry["local_task_id"].as_str().expect("source Task")]);
    }
    Ok((groups.into_values().collect(), interval))
}

pub(super) fn source_history_from_manifest(
    manifest: &WorkflowPackageManifest,
) -> Result<JsonValue, String> {
    let history = manifest.side_history.iter()
        .flat_map(|group| &group.history_entries)
        .chain(&manifest.history_entries)
        .map(|entry| {
        let snapshots = entry["snapshots"].as_array().ok_or("Sealed entry has no Snapshot members")?.iter().map(|snapshot| {
            let mut member = json!({"snapshot_id":required_string_field(snapshot,"snapshot_id")?});
            if let Some(reference) = snapshot.get("local_change_ref") {
                member["local_change_ref"] = reference.clone();
            }
            Ok(member)
        }).collect::<Result<Vec<_>, String>>()?;
        Ok(json!({"local_task_id":required_string_field(entry,"local_task_id")?,"snapshots":snapshots}))
    }).collect::<Result<Vec<_>, String>>()?;
    Ok(JsonValue::Array(history))
}

pub(super) fn source_history_unavailable(result: &mut JsonValue) {
    result["source_history"] = JsonValue::Null;
    result["source_history_error"] = json!("Original sealed source membership is unavailable from lawful retained evidence. Preserve proven acceptance and mappings; do not infer membership from summary JSON, endpoints or later heads.");
}

/// Recover only the original completed source inventory and the exact pinned
/// replay chain. This read never captures, rebases, uploads or selects a Job.
pub(super) fn recover_source_history(
    repo: &RepoRuntime,
    reference: &str,
    remote_name: &str,
    identity: &PackageWorkflowExpectedIdentity,
) -> Result<(String, Vec<PackageMappingExpectation>), String> {
    identity.validate()?;
    if repo.require_repository_index()?.get() != identity.repository_index {
        return Err("Package identity belongs to another Repository".into());
    }
    let selected =
        workflow_completed_local_entry_if_present(repo, reference, Some(remote_name))?
            .ok_or("Exact completed Local source is unavailable; package outcome is unknown")?;
    let receipt = &selected["state"]["local_finish"];
    let target = required_string_field(receipt, "target_line")?;
    let original_final = required_string_field(receipt, "landed_snapshot_id")?;
    let selected_id = required_string_field(&selected["state"]["task"], "task_id")?;
    let tasks = repo.task_store()?;
    let owner = |id: &str| -> Result<(String, Option<String>), String> {
        let rows = tasks
            .snapshot_ownership_rows(&[id.to_string()])
            .map_err(|error| error.to_string())?;
        let row = rows
            .first()
            .filter(|_| rows.len() == 1)
            .ok_or("Exact package source Snapshot owner is unavailable")?;
        if row["ownership_source"].as_str() != Some("durable_snapshot_binding") {
            return Err("Package source Snapshot has no fixed owner".into());
        }
        let task = required_string_field(row, "task_id")?;
        let change = string_field(row, "change_id").map(|id| format!("{task}/{id}"));
        Ok((task, change))
    };
    let snapshots = repo.local_snapshot_operation_store::<SNAPSHOT_BINARY_DB_WRITE_LAYOUT>(
        &repo.workspace_root(),
    )?;
    // The sealed tested chain pins the source sequence independently of the
    // deliberately truncated local representation of its Remote base.
    let mut cursor = identity.revision_snapshot_id.clone();
    let mut seen = BTreeSet::new();
    let mut reversed_tasks = Vec::new();
    let mut tested = Vec::new();
    while cursor != identity.base_snapshot_id {
        if !seen.insert(cursor.clone()) || seen.len() > 65536 {
            return Err("Pinned package chain is cyclic or exceeds its bounded inventory".into());
        }
        let snapshot = snapshot_by_id_with_snapshot_store(&snapshots, &cursor)?
            .ok_or("Pinned source Snapshot is unavailable; outcome is unknown")?;
        let (task, change) = owner(&cursor)?;
        if reversed_tasks.is_empty() && task != selected_id {
            return Err("Pinned final Snapshot belongs to a different source Task".into());
        }
        if reversed_tasks.last() != Some(&task) {
            reversed_tasks.push(task.clone());
        }
        tested.push((cursor.clone(), task, change));
        let parent = snapshot
            .parent_snapshot_ids
            .first()
            .ok_or("Pinned tested history has no receipt primary parent")?;
        cursor = parent.clone();
    }
    let first = reversed_tasks
        .last()
        .ok_or("Pinned package has no source Task")?;
    let first_entry = workflow_completed_local_entry_if_present(repo, first, Some(remote_name))?
        .ok_or("Original first source receipt is unavailable; outcome is unknown")?;
    if required_string_field(&first_entry["state"]["local_finish"], "target_line")? != target {
        return Err("Pinned source receipts target a different Line".into());
    }
    let recorded_pre = required_string_field(
        &first_entry["state"]["local_finish"],
        "pre_land_target_snapshot_id",
    )?;
    let first_final =
        required_string_field(&first_entry["state"]["local_finish"], "landed_snapshot_id")?;
    let common = if recorded_pre != first_final {
        recorded_pre
    } else if first_entry["state"]["change"].is_null() {
        local_completion::workflow_recover_task_receipt_boundary(repo, first, &first_final)?
    } else {
        local_completion::workflow_effective_pre_land_target_snapshot_id(
            repo,
            &first_entry["state"]["change"],
            &first_final,
            &recorded_pre,
        )?
        .0
    };
    let (main, _) = local_completion::workflow_local_history_entries(
        repo,
        &selected_id,
        &target,
        &common,
        &original_final,
    )?;
    let (side, _) = side_sources(repo, &target, &common, &original_final, &main)?;
    let entries = side
        .iter()
        .flat_map(|group| &group.history_entries)
        .chain(&main)
        .collect::<Vec<_>>();
    let mut inventory = entries
        .iter()
        .map(|entry| {
            Ok((
                required_string_field(entry, "local_task_id")?,
                BTreeMap::<String, Option<String>>::new(),
            ))
        })
        .collect::<Result<BTreeMap<_, _>, String>>()?;
    for (position, entry) in entries.iter().enumerate() {
        let task_id = required_string_field(entry, "local_task_id")?;
        let original = tasks
            .completed_task_source_snapshots(&task_id)
            .map_err(|error| error.to_string())?;
        if original.is_empty() && !intermediate_noop(entry, entries.get(position + 1).copied()) {
            return Err(
                "Original fixed source Snapshot inventory is unavailable; outcome is unknown"
                    .into(),
            );
        }
        for (id, binding) in original {
            // Selection uses the original fixed-link prefix, never the broad
            // current Task inventory that may include other ready candidates.
            snapshot_by_id_with_snapshot_store(&snapshots, &id)?
                .ok_or("Original source Snapshot is unavailable; outcome is unknown")?;
            let change =
                (!binding.change_id.is_empty()).then(|| format!("{task_id}/{}", binding.change_id));
            inventory
                .get_mut(&task_id)
                .expect("source Task inventoried")
                .insert(id, change);
        }
    }
    for (id, task, change) in tested {
        inventory
            .get_mut(&task)
            .ok_or("Pinned Snapshot belongs to a different source Task")?
            .insert(id, change);
    }
    reversed_tasks.reverse();
    let expected_tasks = main
        .iter()
        .enumerate()
        .filter(|(position, entry)| !intermediate_noop(entry, main.get(position + 1)))
        .map(|(_, entry)| required_string_field(entry, "local_task_id"))
        .collect::<Result<Vec<_>, _>>()?;
    if reversed_tasks != expected_tasks {
        return Err("Pinned tested chain does not cover the exact original Task sequence".into());
    }
    let mappings = entries
        .iter()
        .enumerate()
        .map(|(position, entry)| {
            let task = &entry["task"];
            let task_id = required_string_field(entry, "local_task_id")?;
            let snapshots = inventory
                .remove(&task_id)
                .expect("source inventoried")
                .into_iter()
                .map(
                    |(snapshot_id, local_change_ref)| PackageSnapshotOwnerExpectation {
                        snapshot_id,
                        local_change_ref,
                    },
                )
                .collect::<Vec<_>>();
            let changes = tasks
                .changes_for_task(&task_id)
                .map_err(|error| error.to_string())?
                .into_iter()
                .map(|change| {
                    let local_change_ref =
                        format!("{task_id}/{}", required_string_field(&change, "change_id")?);
                    let mapped = string_field(&change, "published_change_id");
                    if mapped.is_none()
                        && !snapshots.iter().any(|row| {
                            row.local_change_ref.as_deref() == Some(local_change_ref.as_str())
                        })
                    {
                        return Err(
                            "Source Change has no Snapshot or explicit mapping; outcome is unknown"
                                .into(),
                        );
                    }
                    Ok(PackageChangeMappingExpectation {
                        local_change_ref,
                        remote_change_ref: mapped,
                    })
                })
                .collect::<Result<Vec<_>, String>>()?;
            if snapshots.is_empty() && !intermediate_noop(entry, entries.get(position + 1).copied())
            {
                return Err("Exact source Snapshot inventory is empty".into());
            }
            Ok(PackageMappingExpectation {
                local_task_id: task_id,
                remote_task_id: string_field(task, "published_task_id"),
                changes,
                snapshots,
            })
        })
        .collect::<Result<Vec<_>, String>>()?;
    Ok((target, mappings))
}
