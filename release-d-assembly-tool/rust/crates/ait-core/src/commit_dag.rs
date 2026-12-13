use crate::commit_store::{validate_commit_parent_set, CommitParentLink, CommitStore};
use std::collections::{BTreeMap, BTreeSet, VecDeque};

pub const DEFAULT_COMMIT_DAG_MAX_DEPTH: usize = 1_000_000;
pub const DEFAULT_COMMIT_DAG_MAX_RESULTS: usize = 1_000_000;
pub const DEFAULT_COMMIT_DAG_BATCH_SIZE: usize = 256;

// Public Rust compatibility spellings identify the same constants, types and functions.
pub use self::{
    commit_ancestor_closure as snapshot_ancestor_closure,
    commit_ancestor_closure_from_parent_map as snapshot_ancestor_closure_from_parent_map,
    commit_ancestor_distance as snapshot_ancestor_distance,
    commit_ancestor_distance_with_cache as snapshot_ancestor_distance_with_cache,
    commit_descendant_closure as snapshot_descendant_closure,
    commit_first_parent_chain as snapshot_first_parent_chain,
    commit_is_ancestor as snapshot_is_ancestor, commit_merge_bases as snapshot_merge_bases,
    commit_merge_bases_from_parent_map as snapshot_merge_bases_from_parent_map,
    topological_commit_order as topological_snapshot_order,
    CommitAncestorDistanceCache as SnapshotAncestorDistanceCache,
    CommitDagLimitMode as SnapshotDagLimitMode, CommitDagLimits as SnapshotDagLimits,
    CommitDagTraversal as SnapshotDagTraversal, CommitParentMode as SnapshotParentMode,
    DEFAULT_COMMIT_DAG_BATCH_SIZE as DEFAULT_SNAPSHOT_DAG_BATCH_SIZE,
    DEFAULT_COMMIT_DAG_MAX_DEPTH as DEFAULT_SNAPSHOT_DAG_MAX_DEPTH,
    DEFAULT_COMMIT_DAG_MAX_RESULTS as DEFAULT_SNAPSHOT_DAG_MAX_RESULTS,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CommitParentMode {
    AllParents,
    FirstParent,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CommitDagLimitMode {
    Error,
    Truncate,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CommitDagLimits {
    pub max_depth: usize,
    pub max_results: usize,
    pub batch_size: usize,
    pub limit_mode: CommitDagLimitMode,
}

impl Default for CommitDagLimits {
    fn default() -> Self {
        Self {
            max_depth: DEFAULT_COMMIT_DAG_MAX_DEPTH,
            max_results: DEFAULT_COMMIT_DAG_MAX_RESULTS,
            batch_size: DEFAULT_COMMIT_DAG_BATCH_SIZE,
            limit_mode: CommitDagLimitMode::Error,
        }
    }
}

impl CommitDagLimits {
    pub fn validate(self) -> Result<Self, String> {
        if self.max_results == 0 {
            return Err("Commit DAG max_results must be greater than zero.".to_string());
        }
        if self.batch_size == 0 {
            return Err("Commit DAG batch_size must be greater than zero.".to_string());
        }
        Ok(self)
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CommitDagTraversal {
    // Retain public field spellings for existing Rust struct literals.
    pub topological_snapshot_ids: Vec<String>,
    pub parent_snapshot_ids: BTreeMap<String, Vec<String>>,
    pub depth_by_snapshot_id: BTreeMap<String, usize>,
    pub truncated: bool,
}

impl CommitDagTraversal {
    pub fn topological_commit_ids(&self) -> &[String] {
        &self.topological_snapshot_ids
    }

    pub fn parent_commit_ids(&self) -> &BTreeMap<String, Vec<String>> {
        &self.parent_snapshot_ids
    }

    pub fn depth_by_commit_id(&self) -> &BTreeMap<String, usize> {
        &self.depth_by_snapshot_id
    }

    pub fn contains(&self, commit_id: &str) -> bool {
        self.parent_snapshot_ids.contains_key(commit_id)
    }

    pub fn distance_from_head(&self, commit_id: &str) -> Option<usize> {
        self.depth_by_snapshot_id.get(commit_id).copied()
    }
}

#[derive(Clone, Debug, Default)]
pub struct CommitAncestorDistanceCache {
    parent_links: BTreeMap<String, Option<CommitParentLink>>,
}

impl CommitAncestorDistanceCache {
    fn parent_links<S>(
        &mut self,
        store: &S,
        commit_ids: &[String],
    ) -> Result<Vec<Option<CommitParentLink>>, String>
    where
        S: CommitStore + ?Sized,
    {
        let missing_commit_ids = commit_ids
            .iter()
            .filter(|commit_id| !self.parent_links.contains_key(*commit_id))
            .cloned()
            .collect::<Vec<_>>();
        if !missing_commit_ids.is_empty() {
            let links = store.snapshot_parent_links(&missing_commit_ids)?;
            if links.len() != missing_commit_ids.len() {
                return Err(format!(
                    "Commit DAG parent batch returned {} rows for {} requested snapshots.",
                    links.len(),
                    missing_commit_ids.len()
                ));
            }
            for (commit_id, link) in missing_commit_ids.into_iter().zip(links) {
                self.parent_links.insert(commit_id, link);
            }
        }
        commit_ids
            .iter()
            .map(|commit_id| {
                self.parent_links.get(commit_id).cloned().ok_or_else(|| {
                    format!("Commit DAG distance cache lost requested commit {commit_id}.")
                })
            })
            .collect()
    }
}

pub fn commit_ancestor_closure<S>(
    store: &S,
    head_commit_ids: &[String],
    stop_at_commit_ids: &BTreeSet<String>,
    parent_mode: CommitParentMode,
    limits: CommitDagLimits,
) -> Result<CommitDagTraversal, String>
where
    S: CommitStore + ?Sized,
{
    let limits = limits.validate()?;
    let heads = canonical_commit_ids(head_commit_ids, "head")?;
    if heads.is_empty() {
        return Ok(CommitDagTraversal {
            topological_snapshot_ids: Vec::new(),
            parent_snapshot_ids: BTreeMap::new(),
            depth_by_snapshot_id: BTreeMap::new(),
            truncated: false,
        });
    }

    let mut pending = VecDeque::new();
    let mut discovered = BTreeSet::new();
    let mut depth_by_commit_id = BTreeMap::new();
    let mut requested_by = BTreeMap::<String, Option<String>>::new();
    let mut discovery_rank = BTreeMap::new();
    let mut next_rank = 0usize;
    let mut truncated = false;
    for head in heads {
        if stop_at_commit_ids.contains(&head) || discovered.contains(&head) {
            continue;
        }
        if discovered.len() >= limits.max_results
            && truncate_or_error(
                limits,
                &mut truncated,
                format!(
                    "Commit DAG traversal exceeded max_results {} while queuing head {head}.",
                    limits.max_results
                ),
            )?
        {
            continue;
        }
        discovered.insert(head.clone());
        depth_by_commit_id.insert(head.clone(), 0);
        requested_by.insert(head.clone(), None);
        discovery_rank.insert(head.clone(), next_rank);
        next_rank += 1;
        pending.push_back(head);
    }

    let mut parent_commit_ids = BTreeMap::new();
    while !pending.is_empty() {
        let mut batch = Vec::with_capacity(limits.batch_size.min(pending.len()));
        while batch.len() < limits.batch_size {
            let Some(commit_id) = pending.pop_front() else {
                break;
            };
            batch.push(commit_id);
        }
        let links = store.snapshot_parent_links(&batch)?;
        if links.len() != batch.len() {
            return Err(format!(
                "Commit DAG parent batch returned {} rows for {} requested snapshots.",
                links.len(),
                batch.len()
            ));
        }
        for (commit_id, link) in batch.into_iter().zip(links) {
            let link = require_parent_link(&commit_id, link, requested_by.get(&commit_id))?;
            let mut parents = selected_parents(&link, parent_mode)?;
            parents.retain(|parent| !stop_at_commit_ids.contains(parent));
            let depth = depth_by_commit_id
                .get(&commit_id)
                .copied()
                .ok_or_else(|| format!("Commit DAG lost depth for {commit_id}."))?;
            if !parents.is_empty()
                && depth >= limits.max_depth
                && truncate_or_error(
                    limits,
                    &mut truncated,
                    format!(
                        "Commit DAG traversal exceeded max_depth {} at {commit_id}.",
                        limits.max_depth
                    ),
                )?
            {
                parents.clear();
            }
            let mut included_parents = Vec::with_capacity(parents.len());
            for parent in parents {
                if !discovered.contains(&parent) {
                    if discovered.len() >= limits.max_results
                        && truncate_or_error(
                            limits,
                            &mut truncated,
                            format!(
                                "Commit DAG traversal exceeded max_results {} while reading parent {parent} of {commit_id}.",
                                limits.max_results
                            ),
                        )?
                    {
                        continue;
                    }
                    discovered.insert(parent.clone());
                    depth_by_commit_id.insert(parent.clone(), depth + 1);
                    requested_by.insert(parent.clone(), Some(commit_id.clone()));
                    discovery_rank.insert(parent.clone(), next_rank);
                    next_rank += 1;
                    pending.push_back(parent.clone());
                }
                included_parents.push(parent);
            }
            parent_commit_ids.insert(commit_id, included_parents);
        }
    }

    let topological_commit_ids =
        topological_order_with_rank(&parent_commit_ids, &BTreeSet::new(), Some(&discovery_rank))?;
    Ok(CommitDagTraversal {
        topological_snapshot_ids: topological_commit_ids,
        parent_snapshot_ids: parent_commit_ids,
        depth_by_snapshot_id: depth_by_commit_id,
        truncated,
    })
}

pub fn commit_ancestor_closure_from_parent_map(
    parent_commit_ids: &BTreeMap<String, Vec<String>>,
    head_commit_ids: &[String],
    stop_at_commit_ids: &BTreeSet<String>,
    parent_mode: CommitParentMode,
    limits: CommitDagLimits,
) -> Result<CommitDagTraversal, String> {
    let limits = limits.validate()?;
    let heads = canonical_commit_ids(head_commit_ids, "head")?;
    let mut pending = VecDeque::new();
    let mut discovered = BTreeSet::new();
    let mut selected = BTreeMap::new();
    let mut depth_by_commit_id = BTreeMap::new();
    let mut discovery_rank = BTreeMap::new();
    let mut next_rank = 0usize;
    let mut truncated = false;
    for head in heads {
        if stop_at_commit_ids.contains(&head) || discovered.contains(&head) {
            continue;
        }
        if discovered.len() >= limits.max_results
            && truncate_or_error(
                limits,
                &mut truncated,
                format!(
                    "Commit DAG traversal exceeded max_results {} while queuing head {head}.",
                    limits.max_results
                ),
            )?
        {
            continue;
        }
        discovered.insert(head.clone());
        pending.push_back(head.clone());
        depth_by_commit_id.insert(head.clone(), 0);
        discovery_rank.insert(head, next_rank);
        next_rank += 1;
    }

    while let Some(commit_id) = pending.pop_front() {
        let parents = parent_commit_ids
            .get(&commit_id)
            .ok_or_else(|| format!("Commit DAG is missing commit {commit_id}."))?;
        validate_commit_parent_set(
            Some(&commit_id),
            parents,
            parents.first().map(String::as_str),
            parents.first().map(String::as_str),
        )?;
        let mut parents = match parent_mode {
            CommitParentMode::AllParents => parents.clone(),
            CommitParentMode::FirstParent => parents.first().cloned().into_iter().collect(),
        };
        parents.retain(|parent| !stop_at_commit_ids.contains(parent));
        let depth = depth_by_commit_id[&commit_id];
        if !parents.is_empty()
            && depth >= limits.max_depth
            && truncate_or_error(
                limits,
                &mut truncated,
                format!(
                    "Commit DAG traversal exceeded max_depth {} at {commit_id}.",
                    limits.max_depth
                ),
            )?
        {
            parents.clear();
        }
        let mut included_parents = Vec::with_capacity(parents.len());
        for parent in parents {
            if !discovered.contains(&parent) {
                if discovered.len() >= limits.max_results
                    && truncate_or_error(
                        limits,
                        &mut truncated,
                        format!(
                            "Commit DAG traversal exceeded max_results {} while reading parent {parent} of {commit_id}.",
                            limits.max_results
                        ),
                    )?
                {
                    continue;
                }
                if !parent_commit_ids.contains_key(&parent) {
                    return Err(format!(
                        "Commit DAG parent {parent} referenced by {commit_id} is missing."
                    ));
                }
                discovered.insert(parent.clone());
                depth_by_commit_id.insert(parent.clone(), depth + 1);
                discovery_rank.insert(parent.clone(), next_rank);
                next_rank += 1;
                pending.push_back(parent.clone());
            }
            included_parents.push(parent);
        }
        selected.insert(commit_id, included_parents);
    }

    let topological_commit_ids =
        topological_order_with_rank(&selected, &BTreeSet::new(), Some(&discovery_rank))?;
    Ok(CommitDagTraversal {
        topological_snapshot_ids: topological_commit_ids,
        parent_snapshot_ids: selected,
        depth_by_snapshot_id: depth_by_commit_id,
        truncated,
    })
}

pub fn commit_descendant_closure<S>(
    store: &S,
    root_commit_ids: &[String],
    parent_mode: CommitParentMode,
    limits: CommitDagLimits,
) -> Result<CommitDagTraversal, String>
where
    S: CommitStore + ?Sized,
{
    let limits = limits.validate()?;
    let roots = canonical_commit_ids(root_commit_ids, "root")?;
    if roots.is_empty() {
        return Ok(CommitDagTraversal {
            topological_snapshot_ids: Vec::new(),
            parent_snapshot_ids: BTreeMap::new(),
            depth_by_snapshot_id: BTreeMap::new(),
            truncated: false,
        });
    }

    let root_links = store.snapshot_parent_links(&roots)?;
    if root_links.len() != roots.len() {
        return Err(format!(
            "Commit DAG root batch returned {} rows for {} requested snapshots.",
            root_links.len(),
            roots.len()
        ));
    }

    let mut discovered = BTreeSet::new();
    let mut depth_by_commit_id = BTreeMap::new();
    let mut discovery_rank = BTreeMap::new();
    let mut link_by_commit_id = BTreeMap::new();
    let mut frontier = BTreeSet::new();
    let mut next_rank = 0usize;
    let mut truncated = false;
    for (root, link) in roots.into_iter().zip(root_links) {
        let link = require_parent_link(&root, link, None)?;
        if discovered.contains(&root) {
            continue;
        }
        if discovered.len() >= limits.max_results
            && truncate_or_error(
                limits,
                &mut truncated,
                format!(
                    "Commit DAG traversal exceeded max_results {} while queuing root {root}.",
                    limits.max_results
                ),
            )?
        {
            continue;
        }
        discovered.insert(root.clone());
        depth_by_commit_id.insert(root.clone(), 0);
        discovery_rank.insert(root.clone(), next_rank);
        next_rank += 1;
        frontier.insert(root.clone());
        link_by_commit_id.insert(root, link);
    }

    let mut depth = 0usize;
    while !frontier.is_empty() {
        let at_depth_limit = depth >= limits.max_depth;
        let available = limits.max_results.saturating_sub(discovered.len());
        let mut candidates = BTreeMap::<String, CommitParentLink>::new();
        let mut cursor = 0usize;
        loop {
            let page = store.snapshot_parent_link_page(cursor, limits.batch_size)?;
            if page.links.len() > limits.batch_size {
                return Err(format!(
                    "Commit parent-link page returned {} rows for limit {}.",
                    page.links.len(),
                    limits.batch_size
                ));
            }
            for link in page.links {
                let child_commit_id = link.snapshot_id.clone();
                let parents = selected_parents(&link, parent_mode)?;
                if !parents.iter().any(|parent| frontier.contains(parent)) {
                    continue;
                }
                if let Some(child_depth) = depth_by_commit_id.get(&child_commit_id).copied() {
                    if child_depth <= depth {
                        return Err(format!(
                            "Cycle detected in Commit DAG at {child_commit_id}."
                        ));
                    }
                    continue;
                }
                if at_depth_limit
                    && truncate_or_error(
                        limits,
                        &mut truncated,
                        format!(
                            "Commit DAG traversal exceeded max_depth {} at descendant {child_commit_id}.",
                            limits.max_depth
                        ),
                    )? {
                        continue;
                    }
                if candidates.contains_key(&child_commit_id) {
                    continue;
                }
                if candidates.len() < available {
                    candidates.insert(child_commit_id, link);
                    continue;
                }
                if limits.limit_mode == CommitDagLimitMode::Error {
                    return Err(format!(
                        "Commit DAG traversal exceeded max_results {} while reading descendant {child_commit_id}.",
                        limits.max_results
                    ));
                }
                truncated = true;
                if let Some(last_commit_id) = candidates.keys().next_back().cloned() {
                    if child_commit_id < last_commit_id {
                        candidates.remove(&last_commit_id);
                        candidates.insert(child_commit_id, link);
                    }
                }
            }
            let Some(next_cursor) = page.next_cursor else {
                break;
            };
            if next_cursor <= cursor {
                return Err(format!(
                    "Commit parent-link page cursor did not advance from {cursor} to {next_cursor}."
                ));
            }
            cursor = next_cursor;
        }

        if candidates.is_empty() {
            break;
        }
        frontier.clear();
        depth = depth.saturating_add(1);
        for (commit_id, link) in candidates {
            discovered.insert(commit_id.clone());
            depth_by_commit_id.insert(commit_id.clone(), depth);
            discovery_rank.insert(commit_id.clone(), next_rank);
            next_rank += 1;
            frontier.insert(commit_id.clone());
            link_by_commit_id.insert(commit_id, link);
        }
    }

    let mut parent_commit_ids = BTreeMap::new();
    for (commit_id, link) in link_by_commit_id {
        let depth = depth_by_commit_id
            .get(&commit_id)
            .copied()
            .ok_or_else(|| format!("Commit DAG lost depth for {commit_id}."))?;
        let mut parents = if depth == 0 {
            Vec::new()
        } else {
            selected_parents(&link, parent_mode)?
        };
        parents.retain(|parent| discovered.contains(parent));
        parent_commit_ids.insert(commit_id, parents);
    }
    let topological_commit_ids =
        topological_order_with_rank(&parent_commit_ids, &BTreeSet::new(), Some(&discovery_rank))?;
    Ok(CommitDagTraversal {
        topological_snapshot_ids: topological_commit_ids,
        parent_snapshot_ids: parent_commit_ids,
        depth_by_snapshot_id: depth_by_commit_id,
        truncated,
    })
}

pub fn topological_commit_order(
    parent_commit_ids: &BTreeMap<String, Vec<String>>,
    known_external_commit_ids: &BTreeSet<String>,
) -> Result<Vec<String>, String> {
    topological_order_with_rank(parent_commit_ids, known_external_commit_ids, None)
}

pub fn commit_is_ancestor<S>(
    store: &S,
    ancestor_commit_id: &str,
    descendant_commit_id: &str,
    limits: CommitDagLimits,
) -> Result<Option<usize>, String>
where
    S: CommitStore + ?Sized,
{
    commit_ancestor_distance(store, ancestor_commit_id, descendant_commit_id, limits)
}

pub fn commit_ancestor_distance<S>(
    store: &S,
    ancestor_commit_id: &str,
    descendant_commit_id: &str,
    limits: CommitDagLimits,
) -> Result<Option<usize>, String>
where
    S: CommitStore + ?Sized,
{
    commit_ancestor_distance_with_cache(
        store,
        ancestor_commit_id,
        descendant_commit_id,
        limits,
        &mut CommitAncestorDistanceCache::default(),
    )
}

pub fn commit_ancestor_distance_with_cache<S>(
    store: &S,
    ancestor_commit_id: &str,
    descendant_commit_id: &str,
    limits: CommitDagLimits,
    cache: &mut CommitAncestorDistanceCache,
) -> Result<Option<usize>, String>
where
    S: CommitStore + ?Sized,
{
    let limits = limits.validate()?;
    let descendants = canonical_commit_ids(&[descendant_commit_id.to_string()], "descendant")?;
    let descendant_commit_id = descendants
        .into_iter()
        .next()
        .expect("one canonical descendant");
    let ancestor_commit_id = ancestor_commit_id.to_string();

    let mut pending = VecDeque::from([descendant_commit_id.clone()]);
    let mut discovered = BTreeSet::from([descendant_commit_id.clone()]);
    let mut depth_by_commit_id = BTreeMap::from([(descendant_commit_id.clone(), 0usize)]);
    let mut requested_by = BTreeMap::from([(descendant_commit_id, None::<String>)]);
    let mut truncated = false;

    while !pending.is_empty() {
        let mut batch = Vec::with_capacity(limits.batch_size.min(pending.len()));
        while batch.len() < limits.batch_size {
            let Some(commit_id) = pending.pop_front() else {
                break;
            };
            batch.push(commit_id);
        }
        let links = cache.parent_links(store, &batch)?;
        for (commit_id, link) in batch.into_iter().zip(links) {
            let link = require_parent_link(&commit_id, link, requested_by.get(&commit_id))?;
            let mut parents = selected_parents(&link, CommitParentMode::AllParents)?;
            let depth = depth_by_commit_id
                .get(&commit_id)
                .copied()
                .ok_or_else(|| format!("Commit DAG lost depth for {commit_id}."))?;
            if commit_id == ancestor_commit_id {
                return Ok(Some(depth));
            }
            if !parents.is_empty()
                && depth >= limits.max_depth
                && truncate_or_error(
                    limits,
                    &mut truncated,
                    format!(
                        "Commit DAG traversal exceeded max_depth {} at {commit_id}.",
                        limits.max_depth
                    ),
                )?
            {
                parents.clear();
            }
            for parent in parents {
                if discovered.contains(&parent) {
                    continue;
                }
                if discovered.len() >= limits.max_results
                    && truncate_or_error(
                        limits,
                        &mut truncated,
                        format!(
                            "Commit DAG traversal exceeded max_results {} while reading parent {parent} of {commit_id}.",
                            limits.max_results
                        ),
                    )?
                {
                    continue;
                }
                discovered.insert(parent.clone());
                depth_by_commit_id.insert(parent.clone(), depth + 1);
                requested_by.insert(parent.clone(), Some(commit_id.clone()));
                pending.push_back(parent);
            }
        }
    }
    Ok(None)
}

pub fn commit_merge_bases<S>(
    store: &S,
    left_commit_id: &str,
    right_commit_id: &str,
    limits: CommitDagLimits,
) -> Result<Vec<String>, String>
where
    S: CommitStore + ?Sized,
{
    let left = commit_ancestor_closure(
        store,
        &[left_commit_id.to_string()],
        &BTreeSet::new(),
        CommitParentMode::AllParents,
        limits,
    )?;
    let right = commit_ancestor_closure(
        store,
        &[right_commit_id.to_string()],
        &BTreeSet::new(),
        CommitParentMode::AllParents,
        limits,
    )?;
    merge_bases_from_traversals(left, right)
}

/// Resolve merge bases from a bounded, caller-provided parent graph. This
/// permits verified remote metadata to supplement a truncated local view
/// without replacing persisted Commit records.
pub fn commit_merge_bases_from_parent_map(
    parents: &BTreeMap<String, Vec<String>>,
    left_commit_id: &str,
    right_commit_id: &str,
    limits: CommitDagLimits,
) -> Result<Vec<String>, String> {
    let closure = |id: &str| {
        commit_ancestor_closure_from_parent_map(
            parents,
            &[id.to_string()],
            &BTreeSet::new(),
            CommitParentMode::AllParents,
            limits,
        )
    };
    merge_bases_from_traversals(closure(left_commit_id)?, closure(right_commit_id)?)
}

fn merge_bases_from_traversals(
    left: CommitDagTraversal,
    right: CommitDagTraversal,
) -> Result<Vec<String>, String> {
    let common = left
        .parent_snapshot_ids
        .keys()
        .filter(|commit_id| right.parent_snapshot_ids.contains_key(*commit_id))
        .cloned()
        .collect::<BTreeSet<_>>();
    if common.is_empty() {
        return Ok(Vec::new());
    }

    // Every ancestor of a common ancestor is itself common. A common node is
    // therefore a lowest/best merge base exactly when no other common node
    // names it as a parent. This retains every base in criss-cross histories.
    let mut has_common_child = BTreeSet::new();
    for commit_id in &common {
        let parents = left
            .parent_snapshot_ids
            .get(commit_id)
            .or_else(|| right.parent_snapshot_ids.get(commit_id))
            .ok_or_else(|| format!("Commit DAG lost common node {commit_id}."))?;
        for parent in parents {
            if common.contains(parent) {
                has_common_child.insert(parent.clone());
            }
        }
    }
    let mut bases = common
        .into_iter()
        .filter(|commit_id| !has_common_child.contains(commit_id))
        .collect::<Vec<_>>();
    bases.sort_by(|left_id, right_id| {
        let left_key = merge_base_sort_key(&left, &right, left_id);
        let right_key = merge_base_sort_key(&left, &right, right_id);
        left_key.cmp(&right_key)
    });
    Ok(bases)
}

pub fn commit_first_parent_chain<S>(
    store: &S,
    target_commit_id: &str,
    selected_target_parent_commit_id: Option<&str>,
    limits: CommitDagLimits,
) -> Result<Vec<String>, String>
where
    S: CommitStore + ?Sized,
{
    let Some(target_link) = store.snapshot_parent_link(target_commit_id)? else {
        return Err(format!("Unknown commit: {target_commit_id}"));
    };
    let Some(selected_parent) = selected_target_parent_commit_id else {
        return Ok(commit_ancestor_closure(
            store,
            &[target_commit_id.to_string()],
            &BTreeSet::new(),
            CommitParentMode::FirstParent,
            limits,
        )?
        .topological_snapshot_ids);
    };
    if !target_link
        .parent_snapshot_ids
        .iter()
        .any(|parent| parent == selected_parent)
    {
        return Err(format!(
            "Commit {target_commit_id} does not have selected parent {selected_parent}; available parents: {}.",
            target_link.parent_snapshot_ids.join(", ")
        ));
    }
    let mut chain = commit_ancestor_closure(
        store,
        &[selected_parent.to_string()],
        &BTreeSet::new(),
        CommitParentMode::FirstParent,
        limits,
    )?
    .topological_snapshot_ids;
    chain.push(target_commit_id.to_string());
    Ok(chain)
}

fn truncate_or_error(
    limits: CommitDagLimits,
    truncated: &mut bool,
    message: String,
) -> Result<bool, String> {
    match limits.limit_mode {
        CommitDagLimitMode::Error => Err(message),
        CommitDagLimitMode::Truncate => {
            *truncated = true;
            Ok(true)
        }
    }
}

fn canonical_commit_ids(values: &[String], role: &str) -> Result<Vec<String>, String> {
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for (ordinal, value) in values.iter().enumerate() {
        if value.trim().is_empty() || value.trim() != value {
            return Err(format!(
                "Commit DAG {role} ordinal {ordinal} must be non-empty canonical text."
            ));
        }
        if seen.insert(value.clone()) {
            out.push(value.clone());
        }
    }
    Ok(out)
}

fn require_parent_link(
    commit_id: &str,
    link: Option<CommitParentLink>,
    requested_by: Option<&Option<String>>,
) -> Result<CommitParentLink, String> {
    let Some(link) = link else {
        return match requested_by.and_then(Option::as_deref) {
            Some(child) => Err(format!(
                "Commit DAG parent {commit_id} referenced by {child} is missing."
            )),
            None => Err(format!("Unknown commit: {commit_id}")),
        };
    };
    if link.snapshot_id != commit_id {
        return Err(format!(
            "Commit DAG parent batch returned {} for requested {commit_id}.",
            link.snapshot_id
        ));
    }
    validate_commit_parent_set(
        Some(commit_id),
        &link.parent_snapshot_ids,
        link.primary_parent_snapshot_id.as_deref(),
        link.parent_snapshot_id.as_deref(),
    )?;
    Ok(link)
}

fn selected_parents(
    link: &CommitParentLink,
    parent_mode: CommitParentMode,
) -> Result<Vec<String>, String> {
    validate_commit_parent_set(
        Some(&link.snapshot_id),
        &link.parent_snapshot_ids,
        link.primary_parent_snapshot_id.as_deref(),
        link.parent_snapshot_id.as_deref(),
    )?;
    Ok(match parent_mode {
        CommitParentMode::AllParents => link.parent_snapshot_ids.clone(),
        CommitParentMode::FirstParent => link
            .primary_parent_snapshot_id
            .clone()
            .into_iter()
            .collect(),
    })
}

fn topological_order_with_rank(
    parent_commit_ids: &BTreeMap<String, Vec<String>>,
    known_external_commit_ids: &BTreeSet<String>,
    discovery_rank: Option<&BTreeMap<String, usize>>,
) -> Result<Vec<String>, String> {
    let mut indegree = BTreeMap::<String, usize>::new();
    let mut children = BTreeMap::<String, Vec<String>>::new();
    for (commit_id, parents) in parent_commit_ids {
        validate_commit_parent_set(
            Some(commit_id),
            parents,
            parents.first().map(String::as_str),
            parents.first().map(String::as_str),
        )?;
        indegree.entry(commit_id.clone()).or_insert(0);
        for parent in parents {
            if known_external_commit_ids.contains(parent) {
                continue;
            }
            if !parent_commit_ids.contains_key(parent) {
                return Err(format!(
                    "Commit DAG parent {parent} referenced by {commit_id} is missing."
                ));
            }
            *indegree.entry(commit_id.clone()).or_insert(0) += 1;
            children
                .entry(parent.clone())
                .or_default()
                .push(commit_id.clone());
        }
    }
    for values in children.values_mut() {
        values.sort_by(|left, right| {
            stable_node_key(left, discovery_rank).cmp(&stable_node_key(right, discovery_rank))
        });
    }
    let mut ready = indegree
        .iter()
        .filter(|(_, count)| **count == 0)
        .map(|(commit_id, _)| stable_node_key(commit_id, discovery_rank))
        .collect::<BTreeSet<_>>();
    let mut ordered = Vec::with_capacity(parent_commit_ids.len());
    while let Some((_, commit_id)) = ready.pop_first() {
        ordered.push(commit_id.clone());
        for child in children.get(&commit_id).into_iter().flatten() {
            let count = indegree
                .get_mut(child)
                .ok_or_else(|| format!("Commit DAG lost indegree for {child}."))?;
            *count = count.saturating_sub(1);
            if *count == 0 {
                ready.insert(stable_node_key(child, discovery_rank));
            }
        }
    }
    if ordered.len() != parent_commit_ids.len() {
        let blocked = indegree
            .iter()
            .filter(|(_, count)| **count > 0)
            .map(|(commit_id, _)| stable_node_key(commit_id, discovery_rank))
            .min()
            .map(|(_, commit_id)| commit_id)
            .unwrap_or_else(|| "unknown".to_string());
        return Err(format!("Cycle detected in Commit DAG at {blocked}."));
    }
    Ok(ordered)
}

fn stable_node_key(
    commit_id: &str,
    discovery_rank: Option<&BTreeMap<String, usize>>,
) -> (usize, String) {
    (
        discovery_rank
            .and_then(|ranks| ranks.get(commit_id).copied())
            .unwrap_or(usize::MAX),
        commit_id.to_string(),
    )
}

fn merge_base_sort_key(
    left: &CommitDagTraversal,
    right: &CommitDagTraversal,
    commit_id: &str,
) -> (usize, usize, String) {
    let left_distance = left.distance_from_head(commit_id).unwrap_or(usize::MAX);
    let right_distance = right.distance_from_head(commit_id).unwrap_or(usize::MAX);
    (
        left_distance.max(right_distance),
        left_distance.saturating_add(right_distance),
        commit_id.to_string(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commit_store::{CommitParentLinkPage, CommitRecord, CommitStoreResult};

    #[derive(Default)]
    struct MemoryCommitStore {
        parents: BTreeMap<String, Vec<String>>,
    }

    impl MemoryCommitStore {
        fn diamond() -> Self {
            Self {
                parents: BTreeMap::from([
                    ("SNP-ROOT".to_string(), vec![]),
                    ("SNP-LEFT".to_string(), vec!["SNP-ROOT".to_string()]),
                    ("SNP-RIGHT".to_string(), vec!["SNP-ROOT".to_string()]),
                    (
                        "SNP-MERGE".to_string(),
                        vec!["SNP-LEFT".to_string(), "SNP-RIGHT".to_string()],
                    ),
                ]),
            }
        }
    }

    impl CommitStore for MemoryCommitStore {
        fn snapshot_exists(&self, commit_id: &str) -> CommitStoreResult<bool> {
            Ok(self.parents.contains_key(commit_id))
        }

        fn snapshot_parent_link(
            &self,
            commit_id: &str,
        ) -> CommitStoreResult<Option<CommitParentLink>> {
            Ok(self.parents.get(commit_id).map(|parents| CommitParentLink {
                snapshot_id: commit_id.to_string(),
                parent_snapshot_ids: parents.clone(),
                primary_parent_snapshot_id: parents.first().cloned(),
                parent_snapshot_id: parents.first().cloned(),
            }))
        }

        fn snapshot_by_id(&self, _commit_id: &str) -> CommitStoreResult<Option<CommitRecord>> {
            Ok(None)
        }

        fn snapshot_parent_link_page(
            &self,
            cursor: usize,
            limit: usize,
        ) -> CommitStoreResult<CommitParentLinkPage> {
            if limit == 0 {
                return Err("limit must be positive".to_string());
            }
            if cursor > self.parents.len() {
                return Err("cursor is out of range".to_string());
            }
            let links = self
                .parents
                .iter()
                .skip(cursor)
                .take(limit)
                .map(|(commit_id, parents)| CommitParentLink {
                    snapshot_id: commit_id.clone(),
                    parent_snapshot_ids: parents.clone(),
                    primary_parent_snapshot_id: parents.first().cloned(),
                    parent_snapshot_id: parents.first().cloned(),
                })
                .collect::<Vec<_>>();
            let next_cursor = cursor.saturating_add(limit).min(self.parents.len());
            Ok(CommitParentLinkPage {
                links,
                next_cursor: (next_cursor < self.parents.len()).then_some(next_cursor),
            })
        }

        fn list_line_snapshots(&self) -> CommitStoreResult<Vec<CommitRecord>> {
            Ok(Vec::new())
        }

        fn snapshot_total_bytes(&self, _commit_id: &str) -> CommitStoreResult<Option<i64>> {
            Ok(None)
        }

        fn snapshot_root_tree_pack_id(
            &self,
            _commit_id: &str,
        ) -> CommitStoreResult<Option<String>> {
            Ok(None)
        }

        fn snapshot_kind(&self, _commit_id: &str) -> CommitStoreResult<Option<String>> {
            Ok(None)
        }

        fn snapshot_chain(&self, commit_id: &str) -> CommitStoreResult<Vec<String>> {
            commit_first_parent_chain(self, commit_id, None, CommitDagLimits::default())
        }

        fn set_snapshot_kind(
            &self,
            _commit_id: &str,
            _commit_kind: &str,
        ) -> CommitStoreResult<usize> {
            Ok(0)
        }
    }

    #[test]
    fn diamond_traversal_is_all_parent_topological_and_reports_shortest_depth() {
        let store = MemoryCommitStore::diamond();
        let traversal = commit_ancestor_closure(
            &store,
            &["SNP-MERGE".to_string()],
            &BTreeSet::new(),
            CommitParentMode::AllParents,
            CommitDagLimits::default(),
        )
        .expect("diamond traversal");
        assert_eq!(
            traversal.topological_snapshot_ids,
            vec!["SNP-ROOT", "SNP-LEFT", "SNP-RIGHT", "SNP-MERGE"]
        );
        assert_eq!(traversal.distance_from_head("SNP-MERGE"), Some(0));
        assert_eq!(traversal.distance_from_head("SNP-ROOT"), Some(2));
        assert_eq!(
            commit_is_ancestor(&store, "SNP-RIGHT", "SNP-MERGE", CommitDagLimits::default())
                .expect("ancestor query"),
            Some(1)
        );
    }

    #[test]
    fn first_parent_is_explicit_and_target_parent_can_be_selected() {
        let store = MemoryCommitStore::diamond();
        assert_eq!(
            commit_first_parent_chain(&store, "SNP-MERGE", None, CommitDagLimits::default())
                .unwrap(),
            vec!["SNP-ROOT", "SNP-LEFT", "SNP-MERGE"]
        );
        assert_eq!(
            commit_first_parent_chain(
                &store,
                "SNP-MERGE",
                Some("SNP-RIGHT"),
                CommitDagLimits::default()
            )
            .unwrap(),
            vec!["SNP-ROOT", "SNP-RIGHT", "SNP-MERGE"]
        );
    }

    #[test]
    fn descendant_traversal_is_paged_topological_and_first_parent_is_explicit() {
        let store = MemoryCommitStore::diamond();
        let all = commit_descendant_closure(
            &store,
            &["SNP-ROOT".to_string()],
            CommitParentMode::AllParents,
            CommitDagLimits {
                batch_size: 2,
                ..CommitDagLimits::default()
            },
        )
        .unwrap();
        assert_eq!(
            all.topological_snapshot_ids,
            vec!["SNP-ROOT", "SNP-LEFT", "SNP-RIGHT", "SNP-MERGE"]
        );
        assert_eq!(all.distance_from_head("SNP-MERGE"), Some(2));
        assert!(!all.truncated);

        let alternate_parent = commit_descendant_closure(
            &store,
            &["SNP-RIGHT".to_string()],
            CommitParentMode::AllParents,
            CommitDagLimits::default(),
        )
        .unwrap();
        assert_eq!(
            alternate_parent.topological_snapshot_ids,
            vec!["SNP-RIGHT", "SNP-MERGE"]
        );
        let first_parent = commit_descendant_closure(
            &store,
            &["SNP-RIGHT".to_string()],
            CommitParentMode::FirstParent,
            CommitDagLimits::default(),
        )
        .unwrap();
        assert_eq!(first_parent.topological_snapshot_ids, vec!["SNP-RIGHT"]);
    }

    #[test]
    fn bounded_queries_truncate_stably_across_wide_and_deep_histories() {
        let mut wide = MemoryCommitStore::default();
        wide.parents.insert("SNP-ROOT".to_string(), vec![]);
        for ordinal in (0..100).rev() {
            wide.parents.insert(
                format!("SNP-CHILD-{ordinal:03}"),
                vec!["SNP-ROOT".to_string()],
            );
        }
        let wide_result = commit_descendant_closure(
            &wide,
            &["SNP-ROOT".to_string()],
            CommitParentMode::AllParents,
            CommitDagLimits {
                max_results: 4,
                batch_size: 7,
                limit_mode: CommitDagLimitMode::Truncate,
                ..CommitDagLimits::default()
            },
        )
        .unwrap();
        assert_eq!(
            wide_result.topological_snapshot_ids,
            vec![
                "SNP-ROOT",
                "SNP-CHILD-000",
                "SNP-CHILD-001",
                "SNP-CHILD-002"
            ]
        );
        assert!(wide_result.truncated);

        let mut deep = MemoryCommitStore::default();
        deep.parents.insert("SNP-000".to_string(), vec![]);
        for ordinal in 1..=256 {
            deep.parents.insert(
                format!("SNP-{ordinal:03}"),
                vec![format!("SNP-{:03}", ordinal - 1)],
            );
        }
        let deep_result = commit_ancestor_closure(
            &deep,
            &["SNP-256".to_string()],
            &BTreeSet::new(),
            CommitParentMode::AllParents,
            CommitDagLimits {
                max_depth: 16,
                max_results: 17,
                limit_mode: CommitDagLimitMode::Truncate,
                ..CommitDagLimits::default()
            },
        )
        .unwrap();
        assert_eq!(deep_result.parent_snapshot_ids.len(), 17);
        assert!(deep_result.truncated);
    }

    #[test]
    fn descendant_traversal_reports_cycles_and_hard_bounds() {
        let cycle = MemoryCommitStore {
            parents: BTreeMap::from([
                ("SNP-A".to_string(), vec!["SNP-B".to_string()]),
                ("SNP-B".to_string(), vec!["SNP-A".to_string()]),
            ]),
        };
        let error = commit_descendant_closure(
            &cycle,
            &["SNP-A".to_string()],
            CommitParentMode::AllParents,
            CommitDagLimits::default(),
        )
        .unwrap_err();
        assert!(error.contains("Cycle detected"));
        assert!(error.contains("SNP-A"));

        let error = commit_descendant_closure(
            &MemoryCommitStore::diamond(),
            &["SNP-ROOT".to_string()],
            CommitParentMode::AllParents,
            CommitDagLimits {
                max_depth: 1,
                ..CommitDagLimits::default()
            },
        )
        .unwrap_err();
        assert!(error.contains("max_depth 1"));
        assert!(error.contains("SNP-MERGE"));
    }

    #[test]
    fn malformed_missing_cycle_and_bounds_fail_with_named_commit() {
        let missing = BTreeMap::from([("SNP-CHILD".to_string(), vec!["SNP-MISSING".to_string()])]);
        let error = commit_ancestor_closure_from_parent_map(
            &missing,
            &["SNP-CHILD".to_string()],
            &BTreeSet::new(),
            CommitParentMode::AllParents,
            CommitDagLimits::default(),
        )
        .unwrap_err();
        assert!(error.contains("SNP-MISSING"));
        assert!(error.contains("SNP-CHILD"));

        let cycle = BTreeMap::from([
            ("SNP-A".to_string(), vec!["SNP-B".to_string()]),
            ("SNP-B".to_string(), vec!["SNP-A".to_string()]),
        ]);
        let error = topological_commit_order(&cycle, &BTreeSet::new()).unwrap_err();
        assert!(error.contains("Cycle detected"));

        let error = commit_ancestor_closure(
            &MemoryCommitStore::diamond(),
            &["SNP-MERGE".to_string()],
            &BTreeSet::new(),
            CommitParentMode::AllParents,
            CommitDagLimits {
                max_results: 2,
                ..CommitDagLimits::default()
            },
        )
        .unwrap_err();
        assert!(error.contains("max_results 2"));

        let error = commit_ancestor_closure_from_parent_map(
            &MemoryCommitStore::diamond().parents,
            &["SNP-LEFT".to_string(), "SNP-RIGHT".to_string()],
            &BTreeSet::new(),
            CommitParentMode::AllParents,
            CommitDagLimits {
                max_results: 1,
                ..CommitDagLimits::default()
            },
        )
        .unwrap_err();
        assert!(error.contains("max_results 1"));
        assert!(error.contains("SNP-RIGHT"));
    }

    #[test]
    fn merge_bases_return_every_best_criss_cross_base_deterministically() {
        let store = MemoryCommitStore {
            parents: BTreeMap::from([
                ("SNP-ROOT".to_string(), vec![]),
                ("SNP-A1".to_string(), vec!["SNP-ROOT".to_string()]),
                ("SNP-B1".to_string(), vec!["SNP-ROOT".to_string()]),
                (
                    "SNP-A2".to_string(),
                    vec!["SNP-A1".to_string(), "SNP-B1".to_string()],
                ),
                (
                    "SNP-B2".to_string(),
                    vec!["SNP-B1".to_string(), "SNP-A1".to_string()],
                ),
                ("SNP-LEFT".to_string(), vec!["SNP-A2".to_string()]),
                ("SNP-RIGHT".to_string(), vec!["SNP-B2".to_string()]),
            ]),
        };

        assert_eq!(
            commit_merge_bases(&store, "SNP-LEFT", "SNP-RIGHT", CommitDagLimits::default())
                .unwrap(),
            vec!["SNP-A1", "SNP-B1"]
        );
        assert_eq!(
            commit_merge_bases_from_parent_map(
                &store.parents,
                "SNP-LEFT",
                "SNP-RIGHT",
                CommitDagLimits::default()
            )
            .unwrap(),
            vec!["SNP-A1", "SNP-B1"]
        );
    }
}
