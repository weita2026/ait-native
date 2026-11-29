//! Shapes emitted by ait_core::external::{status,doctor,update,materializer}
//! and the existing external link/unlink service. These are output facts,
//! separate from external selection, validation and materialization policy.
use super::{closed, object};
use ait_core::json_support::JsonValue;

pub(super) fn augment(defs: &mut JsonValue) {
    defs["ExternalBinding"] = closed(
        "language kind path",
        "language:s kind:s path:s package:s module:s",
    );
    defs["ExternalToolchain"] = closed("status message", "status:s message:s?");
    defs["ExternalBindingCheck"] = closed("name parent_path materialize_to language kind path full_path exists supported tool toolchain", "name:s parent_path:s materialize_to:s language:s kind:s path:s full_path:s exists:b supported:b tool:s? toolchain:ExternalToolchain");
    defs["ExternalLockDrift"] = closed(
        "kind name parent_path field manifest_value lock_value message",
        "kind:s name:s parent_path:s field:s? manifest_value:s? lock_value:s? message:s",
    );
    defs["ExternalDuplicateEntry"] = closed(
        "parent_path materialize_to repo_name repository_index snapshot",
        "parent_path:s materialize_to:s repo_name:s repository_index:i snapshot:s",
    );
    defs["ExternalDuplicate"] = closed(
        "name policy entries",
        "name:s policy:s entries:[ExternalDuplicateEntry]",
    );
    defs["ExternalStatusRow"] = closed("name repo_name repository_index snapshot parent_path materialize_to state linked dirty outdated lock_drift link_path license bindings", "name:s repo_name:s repository_index:i snapshot:s parent_path:s materialize_to:s state:s linked:b dirty:b outdated:b lock_drift:b link_path:s? license:s bindings:[ExternalBinding]");
    defs["ExternalArtifactState"] = closed("name role path state reason expected_profile metadata_sha256 actual_sha256 metadata_mtime_ns actual_mtime_ns", "name:s role:s path:s? state:s reason:s? expected_profile:s? metadata_sha256:s? actual_sha256:s? metadata_mtime_ns:i? actual_mtime_ns:i?");
    defs["ExternalCurrentSource"] = closed("repo_root metadata_path metadata_present core_repo_root core_source_fingerprint core_source_mtime_ns active_binary_path active_binary_role artifacts summary", "repo_root:s metadata_path:s metadata_present:b core_repo_root:s? core_source_fingerprint:s? core_source_mtime_ns:i? active_binary_path:s? active_binary_role:s artifacts:[ExternalArtifactState] summary:{i}");
    defs["ExternalStatusSummary"] = closed(
        "missing linked dirty outdated lock_drift duplicate_names",
        "missing:i linked:i dirty:i outdated:i lock_drift:i duplicate_names:i",
    );
    defs["ExternalStatus"] = closed("command repo_name manifest_path lockfile_path externals duplicates lock_drifts binding_checks current_source_core summary", "command:s repo_name:s manifest_path:s lockfile_path:s externals:[ExternalStatusRow] duplicates:[ExternalDuplicate] lock_drifts:[ExternalLockDrift] binding_checks:[ExternalBindingCheck] current_source_core:ExternalCurrentSource? summary:ExternalStatusSummary");
    defs["ExternalDoctorFinding"] = closed(
        "code severity release_blocking name path message",
        "code:s severity:s release_blocking:b name:s? path:s? message:s",
    );
    defs["ExternalDoctorChecked"] = closed(
        "manifest lockfile materialization bindings licenses current_source_core",
        "manifest:b lockfile:b materialization:b bindings:b licenses:b current_source_core:b",
    );
    defs["ExternalDoctor"] = closed("command repo_name release_ready checked findings summary", "command:s repo_name:s release_ready:b checked:ExternalDoctorChecked findings:[ExternalDoctorFinding] summary:{i}");
    defs["ExternalPinChange"] = closed(
        "name repo_name repository_index remote line previous_snapshot new_snapshot",
        "name:s repo_name:s repository_index:i remote:s line:s previous_snapshot:s new_snapshot:s",
    );
    defs["ExternalMaterializationEntry"] = closed(
        "name repo_name repository_index snapshot parent_path materialize_to state",
        "name:s repo_name:s repository_index:i snapshot:s parent_path:s materialize_to:s state:s",
    );
    defs["ExternalMaterialization"] = closed(
        "entries summary",
        "entries:[ExternalMaterializationEntry] summary:{i}",
    );
    defs["ExternalUpdateStates"] = closed(
        "updated materialized unchanged validation_required",
        "updated:b materialized:b unchanged:b validation_required:b",
    );
    defs["ExternalValidationSummary"] = closed(
        "errors findings passed warnings",
        "errors:i findings:i passed:b warnings:i",
    );
    defs["ExternalValidation"] = object("", "authority:s source:s recursive:b locked:b release_ready:b binding_checks:[ExternalBindingCheck] summary:ExternalValidationSummary findings:[ExternalDoctorFinding]");
    defs["ExternalUpdate"] = closed("command mode recursive locked validated changed_pins manifest_changed lockfile_changed states materialization", "command:s mode:s recursive:b locked:b validated:b changed_pins:[ExternalPinChange] manifest_changed:b lockfile_changed:b states:ExternalUpdateStates materialization:ExternalMaterialization validation:ExternalValidation");
    defs["ExternalLink"] = closed(
        "command repo_name name path links_path changed state",
        "command:s repo_name:s name:s path:s links_path:s changed:b state:s",
    );
    defs["ExternalUnlink"] = closed("command repo_name name links_path changed restored restore_state materialization state", "command:s repo_name:s name:s links_path:s changed:b restored:b restore_state:s materialization:ExternalMaterialization? state:s");
}
