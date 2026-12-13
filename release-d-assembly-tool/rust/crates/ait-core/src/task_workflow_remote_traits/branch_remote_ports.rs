use crate::json_support::JsonValue as Value;

use super::http_client_types::TaskWorkflowHttpClientResult;

pub trait TaskWorkflowLineagePayloadBuilder {
    fn change_lineage_payload(
        &self,
        base_branch: &str,
        branch_row: Option<&Value>,
    ) -> Result<Value, String>;
}

pub trait TaskWorkflowBranchReader {
    fn get_branch(
        &mut self,
        repo_name: &str,
        branch_name: &str,
    ) -> TaskWorkflowHttpClientResult<Value> {
        self.get_line(repo_name, branch_name)
    }

    // Required legacy methods preserve existing external implementations.
    fn get_line(
        &mut self,
        repo_name: &str,
        branch_name: &str,
    ) -> TaskWorkflowHttpClientResult<Value>;
}

pub trait TaskWorkflowBranchLister {
    fn list_branches(&mut self, repo_name: &str) -> TaskWorkflowHttpClientResult<Vec<Value>> {
        self.list_lines(repo_name)
    }

    fn list_lines(&mut self, repo_name: &str) -> TaskWorkflowHttpClientResult<Vec<Value>>;
}

pub trait TaskWorkflowBranchHeadUpdater {
    fn update_remote_branch(
        &mut self,
        repo_name: &str,
        branch_name: &str,
        head_commit_id: Option<&str>,
        expected_head_commit_id: Option<&str>,
    ) -> TaskWorkflowHttpClientResult<Value> {
        self.update_remote_line(
            repo_name,
            branch_name,
            head_commit_id,
            expected_head_commit_id,
        )
    }

    fn update_remote_line(
        &mut self,
        repo_name: &str,
        branch_name: &str,
        head_commit_id: Option<&str>,
        expected_head_commit_id: Option<&str>,
    ) -> TaskWorkflowHttpClientResult<Value>;
}

pub trait TaskWorkflowBranchCloser {
    fn close_branch(
        &mut self,
        repo_name: &str,
        branch_name: &str,
        status: &str,
    ) -> TaskWorkflowHttpClientResult<Value> {
        self.close_line(repo_name, branch_name, status)
    }

    fn close_line(
        &mut self,
        repo_name: &str,
        branch_name: &str,
        status: &str,
    ) -> TaskWorkflowHttpClientResult<Value>;
}

pub trait TaskWorkflowBranchRenamer {
    #[allow(clippy::too_many_arguments)]
    fn rename_remote_branch(
        &mut self,
        repo_name: &str,
        old_branch_name: &str,
        new_branch_name: &str,
        expected_branch_id: &str,
        expected_head_commit_id: Option<&str>,
        idempotency_key: &str,
    ) -> TaskWorkflowHttpClientResult<Value> {
        self.rename_remote_line(
            repo_name,
            old_branch_name,
            new_branch_name,
            expected_branch_id,
            expected_head_commit_id,
            idempotency_key,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn rename_remote_line(
        &mut self,
        repo_name: &str,
        old_branch_name: &str,
        new_branch_name: &str,
        expected_branch_id: &str,
        expected_head_commit_id: Option<&str>,
        idempotency_key: &str,
    ) -> TaskWorkflowHttpClientResult<Value>;
}

pub trait TaskWorkflowBranchDeleter {
    fn delete_remote_branch(
        &mut self,
        repo_name: &str,
        branch_name: &str,
        expected_branch_id: &str,
        expected_head_commit_id: Option<&str>,
        idempotency_key: &str,
    ) -> TaskWorkflowHttpClientResult<Value> {
        self.delete_remote_line(
            repo_name,
            branch_name,
            expected_branch_id,
            expected_head_commit_id,
            idempotency_key,
        )
    }

    fn delete_remote_line(
        &mut self,
        repo_name: &str,
        branch_name: &str,
        expected_branch_id: &str,
        expected_head_commit_id: Option<&str>,
        idempotency_key: &str,
    ) -> TaskWorkflowHttpClientResult<Value>;
}

pub trait TaskWorkflowBranchRemote:
    TaskWorkflowLineagePayloadBuilder
    + TaskWorkflowBranchReader
    + TaskWorkflowBranchLister
    + TaskWorkflowBranchHeadUpdater
    + TaskWorkflowBranchCloser
{
}

impl<R> TaskWorkflowBranchRemote for R where
    R: TaskWorkflowLineagePayloadBuilder
        + TaskWorkflowBranchReader
        + TaskWorkflowBranchLister
        + TaskWorkflowBranchHeadUpdater
        + TaskWorkflowBranchCloser
        + ?Sized
{
}
