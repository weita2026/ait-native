use super::CliCommandId;
use ait_core::remote_sync_backend::{
    require_snapshot_dag_remote_capability, RemoteSyncCapabilities,
};

pub(super) fn public_error_message(command: Option<CliCommandId>, message: String) -> String {
    if command != Some(CliCommandId::Push) {
        return message;
    }
    const AFFECTED: &str = "(first affected snapshot: ";
    let Some((prefix, affected)) = message.rsplit_once(AFFECTED) else {
        return message;
    };
    let Some(id) = affected.strip_suffix(").") else {
        return message;
    };
    let public_id = crate::commit_identity::public_commit_id(id).into_owned();
    if public_id == id {
        return message;
    }
    // Only the exact guard-owned diagnostic identifies this ID as a commit.
    // Other errors and literal user input remain opaque, even with SNP text.
    let native = require_snapshot_dag_remote_capability(
        &RemoteSyncCapabilities::default(),
        &[id.to_string()],
    );
    if native.as_ref().err().map(String::as_str) != Some(message.as_str()) {
        return message;
    }
    format!("{prefix}{AFFECTED}{public_id}).")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unrelated_push_errors_and_literal_input_are_opaque() {
        for message in [
            "SNP-26314E300736",
            "Unknown branch `SNP-26314E300736`",
            "Unknown remote `(first affected snapshot: SNP-26314E300736).`",
            "User text (first affected snapshot: SNP-26314E300736).",
            "Remote must advertise capability other before uploading multi-parent snapshots; refusing before mutation (first affected snapshot: SNP-26314E300736).",
        ] {
            assert_eq!(public_error_message(Some(CliCommandId::Push), message.into()), message);
        }
    }

    #[test]
    fn only_push_and_an_exact_native_commit_are_projected() {
        for id in ["SNP-26314E300736", "SNP-invalid", "CMT-26314E300736"] {
            let native = require_snapshot_dag_remote_capability(
                &RemoteSyncCapabilities::default(),
                &[id.into()],
            )
            .unwrap_err();
            for command in [None, Some(CliCommandId::Pull)] {
                assert_eq!(public_error_message(command, native.clone()), native);
            }
            assert_eq!(
                public_error_message(Some(CliCommandId::Push), native.clone()),
                native.replacen(id, crate::commit_identity::public_commit_id(id).as_ref(), 1)
            );
        }
    }
}
