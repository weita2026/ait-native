pub type BranchStoreResult<T> = Result<T, String>;

// Preserve the existing public Rust identities and required implementation surface.
pub use self::{
    branch_by_name_with_branch_store as line_by_name_with_line_store, BranchRecord as LineRecord,
    BranchStore as LineStore, BranchStoreResult as LineStoreResult,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BranchRecord {
    // Keep field spellings for existing DTO consumers and Rust struct literals.
    pub line_id: String,
    pub line_name: String,
    pub status: String,
    pub archived_at: Option<String>,
    pub created_at: Option<String>,
    pub updated_at: Option<String>,
    pub head_snapshot_id: Option<String>,
}

impl BranchRecord {
    pub fn branch_id(&self) -> &str {
        &self.line_id
    }

    pub fn branch_name(&self) -> &str {
        &self.line_name
    }

    pub fn head_commit_id(&self) -> Option<&str> {
        self.head_snapshot_id.as_deref()
    }
}

pub trait BranchStore {
    fn list_branches(&self) -> BranchStoreResult<Vec<BranchRecord>> {
        self.list_lines()
    }

    fn branch_count(&self) -> BranchStoreResult<usize> {
        self.line_count()
    }

    fn branch_by_name(&self, branch_name: &str) -> BranchStoreResult<Option<BranchRecord>> {
        self.line_by_name(branch_name)
    }

    fn create_branch(
        &self,
        branch_name: &str,
        head_commit_id: Option<&str>,
        created_at: &str,
    ) -> BranchStoreResult<BranchRecord> {
        self.create_line(branch_name, head_commit_id, created_at)
    }

    fn archive_branch(
        &self,
        branch_name: &str,
        archived_at: &str,
    ) -> BranchStoreResult<BranchRecord> {
        self.archive_line(branch_name, archived_at)
    }

    fn rename_branch(
        &self,
        old_branch_name: &str,
        new_branch_name: &str,
        updated_at: &str,
    ) -> BranchStoreResult<BranchRecord> {
        self.rename_line(old_branch_name, new_branch_name, updated_at)
    }

    fn delete_branch(
        &self,
        branch_name: &str,
        deleted_at: &str,
    ) -> BranchStoreResult<BranchRecord> {
        self.delete_line(branch_name, deleted_at)
    }

    fn set_branch_head(
        &self,
        branch_name: &str,
        head_commit_id: Option<&str>,
        updated_at: &str,
    ) -> BranchStoreResult<BranchRecord> {
        self.set_line_head(branch_name, head_commit_id, updated_at)
    }

    fn compare_and_swap_branch_head(
        &self,
        branch_name: &str,
        expected_head_commit_id: Option<&str>,
        head_commit_id: Option<&str>,
        updated_at: &str,
    ) -> BranchStoreResult<BranchRecord> {
        self.compare_and_swap_line_head(
            branch_name,
            expected_head_commit_id,
            head_commit_id,
            updated_at,
        )
    }

    fn branch_updated_at(&self, branch_name: &str) -> BranchStoreResult<Option<String>> {
        self.line_updated_at(branch_name)
    }

    fn set_branch_updated_at(
        &self,
        branch_name: &str,
        updated_at: Option<&str>,
    ) -> BranchStoreResult<()> {
        self.set_line_updated_at(branch_name, updated_at)
    }

    fn touch_branch_updated_at(
        &self,
        branch_name: &str,
        updated_at: &str,
    ) -> BranchStoreResult<()> {
        self.touch_line_updated_at(branch_name, updated_at)
    }

    // Required legacy methods remain valid for existing external implementations.
    fn list_lines(&self) -> BranchStoreResult<Vec<BranchRecord>>;
    fn line_count(&self) -> BranchStoreResult<usize> {
        self.list_lines().map(|branches| branches.len())
    }
    fn line_by_name(&self, branch_name: &str) -> BranchStoreResult<Option<BranchRecord>>;
    fn create_line(
        &self,
        branch_name: &str,
        head_commit_id: Option<&str>,
        created_at: &str,
    ) -> BranchStoreResult<BranchRecord>;
    fn archive_line(&self, branch_name: &str, archived_at: &str)
        -> BranchStoreResult<BranchRecord>;
    fn rename_line(
        &self,
        old_branch_name: &str,
        new_branch_name: &str,
        updated_at: &str,
    ) -> BranchStoreResult<BranchRecord> {
        let _ = (old_branch_name, new_branch_name, updated_at);
        Err("Line rename is not supported by this store".to_string())
    }
    fn delete_line(&self, branch_name: &str, deleted_at: &str) -> BranchStoreResult<BranchRecord> {
        let _ = (branch_name, deleted_at);
        Err("Line delete is not supported by this store".to_string())
    }
    fn set_line_head(
        &self,
        branch_name: &str,
        head_commit_id: Option<&str>,
        updated_at: &str,
    ) -> BranchStoreResult<BranchRecord>;
    fn compare_and_swap_line_head(
        &self,
        branch_name: &str,
        expected_head_commit_id: Option<&str>,
        head_commit_id: Option<&str>,
        updated_at: &str,
    ) -> BranchStoreResult<BranchRecord> {
        let current = self
            .line_by_name(branch_name)?
            .ok_or_else(|| format!("Unknown line: {branch_name}"))?;
        if current.head_snapshot_id.as_deref() != expected_head_commit_id {
            return Err(format!(
                "Line {branch_name} compare-and-swap expected head {} but found {}.",
                expected_head_commit_id.unwrap_or("none"),
                current.head_snapshot_id.as_deref().unwrap_or("none")
            ));
        }
        self.set_line_head(branch_name, head_commit_id, updated_at)
    }
    fn line_updated_at(&self, branch_name: &str) -> BranchStoreResult<Option<String>>;
    fn set_line_updated_at(
        &self,
        branch_name: &str,
        updated_at: Option<&str>,
    ) -> BranchStoreResult<()>;
    fn touch_line_updated_at(&self, branch_name: &str, updated_at: &str) -> BranchStoreResult<()>;
}

pub fn branch_by_name_with_branch_store<S>(
    store: &S,
    branch_name: &str,
) -> BranchStoreResult<Option<BranchRecord>>
where
    S: BranchStore + ?Sized,
{
    store.branch_by_name(branch_name)
}
