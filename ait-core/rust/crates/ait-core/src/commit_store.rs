pub type CommitStoreResult<T> = Result<T, String>;

pub const MAX_COMMIT_PARENT_COUNT: usize = 1_024;

// Public Rust compatibility spellings preserve the same DTOs, port and helpers.
pub use self::{
    commit_by_id_with_commit_store as snapshot_by_id_with_snapshot_store,
    commit_chain_with_commit_store as snapshot_chain_with_snapshot_store,
    commit_exists_with_commit_store as snapshot_exists_with_snapshot_store,
    commit_kind_with_commit_store as snapshot_kind_with_snapshot_store,
    compatibility_commit_parent_projections as compatibility_parent_projections,
    normalize_commit_parent_set as normalize_snapshot_parent_set,
    set_commit_kind_with_commit_store as set_snapshot_kind_with_snapshot_store,
    validate_commit_parent_set as validate_snapshot_parent_set,
    CommitParentLink as SnapshotParentLink, CommitParentLinkPage as SnapshotParentLinkPage,
    CommitRecord as SnapshotRecord, CommitStore as SnapshotStore,
    CommitStoreResult as SnapshotStoreResult, MAX_COMMIT_PARENT_COUNT as MAX_SNAPSHOT_PARENT_COUNT,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommitRecord {
    // Keep field spellings for native DTO consumers and existing Rust struct literals.
    pub snapshot_id: String,
    pub parent_snapshot_ids: Vec<String>,
    pub primary_parent_snapshot_id: Option<String>,
    pub parent_snapshot_id: Option<String>,
    pub root_tree_pack_id: Option<String>,
    pub root_entry_ordinal: Option<i64>,
    pub manifest_hash: String,
    pub message: Option<String>,
    pub line_name: String,
    pub snapshot_kind: String,
    pub file_count: i64,
    pub total_bytes: i64,
    pub created_at: String,
}

impl CommitRecord {
    pub fn commit_id(&self) -> &str {
        &self.snapshot_id
    }

    pub fn parent_commit_ids(&self) -> &[String] {
        &self.parent_snapshot_ids
    }

    pub fn primary_parent_commit_id(&self) -> Option<&str> {
        self.primary_parent_snapshot_id.as_deref()
    }

    pub fn parent_commit_id(&self) -> Option<&str> {
        self.parent_snapshot_id.as_deref()
    }

    pub fn branch_name(&self) -> &str {
        &self.line_name
    }

    pub fn commit_kind(&self) -> &str {
        &self.snapshot_kind
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommitParentLink {
    pub snapshot_id: String,
    pub parent_snapshot_ids: Vec<String>,
    pub primary_parent_snapshot_id: Option<String>,
    pub parent_snapshot_id: Option<String>,
}

impl CommitParentLink {
    pub fn commit_id(&self) -> &str {
        &self.snapshot_id
    }

    pub fn parent_commit_ids(&self) -> &[String] {
        &self.parent_snapshot_ids
    }

    pub fn primary_parent_commit_id(&self) -> Option<&str> {
        self.primary_parent_snapshot_id.as_deref()
    }

    pub fn parent_commit_id(&self) -> Option<&str> {
        self.parent_snapshot_id.as_deref()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommitParentLinkPage {
    pub links: Vec<CommitParentLink>,
    pub next_cursor: Option<usize>,
}

pub fn validate_commit_parent_set(
    commit_id: Option<&str>,
    parent_commit_ids: &[String],
    primary_parent_commit_id: Option<&str>,
    parent_commit_id: Option<&str>,
) -> CommitStoreResult<()> {
    if parent_commit_ids.len() > MAX_COMMIT_PARENT_COUNT {
        return Err(format!(
            "snapshot parent count {} exceeds {MAX_COMMIT_PARENT_COUNT}",
            parent_commit_ids.len()
        ));
    }
    let expected_primary = parent_commit_ids.first().map(String::as_str);
    if primary_parent_commit_id != expected_primary {
        return Err(format!(
            "primary_parent_snapshot_id projection {:?} does not match ordered parent ordinal 0 {:?}",
            primary_parent_commit_id, expected_primary
        ));
    }
    if parent_commit_id != expected_primary {
        return Err(format!(
            "parent_snapshot_id compatibility projection {:?} does not match ordered parent ordinal 0 {:?}",
            parent_commit_id, expected_primary
        ));
    }

    let mut seen = std::collections::BTreeSet::new();
    for (ordinal, parent_id) in parent_commit_ids.iter().enumerate() {
        if parent_id.trim().is_empty() || parent_id.trim() != parent_id {
            return Err(format!(
                "parent snapshot ordinal {ordinal} must be non-empty canonical text"
            ));
        }
        if commit_id.is_some_and(|child| child.eq_ignore_ascii_case(parent_id)) {
            return Err(format!(
                "snapshot {} cannot name itself as parent ordinal {ordinal}",
                commit_id.unwrap_or_default()
            ));
        }
        if !seen.insert(parent_id.to_ascii_lowercase()) {
            return Err(format!(
                "duplicate parent snapshot {parent_id} at ordinal {ordinal}"
            ));
        }
    }
    Ok(())
}

pub fn compatibility_commit_parent_projections(
    parent_commit_ids: &[String],
) -> (Option<String>, Option<String>) {
    let primary = parent_commit_ids.first().cloned();
    (primary.clone(), primary)
}

pub fn normalize_commit_parent_set(
    commit_id: Option<&str>,
    parent_commit_ids: Option<Vec<String>>,
    primary_parent_commit_id: Option<String>,
    parent_commit_id: Option<String>,
) -> CommitStoreResult<(Vec<String>, Option<String>, Option<String>)> {
    let parent_commit_ids = match parent_commit_ids {
        Some(parent_commit_ids) => parent_commit_ids,
        None => primary_parent_commit_id
            .clone()
            .or_else(|| parent_commit_id.clone())
            .into_iter()
            .collect(),
    };
    let (expected_primary, expected_compatibility) =
        compatibility_commit_parent_projections(&parent_commit_ids);
    if primary_parent_commit_id
        .as_ref()
        .is_some_and(|value| Some(value.as_str()) != expected_primary.as_deref())
    {
        return Err(format!(
            "primary_parent_snapshot_id projection {:?} does not match ordered parent ordinal 0 {:?}",
            primary_parent_commit_id, expected_primary
        ));
    }
    if parent_commit_id
        .as_ref()
        .is_some_and(|value| Some(value.as_str()) != expected_compatibility.as_deref())
    {
        return Err(format!(
            "parent_snapshot_id compatibility projection {:?} does not match ordered parent ordinal 0 {:?}",
            parent_commit_id, expected_compatibility
        ));
    }
    validate_commit_parent_set(
        commit_id,
        &parent_commit_ids,
        expected_primary.as_deref(),
        expected_compatibility.as_deref(),
    )?;
    Ok((parent_commit_ids, expected_primary, expected_compatibility))
}

pub trait CommitStore {
    fn commit_exists(&self, commit_id: &str) -> CommitStoreResult<bool> {
        self.snapshot_exists(commit_id)
    }

    fn commit_parent_link(&self, commit_id: &str) -> CommitStoreResult<Option<CommitParentLink>> {
        self.snapshot_parent_link(commit_id)
    }

    fn commit_parent_links(
        &self,
        commit_ids: &[String],
    ) -> CommitStoreResult<Vec<Option<CommitParentLink>>> {
        self.snapshot_parent_links(commit_ids)
    }

    fn commit_parent_link_page(
        &self,
        cursor: usize,
        limit: usize,
    ) -> CommitStoreResult<CommitParentLinkPage> {
        self.snapshot_parent_link_page(cursor, limit)
    }

    fn commit_by_id(&self, commit_id: &str) -> CommitStoreResult<Option<CommitRecord>> {
        self.snapshot_by_id(commit_id)
    }

    fn list_branch_commits(&self) -> CommitStoreResult<Vec<CommitRecord>> {
        self.list_line_snapshots()
    }

    fn commit_total_bytes(&self, commit_id: &str) -> CommitStoreResult<Option<i64>> {
        self.snapshot_total_bytes(commit_id)
    }

    fn commit_root_tree_pack_id(&self, commit_id: &str) -> CommitStoreResult<Option<String>> {
        self.snapshot_root_tree_pack_id(commit_id)
    }

    fn commit_kind(&self, commit_id: &str) -> CommitStoreResult<Option<String>> {
        self.snapshot_kind(commit_id)
    }

    fn commit_chain(&self, commit_id: &str) -> CommitStoreResult<Vec<String>> {
        self.snapshot_chain(commit_id)
    }

    fn set_commit_kind(&self, commit_id: &str, commit_kind: &str) -> CommitStoreResult<usize> {
        self.set_snapshot_kind(commit_id, commit_kind)
    }

    // Required legacy methods remain valid for existing external implementations.
    fn snapshot_exists(&self, commit_id: &str) -> CommitStoreResult<bool>;
    fn snapshot_parent_link(&self, commit_id: &str) -> CommitStoreResult<Option<CommitParentLink>>;
    fn snapshot_parent_links(
        &self,
        commit_ids: &[String],
    ) -> CommitStoreResult<Vec<Option<CommitParentLink>>> {
        commit_ids
            .iter()
            .map(|commit_id| self.snapshot_parent_link(commit_id))
            .collect()
    }
    fn snapshot_parent_link_page(
        &self,
        _cursor: usize,
        _limit: usize,
    ) -> CommitStoreResult<CommitParentLinkPage> {
        Err("Snapshot parent-link paging is unavailable for this store.".to_string())
    }
    fn snapshot_by_id(&self, commit_id: &str) -> CommitStoreResult<Option<CommitRecord>>;
    fn list_line_snapshots(&self) -> CommitStoreResult<Vec<CommitRecord>>;
    fn snapshot_total_bytes(&self, commit_id: &str) -> CommitStoreResult<Option<i64>>;
    fn snapshot_root_tree_pack_id(&self, commit_id: &str) -> CommitStoreResult<Option<String>>;
    fn snapshot_kind(&self, commit_id: &str) -> CommitStoreResult<Option<String>>;
    fn snapshot_chain(&self, commit_id: &str) -> CommitStoreResult<Vec<String>>;
    fn set_snapshot_kind(&self, commit_id: &str, commit_kind: &str) -> CommitStoreResult<usize>;
}

pub fn commit_exists_with_commit_store<S>(store: &S, commit_id: &str) -> CommitStoreResult<bool>
where
    S: CommitStore + ?Sized,
{
    store.commit_exists(commit_id)
}

pub fn commit_by_id_with_commit_store<S>(
    store: &S,
    commit_id: &str,
) -> CommitStoreResult<Option<CommitRecord>>
where
    S: CommitStore + ?Sized,
{
    store.commit_by_id(commit_id)
}

pub fn commit_kind_with_commit_store<S>(
    store: &S,
    commit_id: &str,
) -> CommitStoreResult<Option<String>>
where
    S: CommitStore + ?Sized,
{
    store.commit_kind(commit_id)
}

pub fn commit_chain_with_commit_store<S>(
    store: &S,
    commit_id: &str,
) -> CommitStoreResult<Vec<String>>
where
    S: CommitStore + ?Sized,
{
    store.commit_chain(commit_id)
}

pub fn set_commit_kind_with_commit_store<S>(
    store: &S,
    commit_id: &str,
    commit_kind: &str,
) -> CommitStoreResult<usize>
where
    S: CommitStore + ?Sized,
{
    store.set_commit_kind(commit_id, commit_kind)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ordered_parent_contract_accepts_many_parents_and_derives_compatibility_projections() {
        let parents = vec![
            "SNP-A".to_string(),
            "SNP-B".to_string(),
            "SNP-C".to_string(),
        ];
        let normalized =
            normalize_commit_parent_set(Some("SNP-CHILD"), Some(parents.clone()), None, None)
                .expect("ordered parent set");
        assert_eq!(normalized.0, parents);
        assert_eq!(normalized.1.as_deref(), Some("SNP-A"));
        assert_eq!(normalized.2, normalized.1);
    }

    #[test]
    fn ordered_parent_contract_rejects_duplicate_self_and_conflicting_projections() {
        let duplicate = normalize_commit_parent_set(
            Some("SNP-CHILD"),
            Some(vec!["SNP-A".to_string(), "snp-a".to_string()]),
            None,
            None,
        )
        .expect_err("duplicate parent ids are case-insensitive");
        assert!(duplicate.contains("duplicate parent"));

        let self_parent = normalize_commit_parent_set(
            Some("SNP-CHILD"),
            Some(vec!["snp-child".to_string()]),
            None,
            None,
        )
        .expect_err("self parent");
        assert!(self_parent.contains("cannot name itself"));

        let conflicting = normalize_commit_parent_set(
            Some("SNP-CHILD"),
            Some(vec!["SNP-A".to_string(), "SNP-B".to_string()]),
            Some("SNP-B".to_string()),
            Some("SNP-A".to_string()),
        )
        .expect_err("primary projection must be ordinal zero");
        assert!(conflicting.contains("primary_parent_snapshot_id"));

        let flattened_root = normalize_commit_parent_set(
            Some("SNP-CHILD"),
            Some(Vec::new()),
            None,
            Some("SNP-HIDDEN".to_string()),
        )
        .expect_err("explicit empty array cannot hide a legacy parent");
        assert!(flattened_root.contains("parent_snapshot_id compatibility projection"));
    }
}
