use super::*;
use super::{
    commit_is_ancestor, commit_merge_bases, current_worktree_commit_store,
    finalize_current_worktree_commit_capture, local_branch_head_commit_id, local_branch_row,
    read_worktree_commit_blob_bytes, write_workspace_commit_row, CommitDagLimits, CommitFileRow,
};
use ait_core::branch_store::BranchStore;
use ait_core::commit_merge::{merge_utf8_text_bytes, TextMergeOutcome};
use ait_core::commit_store::CommitStore;
use ait_core::local_commit::{
    LocalCommitBlobReadStore, LocalCommitOperationStore, LocalCommitWriteStore,
};

const BRANCH_MERGE_CONTRACT: &str = "line-merge/v1";
const MERGE_MARKER_PREFIX: &str = "<<<<<<< AIT target:";
const MERGE_MARKER_SUFFIX: &str = ">>>>>>> AIT source:";

#[derive(Clone, Debug)]
pub(super) enum MergePathAction {
    Keep,
    Remove,
    WriteRow(CommitFileRow),
    WriteBytes { bytes: Vec<u8>, mode: String },
    Conflict { kind: String },
}

#[derive(Clone, Debug)]
struct MergePathPlan {
    path: String,
    base: Option<CommitFileRow>,
    target: Option<CommitFileRow>,
    source: Option<CommitFileRow>,
    action: MergePathAction,
}

#[derive(Clone, Debug)]
struct BranchMergeTreePlan {
    files: Vec<MergePathPlan>,
    conflict_paths: Vec<String>,
    conflict_kinds: BTreeMap<String, String>,
}

pub fn branch_merge(
    repo: &RepoRuntime,
    source_branch_name: Option<&str>,
    message: Option<&str>,
    continue_merge: bool,
    abort_merge: bool,
) -> Result<JsonValue, String> {
    run_locked_workspace_command(repo, "ait-cli branch merge", || {
        match (continue_merge, abort_merge) {
            (true, true) => Err("--continue and --abort cannot be used together.".to_string()),
            (true, false) => continue_branch_merge_unlocked(repo, message),
            (false, true) => {
                if message.is_some() {
                    return Err("--message cannot be used with --abort.".to_string());
                }
                abort_branch_merge_unlocked(repo)
            }
            (false, false) => {
                let source_branch_name = normalized_text(source_branch_name).ok_or_else(|| {
                    "A source branch is required unless --continue or --abort is used.".to_string()
                })?;
                start_branch_merge_unlocked(repo, &source_branch_name, message)
            }
        }
    })
}

fn start_branch_merge_unlocked(
    repo: &RepoRuntime,
    source_branch_name: &str,
    message: Option<&str>,
) -> Result<JsonValue, String> {
    if source_branch_name == repo.current_line_name()? {
        return Err(format!(
            "Cannot merge branch {source_branch_name} into itself."
        ));
    }
    let source_branch = local_branch_row(repo, source_branch_name)?;
    require_active_branch(&source_branch, source_branch_name)?;
    let source_commit_id = required_branch_head(&source_branch, source_branch_name)?;
    start_branch_merge_from_commit_unlocked(
        repo,
        source_branch_name,
        &source_commit_id,
        Some(source_branch_name),
        None,
        message,
    )
}

pub(in crate::primitives) fn start_branch_merge_from_commit_unlocked(
    repo: &RepoRuntime,
    source_label: &str,
    source_commit_id: &str,
    source_verification_branch: Option<&str>,
    target_branch_name: Option<&str>,
    message: Option<&str>,
) -> Result<JsonValue, String> {
    guard_current_worktree_task_bound_authoring(repo, "branch merge")?;
    guard_no_planning_only_artifact_drift(repo, "ait branch merge")?;
    let current_branch_name = repo.current_line_name()?;
    let target_branch_name =
        normalized_text(target_branch_name).unwrap_or_else(|| current_branch_name.clone());
    if target_branch_name != current_branch_name {
        return Err(format!(
            "Merge target {target_branch_name} is not the current branch {current_branch_name}. Switch with `ait branch switch {target_branch_name} --restore` before merging."
        ));
    }
    if source_verification_branch == Some(target_branch_name.as_str()) {
        return Err(format!("Cannot merge branch {source_label} into itself."));
    }
    let worktree_name = require_merge_worktree(repo)?;
    let metadata = worktree_metadata_with_defaults(&load_worktree_metadata(repo, &worktree_name)?);
    guard_idle_merge_and_rebase_state(&metadata, &worktree_name)?;

    let target_branch = local_branch_row(repo, &target_branch_name)?;
    require_active_branch(&target_branch, &target_branch_name)?;
    let target_commit_id = required_branch_head(&target_branch, &target_branch_name)?;
    require_clean_merge_workspace(repo, &target_commit_id)?;
    let store = current_worktree_commit_store(repo)?;

    if target_commit_id == source_commit_id {
        return Ok(branch_merge_result(
            "already_equal",
            &target_branch_name,
            source_label,
            &target_commit_id,
            source_commit_id,
            &[],
            None,
            &[],
            &BTreeMap::new(),
        ));
    }
    if commit_is_ancestor(
        &store,
        &target_commit_id,
        source_commit_id,
        CommitDagLimits::default(),
    )?
    .is_some()
    {
        restore_workspace_all(
            repo,
            Some(source_commit_id),
            Some(&target_commit_id),
            false,
            false,
        )?;
        if let Err(error) = store.compare_and_swap_line_head(
            &target_branch_name,
            Some(&target_commit_id),
            Some(source_commit_id),
            &system_event_timestamp(),
        ) {
            let _ = restore_workspace_all(
                repo,
                Some(&target_commit_id),
                Some(source_commit_id),
                true,
                false,
            );
            return Err(error);
        }
        repo.set_worktree_materialized_snapshot(Some(source_commit_id))?;
        return Ok(branch_merge_result(
            "fast_forward",
            &target_branch_name,
            source_label,
            &target_commit_id,
            source_commit_id,
            std::slice::from_ref(&target_commit_id),
            None,
            &[],
            &BTreeMap::new(),
        ));
    }
    if commit_is_ancestor(
        &store,
        source_commit_id,
        &target_commit_id,
        CommitDagLimits::default(),
    )?
    .is_some()
    {
        return Ok(branch_merge_result(
            "already_contains_source",
            &target_branch_name,
            source_label,
            &target_commit_id,
            source_commit_id,
            &[source_commit_id.to_string()],
            None,
            &[],
            &BTreeMap::new(),
        ));
    }

    let merge_base_commit_ids = commit_merge_bases(
        &store,
        &target_commit_id,
        source_commit_id,
        CommitDagLimits::default(),
    )?;
    if merge_base_commit_ids.is_empty() {
        return Err(format!(
            "Branch {target_branch_name} and source {source_label} have unrelated commit histories; an ordinary merge requires at least one common base."
        ));
    }
    guard_current_worktree_merge_capture(repo)?;
    let plan = compute_branch_merge_tree_plan(
        &store,
        &merge_base_commit_ids,
        &target_commit_id,
        source_commit_id,
    )?;
    let resolved_message = normalized_text(message)
        .unwrap_or_else(|| format!("Merge {source_label} into {target_branch_name}"));
    save_branch_merge_state(
        repo,
        &worktree_name,
        "applying",
        &target_branch_name,
        source_label,
        source_verification_branch,
        &target_commit_id,
        source_commit_id,
        &merge_base_commit_ids,
        &resolved_message,
        &plan,
    )?;
    if let Err(error) = apply_branch_merge_plan(
        repo,
        &plan,
        &target_branch_name,
        source_label,
        &target_commit_id,
        source_commit_id,
    ) {
        let _ = restore_workspace_all(
            repo,
            Some(&target_commit_id),
            Some(&target_commit_id),
            true,
            false,
        );
        let _ = clear_branch_merge_state(repo, &worktree_name);
        return Err(error);
    }
    if !plan.conflict_paths.is_empty() {
        save_branch_merge_state(
            repo,
            &worktree_name,
            "conflicted",
            &target_branch_name,
            source_label,
            source_verification_branch,
            &target_commit_id,
            source_commit_id,
            &merge_base_commit_ids,
            &resolved_message,
            &plan,
        )?;
        return Ok(branch_merge_result(
            "conflicted",
            &target_branch_name,
            source_label,
            &target_commit_id,
            source_commit_id,
            &merge_base_commit_ids,
            None,
            &plan.conflict_paths,
            &plan.conflict_kinds,
        ));
    }

    let parent_commit_ids = vec![target_commit_id.clone(), source_commit_id.to_string()];
    let commit = match store.create_snapshot_with_parents(
        &repo.repo_name(),
        &target_branch_name,
        &parent_commit_ids,
        Some(&resolved_message),
        repo.is_worktree(),
    ) {
        Ok(commit) => commit,
        Err(error) => {
            let _ = restore_workspace_all(
                repo,
                Some(&target_commit_id),
                Some(&target_commit_id),
                true,
                false,
            );
            let _ = clear_branch_merge_state(repo, &worktree_name);
            return Err(error);
        }
    };
    let merge_commit_id = required_string_field(&commit, "snapshot_id")?;
    finalize_current_worktree_commit_capture(repo, &commit)?;
    repo.set_worktree_materialized_snapshot(Some(&merge_commit_id))?;
    clear_branch_merge_state(repo, &worktree_name)?;
    Ok(branch_merge_result(
        "merged",
        &target_branch_name,
        source_label,
        &target_commit_id,
        source_commit_id,
        &merge_base_commit_ids,
        Some(&merge_commit_id),
        &[],
        &BTreeMap::new(),
    ))
}

fn continue_branch_merge_unlocked(
    repo: &RepoRuntime,
    message: Option<&str>,
) -> Result<JsonValue, String> {
    guard_current_worktree_task_bound_authoring(repo, "branch merge --continue")?;
    guard_no_planning_only_artifact_drift(repo, "ait branch merge --continue")?;
    let worktree_name = require_merge_worktree(repo)?;
    let metadata = load_worktree_metadata(repo, &worktree_name)?;
    if !matches!(
        metadata_string(&metadata, "merge_state").as_deref(),
        Some("conflicted" | "applying")
    ) {
        return Err(format!(
            "Worktree {worktree_name} has no conflicted branch merge to continue."
        ));
    }
    let target_branch_name = required_metadata_string(&metadata, "merge_target_line")?;
    let source_branch_name = required_metadata_string(&metadata, "merge_source_line")?;
    let source_verification_branch = metadata_string(&metadata, "merge_source_verification_line");
    let target_commit_id = required_metadata_string(&metadata, "merge_target_snapshot_id")?;
    let source_commit_id = required_metadata_string(&metadata, "merge_source_snapshot_id")?;
    let merge_base_commit_ids = metadata_string_list(&metadata, "merge_base_snapshot_ids");
    let conflict_paths = metadata_string_list(&metadata, "merge_conflict_paths");
    let conflict_kinds = metadata_string_map(&metadata, "merge_conflict_kinds");
    if repo.current_line_name()? != target_branch_name {
        return Err(format!(
            "Conflicted merge targets branch {target_branch_name}; switch back to that branch before continuing."
        ));
    }
    verify_merge_parent_heads(
        repo,
        &target_branch_name,
        source_verification_branch.as_deref(),
        &target_commit_id,
        &source_commit_id,
    )?;
    let unresolved = conflict_paths
        .iter()
        .filter(|path| workspace_path_has_merge_marker(repo, path))
        .cloned()
        .collect::<Vec<_>>();
    if !unresolved.is_empty() {
        return Err(format!(
            "Merge conflicts remain unresolved: {}. Remove every AIT merge marker after choosing the intended content, then rerun `ait branch merge --continue`.",
            summarize_path_sample(&unresolved)
        ));
    }
    let resolved_message = normalized_text(message)
        .or_else(|| metadata_string(&metadata, "merge_message"))
        .unwrap_or_else(|| format!("Merge branch {source_branch_name} into {target_branch_name}"));
    guard_current_worktree_merge_capture(repo)?;
    let store = current_worktree_commit_store(repo)?;
    let parents = vec![target_commit_id.clone(), source_commit_id.clone()];
    let commit = store.create_snapshot_with_parents(
        &repo.repo_name(),
        &target_branch_name,
        &parents,
        Some(&resolved_message),
        repo.is_worktree(),
    )?;
    let merge_commit_id = required_string_field(&commit, "snapshot_id")?;
    finalize_current_worktree_commit_capture(repo, &commit)?;
    repo.set_worktree_materialized_snapshot(Some(&merge_commit_id))?;
    clear_branch_merge_state(repo, &worktree_name)?;
    Ok(branch_merge_result(
        "continued",
        &target_branch_name,
        &source_branch_name,
        &target_commit_id,
        &source_commit_id,
        &merge_base_commit_ids,
        Some(&merge_commit_id),
        &conflict_paths,
        &conflict_kinds,
    ))
}

pub(super) fn validate_resumed_branch_merge_capture(
    repo: &RepoRuntime,
    id: &str,
) -> Result<Option<String>, String> {
    let name = resolve_runtime_worktree_name(repo, None)?;
    let metadata = load_worktree_metadata(repo, &name)?;
    if !matches!(
        metadata_string(&metadata, "merge_state").as_deref(),
        Some("applying" | "conflicted")
    ) {
        return Ok(None);
    }
    let commit = repo
        .local_snapshot_operation_store::<1>(&repo.workspace_root())?
        .snapshot_by_id(id)?
        .ok_or("Resumed merge commit is missing")?;
    let parents = vec![
        required_metadata_string(&metadata, "merge_target_snapshot_id")?,
        required_metadata_string(&metadata, "merge_source_snapshot_id")?,
    ];
    if commit.line_name != required_metadata_string(&metadata, "merge_target_line")?
        || commit.parent_snapshot_ids != parents
    {
        return Err("Resumed capture does not match the pending merge parents".to_string());
    }
    Ok(Some(name))
}

fn abort_branch_merge_unlocked(repo: &RepoRuntime) -> Result<JsonValue, String> {
    let worktree_name = require_merge_worktree(repo)?;
    let metadata = load_worktree_metadata(repo, &worktree_name)?;
    let merge_state = metadata_string(&metadata, "merge_state").unwrap_or_else(|| "idle".into());
    if !matches!(merge_state.as_str(), "conflicted" | "applying") {
        return Err(format!(
            "Worktree {worktree_name} has no active branch merge to abort."
        ));
    }
    let target_branch_name = required_metadata_string(&metadata, "merge_target_line")?;
    let source_branch_name = required_metadata_string(&metadata, "merge_source_line")?;
    let target_commit_id = required_metadata_string(&metadata, "merge_target_snapshot_id")?;
    let source_commit_id = required_metadata_string(&metadata, "merge_source_snapshot_id")?;
    if repo.current_line_name()? != target_branch_name {
        return Err(format!(
            "Active merge targets branch {target_branch_name}; switch back before aborting."
        ));
    }
    let current_target_head = local_branch_head_commit_id(repo, &target_branch_name)?;
    if current_target_head.as_deref() != Some(target_commit_id.as_str()) {
        return Err(format!(
            "Cannot abort merge because target branch {target_branch_name} moved from {target_commit_id} to {}.",
            current_target_head.as_deref().unwrap_or("none")
        ));
    }
    restore_workspace_all(
        repo,
        Some(&target_commit_id),
        Some(&target_commit_id),
        true,
        false,
    )?;
    repo.set_worktree_materialized_snapshot(Some(&target_commit_id))?;
    clear_branch_merge_state(repo, &worktree_name)?;
    Ok(branch_merge_result(
        "aborted",
        &target_branch_name,
        &source_branch_name,
        &target_commit_id,
        &source_commit_id,
        &metadata_string_list(&metadata, "merge_base_snapshot_ids"),
        None,
        &metadata_string_list(&metadata, "merge_conflict_paths"),
        &metadata_string_map(&metadata, "merge_conflict_kinds"),
    ))
}

fn compute_branch_merge_tree_plan<S>(
    store: &S,
    merge_base_commit_ids: &[String],
    target_commit_id: &str,
    source_commit_id: &str,
) -> Result<BranchMergeTreePlan, String>
where
    S: LocalCommitOperationStore + ?Sized,
{
    let file_map = |commit_id: &str| {
        store.snapshot_tree_file_rows(Some(commit_id)).map(|rows| {
            rows.into_iter()
                .map(|row| (row.path.clone(), row))
                .collect::<BTreeMap<_, _>>()
        })
    };
    let base_maps = merge_base_commit_ids
        .iter()
        .map(|commit_id| file_map(commit_id))
        .collect::<Result<Vec<_>, _>>()?;
    let target_files = file_map(target_commit_id)?;
    let source_files = file_map(source_commit_id)?;
    let (base_files, ambiguous_base_paths) = agreed_merge_base_files(&base_maps);
    let rename_conflicts = classify_rename_conflicts(&base_files, &target_files, &source_files);

    let all_paths = base_files
        .keys()
        .chain(target_files.keys())
        .chain(source_files.keys())
        .chain(rename_conflicts.keys())
        .cloned()
        .collect::<BTreeSet<_>>();
    let mut files = Vec::new();
    let mut conflict_paths = Vec::new();
    let mut conflict_kinds = BTreeMap::new();
    for path in all_paths {
        let base = base_files.get(&path).cloned().flatten();
        let target = target_files.get(&path).cloned();
        let source = source_files.get(&path).cloned();
        let action = if let Some(kind) = rename_conflicts.get(&path) {
            MergePathAction::Conflict { kind: kind.clone() }
        } else if ambiguous_base_paths.contains(&path) && target != source {
            MergePathAction::Conflict {
                kind: "multiple_merge_base".to_string(),
            }
        } else {
            classify_merge_path(store, base.as_ref(), target.as_ref(), source.as_ref())?
        };
        if let MergePathAction::Conflict { kind } = &action {
            conflict_paths.push(path.clone());
            conflict_kinds.insert(path.clone(), kind.clone());
        }
        files.push(MergePathPlan {
            path,
            base,
            target,
            source,
            action,
        });
    }
    Ok(BranchMergeTreePlan {
        files,
        conflict_paths,
        conflict_kinds,
    })
}

fn classify_rename_conflicts(
    base_files: &BTreeMap<String, Option<CommitFileRow>>,
    target_files: &BTreeMap<String, CommitFileRow>,
    source_files: &BTreeMap<String, CommitFileRow>,
) -> BTreeMap<String, String> {
    let target_renames = exact_renames(base_files, target_files);
    let source_renames = exact_renames(base_files, source_files);
    let mut rename_conflicts = BTreeMap::new();
    for (old_path, target_new_path) in &target_renames {
        if let Some(source_new_path) = source_renames.get(old_path) {
            if target_new_path != source_new_path {
                rename_conflicts.insert(old_path.clone(), "rename_rename".to_string());
            }
        } else if source_files
            .get(old_path)
            .is_some_and(|source| base_files.get(old_path).and_then(Option::as_ref) != Some(source))
        {
            rename_conflicts.insert(old_path.clone(), "rename_modify".to_string());
        }
    }
    for old_path in source_renames.keys() {
        if !target_renames.contains_key(old_path)
            && target_files.get(old_path).is_some_and(|target| {
                base_files.get(old_path).and_then(Option::as_ref) != Some(target)
            })
        {
            rename_conflicts.insert(old_path.clone(), "modify_rename".to_string());
        }
    }
    rename_conflicts
}

fn classify_merge_path<S>(
    store: &S,
    base: Option<&CommitFileRow>,
    target: Option<&CommitFileRow>,
    source: Option<&CommitFileRow>,
) -> Result<MergePathAction, String>
where
    S: LocalCommitBlobReadStore + ?Sized,
{
    classify_merge_path_with_reader(base, target, source, |row| {
        store.read_blob_bytes(&row.blob_id)
    })
}

pub(super) fn classify_merge_path_with_reader(
    base: Option<&CommitFileRow>,
    target: Option<&CommitFileRow>,
    source: Option<&CommitFileRow>,
    read: impl Fn(&CommitFileRow) -> Result<Vec<u8>, String>,
) -> Result<MergePathAction, String> {
    if target == source {
        return Ok(MergePathAction::Keep);
    }
    if target == base {
        return Ok(match source {
            Some(source) => MergePathAction::WriteRow(source.clone()),
            None => MergePathAction::Remove,
        });
    }
    if source == base {
        return Ok(MergePathAction::Keep);
    }
    let (Some(base), Some(target), Some(source)) = (base, target, source) else {
        let kind = match (base.is_some(), target.is_some(), source.is_some()) {
            (false, true, true) => "add_add",
            (true, false, true) => "delete_modify",
            (true, true, false) => "modify_delete",
            _ => "path_type",
        };
        return Ok(MergePathAction::Conflict {
            kind: kind.to_string(),
        });
    };
    if [base, target, source]
        .iter()
        .any(|row| commit_mode_is_symlink(&row.mode))
    {
        return Ok(MergePathAction::Conflict {
            kind: "symlink".to_string(),
        });
    }

    let target_content_changed = target.blob_id != base.blob_id;
    let source_content_changed = source.blob_id != base.blob_id;
    let target_mode_changed = target.mode != base.mode;
    let source_mode_changed = source.mode != base.mode;
    if target_content_changed
        && !target_mode_changed
        && !source_content_changed
        && source_mode_changed
    {
        let mut merged = target.clone();
        merged.mode = source.mode.clone();
        return Ok(MergePathAction::WriteRow(merged));
    }
    if source_content_changed
        && !source_mode_changed
        && !target_content_changed
        && target_mode_changed
    {
        let mut merged = source.clone();
        merged.mode = target.mode.clone();
        return Ok(MergePathAction::WriteRow(merged));
    }
    if target.mode != source.mode {
        return Ok(MergePathAction::Conflict {
            kind: "mode".to_string(),
        });
    }

    let base_bytes = read(base)?;
    let target_bytes = read(target)?;
    let source_bytes = read(source)?;
    Ok(
        match merge_utf8_text_bytes(&base_bytes, &target_bytes, &source_bytes) {
            TextMergeOutcome::Merged(bytes) => MergePathAction::WriteBytes {
                bytes,
                mode: target.mode.clone(),
            },
            TextMergeOutcome::Conflict => MergePathAction::Conflict {
                kind: "text".to_string(),
            },
            TextMergeOutcome::NonText => MergePathAction::Conflict {
                kind: "binary".to_string(),
            },
        },
    )
}

fn agreed_merge_base_files(
    base_maps: &[BTreeMap<String, CommitFileRow>],
) -> (BTreeMap<String, Option<CommitFileRow>>, BTreeSet<String>) {
    let all_paths = base_maps
        .iter()
        .flat_map(|files| files.keys().cloned())
        .collect::<BTreeSet<_>>();
    let mut agreed = BTreeMap::new();
    let mut ambiguous = BTreeSet::new();
    for path in all_paths {
        let first = base_maps
            .first()
            .and_then(|files| files.get(&path))
            .cloned();
        if base_maps
            .iter()
            .all(|files| files.get(&path) == first.as_ref())
        {
            agreed.insert(path, first);
        } else {
            ambiguous.insert(path.clone());
            agreed.insert(path, first);
        }
    }
    (agreed, ambiguous)
}

fn exact_renames(
    base_files: &BTreeMap<String, Option<CommitFileRow>>,
    side_files: &BTreeMap<String, CommitFileRow>,
) -> BTreeMap<String, String> {
    let added = side_files
        .iter()
        .filter(|(path, _)| !base_files.get(*path).is_some_and(Option::is_some))
        .collect::<Vec<_>>();
    let mut renames = BTreeMap::new();
    for (old_path, base) in base_files {
        let Some(base) = base else {
            continue;
        };
        if side_files.contains_key(old_path) {
            continue;
        }
        let candidates = added
            .iter()
            .filter(|(_, candidate)| same_file_identity(base, candidate))
            .map(|(path, _)| (*path).clone())
            .collect::<Vec<_>>();
        if candidates.len() == 1 {
            renames.insert(old_path.clone(), candidates[0].clone());
        }
    }
    renames
}

fn same_file_identity(left: &CommitFileRow, right: &CommitFileRow) -> bool {
    left.blob_id == right.blob_id
        && left.sha256 == right.sha256
        && left.size_bytes == right.size_bytes
        && left.mode == right.mode
}

fn commit_mode_bits(mode: &str) -> Option<u32> {
    let value = mode.trim();
    let octal = value
        .strip_prefix("0o")
        .or_else(|| value.strip_prefix("0O"))
        .unwrap_or(value);
    u32::from_str_radix(octal, 8).ok()
}

fn commit_mode_is_symlink(mode: &str) -> bool {
    commit_mode_bits(mode).is_some_and(|bits| bits & 0o170000 == 0o120000)
}

fn apply_branch_merge_plan(
    repo: &RepoRuntime,
    plan: &BranchMergeTreePlan,
    target_branch_name: &str,
    source_branch_name: &str,
    target_commit_id: &str,
    source_commit_id: &str,
) -> Result<(), String> {
    for file in &plan.files {
        match &file.action {
            MergePathAction::Keep => {}
            MergePathAction::Remove => write_workspace_commit_row(repo, &file.path, None)?,
            MergePathAction::WriteRow(row) => {
                let row = commit_file_row_json(row);
                write_workspace_commit_row(repo, &file.path, Some(&row))?;
            }
            MergePathAction::WriteBytes { bytes, mode } => {
                write_workspace_bytes(repo, &file.path, bytes, mode)?;
            }
            MergePathAction::Conflict { kind } => {
                let marker = render_branch_merge_conflict_marker(
                    repo,
                    file,
                    kind,
                    target_branch_name,
                    source_branch_name,
                    target_commit_id,
                    source_commit_id,
                )?;
                write_workspace_bytes(repo, &file.path, marker.as_bytes(), "0o644")?;
            }
        }
    }
    Ok(())
}

fn render_branch_merge_conflict_marker(
    repo: &RepoRuntime,
    file: &MergePathPlan,
    kind: &str,
    target_branch_name: &str,
    source_branch_name: &str,
    target_commit_id: &str,
    source_commit_id: &str,
) -> Result<String, String> {
    if kind == "text" {
        let base = read_worktree_commit_blob_bytes(
            repo,
            file.base.as_ref().map(commit_file_row_json).as_ref(),
        )?;
        let target = read_worktree_commit_blob_bytes(
            repo,
            file.target.as_ref().map(commit_file_row_json).as_ref(),
        )?;
        let source = read_worktree_commit_blob_bytes(
            repo,
            file.source.as_ref().map(commit_file_row_json).as_ref(),
        )?;
        if let (Ok(base), Ok(target), Ok(source)) = (
            String::from_utf8(base),
            String::from_utf8(target),
            String::from_utf8(source),
        ) {
            return Ok(format!(
                "{MERGE_MARKER_PREFIX}{target_branch_name}@{target_commit_id}\n{target}||||||| AIT base\n{base}=======\n{source}{MERGE_MARKER_SUFFIX}{source_branch_name}@{source_commit_id}\n"
            ));
        }
    }
    Ok(format!(
        "{MERGE_MARKER_PREFIX}{target_branch_name}@{target_commit_id}\nAIT merge conflict: {kind}\npath: {}\ntarget_blob: {}\n||||||| AIT base\nbase_blob: {}\n=======\nsource_blob: {}\n{MERGE_MARKER_SUFFIX}{source_branch_name}@{source_commit_id}\n",
        file.path,
        file.target.as_ref().map(|row| row.blob_id.as_str()).unwrap_or("deleted"),
        file.base.as_ref().map(|row| row.blob_id.as_str()).unwrap_or("absent_or_ambiguous"),
        file.source.as_ref().map(|row| row.blob_id.as_str()).unwrap_or("deleted"),
    ))
}

pub(super) fn write_workspace_bytes(
    repo: &RepoRuntime,
    path: &str,
    bytes: &[u8],
    mode: &str,
) -> Result<(), String> {
    let abs_path = repo.workspace_root().join(path);
    if let Ok(metadata) = fs::symlink_metadata(&abs_path) {
        if metadata.file_type().is_symlink() || metadata.is_dir() {
            if metadata.is_dir() {
                return Err(format!("Cannot write merge result over directory: {path}"));
            }
            fs::remove_file(&abs_path).map_err(|error| error.to_string())?;
        }
    }
    if let Some(parent) = abs_path.parent() {
        fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    }
    fs::write(&abs_path, bytes).map_err(|error| error.to_string())?;
    let mode = commit_mode_bits(mode)
        .ok_or_else(|| format!("Invalid commit mode {mode:?} for {path}."))?;
    set_portable_mode(&abs_path, mode & 0o777).map_err(|error| error.to_string())
}

#[expect(
    clippy::too_many_arguments,
    reason = "merge state fields map directly to the resumable persisted record"
)]
fn save_branch_merge_state(
    repo: &RepoRuntime,
    worktree_name: &str,
    state: &str,
    target_branch_name: &str,
    source_branch_name: &str,
    source_verification_branch: Option<&str>,
    target_commit_id: &str,
    source_commit_id: &str,
    merge_base_commit_ids: &[String],
    message: &str,
    plan: &BranchMergeTreePlan,
) -> Result<(), String> {
    let mut metadata = load_worktree_metadata(repo, worktree_name)?;
    metadata.insert(
        "merge_state".to_string(),
        JsonValue::String(state.to_string()),
    );
    metadata.insert(
        "merge_started_at".to_string(),
        JsonValue::String(system_event_timestamp()),
    );
    for (key, value) in [
        ("merge_target_line", target_branch_name),
        ("merge_source_line", source_branch_name),
        ("merge_target_snapshot_id", target_commit_id),
        ("merge_source_snapshot_id", source_commit_id),
        ("merge_pre_workspace_snapshot_id", target_commit_id),
        ("merge_message", message),
    ] {
        metadata.insert(key.to_string(), JsonValue::String(value.to_string()));
    }
    match source_verification_branch {
        Some(branch_name) => {
            metadata.insert(
                "merge_source_verification_line".to_string(),
                JsonValue::String(branch_name.to_string()),
            );
        }
        None => {
            metadata.remove("merge_source_verification_line");
        }
    }
    metadata.insert(
        "merge_base_snapshot_ids".to_string(),
        json_string_array(merge_base_commit_ids),
    );
    metadata.insert(
        "merge_conflict_paths".to_string(),
        json_string_array(&plan.conflict_paths),
    );
    metadata.insert(
        "merge_conflict_kinds".to_string(),
        JsonValue::Object(
            plan.conflict_kinds
                .iter()
                .map(|(path, kind)| (path.clone(), JsonValue::String(kind.clone())))
                .collect(),
        ),
    );
    metadata.insert(
        "merge_plan".to_string(),
        JsonValue::Array(plan.files.iter().map(merge_path_plan_json).collect()),
    );
    save_worktree_metadata(repo, worktree_name, &metadata)
}

pub(super) fn clear_branch_merge_state(
    repo: &RepoRuntime,
    worktree_name: &str,
) -> Result<(), String> {
    let mut metadata = load_worktree_metadata(repo, worktree_name)?;
    for key in [
        "merge_started_at",
        "merge_target_line",
        "merge_source_line",
        "merge_source_verification_line",
        "merge_target_snapshot_id",
        "merge_source_snapshot_id",
        "merge_pre_workspace_snapshot_id",
        "merge_message",
        "merge_base_snapshot_ids",
        "merge_conflict_paths",
        "merge_conflict_kinds",
        "merge_plan",
    ] {
        metadata.remove(key);
    }
    metadata.insert(
        "merge_state".to_string(),
        JsonValue::String("idle".to_string()),
    );
    save_worktree_metadata(repo, worktree_name, &metadata)
}

#[expect(
    clippy::too_many_arguments,
    reason = "arguments map directly to the stable branch merge result payload"
)]
fn branch_merge_result(
    status: &str,
    target_branch_name: &str,
    source_branch_name: &str,
    target_commit_id: &str,
    source_commit_id: &str,
    merge_base_commit_ids: &[String],
    merge_commit_id: Option<&str>,
    conflict_paths: &[String],
    conflict_kinds: &BTreeMap<String, String>,
) -> JsonValue {
    json!({
        "contract": BRANCH_MERGE_CONTRACT,
        "status": status,
        "target_line_name": target_branch_name,
        "source_line_name": source_branch_name,
        "target_snapshot_id": target_commit_id,
        "source_snapshot_id": source_commit_id,
        "merge_base_snapshot_ids": merge_base_commit_ids,
        "merge_snapshot_id": merge_commit_id,
        "merge_snapshot_created": merge_commit_id.is_some(),
        "parent_snapshot_ids": merge_commit_id.map(|_| vec![target_commit_id, source_commit_id]).unwrap_or_default(),
        "conflict_count": conflict_paths.len(),
        "conflict_paths": conflict_paths,
        "conflict_kinds": conflict_kinds,
    })
}

fn merge_path_plan_json(plan: &MergePathPlan) -> JsonValue {
    let (status, kind) = match &plan.action {
        MergePathAction::Keep => ("keep", None),
        MergePathAction::Remove => ("remove", None),
        MergePathAction::WriteRow(_) => ("write", None),
        MergePathAction::WriteBytes { .. } => ("write_merged_text", None),
        MergePathAction::Conflict { kind } => ("conflict", Some(kind.as_str())),
    };
    json!({
        "path": plan.path,
        "status": status,
        "conflict_kind": kind,
        "base": plan.base.as_ref().map(commit_file_row_json),
        "target": plan.target.as_ref().map(commit_file_row_json),
        "source": plan.source.as_ref().map(commit_file_row_json),
    })
}

fn commit_file_row_json(row: &CommitFileRow) -> JsonValue {
    json!({
        "path": row.path,
        "blob_id": row.blob_id,
        "size_bytes": row.size_bytes,
        "mode": row.mode,
        "sha256": row.sha256,
    })
}

fn require_merge_worktree(repo: &RepoRuntime) -> Result<String, String> {
    resolve_runtime_worktree_name(repo, None).map_err(|_| {
        "Divergent branch merge requires a managed worktree so conflicts can be resumed or aborted safely. Start or enter a Task worktree first.".to_string()
    })
}

pub(in crate::primitives) fn guard_no_active_branch_merge(
    repo: &RepoRuntime,
    worktree_name: Option<&str>,
    operation: &str,
) -> Result<(), String> {
    let resolved_worktree_name = match resolve_runtime_worktree_name(repo, worktree_name) {
        Ok(value) => value,
        Err(_) if worktree_name.is_none() => return Ok(()),
        Err(error) => return Err(error),
    };
    let metadata = load_worktree_metadata(repo, &resolved_worktree_name)?;
    let merge_state = metadata_string(&metadata, "merge_state").unwrap_or_else(|| "idle".into());
    if merge_state == "idle" {
        return Ok(());
    }
    Err(format!(
        "Worktree {resolved_worktree_name} has an active branch merge in state {merge_state}. Run `ait branch merge --continue` or `ait branch merge --abort` before {operation}."
    ))
}

fn guard_idle_merge_and_rebase_state(
    metadata: &JsonMap<String, JsonValue>,
    worktree_name: &str,
) -> Result<(), String> {
    if metadata_string(metadata, "merge_state").is_some_and(|state| state != "idle") {
        return Err(format!(
            "Worktree {worktree_name} already has an active branch merge. Use `ait branch merge --continue` or `--abort`."
        ));
    }
    if metadata_string(metadata, "rebase_state").as_deref() == Some("conflicted") {
        return Err(format!(
            "Worktree {worktree_name} has a conflicted rebase. Continue or abort it before merging."
        ));
    }
    Ok(())
}

fn require_active_branch(row: &JsonValue, branch_name: &str) -> Result<(), String> {
    let status = string_field(row, "status").unwrap_or_else(|| "active".to_string());
    if status == "archived" {
        Err(format!(
            "Branch {branch_name} is archived and cannot be merged."
        ))
    } else {
        Ok(())
    }
}

fn required_branch_head(row: &JsonValue, branch_name: &str) -> Result<String, String> {
    string_field(row, "head_snapshot_id")
        .ok_or_else(|| format!("Branch {branch_name} has no head commit to merge."))
}

fn require_clean_merge_workspace(repo: &RepoRuntime, target_commit_id: &str) -> Result<(), String> {
    let workspace = workspace_delta_payload(repo, Some(target_commit_id), None)?;
    if workspace
        .get("clean")
        .and_then(JsonValue::as_bool)
        .unwrap_or(false)
    {
        return Ok(());
    }
    let paths = json_path_list(workspace.get("changed_paths"));
    Err(format!(
        "Branch merge requires a clean workspace at target head {target_commit_id}; changed paths: {}.",
        summarize_path_sample(&paths)
    ))
}

fn verify_merge_parent_heads(
    repo: &RepoRuntime,
    target_branch_name: &str,
    source_verification_branch: Option<&str>,
    target_commit_id: &str,
    source_commit_id: &str,
) -> Result<(), String> {
    let mut expected_heads = vec![(target_branch_name, target_commit_id)];
    if let Some(source_branch_name) = source_verification_branch {
        expected_heads.push((source_branch_name, source_commit_id));
    }
    for (branch_name, expected) in expected_heads {
        let actual = local_branch_head_commit_id(repo, branch_name)?;
        if actual.as_deref() != Some(expected) {
            return Err(format!(
                "Cannot continue merge because branch {branch_name} moved from {expected} to {}.",
                actual.as_deref().unwrap_or("none")
            ));
        }
    }
    Ok(())
}

fn workspace_path_has_merge_marker(repo: &RepoRuntime, path: &str) -> bool {
    fs::read(repo.workspace_root().join(path))
        .ok()
        .and_then(|bytes| String::from_utf8(bytes).ok())
        .is_some_and(|text| {
            text.contains(MERGE_MARKER_PREFIX) || text.contains(MERGE_MARKER_SUFFIX)
        })
}

fn required_metadata_string(
    metadata: &JsonMap<String, JsonValue>,
    key: &str,
) -> Result<String, String> {
    metadata_string(metadata, key).ok_or_else(|| {
        format!("Active merge metadata is missing {key}; abort recovery is required.")
    })
}

fn metadata_string_list(metadata: &JsonMap<String, JsonValue>, key: &str) -> Vec<String> {
    metadata
        .get(key)
        .and_then(JsonValue::as_array)
        .into_iter()
        .flatten()
        .filter_map(JsonValue::as_str)
        .map(str::to_string)
        .collect()
}

fn metadata_string_map(
    metadata: &JsonMap<String, JsonValue>,
    key: &str,
) -> BTreeMap<String, String> {
    metadata
        .get(key)
        .and_then(JsonValue::as_object)
        .into_iter()
        .flat_map(|values| values.iter())
        .filter_map(|(path, value)| value.as_str().map(|kind| (path.clone(), kind.to_string())))
        .collect()
}

fn json_string_array(values: &[String]) -> JsonValue {
    JsonValue::Array(values.iter().cloned().map(JsonValue::String).collect())
}

// Internal compatibility ports for existing workflow recovery callers.
pub use branch_merge as line_merge;
pub(super) use clear_branch_merge_state as clear_line_merge_state;
pub(in crate::primitives) use guard_no_active_branch_merge as guard_no_active_line_merge;
pub(in crate::primitives) use start_branch_merge_from_commit_unlocked as start_line_merge_from_snapshot_unlocked;
pub(super) use validate_resumed_branch_merge_capture as validate_resumed_line_merge_capture;

#[cfg(test)]
mod tests {
    use super::*;

    struct MemoryBlobs(BTreeMap<String, Vec<u8>>);

    impl LocalCommitBlobReadStore for MemoryBlobs {
        fn read_blob_bytes(&self, blob_id: &str) -> Result<Vec<u8>, String> {
            self.0
                .get(blob_id)
                .cloned()
                .ok_or_else(|| format!("missing blob {blob_id}"))
        }
    }

    fn row(path: &str, blob: &str, mode: &str) -> CommitFileRow {
        CommitFileRow {
            path: path.to_string(),
            blob_id: blob.to_string(),
            size_bytes: 1,
            mode: mode.to_string(),
            sha256: blob.to_string(),
        }
    }

    #[test]
    fn agreed_merge_bases_mark_only_disputed_paths_ambiguous() {
        let (agreed, ambiguous) = agreed_merge_base_files(&[
            BTreeMap::from([
                ("same".to_string(), row("same", "A", "0o644")),
                ("different".to_string(), row("different", "B", "0o644")),
            ]),
            BTreeMap::from([
                ("same".to_string(), row("same", "A", "0o644")),
                ("different".to_string(), row("different", "C", "0o644")),
            ]),
        ]);
        assert_eq!(agreed["same"].as_ref().unwrap().blob_id, "A");
        assert_eq!(ambiguous, BTreeSet::from(["different".to_string()]));
    }

    #[test]
    fn exact_rename_detection_requires_one_content_identity_candidate() {
        let base = BTreeMap::from([("old".to_string(), Some(row("old", "A", "0o644")))]);
        let side = BTreeMap::from([("new".to_string(), row("new", "A", "0o644"))]);
        assert_eq!(
            exact_renames(&base, &side),
            BTreeMap::from([("old".to_string(), "new".to_string())])
        );
    }

    fn conflict_kind(action: MergePathAction) -> String {
        match action {
            MergePathAction::Conflict { kind } => kind,
            _ => panic!("expected conflict action"),
        }
    }

    #[test]
    fn merge_path_conflict_classifications_are_stable() {
        let store = MemoryBlobs(BTreeMap::from([
            ("B".to_string(), b"base\n".to_vec()),
            ("T".to_string(), b"target\n".to_vec()),
            ("S".to_string(), b"source\n".to_vec()),
            ("BB".to_string(), vec![0, 1]),
            ("BT".to_string(), vec![0, 2]),
            ("BS".to_string(), vec![0, 3]),
        ]));
        let base = row("file", "B", "0o644");
        let target = row("file", "T", "0o644");
        let source = row("file", "S", "0o644");
        assert_eq!(
            conflict_kind(classify_merge_path(&store, None, Some(&target), Some(&source)).unwrap()),
            "add_add"
        );
        assert_eq!(
            conflict_kind(classify_merge_path(&store, Some(&base), None, Some(&source)).unwrap()),
            "delete_modify"
        );
        assert_eq!(
            conflict_kind(classify_merge_path(&store, Some(&base), Some(&target), None).unwrap()),
            "modify_delete"
        );
        assert_eq!(
            conflict_kind(
                classify_merge_path(&store, Some(&base), Some(&target), Some(&source)).unwrap()
            ),
            "text"
        );

        let binary_base = row("binary", "BB", "0o644");
        let binary_target = row("binary", "BT", "0o644");
        let binary_source = row("binary", "BS", "0o644");
        assert_eq!(
            conflict_kind(
                classify_merge_path(
                    &store,
                    Some(&binary_base),
                    Some(&binary_target),
                    Some(&binary_source),
                )
                .unwrap()
            ),
            "binary"
        );

        let mode_target = row("file", "B", "0o755");
        let mode_source = row("file", "B", "0o700");
        assert_eq!(
            conflict_kind(
                classify_merge_path(&store, Some(&base), Some(&mode_target), Some(&mode_source),)
                    .unwrap()
            ),
            "mode"
        );

        let symlink_base = row("link", "B", "0o120777");
        let symlink_target = row("link", "T", "0o120777");
        let symlink_source = row("link", "S", "0o120777");
        assert_eq!(
            conflict_kind(
                classify_merge_path(
                    &store,
                    Some(&symlink_base),
                    Some(&symlink_target),
                    Some(&symlink_source),
                )
                .unwrap()
            ),
            "symlink"
        );
    }

    #[test]
    fn rename_conflict_classifications_are_stable() {
        let base = BTreeMap::from([("old".to_string(), Some(row("old", "A", "0o644")))]);
        let target_renamed =
            BTreeMap::from([("target-new".to_string(), row("target-new", "A", "0o644"))]);
        let source_modified = BTreeMap::from([("old".to_string(), row("old", "B", "0o644"))]);
        assert_eq!(
            classify_rename_conflicts(&base, &target_renamed, &source_modified)["old"],
            "rename_modify"
        );
        assert_eq!(
            classify_rename_conflicts(&base, &source_modified, &target_renamed)["old"],
            "modify_rename"
        );
        let source_renamed =
            BTreeMap::from([("source-new".to_string(), row("source-new", "A", "0o644"))]);
        assert_eq!(
            classify_rename_conflicts(&base, &target_renamed, &source_renamed)["old"],
            "rename_rename"
        );
    }

    #[test]
    fn commit_mode_classification_accepts_git_and_native_octal_forms() {
        assert!(commit_mode_is_symlink("0o120000"));
        assert!(commit_mode_is_symlink("120777"));
        assert!(!commit_mode_is_symlink("0o100644"));
        assert!(!commit_mode_is_symlink("0o755"));
        assert_eq!(commit_mode_bits("0o100755").unwrap() & 0o777, 0o755);
    }
}
