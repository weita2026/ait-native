mod attestation_remote_ports;
mod branch_remote_ports;
mod change_remote_ports;
mod closeout_remote_ports;
mod commit_remote_ports;
mod finish_remote_ports;
mod history_promotion_remote_ports;
mod http_client_remote_ports;
mod http_client_types;
mod mutation_receipt_remote_ports;
mod patchset_ci_remote_ports;
mod patchset_remote_ports;
mod policy_remote_ports;
mod queue_remote_ports;
mod repository_remote_ports;
mod review_remote_ports;
mod task_lifecycle_remote_ports;
mod task_record_remote_ports;
mod task_remote_ports;

pub use attestation_remote_ports::{
    TaskWorkflowAttestationReader, TaskWorkflowAttestationRemote, TaskWorkflowAttestationWriter,
};
pub use branch_remote_ports::{
    TaskWorkflowBranchCloser, TaskWorkflowBranchDeleter, TaskWorkflowBranchHeadUpdater,
    TaskWorkflowBranchLister, TaskWorkflowBranchReader, TaskWorkflowBranchRemote,
    TaskWorkflowBranchRenamer, TaskWorkflowLineagePayloadBuilder,
};
pub use change_remote_ports::{
    TaskWorkflowChangeRemote, TaskWorkflowRemoteChangeCloser, TaskWorkflowRemoteChangeCreator,
    TaskWorkflowRemoteChangeDetailReader, TaskWorkflowRemoteChangeLister,
    TaskWorkflowRemoteChangeReader,
};
pub use closeout_remote_ports::TaskWorkflowCloseoutRemote;
pub use finish_remote_ports::{
    TaskWorkflowAtomicTaskFinishSubmitter, TaskWorkflowFinishReader, TaskWorkflowFinishRemote,
    TaskWorkflowFinishRetryer, TaskWorkflowFinishSubmitter,
};
pub use history_promotion_remote_ports::TaskWorkflowHistoryPromotionPreparer;
pub use http_client_remote_ports::{
    TaskWorkflowHttpClientCloser, TaskWorkflowHttpClientInspector, TaskWorkflowHttpClientRemote,
};
pub use http_client_types::{
    TaskWorkflowHttpClientConfig, TaskWorkflowHttpClientError, TaskWorkflowHttpClientManager,
    TaskWorkflowHttpClientResult, TaskWorkflowHttpClientStats,
};
// Public Rust compatibility spellings preserve the same trait identities.
pub use branch_remote_ports::{
    TaskWorkflowBranchCloser as TaskWorkflowLineCloser,
    TaskWorkflowBranchDeleter as TaskWorkflowLineDeleter,
    TaskWorkflowBranchHeadUpdater as TaskWorkflowLineHeadUpdater,
    TaskWorkflowBranchLister as TaskWorkflowLineLister,
    TaskWorkflowBranchReader as TaskWorkflowLineReader,
    TaskWorkflowBranchRemote as TaskWorkflowLineRemote,
    TaskWorkflowBranchRenamer as TaskWorkflowLineRenamer,
};
pub use commit_remote_ports::{
    TaskWorkflowCommitExistenceReader as TaskWorkflowSnapshotExistenceReader,
    TaskWorkflowCommitMetadataReader as TaskWorkflowSnapshotMetadataReader,
    TaskWorkflowCommitRemote as TaskWorkflowSnapshotRemote,
};
pub use commit_remote_ports::{
    TaskWorkflowCommitExistenceReader, TaskWorkflowCommitMetadataReader, TaskWorkflowCommitRemote,
    TaskWorkflowZstdPackReader, TaskWorkflowZstdPackUploader,
};
pub use mutation_receipt_remote_ports::{
    TaskWorkflowActionMutationReceiptsBuilder, TaskWorkflowMutationReceiptBuilder,
    TaskWorkflowMutationReceiptRemote,
};
pub use patchset_ci_remote_ports::{
    TaskWorkflowPatchsetCiRemote, TaskWorkflowPatchsetCiStatusReader, TaskWorkflowRepoJobLister,
};
pub use patchset_remote_ports::{
    TaskWorkflowPatchsetCiRunner, TaskWorkflowPatchsetLister, TaskWorkflowPatchsetPublisher,
    TaskWorkflowPatchsetReader, TaskWorkflowPatchsetRemote, TaskWorkflowPatchsetSelector,
};
pub use policy_remote_ports::{
    TaskWorkflowPolicyEvaluator, TaskWorkflowPolicyReader, TaskWorkflowPolicyRemote,
    TaskWorkflowPolicyWaiverCreator,
};
pub use queue_remote_ports::{
    TaskWorkflowQueueRemote, TaskWorkflowQueueSummaryBundleReader, TaskWorkflowReviewerInboxReader,
    TaskWorkflowTaskQueueReader,
};
pub use repository_remote_ports::{
    TaskWorkflowRepositoryEnsurer, TaskWorkflowRepositoryReader, TaskWorkflowRepositoryRemote,
};
pub use review_remote_ports::{
    TaskWorkflowReviewLister, TaskWorkflowReviewRecorder, TaskWorkflowReviewRemote,
    TaskWorkflowReviewRequester,
};
pub use task_lifecycle_remote_ports::TaskWorkflowRemoteTaskCloser;
pub use task_record_remote_ports::{
    TaskWorkflowRemoteTaskAuditReader, TaskWorkflowRemoteTaskCreator, TaskWorkflowRemoteTaskLister,
    TaskWorkflowRemoteTaskReader, TaskWorkflowTaskRecordRemote,
};
pub use task_remote_ports::TaskWorkflowTaskRemote;

// Released Rust trait names keep their identities and required methods.
pub use TaskWorkflowAtomicTaskFinishSubmitter as TaskWorkflowAtomicTaskLandSubmitter;
pub use TaskWorkflowFinishReader as TaskWorkflowLandReader;
pub use TaskWorkflowFinishRemote as TaskWorkflowLandRemote;
pub use TaskWorkflowFinishRetryer as TaskWorkflowLandRetryer;
pub use TaskWorkflowFinishSubmitter as TaskWorkflowLandSubmitter;
