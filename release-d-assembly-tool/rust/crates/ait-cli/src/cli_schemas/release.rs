//! Release dossiers retain their native source, qualification and publication
//! facts. Portable preparation never manufactures endpoint authorization.
use super::{closed, fields, object, reference, typed};
use ait_core::json_support::{json, JsonValue};

pub(super) fn augment(defs: &mut JsonValue) {
    defs["NativeCommandEvidence"] = closed("public_identity source_binary_identity sha256 size_bytes executable_mode", "public_identity:s source_binary_identity:s archive_path:s runtime_authority:s sha256:s size_bytes:i executable_mode:s paired_with:[s]");
    defs["NativeRustcEvidence"] = closed("path requested_toolchain observed_version exit_code stdout_sha256 stderr_sha256", "path:s requested_toolchain:s observed_version:s exit_code:i stdout_sha256:s stderr_sha256:s");
    defs["NativeRunnerEvidence"] = closed(
        "label image os architecture rustc",
        "label:s image:s os:s architecture:s rustc:NativeRustcEvidence",
    );
    defs["NativeSmokeCheck"] = object("check_id argv exit_code stdout_channel_captured stderr_channel_captured stdout_nonempty stderr_nonempty stdout_json_valid stdout_identity_valid passed", "check_id:s argv:[s] exit_code:i stdout_channel_captured:b stderr_channel_captured:b stdout_nonempty:b stderr_nonempty:b stdout_json_valid:b stdout_identity_valid:b passed:b stdout_sha256:s stderr_sha256:s");
    defs["NativeSmokeSummary"] = closed("check_count failed_count", "check_count:i failed_count:i");
    defs["NativeSmokeEvidence"] = closed("contract target native_execution passed checks summary", "contract:s target:s native_execution:b passed:b checks:[NativeSmokeCheck] summary:NativeSmokeSummary");
    defs["NativeSourceDescriptor"] = closed("contract schema_version version release_id source_snapshot_id source_manifest_hash external_closure_sha256 target cargo_profile command_profile commands runner smoke", "contract:s schema_version:i version:s release_id:s source_snapshot_id:s source_manifest_hash:s external_closure_sha256:s? target:s cargo_profile:s command_profile:s commands:[NativeCommandEvidence] runner:NativeRunnerEvidence smoke:NativeSmokeEvidence");
    defs["NativeAgentPair"] = closed("members policy", "members:[s] policy:s");
    defs["NativeBundleDigest"] = closed("filename digest_algorithm content_sha256 content_digest_scope source_date_epoch timestamp_source", "filename:s digest_algorithm:s content_sha256:s content_digest_scope:s source_date_epoch:i timestamp_source:s");
    defs["ReleaseProvenance"] = object("", "repo_name:s source_repository:s snapshot_id:s source_snapshot_id:s manifest_hash:s task_id:s? change_ref:s? remote_name:s?");
    defs["NativeBundleManifest"] = closed("contract schema_version product version release_id source_snapshot_id profile target commands agent_pair bundle provenance launcher_conformance", "contract:s schema_version:i product:s version:s release_id:s source_snapshot_id:s profile:s target:NativeTarget commands:[NativeCommandEvidence] agent_pair:NativeAgentPair bundle:NativeBundleDigest provenance:[ReleaseProvenance] launcher_conformance:LauncherConformance");
    defs["ReleaseCheck"] = object(
        "check_id status blocking",
        "check_id:s label:s status:s details:s blocking:b",
    );
    defs["ReleaseCheckSummary"] = closed(
        "total passed failed blocking",
        "total:i passed:i warned:i failed:i skipped:i blocking:i decision:s",
    );
    defs["ReleaseAuthority"] = closed("source persistence local_release_authority", "source:s persistence:s local_release_authority:s remote_release_authority:s remote_publish_supported:b binary_db_layout_changed:b");
    defs["ReleaseAuthorization"] = closed("required granted protected_environment_required public_source_readback_required snapshot_to_git_tree_equality_required binary_publication_before_source_allowed", "required:b granted:b protected_environment_required:b public_source_readback_required:b snapshot_to_git_tree_equality_required:b binary_publication_before_source_allowed:b");
    defs["ReleaseMutation"] = closed("", concat!(
        "registry_write:b performed:b credentials_loaded:b rebuild_allowed:b component_rebuild:b ",
        "signing:b tag_write:b public_publish:b service_start:b service_enable:b service_registration:b ",
        "server_authority_initialization:b"
    ));
    defs["FamilyIdentity"] = closed(
        "name version channel tag",
        "name:s version:s channel:s tag:s",
    );
    defs["FamilyArtifactRequirement"] = closed("kind targets", "kind:s targets:[s]");
    defs["FamilyComponent"] = closed("id source_repository ecosystem license version_scheme version artifacts", "id:s source_repository:s source_commit:s source_snapshot:s ecosystem:s license:s version_scheme:s version:s artifacts:[FamilyArtifactRequirement]");
    defs["FamilyDistribution"] = closed(
        "channel role identity components targets",
        "channel:s role:s identity:s components:[s] targets:[s]",
    );
    defs["PublicBuildEntrypoints"] = closed(
        "unix windows implementation",
        "unix:s windows:s implementation:s",
    );
    defs["PublicSourceSubtree"] = closed(
        "source_repository path transforms",
        "source_repository:s path:s transforms:[s]",
    );
    defs["PublicSourceTransform"] = closed(
        "id source_repository path from to",
        "id:s source_repository:s path:s from:s to:s",
    );
    defs["PublicSourceManifest"] = closed("model identity product_document family_manifest mapping_manifest build_entrypoints subtrees transforms", "model:s identity:s product_document:s family_manifest:s mapping_manifest:s build_entrypoints:PublicBuildEntrypoints subtrees:[PublicSourceSubtree] transforms:[PublicSourceTransform]");
    defs["FamilyManifest"] = closed("schema family targets public_source components distributions compatibility", "schema:s family:FamilyIdentity targets:[s] public_source:PublicSourceManifest components:[FamilyComponent] distributions:[FamilyDistribution] compatibility:{s}");
    defs["SourcePublicationSubtree"] = closed("source_repository path license components transforms public_source_url agpl_corresponding_source locked_external_source_closure_required status", "source_repository:s source_commit:s source_snapshot:s path:s license:s components:[s] transforms:[s] public_source_url:s agpl_corresponding_source:b locked_external_source_closure_required:b status:s");
    defs["SourcePublicationRequirement"] = closed("model github_repository tag public_source_url mapping_manifest product_document subtrees required_evidence status", "model:s github_repository:s tag:s public_source_url:s mapping_manifest:s product_document:s subtrees:[SourcePublicationSubtree] required_evidence:[s] status:s");
    defs["SourcePublication"] = closed("status publication_order binary_publication_allowed source_requirement_count subtree_count requirements", "status:s publication_order:s binary_publication_allowed:b source_requirement_count:i subtree_count:i requirements:[SourcePublicationRequirement] coordinator_commit:s");
    defs["ReleaseRoute"] = closed("", "tag:s prerelease:b draft:b version:s dist_tag:s repository:s version_tag:s moving_tag:s channel:s stable_formula_mutation:b suite:s route:s community_manifest_submission:b");
    defs["ReleaseRoutes"] = closed("distributions github npm pypi oci homebrew apt winget", "distributions:[FamilyDistribution] github:ReleaseRoute npm:ReleaseRoute pypi:ReleaseRoute oci:ReleaseRoute homebrew:ReleaseRoute apt:ReleaseRoute winget:ReleaseRoute");
    defs["ReleasePromotion"] = closed("authorized performed registry_write source_publication routes", "authorized:b performed:b registry_write:b source_publication:SourcePublication routes:ReleaseRoutes");
    defs["ComponentReceiptEvidence"] = closed("path sha256 contract repo_name version components git_commit", "path:s sha256:s contract:s repo_name:s source_commit:s snapshot_id:s version:s components:[s] git_commit:s?");
    for (name, canonical, legacy) in [
        ("ComponentReceiptEvidence", "source_commit", "snapshot_id"),
        ("FamilyComponent", "source_commit", "source_snapshot"),
        (
            "SourcePublicationSubtree",
            "source_commit",
            "source_snapshot",
        ),
    ] {
        defs[name]["anyOf"] = json!([{"required":[canonical]}, {"required":[legacy]}]);
    }
    defs["LicenseFile"] = closed("path role", "path:s role:s");
    defs["ReleaseLicenseFiles"] = json!({"anyOf":[typed("[s]"),typed("[LicenseFile]")]});
    defs["ReleasePackage"] = object("name version", "name:s? version:s? description:s? requires_python:s? license:s? license_files:ReleaseLicenseFiles dependencies:[s] scripts:{s} urls:{s} classifiers:[s] keywords:[s] adapter_contract:s readme:ReleaseReadme");
    defs["ReleaseReadme"] =
        json!({"anyOf":[typed("s"),object("", "file:s content-type:s text:s"),typed("null")]});
    defs["ReleaseFormula"] = closed("", "name:s class_name:s path:s artifact_kind:s homepage:s license:s? url:s? sha256:s? wheel_filename:s");
    defs["ReleaseCommandPhases"] = closed(
        "prepare test build smoke",
        "prepare:[[s]] test:[[s]] build:[[s]] smoke:[[s]]",
    );
    defs["ReleaseComponent"] = closed("id ecosystem working_directory dependency_files commands artifacts", "id:s ecosystem:s working_directory:s dependency_files:[s] commands:ReleaseCommandPhases artifacts:[ReleaseArtifact]");
    defs["ReleaseAdapter"] = object("", "schema:s manifest_path:s manifest_sha256:s package:ReleasePackage components:[ReleaseComponent] component_count:i declared_artifact_count:i");
    defs["BuildProfile"] = closed("cargo_profile opt_level debug debug_assertions overflow_checks incremental diagnostic_role artifact_path_policy", "cargo_profile:s opt_level:i debug:i debug_assertions:b overflow_checks:b incremental:b rustc_opt_level_flag:s profile_source:s diagnostic_role:s artifact_path_policy:s");
    defs["ReleaseBuildMetadata"] = object("", "built_at:s source_date_epoch:i builder:s rust_release_profile:BuildProfile rust_ci_profile:BuildProfile matrix_dir:s dist_dir:s command_profile:s? built_targets:[s] missing_targets:[s] rejected_targets:[NativeTargetRejection] python_distribution_built:b native_agent_pair_required:b public_publish:b commands:[ReleaseCommandEvidence]");
    defs["ReleaseCommandEvidence"] = object("", "component:s phase:s command:[s] cwd:s status:s exit_code:i? stdout_tail:s stderr_tail:s stdout_truncated:b stderr_truncated:b duration_ms:n");
    defs["NativeTarget"] = closed(
        "triple os architecture libc executable_suffix",
        "triple:s os:s architecture:s libc:s? executable_suffix:s",
    );
    defs["NativeTargetKey"] = json!({"anyOf":[typed("s"),reference("NativeTarget")]});
    defs["NativeTargetRejection"] = object("", "target:s reason:s details:s error:s");
    defs["LauncherConformance"] = closed("contract allowed forbidden failure_policy native_runtime_authority public_command source_binary", "contract:s allowed:[s] forbidden:[s] failure_policy:s native_runtime_authority:s public_command:s source_binary:s");
    defs["NativeConsumerProjection"] = object("", "ecosystem:s target:s package_name:s artifact_kind:s supported:b artifact:ReleaseArtifact artifacts:[ReleaseArtifact] reason:s");
    defs["NativeDistribution"] = object(
        "contract state",
        concat!(
        "contract:s matrix_revision:s state:s version:s release_id:s source_snapshot_id:s ",
        "command_profile:s configured_count:i configured_targets:[NativeTargetKey] built_count:i ",
        "built_targets:[s] missing_targets:[s] rejected_targets:[NativeTargetRejection] ",
        "consumer_projections:[NativeConsumerProjection] required_consumer_ecosystems:[s] ",
        "launcher_conformance:LauncherConformance source_layout:s multi_ecosystem_ready:b ",
        "migration_state:s blockers:[s]"
    ),
    );
    defs["ReleaseMetadata"] = object("", concat!(
        "package:ReleasePackage profile:s profile_settings:ReleaseProfile source_snapshot_created_at:s? ",
        "native_distribution:NativeDistribution release_adapter:ReleaseAdapter artifact_selection:s ",
        "target:s build:ReleaseBuildMetadata formula:ReleaseFormula"
    ));
    defs["ReleaseProfile"] = object("", "id:s profile:s required_scripts:[s] forbidden_scripts:[s] release_docs:[s] license_files:[s] contributor_files:[s] quickstart_files:[s] excluded_paths:[s] setuptools_package_excludes:[s] description:s license:s readme_file:s? keywords:[s] classifiers:[s] required_package_urls:[s] publish_support:b");
    fields(defs, "ReleaseArtifact", concat!(
        "absolute_path:s url:s? component:s ecosystem:s role:s material_role:s source_repository:s ",
        "source_commit:s source_snapshot:s source_receipt:s source_receipts:[s] source_path:s declared_path:s ",
        "content_entry_name:s target:s? profile:s version:s runtime_authority:s python_fallback:b ",
        "native_manifest:NativeBundleManifest ait_sha256:s"
    ));
    fields(defs, "Release", concat!(
        "contract:s command:s line:s line_name:s manifest_hash:s profile:s status:s tag:s ",
        "package_name:s? package_version:s? package_requires_python:s? package:ReleasePackage ",
        "formula:ReleaseFormula metadata:ReleaseMetadata family:FamilyManifest ",
        "family_manifest_path:s family_manifest_sha256:s frozen_manifest_path:s checksum_path:s ",
        "dossier_path:s component_count:i target_count:i expected_artifact_count:i ",
        "checks:[ReleaseCheck] check_summary:ReleaseCheckSummary component_receipts:[ComponentReceiptEvidence] ",
        "license_material:[ReleaseArtifact] authority:ReleaseAuthority promotion:ReleasePromotion ",
        "authorization:ReleaseAuthorization source_publication:SourcePublication mutation:ReleaseMutation ",
        "routes:ReleaseRoutes route:ReleaseRoute distributions:[FamilyDistribution] ",
        "release_channel:s source_date_epoch:i frozen_manifest_sha256:s frozen_checksum_sha256:s ",
        "artifact_count:i created_at:s updated_at:s next_action:NextAction native_distribution:NativeDistribution ",
        "descriptor_path:s descriptor_sha256:s native_source:NativeSourceDescriptor"
    ));
}
