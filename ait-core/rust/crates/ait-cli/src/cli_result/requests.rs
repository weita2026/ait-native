//! Semantic requests for the public vocabulary migration. No argv is accepted.
use ait_core::json_support::JsonValue;

fn field_schema(name: &str, decoder: &str) -> JsonValue {
    use ait_core::json_support::json;
    let (kind, required, default) = match decoder {
        "text" => ("string", true, JsonValue::Null),
        "optional_text" | "optional_path" => ("string", false, JsonValue::Null),
        "boolean" => ("boolean", false, json!(false)),
        "max_bytes" => ("integer", false, json!(128_000)),
        "ancestry_count" => ("integer", false, json!(10_000)),
        "idle_for" => ("string", false, json!("7d")),
        "optional_count" => ("integer", false, JsonValue::Null),
        "optional_limit" => ("integer", false, JsonValue::Null),
        "strings" => ("array", false, json!([])),
        _ => unreachable!("request decoder must have an explicit schema"),
    };
    let mut field =
        json!({"name":name,"type":kind,"required":required,"nullable":!required,"default":default});
    if kind == "integer" {
        field["minimum"] = json!(if decoder == "optional_limit" { 0 } else { 1 });
        field["maximum"] = json!(usize::MAX);
    }
    if kind == "array" {
        field["items"] = json!({"type":"string"});
    }
    field
}

struct Fields<'a>(&'a JsonValue);

impl<'a> Fields<'a> {
    fn new(value: &'a JsonValue, allowed: &[&str]) -> Result<Self, String> {
        let fields = value.as_object().ok_or("CLI request must be an object")?;
        if let Some(key) = fields.keys().find(|key| !allowed.contains(&key.as_str())) {
            return Err(format!("Unknown CLI request field: {key}"));
        }
        Ok(Self(value))
    }
    fn text(&self, name: &str) -> Result<String, String> {
        self.0
            .get(name)
            .and_then(JsonValue::as_str)
            .map(str::to_string)
            .ok_or_else(|| format!("CLI request requires string {name}"))
    }
    fn optional_text(&self, name: &str) -> Result<Option<String>, String> {
        match self.0.get(name) {
            None | Some(JsonValue::Null) => Ok(None),
            Some(JsonValue::String(value)) => Ok(Some(value.clone())),
            _ => Err(format!("CLI request {name} must be a string or null")),
        }
    }
    fn boolean(&self, name: &str) -> Result<bool, String> {
        match self.0.get(name) {
            None | Some(JsonValue::Null) => Ok(false),
            Some(JsonValue::Bool(value)) => Ok(*value),
            _ => Err(format!("CLI request {name} must be a boolean")),
        }
    }
    fn optional_path(&self, name: &str) -> Result<Option<std::path::PathBuf>, String> {
        self.optional_text(name).map(|path| path.map(Into::into))
    }
    fn strings(&self, name: &str) -> Result<Vec<String>, String> {
        match self.0.get(name) {
            None | Some(JsonValue::Null) => Ok(Vec::new()),
            Some(JsonValue::Array(values)) => values
                .iter()
                .map(|v| {
                    v.as_str()
                        .map(str::to_string)
                        .ok_or_else(|| format!("CLI request {name} must contain only strings"))
                })
                .collect(),
            _ => Err(format!("CLI request {name} must be an array of strings")),
        }
    }
    fn optional_count(&self, name: &str) -> Result<Option<usize>, String> {
        match self.0.get(name) {
            None | Some(JsonValue::Null) => Ok(None),
            Some(value) => value
                .as_u64()
                .and_then(|value| usize::try_from(value).ok())
                .filter(|value| *value > 0)
                .map(Some)
                .ok_or_else(|| {
                    format!("CLI request {name} must be a positive native-size integer")
                }),
        }
    }
    fn optional_limit(&self, name: &str) -> Result<Option<usize>, String> {
        match self.0.get(name) {
            None | Some(JsonValue::Null) => Ok(None),
            Some(value) => value
                .as_u64()
                .and_then(|n| usize::try_from(n).ok())
                .map(Some)
                .ok_or_else(|| {
                    format!("CLI request {name} must be a non-negative native-size integer")
                }),
        }
    }
    fn max_bytes(&self, name: &str) -> Result<usize, String> {
        Ok(self.optional_count(name)?.unwrap_or(128_000))
    }
    fn ancestry_count(&self, name: &str) -> Result<usize, String> {
        Ok(self.optional_count(name)?.unwrap_or(10_000))
    }
    fn idle_for(&self, name: &str) -> Result<String, String> {
        Ok(self.optional_text(name)?.unwrap_or_else(|| "7d".into()))
    }
}

macro_rules! request {
    ($name:ident { $($field:ident: $ty:ty => $decoder:ident),* $(,)? }) => {
        #[derive(Clone, Debug)]
        pub struct $name { $(pub $field: $ty),* }
        impl $name {
            pub fn schema() -> JsonValue {
                ait_core::json_support::json!({"name":stringify!($name),"unknown_fields":"reject","fields":[
                    $(field_schema(stringify!($field),stringify!($decoder))),*
                ]})
            }
            pub fn from_value(value: &JsonValue) -> Result<Self, String> {
                let fields = Fields::new(value, &[$(stringify!($field)),*])?;
                let _ = &fields;
                Ok(Self { $($field: fields.$decoder(stringify!($field))?),* })
            }
        }
    };
}

request!(CommitCreateRequest {
    task_ref: String => text,
    message: Option<String> => optional_text,
    resume_commit_id: Option<String> => optional_text,
});
request!(CommitListRequest { all: bool => boolean });
request!(CommitShowRequest { commit_id: String => text, files: bool => boolean });
request!(CommitDiffRequest {
    old_commit_id: String => text, new_commit_id: String => text,
    max_bytes: usize => max_bytes,
});
request!(CommitRestoreLinesRequest {
    commit_id: String => text, path: String => text,
    line: Option<usize> => optional_count, start_line: Option<usize> => optional_count,
    end_line: Option<usize> => optional_count, apply: bool => boolean,
});
request!(CommitRevertRequest {
    commit_id: String => text, force: bool => boolean, dry_run: bool => boolean,
});
request!(CommitReplayRequest {
    commit_id: String => text, onto_branch: Option<String> => optional_text,
    force: bool => boolean, dry_run: bool => boolean,
});
request!(CommitAncestryRequest {
    commit_id: String => text, descendants: bool => boolean, first_parent: bool => boolean,
    max_depth: usize => ancestry_count, limit: usize => ancestry_count,
});
request!(CommitIsAncestorRequest { older_commit_id: String => text, newer_commit_id: String => text });
request!(CommitMergeBaseRequest {
    left_commit_id: String => text, right_commit_id: String => text, all: bool => boolean,
});
request!(BranchListRequest {
    all: bool => boolean, archived: bool => boolean, remote_name: Option<String> => optional_text,
});
request!(BranchShowRequest { name: Option<String> => optional_text, remote_name: Option<String> => optional_text });
request!(BranchCreateRequest { name: String => text, from_commit_id: Option<String> => optional_text, switch: bool => boolean });
request!(BranchSwitchRequest { name: String => text, restore: bool => boolean, force: bool => boolean });
request!(BranchArchiveRequest { name: String => text, remote_name: Option<String> => optional_text });
request!(BranchRenameRequest { old_name: String => text, new_name: String => text, remote_name: Option<String> => optional_text });
request!(BranchDeleteRequest { name: String => text, remote_name: Option<String> => optional_text, apply: bool => boolean });
request!(BranchMergeRequest {
    source: Option<String> => optional_text, message: Option<String> => optional_text,
    continue_merge: bool => boolean, abort_merge: bool => boolean,
});
request!(BranchCleanupRequest {
    idle_for: String => idle_for, kind: Option<String> => optional_text,
    limit: Option<usize> => optional_limit, include_protected: bool => boolean,
    apply: bool => boolean, all: bool => boolean,
});
request!(TaskStartRequest {
    title: Option<String> => optional_text, source: Option<String> => optional_text,
    intent: String => text, local: bool => boolean, remote_name: Option<String> => optional_text,
    edit_root: Option<std::path::PathBuf> => optional_path, human_progress: bool => boolean,
    target_branch: Option<String> => optional_text,
});
request!(TaskQuickRequest {
    title: Option<String> => optional_text, intent: String => text,
    local: bool => boolean, remote_name: Option<String> => optional_text,
    edit_root: Option<std::path::PathBuf> => optional_path, human_progress: bool => boolean,
    target_branch: Option<String> => optional_text,
});
request!(TaskReferenceRequest {
    task_id: String => text, local: bool => boolean, remote_name: Option<String> => optional_text,
});
request!(TaskListRequest { all: bool => boolean, local: bool => boolean, remote_name: Option<String> => optional_text });
request!(TaskFinishRequest {
    task_id: String => text, local: bool => boolean, remote_name: Option<String> => optional_text,
    message: Option<String> => optional_text, sync_plan_markdown: bool => boolean,
});
request!(WorkflowReadyRequest {
    task_id: String => text, apply: bool => boolean, remote_name: Option<String> => optional_text,
    expected_identity_path: Option<std::path::PathBuf> => optional_path, commit_message: Option<String> => optional_text,
    summary: Option<String> => optional_text, tests: Option<String> => optional_text,
    lint: Option<String> => optional_text, security: Option<String> => optional_text,
    license: Option<String> => optional_text, author_mode: Option<String> => optional_text,
    model: Option<String> => optional_text, run_ci_once: bool => boolean,
});
request!(WorkflowFinishRequest {
    task_id: String => text, apply: bool => boolean, remote_name: Option<String> => optional_text,
    expected_identity_path: Option<std::path::PathBuf> => optional_path, reviewer: Option<String> => optional_text,
    review_message: Option<String> => optional_text,
});
request!(EmptyRequest {});
request!(RemoteOnlyRequest {remote_name:Option<String> => optional_text});
request!(PublicChangeCreateRequest {
    task_id:String => text, title:String => text, base_branch:Option<String> => optional_text,
    fork_commit_id:Option<String> => optional_text, local:bool => boolean, remote_name:Option<String> => optional_text,
});
request!(ChangeReferenceRequest { reference:String => text, local:bool => boolean, remote_name:Option<String> => optional_text });
request!(ChangePublishRequest {reference:String => text, remote_name:Option<String> => optional_text});
request!(ChangeMutationRequest {reference:String => text, local:bool => boolean, remote_name:Option<String> => optional_text, force:bool => boolean, dry_run:bool => boolean});
request!(ChangeReplayRequest {reference:String => text, onto_branch:Option<String> => optional_text, local:bool => boolean, remote_name:Option<String> => optional_text, force:bool => boolean, dry_run:bool => boolean});
request!(PatchsetPublishRequest {reference:String => text, summary:String => text, author_mode:Option<String> => optional_text, remote_name:Option<String> => optional_text});
request!(PatchsetReferenceRequest {patchset_id:String => text, remote_name:Option<String> => optional_text});
request!(PublicExternalUpdateRequest {
    name:Option<String> => optional_text, commit_id:Option<String> => optional_text,
    latest:bool => boolean, locked:bool => boolean, validate:bool => boolean, no_recursive:bool => boolean,
});
request!(WorkspaceDiffRequest { paths: Vec<String> => strings });
request!(PublicBlameRequest {
    path:String => text, line:Option<usize> => optional_count,
    start_line:Option<usize> => optional_count, end_line:Option<usize> => optional_count,
    commit_id:Option<String> => optional_text, via_parent_commit_id:Option<String> => optional_text,
    patchset_id:Option<String> => optional_text, remote_name:Option<String> => optional_text,
    plan_id:Option<String> => optional_text, plan_ref:Option<String> => optional_text,
});
request!(PublicPullRequest {
    remote_name:Option<String> => optional_text, branch_name:Option<String> => optional_text,
    merge:bool => boolean, restore:bool => boolean, force:bool => boolean,
});
request!(PublicPushRequest {remote_name:Option<String> => optional_text, branch_name:Option<String> => optional_text});
request!(PublicTagCreateRequest { name:String => text, commit_id:Option<String> => optional_text, message:String => text });
request!(TagNameRequest { name:String => text });
request!(StashSaveRequest { message:Option<String> => optional_text, keep_workspace:bool => boolean });
request!(StashReferenceRequest { stash_id:String => text });
request!(StashRestoreRequest { stash_id:String => text, force:bool => boolean });

request!(WorktreeStatusRequest { name:Option<String> => optional_text, commit_id:Option<String> => optional_text, branch_name:Option<String> => optional_text });
request!(PublicWorktreeRestoreRequest {
    name:Option<String> => optional_text, commit_id:Option<String> => optional_text, branch_name:Option<String> => optional_text,
    paths:Vec<String> => strings, force:bool => boolean, dry_run:bool => boolean,
});
request!(WorktreeNameRequest { name:Option<String> => optional_text });
request!(WorktreeRefreshRequest { refresh:bool => boolean });
request!(WorktreeCleanupCandidatesRequest {
    older_than:String => idle_for, cleanup_policy:Option<String> => optional_text,
    include_protected:bool => boolean, allow_manual_only:bool => boolean,
});
request!(PublicWorktreeCleanupRequest {
    older_than:String => idle_for, cleanup_policy:Option<String> => optional_text,
    allow_manual_only:bool => boolean, limit:Option<usize> => optional_limit, dry_run:bool => boolean, apply:bool => boolean,
});
request!(WorktreePruneRequest { dry_run:bool => boolean, apply:bool => boolean });
request!(PublicWorktreeSyncRequest {
    name:Option<String> => optional_text, branch_name:Option<String> => optional_text,
    all_worktrees:bool => boolean, force:bool => boolean, dry_run:bool => boolean,
});
request!(WorktreeNamePreviewRequest { name:Option<String> => optional_text, dry_run:bool => boolean });
request!(WorktreeRecoverTaskRequest {
    task_id:String => text, change_ref:Option<String> => optional_text, remote_name:Option<String> => optional_text, dry_run:bool => boolean,
});
request!(PublicWorktreeRebaseRequest {
    name:Option<String> => optional_text, onto_branch:Option<String> => optional_text,
    continue_rebase:bool => boolean, abort_rebase:bool => boolean, dry_run:bool => boolean,
});
request!(PublicWorktreeRemoveRequest {
    names:Vec<String> => strings, all_stale:bool => boolean, delete_path:bool => boolean,
    force:bool => boolean, dry_run:bool => boolean, apply:bool => boolean,
});

request!(CliTextOptions {
    all: bool => boolean, files: bool => boolean, include_protected: bool => boolean,
    stat:bool => boolean, name_only:bool => boolean,
    verbose:bool => boolean, shell_output:bool => boolean, all_stale:bool => boolean,
    dry_run:bool => boolean, multiple:bool => boolean,
    idle_for: String => idle_for, kind: Option<String> => optional_text,
    limit: Option<usize> => optional_limit, remote_name: Option<String> => optional_text, local: bool => boolean,
});
impl Default for CliTextOptions {
    fn default() -> Self {
        Self {
            all: false,
            files: false,
            stat: false,
            name_only: false,
            verbose: false,
            shell_output: false,
            all_stale: false,
            dry_run: false,
            multiple: false,
            include_protected: false,
            idle_for: "7d".into(),
            kind: None,
            limit: None,
            remote_name: None,
            local: false,
        }
    }
}

pub(super) fn schema(command: super::CliCommandId) -> JsonValue {
    use super::CliCommandId::*;
    let mut result = match command {
        CommitCreate => CommitCreateRequest::schema(),
        CommitList => CommitListRequest::schema(),
        CommitShow => CommitShowRequest::schema(),
        CommitDiff => CommitDiffRequest::schema(),
        CommitRestoreLines => CommitRestoreLinesRequest::schema(),
        CommitRevert => CommitRevertRequest::schema(),
        CommitReplay => CommitReplayRequest::schema(),
        CommitAncestry => CommitAncestryRequest::schema(),
        CommitIsAncestor => CommitIsAncestorRequest::schema(),
        CommitMergeBase => CommitMergeBaseRequest::schema(),
        BranchList => BranchListRequest::schema(),
        BranchShow => BranchShowRequest::schema(),
        BranchCreate => BranchCreateRequest::schema(),
        BranchSwitch => BranchSwitchRequest::schema(),
        BranchArchive => BranchArchiveRequest::schema(),
        BranchRename => BranchRenameRequest::schema(),
        BranchDelete => BranchDeleteRequest::schema(),
        BranchMerge => BranchMergeRequest::schema(),
        BranchCleanup => BranchCleanupRequest::schema(),
        TaskStart => TaskStartRequest::schema(),
        TaskQuick => TaskQuickRequest::schema(),
        TaskList => TaskListRequest::schema(),
        TaskShow | TaskAudit | TaskAbandon => TaskReferenceRequest::schema(),
        TaskFinish => TaskFinishRequest::schema(),
        WorkflowReady => WorkflowReadyRequest::schema(),
        WorkflowFinish => WorkflowFinishRequest::schema(),
        Status | TagList | StashList => EmptyRequest::schema(),
        ExternalStatus => EmptyRequest::schema(),
        QueueSummary => RemoteOnlyRequest::schema(),
        ExternalUpdate => PublicExternalUpdateRequest::schema(),
        ExternalUnlink => TagNameRequest::schema(),
        ChangeCreate => PublicChangeCreateRequest::schema(),
        ChangeList => TaskListRequest::schema(),
        ChangeShow | ChangeClose => ChangeReferenceRequest::schema(),
        ChangePublish | PatchsetList => ChangePublishRequest::schema(),
        ChangeRevert => ChangeMutationRequest::schema(),
        ChangeReplay => ChangeReplayRequest::schema(),
        PatchsetPublish => PatchsetPublishRequest::schema(),
        PatchsetShow | PatchsetSelect | PatchsetCiStatus | PatchsetRerunCi => {
            PatchsetReferenceRequest::schema()
        }
        Diff => WorkspaceDiffRequest::schema(),
        Blame => PublicBlameRequest::schema(),
        Pull => PublicPullRequest::schema(),
        Push => PublicPushRequest::schema(),
        TagCreate => PublicTagCreateRequest::schema(),
        TagShow | TagDelete => TagNameRequest::schema(),
        StashSave => StashSaveRequest::schema(),
        StashShow | StashDrop => StashReferenceRequest::schema(),
        StashApply | StashPop => StashRestoreRequest::schema(),
        WorktreeStatus => WorktreeStatusRequest::schema(),
        WorktreeRestore => PublicWorktreeRestoreRequest::schema(),
        WorktreeShow | WorktreePath => WorktreeNameRequest::schema(),
        WorktreeList | WorktreeDoctor => WorktreeRefreshRequest::schema(),
        WorktreeCleanupCandidates => WorktreeCleanupCandidatesRequest::schema(),
        WorktreeCleanup => PublicWorktreeCleanupRequest::schema(),
        WorktreePruneStale => WorktreePruneRequest::schema(),
        WorktreeSync => PublicWorktreeSyncRequest::schema(),
        WorktreeRecreate | WorktreeRestoreOwnedHead => WorktreeNamePreviewRequest::schema(),
        WorktreeRecoverTask => WorktreeRecoverTaskRequest::schema(),
        WorktreeRebase => PublicWorktreeRebaseRequest::schema(),
        WorktreeRemove => PublicWorktreeRemoveRequest::schema(),
        _ => return JsonValue::Null,
    };
    if command == BranchDelete {
        if let Some(field) = result["fields"].as_array_mut().and_then(|fields| {
            fields
                .iter_mut()
                .find(|field| field["name"].as_str() == Some("apply"))
        }) {
            field["required"] = ait_core::json_support::json!(true);
            field["nullable"] = ait_core::json_support::json!(false);
            field["const"] = ait_core::json_support::json!(true);
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use ait_core::json_support::json;

    #[test]
    fn semantic_requests_preserve_literals_and_reject_unknown_or_invalid_fields() {
        let request = CommitCreateRequest::from_value(&json!({"task_ref":"LCT-0001","message":"snapshot line and snapshot_id","resume_commit_id":null})).unwrap();
        assert_eq!(
            request.message.as_deref(),
            Some("snapshot line and snapshot_id")
        );
        assert!(CommitCreateRequest::from_value(
            &json!({"task_ref":"LCT-0001","argv":["snapshot","create"]})
        )
        .is_err());
        assert!(CommitDiffRequest::from_value(
            &json!({"old_commit_id":"SNP-1","new_commit_id":"SNP-2","max_bytes":0})
        )
        .is_err());
        assert!(
            BranchCreateRequest::from_value(&json!({"name":"snapshot/line","switch":"false"}))
                .is_err()
        );
        let request =
            BranchCreateRequest::from_value(&json!({"name":"snapshot/line","switch":null}))
                .unwrap();
        assert_eq!(request.name, "snapshot/line");
        assert!(!request.switch);
        let request = BranchCleanupRequest::from_value(&json!({})).unwrap();
        assert_eq!(request.idle_for, "7d");
        assert!(!request.apply);
        assert_eq!(
            BranchCleanupRequest::from_value(&json!({"limit":0}))
                .unwrap()
                .limit,
            Some(0)
        );
        assert_eq!(
            PublicWorktreeCleanupRequest::from_value(&json!({"limit":0,"dry_run":true}))
                .unwrap()
                .limit,
            Some(0)
        );
        assert!(
            CommitAncestryRequest::from_value(&json!({"commit_id":"SNP-1","limit":0})).is_err()
        );
    }

    #[test]
    fn missing_delete_consent_is_a_request_failure_before_repository_admission() {
        let completion = super::super::cli_branch_delete(
            "/this-repository-does-not-exist",
            BranchDeleteRequest {
                name: "snapshot/line".into(),
                remote_name: None,
                apply: false,
            },
        );
        assert_eq!(completion.exit_code, 2);
        assert_eq!(completion.result["error"]["code"], "INVALID_REQUEST");
    }
}
