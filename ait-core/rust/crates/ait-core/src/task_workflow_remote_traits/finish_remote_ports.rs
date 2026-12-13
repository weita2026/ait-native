use crate::json_support::JsonValue as Value;

use super::http_client_types::TaskWorkflowHttpClientResult;

pub trait TaskWorkflowAtomicTaskFinishSubmitter {
    fn submit_task_land(
        &mut self,
        task_or_change_ref: &str,
        target_line: Option<&str>,
        mode: &str,
        idempotency_key: &str,
        repo_name: Option<&str>,
    ) -> TaskWorkflowHttpClientResult<Value>;

    fn submit_task_finish(
        &mut self,
        task_or_change_ref: &str,
        target_line: Option<&str>,
        mode: &str,
        idempotency_key: &str,
        repo_name: Option<&str>,
    ) -> TaskWorkflowHttpClientResult<Value> {
        self.submit_task_land(
            task_or_change_ref,
            target_line,
            mode,
            idempotency_key,
            repo_name,
        )
    }
}

pub trait TaskWorkflowFinishSubmitter {
    fn submit_land(
        &mut self,
        change_id: &str,
        patchset_id: Option<&str>,
        target_line: &str,
        mode: &str,
        repo_name: Option<&str>,
    ) -> TaskWorkflowHttpClientResult<Value>;

    fn submit_finish(
        &mut self,
        change_id: &str,
        patchset_id: Option<&str>,
        target_line: &str,
        mode: &str,
        repo_name: Option<&str>,
    ) -> TaskWorkflowHttpClientResult<Value> {
        self.submit_land(change_id, patchset_id, target_line, mode, repo_name)
    }
}

pub trait TaskWorkflowFinishReader {
    fn get_land(
        &mut self,
        submission_id: &str,
        repo_name: Option<&str>,
    ) -> TaskWorkflowHttpClientResult<Value>;

    fn get_finish(
        &mut self,
        submission_id: &str,
        repo_name: Option<&str>,
    ) -> TaskWorkflowHttpClientResult<Value> {
        self.get_land(submission_id, repo_name)
    }
}

pub trait TaskWorkflowFinishRetryer {
    fn retry_land(
        &mut self,
        submission_id: &str,
        reason: Option<&str>,
        repo_name: Option<&str>,
    ) -> TaskWorkflowHttpClientResult<Value>;

    fn retry_finish(
        &mut self,
        submission_id: &str,
        reason: Option<&str>,
        repo_name: Option<&str>,
    ) -> TaskWorkflowHttpClientResult<Value> {
        self.retry_land(submission_id, reason, repo_name)
    }
}

pub trait TaskWorkflowFinishRemote:
    TaskWorkflowFinishSubmitter + TaskWorkflowFinishReader + TaskWorkflowFinishRetryer
{
}

impl<R> TaskWorkflowFinishRemote for R where
    R: TaskWorkflowFinishSubmitter + TaskWorkflowFinishReader + TaskWorkflowFinishRetryer + ?Sized
{
}
