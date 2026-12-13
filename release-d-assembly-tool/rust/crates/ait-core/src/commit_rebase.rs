//! Pure tree and ordered history replay. This module neither authors Commits
//! nor changes workflow receipts, ownership, or publication mappings.
use std::collections::{BTreeMap, BTreeSet};

use crate::local_commit::CommitFileRow;
use crate::workflow_binary_db::SnapshotWorkflowBinding as CommitWorkflowBinding;

pub type CommitFileMap = BTreeMap<String, CommitFileRow>;

// Public Rust compatibility spellings identify the same planning API.
pub use self::{
    plan_commit_history_rebase as plan_snapshot_history_rebase,
    rebase_commit_files as rebase_snapshot_files, CommitFileMap as SnapshotFileMap,
    CommitHistoryBoundary as SnapshotHistoryBoundary,
    CommitHistoryRebaseError as SnapshotHistoryRebaseError,
    CommitHistoryRebaseStep as SnapshotHistoryRebaseStep, CommitRebaseApply as SnapshotRebaseApply,
    CommitRebasePath as SnapshotRebasePath, CommitRebaseResolution as SnapshotRebaseResolution,
    CommitReplayParent as SnapshotReplayParent, CommitTreeRebasePlan as SnapshotTreeRebasePlan,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CommitRebaseResolution {
    Target,
    Feature,
    SameResult,
    Conflict,
}

impl CommitRebaseResolution {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Target => "target",
            Self::Feature => "feature",
            Self::SameResult => "same_result",
            Self::Conflict => "conflict",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CommitRebaseApply {
    Unchanged,
    Write,
    Remove,
    Conflict,
}

impl CommitRebaseApply {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Unchanged => "unchanged",
            Self::Write => "write",
            Self::Remove => "remove",
            Self::Conflict => "conflict",
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CommitRebasePath {
    pub path: String,
    pub feature_changed: bool,
    pub target_changed: bool,
    pub resolution: CommitRebaseResolution,
    pub apply: CommitRebaseApply,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CommitTreeRebasePlan {
    pub feature_delta_count: usize,
    pub paths: Vec<CommitRebasePath>,
    pub write_paths: Vec<String>,
    pub remove_paths: Vec<String>,
    pub conflict_paths: Vec<String>,
    /// Never expose a partially merged tree as a successful replay.
    pub merged_files: Option<CommitFileMap>,
}

/// The worktree rebase rule: apply an exclusive feature change, keep an
/// exclusive target change, deduplicate equal results, and stop on divergence.
/// Full rows participate in equality, including mode and symlink identity.
pub fn rebase_commit_files(
    base: &CommitFileMap,
    feature: &CommitFileMap,
    target: &CommitFileMap,
) -> CommitTreeRebasePlan {
    let paths = base
        .keys()
        .chain(feature.keys())
        .chain(target.keys())
        .cloned()
        .collect::<BTreeSet<_>>();
    let mut plan = CommitTreeRebasePlan {
        feature_delta_count: 0,
        paths: Vec::new(),
        write_paths: Vec::new(),
        remove_paths: Vec::new(),
        conflict_paths: Vec::new(),
        merged_files: None,
    };
    let mut merged = target.clone();
    for path in paths {
        let old = base.get(&path);
        let source = feature.get(&path);
        let destination = target.get(&path);
        let feature_changed = source != old;
        let target_changed = destination != old;
        if !feature_changed && !target_changed {
            continue;
        }
        plan.feature_delta_count += usize::from(feature_changed);
        let (resolution, apply) = if !feature_changed {
            (CommitRebaseResolution::Target, CommitRebaseApply::Unchanged)
        } else if !target_changed {
            if let Some(row) = source {
                merged.insert(path.clone(), row.clone());
                plan.write_paths.push(path.clone());
                (CommitRebaseResolution::Feature, CommitRebaseApply::Write)
            } else {
                merged.remove(&path);
                plan.remove_paths.push(path.clone());
                (CommitRebaseResolution::Feature, CommitRebaseApply::Remove)
            }
        } else if source == destination {
            (
                CommitRebaseResolution::SameResult,
                CommitRebaseApply::Unchanged,
            )
        } else {
            plan.conflict_paths.push(path.clone());
            (
                CommitRebaseResolution::Conflict,
                CommitRebaseApply::Conflict,
            )
        };
        plan.paths.push(CommitRebasePath {
            path,
            feature_changed,
            target_changed,
            resolution,
            apply,
        });
    }
    if plan.conflict_paths.is_empty() {
        plan.merged_files = Some(merged);
    }
    plan
}

/// One validated, consecutive source boundary. Metadata is borrowed unchanged
/// by the plan so the caller retains its original receipts and published maps.
#[derive(Clone, Debug)]
pub struct CommitHistoryBoundary<M> {
    // Public field spellings remain compatible with existing Rust struct literals.
    pub base_snapshot_id: String,
    pub snapshot_id: String,
    pub owner: CommitWorkflowBinding,
    pub base_files: CommitFileMap,
    pub files: CommitFileMap,
    pub metadata: M,
}

impl<M> CommitHistoryBoundary<M> {
    pub fn base_commit_id(&self) -> &str {
        &self.base_snapshot_id
    }

    pub fn commit_id(&self) -> &str {
        &self.snapshot_id
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum CommitReplayParent {
    Existing(String),
    /// Index of the preceding step whose newly authored ID is not known yet.
    Replayed(usize),
}

#[derive(Debug)]
pub struct CommitHistoryRebaseStep<'a, M> {
    pub source: &'a CommitHistoryBoundary<M>,
    pub parent: CommitReplayParent,
    pub files: CommitFileMap,
    /// Same content is insufficient for reuse: its parent must also match.
    pub reuse_snapshot_id: Option<&'a str>,
}

impl<'a, M> CommitHistoryRebaseStep<'a, M> {
    pub fn reuse_commit_id(&self) -> Option<&'a str> {
        self.reuse_snapshot_id
    }

    pub fn set_reuse_commit_id(&mut self, commit_id: Option<&'a str>) {
        self.reuse_snapshot_id = commit_id;
    }
}

#[derive(Debug, Eq, PartialEq)]
pub enum CommitHistoryRebaseError {
    InvalidHistory(String),
    Conflict {
        task_id: String,
        snapshot_id: String,
        paths: Vec<String>,
    },
}

impl CommitHistoryRebaseError {
    pub fn commit_id(&self) -> Option<&str> {
        match self {
            Self::InvalidHistory(_) => None,
            Self::Conflict { snapshot_id, .. } => Some(snapshot_id),
        }
    }
}

/// Replay each eligible boundary on the target or the previous replay output.
/// Inputs must exclude any prefix already present in the target. A conflict
/// returns no partial plan; callers must resolve it before capture or CI.
pub fn plan_commit_history_rebase<'a, M>(
    target_commit_id: &str,
    target_files: &CommitFileMap,
    boundaries: &'a [CommitHistoryBoundary<M>],
) -> Result<Vec<CommitHistoryRebaseStep<'a, M>>, CommitHistoryRebaseError> {
    let invalid = |message: &str| CommitHistoryRebaseError::InvalidHistory(message.into());
    if target_commit_id.trim().is_empty() || boundaries.is_empty() {
        return Err(invalid(
            "History replay requires a target and source boundaries",
        ));
    }
    let mut seen_commits = BTreeSet::from([&boundaries[0].base_snapshot_id]);
    let mut seen_tasks = BTreeSet::new();
    let mut previous_task = None;
    let mut previous_source: Option<&CommitHistoryBoundary<M>> = None;
    // Validate the complete input before computing any output.
    for boundary in boundaries {
        if boundary.base_snapshot_id.trim().is_empty()
            || boundary.snapshot_id.trim().is_empty()
            || boundary.base_snapshot_id == boundary.snapshot_id
            || boundary.owner.task_id.trim().is_empty()
            || boundary.owner.line_name.trim().is_empty()
            || !seen_commits.insert(&boundary.snapshot_id)
        {
            return Err(invalid(
                "History replay has an invalid identity or repeated Snapshot",
            ));
        }
        if previous_task != Some(&boundary.owner.task_id) {
            if !seen_tasks.insert(&boundary.owner.task_id) {
                return Err(invalid("History replay returns to an earlier Task"));
            }
            previous_task = Some(&boundary.owner.task_id);
        }
        if let Some(previous) = previous_source {
            if boundary.base_snapshot_id != previous.snapshot_id
                || boundary.base_files != previous.files
            {
                return Err(invalid(
                    "History replay contains a gap or conflicting immutable tree",
                ));
            }
        }
        if boundary.snapshot_id == target_commit_id {
            return Err(invalid(
                "Select only the history suffix not already present in the target",
            ));
        }
        if boundary.base_snapshot_id == target_commit_id && boundary.base_files != *target_files {
            return Err(invalid(
                "Target Snapshot has conflicting immutable tree content",
            ));
        }
        previous_source = Some(boundary);
    }
    let mut parent = CommitReplayParent::Existing(target_commit_id.into());
    let mut files = target_files.clone();
    let mut steps = Vec::with_capacity(boundaries.len());
    for (index, source) in boundaries.iter().enumerate() {
        let merged = rebase_commit_files(&source.base_files, &source.files, &files);
        let Some(replayed_files) = merged.merged_files else {
            return Err(CommitHistoryRebaseError::Conflict {
                task_id: source.owner.task_id.clone(),
                snapshot_id: source.snapshot_id.clone(),
                paths: merged.conflict_paths,
            });
        };
        let reuse = parent == CommitReplayParent::Existing(source.base_snapshot_id.clone())
            && replayed_files == source.files;
        let next_parent = if reuse {
            CommitReplayParent::Existing(source.snapshot_id.clone())
        } else {
            CommitReplayParent::Replayed(index)
        };
        steps.push(CommitHistoryRebaseStep {
            source,
            parent,
            files: replayed_files.clone(),
            reuse_snapshot_id: reuse.then_some(source.snapshot_id.as_str()),
        });
        files = replayed_files;
        parent = next_parent;
    }
    Ok(steps)
}

#[cfg(test)]
mod tests;
