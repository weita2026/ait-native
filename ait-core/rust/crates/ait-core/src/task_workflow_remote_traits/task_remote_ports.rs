use super::branch_remote_ports::TaskWorkflowBranchRemote;
use super::change_remote_ports::TaskWorkflowChangeRemote;
use super::commit_remote_ports::TaskWorkflowCommitRemote;
use super::http_client_remote_ports::TaskWorkflowHttpClientRemote;
use super::queue_remote_ports::TaskWorkflowQueueRemote;
use super::repository_remote_ports::TaskWorkflowRepositoryRemote;
use super::task_record_remote_ports::TaskWorkflowTaskRecordRemote;

pub trait TaskWorkflowTaskRemote:
    TaskWorkflowHttpClientRemote
    + TaskWorkflowRepositoryRemote
    + TaskWorkflowBranchRemote
    + TaskWorkflowTaskRecordRemote
    + TaskWorkflowQueueRemote
    + TaskWorkflowChangeRemote
    + TaskWorkflowCommitRemote
{
}

impl<R> TaskWorkflowTaskRemote for R where
    R: TaskWorkflowHttpClientRemote
        + TaskWorkflowRepositoryRemote
        + TaskWorkflowBranchRemote
        + TaskWorkflowTaskRecordRemote
        + TaskWorkflowQueueRemote
        + TaskWorkflowChangeRemote
        + TaskWorkflowCommitRemote
        + ?Sized
{
}
