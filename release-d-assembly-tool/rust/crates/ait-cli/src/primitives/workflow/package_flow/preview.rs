//! Disposable local evidence for the first guarded upload. Native encoding and
//! upload remain the only package producer and transport.
use super::*;
use ait_core::json_support::{JsonCodec, JsonEncodeOptions};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::io::Write;

const CONTRACT: &str = "workflow-package-preview/v1";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct PackagePreviewIdentity {
    contract: String,
    repository_index: u32,
    repo_name: String,
    remote_name: String,
    authority_sha256: String,
    local_task_id: String,
    target_branch: String,
    target_branch_id: String,
    base_commit_id: String,
    revision_commit_id: String,
    source_head_commit_id: String,
    author_mode: String,
    summary: String,
    package_hash: String,
    manifest_sha256: String,
    plan_inputs_sha256: String,
    evidence_path: PathBuf,
}

fn hash(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

pub(super) fn verify_repository(
    repo: &RepoRuntime,
    remote: &RemoteRow,
    name: &str,
) -> Result<(), String> {
    let mut client = package_client(repo, remote, name)?;
    let response = client
        .get_repository_by_index(repo.require_repository_index()?)
        .map_err(|error| error.to_string())?;
    let data = ait_core::workflow_package::package_response_data(&response)?;
    let authority = data.get("repository").unwrap_or(data);
    if authority["repository_index"].as_u64()
        != Some(u64::from(repo.require_repository_index()?.get()))
        || authority["repository_name"].as_str() != Some(name)
        || authority["namespace"].as_str() != Some(repo.id_namespace_prefix().as_str())
        || authority["tombstoned"].as_bool() != Some(false)
    {
        return Err(
            "EXPECTED_CANDIDATE_MISMATCH: Server Repository authority differs or is unavailable"
                .into(),
        );
    }
    Ok(())
}

fn encoded(value: &impl Serialize) -> Result<Vec<u8>, String> {
    JsonCodec::encode_serializable_to_vec_with_error_prefix(
        value,
        JsonEncodeOptions::compact(),
        "Package preview JSON",
    )
    .map_err(|error| error.to_string())
}

fn decode<T: serde::de::DeserializeOwned>(bytes: &[u8]) -> Result<T, String> {
    let text = std::str::from_utf8(bytes).map_err(|error| error.to_string())?;
    JsonCodec::parse_deserializable_with_error_prefix(text, "Package preview JSON")
        .map_err(|error| error.to_string())
}

pub(crate) fn read_preview_identity(
    bytes: &[u8],
) -> Result<Option<PackagePreviewIdentity>, String> {
    let value: JsonValue = decode(bytes)?;
    if !value["contract"]
        .as_str()
        .is_some_and(|value| value.starts_with("workflow-package-preview/"))
    {
        return Ok(None);
    }
    // Decode the original bytes so duplicate fields cannot replace a seal.
    let pin: PackagePreviewIdentity =
        decode(bytes).map_err(|error| format!("Invalid package preview identity: {error}"))?;
    pin.validate()?;
    Ok(Some(pin))
}

impl PackagePreviewIdentity {
    fn validate(&self) -> Result<(), String> {
        if self.contract != CONTRACT || !self.evidence_path.is_absolute() {
            return Err("Invalid package preview contract or absolute evidence path".into());
        }
        for text in [
            &self.repo_name,
            &self.remote_name,
            &self.local_task_id,
            &self.author_mode,
        ] {
            if text.is_empty() || text.trim() != text {
                return Err(
                    "Package preview requires exact nonempty authority and source inputs".into(),
                );
            }
        }
        for digest in [
            &self.authority_sha256,
            &self.package_hash,
            &self.manifest_sha256,
            &self.plan_inputs_sha256,
        ] {
            if digest.len() != 64
                || !digest
                    .bytes()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
            {
                return Err("Package preview requires lowercase SHA-256 identities".into());
            }
        }
        for id in [
            &self.base_commit_id,
            &self.revision_commit_id,
            &self.source_head_commit_id,
        ] {
            let native = crate::commit_identity::native_commit_id(id)?;
            ait_core::content_binary_db::snapshot_hash48_from_id(&native)?;
        }
        self.target().validate()?;
        ait_core::patchset_summary::require_aggregate_summary(Some(&self.summary))?;
        Ok(())
    }

    fn target(&self) -> WorkflowTargetIdentity {
        WorkflowTargetIdentity {
            target_line: self.target_branch.clone(),
            target_line_id: self.target_branch_id.clone(),
        }
    }

    fn check_context(
        &self,
        repo: &RepoRuntime,
        remote: &RemoteRow,
        reference: &str,
        options: &PackageReadyOptions<'_>,
    ) -> Result<(), String> {
        self.validate()?;
        if self.repository_index != repo.require_repository_index()?.get()
            || self.repo_name != remote.repo_name.clone().unwrap_or_else(|| repo.repo_name())
            || self.remote_name != remote.name
            || self.authority_sha256 != hash(remote.url.as_bytes())
            || self.local_task_id != reference
            || options
                .author_mode
                .is_some_and(|mode| mode != self.author_mode)
            || options
                .summary
                .is_some_and(|summary| summary != self.summary)
        {
            return Err("EXPECTED_CANDIDATE_MISMATCH: package preview authority, source, author mode or summary changed".into());
        }
        Ok(())
    }
}

pub(super) fn plan_inputs_hash(
    repo: &RepoRuntime,
    remote: &RemoteRow,
    candidate: &JsonValue,
) -> Result<String, String> {
    use ait_core::plan_store::{get_plan_revision_by_id_with_plan_store, get_plan_with_plan_store};
    let store = repo
        .binary_db_stores::<SNAPSHOT_BINARY_DB_WRITE_LAYOUT>()
        .plans();
    let mut inputs = Vec::new();
    for entry in candidate["history_entries"]
        .as_array()
        .ok_or("Package Plan inputs have no source history")?
    {
        let task = &entry["task"];
        let Some(plan_id) = string_field(task, "plan_id") else {
            continue;
        };
        let revision_id = required_string_field(task, "origin_plan_revision_id")?;
        let plan = get_plan_with_plan_store(&store, &plan_id).map_err(|error| error.to_string())?;
        let revision = get_plan_revision_by_id_with_plan_store(&store, &revision_id)
            .map_err(|error| error.to_string())?;
        let head = plan
            .head_revision
            .as_ref()
            .ok_or("Package Plan has no exact head revision")?;
        if revision.plan_id != plan_id
            || plan
                .published_remote_name
                .as_deref()
                .is_some_and(|name| name != remote.name)
            || plan.published_plan_id.is_none()
            || revision.published_plan_revision_id.is_none()
            || head.published_plan_revision_id.is_none()
            || plan.published_head_revision_id != head.published_plan_revision_id
        {
            return Err(format!("Local package Plan {plan_id} has unpublished inputs; sync the exact Plan explicitly before preview or guarded ready"));
        }
        let bytes = fs::read(repo.authoritative_repo_root().join(&head.artifact_path))
            .map_err(|error| error.to_string())?;
        inputs.push(json!({"task_id":task["task_id"],"plan_id":plan_id,"origin_plan_revision_id":revision_id,
            "published_plan_id":plan.published_plan_id,"published_revision_id":revision.published_plan_revision_id,
            "head_revision_id":head.plan_revision_id,"published_head_revision_id":head.published_plan_revision_id,
            "artifact_path":head.artifact_path,"artifact_selector":head.artifact_selector,"artifact_blob_id":head.artifact_blob_id,"artifact_sha256":hash(&bytes)}));
    }
    Ok(hash(&encoded(&inputs)?))
}

fn private_directory(path: &Path) -> Result<(), String> {
    let builder = fs::DirBuilder::new();
    #[cfg(unix)]
    let builder = {
        use std::os::unix::fs::DirBuilderExt;
        let mut builder = builder;
        builder.mode(0o700);
        builder
    };
    match builder.create(path) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
        Err(error) => return Err(error.to_string()),
    }
    check_private_directory(path)
}

fn check_private_directory(path: &Path) -> Result<(), String> {
    let metadata = fs::symlink_metadata(path).map_err(|error| error.to_string())?;
    if !metadata.is_dir() {
        return Err("Package preview storage must be a private directory".into());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if metadata.permissions().mode() & 0o077 != 0 {
            return Err("Package preview directory must have private permissions".into());
        }
    }
    Ok(())
}

fn check_evidence_directory(repo: &RepoRuntime, path: &Path) -> Result<(), String> {
    let canonical = fs::canonicalize(path)
        .map_err(|error| format!("Native package preview evidence is unavailable: {error}"))?;
    for root in [repo.authoritative_repo_root(), repo.workspace_root()] {
        if canonical.starts_with(fs::canonicalize(root).map_err(|error| error.to_string())?) {
            return Err(
                "Native package preview evidence must remain outside the governed source checkout"
                    .into(),
            );
        }
    }
    check_private_directory(path)
}

fn read_evidence(
    repo: &RepoRuntime,
    pin: &PackagePreviewIdentity,
) -> Result<(Vec<u8>, Vec<u8>), String> {
    check_evidence_directory(repo, &pin.evidence_path)?;
    let recorded = read_preview_identity(
        &fs::read(pin.evidence_path.join("identity.json")).map_err(|error| error.to_string())?,
    )?
    .ok_or("Package preview evidence identity missing")?;
    let manifest =
        fs::read(pin.evidence_path.join("manifest.json")).map_err(|error| error.to_string())?;
    let bytes =
        fs::read(pin.evidence_path.join("package.tar.zst")).map_err(|error| error.to_string())?;
    if recorded != *pin
        || hash(&manifest) != pin.manifest_sha256
        || hash(&bytes) != pin.package_hash
    {
        return Err("EXPECTED_CANDIDATE_MISMATCH: native package preview evidence changed".into());
    }
    Ok((manifest, bytes))
}

fn write_private(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let parent = path
        .parent()
        .ok_or("Package evidence has no parent directory")?;
    let mut file = tempfile::NamedTempFile::new_in(parent).map_err(|error| error.to_string())?;
    file.write_all(bytes).map_err(|error| error.to_string())?;
    file.as_file()
        .sync_all()
        .map_err(|error| error.to_string())?;
    file.persist(path).map_err(|error| error.to_string())?;
    #[cfg(unix)]
    fs::File::open(parent)
        .and_then(|file| file.sync_all())
        .map_err(|error| error.to_string())?;
    Ok(())
}

pub(super) fn create(
    repo: &RepoRuntime,
    remote: &RemoteRow,
    reference: &str,
    prepared: &PreparedSource,
) -> Result<JsonValue, String> {
    let temporary = fs::canonicalize(std::env::temp_dir()).map_err(|error| error.to_string())?;
    for root in [repo.authoritative_repo_root(), repo.workspace_root()] {
        if temporary.starts_with(fs::canonicalize(root).map_err(|error| error.to_string())?) {
            return Err("Package preview evidence requires a private temporary location outside the source checkout".into());
        }
    }
    let directory = tempfile::Builder::new()
        .prefix("ait-package-preview-")
        .tempdir_in(temporary)
        .map_err(|error| error.to_string())?;
    set_portable_mode(directory.path(), 0o700).map_err(|error| error.to_string())?;
    check_private_directory(directory.path())?;
    let target = prepared
        .remote_target
        .as_ref()
        .ok_or("Package preview has no exact Server target")?;
    let head = local_branch_head_commit_id(repo, &target.target_line)?
        .ok_or("Package source has no Local head")?;
    let manifest = prepared.manifest.to_value()?;
    let pin = PackagePreviewIdentity {
        contract: CONTRACT.into(),
        repository_index: prepared.manifest.repository_index,
        repo_name: remote.repo_name.clone().unwrap_or_else(|| repo.repo_name()),
        remote_name: remote.name.clone(),
        authority_sha256: hash(remote.url.as_bytes()),
        local_task_id: reference.into(),
        target_branch: target.target_line.clone(),
        target_branch_id: target.target_line_id.clone(),
        base_commit_id: crate::commit_identity::public_commit_id(
            &prepared.manifest.base_snapshot_id,
        )
        .into_owned(),
        revision_commit_id: crate::commit_identity::public_commit_id(
            &prepared.manifest.revision_snapshot_id,
        )
        .into_owned(),
        source_head_commit_id: crate::commit_identity::public_commit_id(&head).into_owned(),
        author_mode: prepared.manifest.author_mode.clone(),
        summary: prepared
            .manifest
            .summary
            .clone()
            .ok_or("Package summary missing")?,
        package_hash: prepared.package.package_hash.clone(),
        manifest_sha256: hash(&encoded(&manifest)?),
        plan_inputs_sha256: prepared
            .plan_inputs_hash
            .clone()
            .ok_or("Package preview Plan inputs missing")?,
        evidence_path: directory.path().to_path_buf(),
    };
    pin.validate()?;
    write_private(
        &directory.path().join("manifest.json"),
        &encoded(&manifest)?,
    )?;
    write_private(
        &directory.path().join("package.tar.zst"),
        &prepared.package.bytes,
    )?;
    write_private(&directory.path().join("identity.json"), &encoded(&pin)?)?;
    let path = directory.keep();
    let mut result = apply::state(reference, None, "prepare_package", "Inspect the native package evidence, then apply ready with its exact --expected-identity file.");
    result["apply_status"] = json!("preview");
    result["expected_identity"] = json!(pin);
    result["expected_identity_path"] = json!(path.join("identity.json"));
    result["package_preview"] = json!({"contract":CONTRACT,"manifest_path":path.join("manifest.json"),"payload_path":path.join("package.tar.zst"),
        "source_count":prepared.mappings.len(),"size_bytes":prepared.package.bytes.len()});
    result["next_action"]["command"] = json!(format!(
        "ait workflow ready '{}' --apply --remote '{}' --expected-identity '{}'",
        reference.replace('\'', "'\\''"),
        remote.name.replace('\'', "'\\''"),
        path.join("identity.json")
            .display()
            .to_string()
            .replace('\'', "'\\''")
    ));
    Ok(result)
}

pub(super) fn verify(
    repo: &RepoRuntime,
    remote: &RemoteRow,
    reference: &str,
    pin: &PackagePreviewIdentity,
    options: &PackageReadyOptions<'_>,
) -> Result<PreparedSource, String> {
    pin.check_context(repo, remote, reference, options)?;
    guard_no_planning_only_artifact_drift(repo, "ait workflow ready --expected-identity")?;
    let (manifest, bytes) = read_evidence(repo, pin)?;
    let prepared = prepare_source_history_with_mode(
        repo,
        remote,
        reference,
        Some(&pin.author_mode),
        Some(&pin.summary),
        PreparationMode::Preview,
    )?;
    let head = local_branch_head_commit_id(repo, &pin.target_branch)?;
    if prepared.remote_target.as_ref() != Some(&pin.target())
        || head.as_deref()
            != Some(crate::commit_identity::native_commit_id(&pin.source_head_commit_id)?.as_str())
        || prepared.manifest.base_snapshot_id
            != crate::commit_identity::native_commit_id(&pin.base_commit_id)?
        || prepared.manifest.revision_snapshot_id
            != crate::commit_identity::native_commit_id(&pin.revision_commit_id)?
        || prepared.plan_inputs_hash.as_deref() != Some(pin.plan_inputs_sha256.as_str())
        || encoded(&prepared.manifest.to_value()?)? != manifest
        || prepared.package.bytes != bytes
        || prepared.package.package_hash != pin.package_hash
    {
        return Err("EXPECTED_CANDIDATE_MISMATCH: Local head, source membership, Plan, target, base or native package changed".into());
    }
    // Re-read the target after all potentially expensive native encoding, before
    // actor registration, Plan publication, package upload or any other write.
    let mut remote_reader = http_task_remote(repo, remote)?;
    verify_repository(repo, remote, &pin.repo_name)?;
    let line = remote_reader
        .get_line(&pin.repo_name, &pin.target_branch)
        .map_err(|error| error.to_string())?;
    if target::remote_target(&line, &pin.repo_name, &pin.target_branch)? != pin.target()
        || workflow_remote_line_head(&line, &pin.target_branch)?.as_deref()
            != Some(prepared.manifest.base_snapshot_id.as_str())
    {
        return Err(
            "EXPECTED_CANDIDATE_MISMATCH: Server target changed before guarded upload".into(),
        );
    }
    guard_no_planning_only_artifact_drift(repo, "ait workflow ready --expected-identity")?;
    let tasks = repo.task_store()?;
    let entries = prepared
        .mappings
        .iter()
        .map(|mapping| {
            let task = ait_core::task_store::TaskStore::get_task(&tasks, &mapping.local_task_id)
                .map_err(|error| error.to_string())?;
            Ok(json!({"task":task}))
        })
        .collect::<Result<Vec<_>, String>>()?;
    if local_branch_head_commit_id(repo, &pin.target_branch)?.as_deref()
        != Some(crate::commit_identity::native_commit_id(&pin.source_head_commit_id)?.as_str())
        || plan_inputs_hash(repo, remote, &json!({"history_entries":entries}))?
            != pin.plan_inputs_sha256
    {
        return Err(
            "EXPECTED_CANDIDATE_MISMATCH: Local head or Plan inputs changed before guarded upload"
                .into(),
        );
    }
    Ok(prepared)
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct UploadAttempt {
    target: WorkflowTargetIdentity,
    evidence_path: PathBuf,
    selected: Option<WorkflowProcessPackageExpectedIdentity>,
}

fn attempt_path(repo: &RepoRuntime, pin: &PackagePreviewIdentity) -> Result<PathBuf, String> {
    let parent = repo.ait_dir.join("workflow-package-upload-guards");
    private_directory(&parent)?;
    let key = hash(&encoded(&(
        pin.repository_index,
        &pin.repo_name,
        &pin.remote_name,
        &pin.authority_sha256,
        &pin.package_hash,
    ))?);
    Ok(parent.join(format!("{key}.json")))
}

pub(super) fn begin_upload(
    repo: &RepoRuntime,
    pin: &PackagePreviewIdentity,
) -> Result<PathBuf, String> {
    let path = attempt_path(repo, pin)?;
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(&path).map_err(|error| format!("UPLOAD_ACKNOWLEDGEMENT_UNKNOWN: guarded upload was already attempted or cannot be durably recorded; retain its original package/Job: {error}"))?;
    file.write_all(&encoded(&UploadAttempt {
        target: pin.target(),
        evidence_path: pin.evidence_path.clone(),
        selected: None,
    })?)
    .and_then(|_| file.sync_all())
    .map_err(|error| error.to_string())?;
    #[cfg(unix)]
    fs::File::open(path.parent().expect("upload journal parent"))
        .and_then(|file| file.sync_all())
        .map_err(|error| error.to_string())?;
    Ok(path)
}

pub(super) fn selected(
    path: &Path,
    identity: &PackageWorkflowExpectedIdentity,
    target: &WorkflowTargetIdentity,
) -> Result<(), String> {
    let mut attempt: UploadAttempt = decode(&fs::read(path).map_err(|error| error.to_string())?)?;
    if attempt.target != *target || attempt.selected.is_some() {
        return Err(
            "EXPECTED_CANDIDATE_MISMATCH: guarded upload journal changed before acknowledgement"
                .into(),
        );
    }
    attempt.selected = Some(WorkflowProcessPackageExpectedIdentity::bind(
        identity.clone(),
        target.clone(),
    )?);
    write_private(path, &encoded(&attempt)?)
}

pub(crate) fn workflow_package_preview_ready<C>(
    repo: &RepoRuntime,
    reference: &str,
    remote_name: Option<&str>,
    pin: &PackagePreviewIdentity,
    apply: bool,
    options: PackageReadyOptions<'_>,
    ci_wait_hook: Option<C>,
) -> Result<JsonValue, String>
where
    C: FnMut(&mut JsonValue) -> Result<bool, String>,
{
    let (remote, _) = remote_context(repo, remote_name, None)?;
    pin.check_context(repo, &remote, reference, &options)?;
    let path = attempt_path(repo, pin)?;
    let existing = match fs::read(&path) {
        Ok(bytes) => {
            let attempt: UploadAttempt = decode(&bytes).map_err(|_| "UPLOAD_ACKNOWLEDGEMENT_UNKNOWN: retain the original guarded upload; its Job acknowledgement is unavailable")?;
            let identity = attempt.selected.ok_or("UPLOAD_ACKNOWLEDGEMENT_UNKNOWN: guarded upload was already attempted; recover the original package Job explicitly, never select another Job")?;
            identity.validate()?;
            if attempt.target != pin.target()
                || attempt.evidence_path != pin.evidence_path
                || identity.repository_index != pin.repository_index
                || identity.package_hash != pin.package_hash
                || identity.base_snapshot_id
                    != crate::commit_identity::native_commit_id(&pin.base_commit_id)?
                || identity.revision_snapshot_id
                    != crate::commit_identity::native_commit_id(&pin.revision_commit_id)?
                || identity.target_identity() != pin.target()
            {
                return Err("EXPECTED_CANDIDATE_MISMATCH: guarded upload journal disagrees with the preview".into());
            }
            read_evidence(repo, pin)?;
            Some(identity)
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
        Err(error) => return Err(error.to_string()),
    };
    let resumed = existing.is_some();
    let options = PackageReadyOptions {
        summary: if existing.is_some() {
            None
        } else {
            Some(&pin.summary)
        },
        author_mode: Some(&pin.author_mode),
        ..options
    };
    let mut result = if let Some(existing) = existing {
        target::workflow_package_ready_with_target(
            repo,
            reference,
            remote_name,
            Some(&existing),
            // A preview authorizes one upload. An acknowledged retry only
            // reads its selected Job; intentional recovery uses the Job selector.
            false,
            options,
            ci_wait_hook,
        )?
    } else {
        apply::workflow_package_ready_impl(
            repo,
            reference,
            remote_name,
            None,
            None,
            Some(pin),
            apply,
            options,
            ci_wait_hook,
        )?
    };
    if result["expected_identity"]
        .get("worker_job_index")
        .is_some()
    {
        let path = pin.evidence_path.join("ready.identity.json");
        let identity_file = check_evidence_directory(repo, &pin.evidence_path).and_then(|_| {
            if resumed {
                let saved: JsonValue =
                    decode(&fs::read(&path).map_err(|error| error.to_string())?)?;
                if saved != result["expected_identity"] {
                    return Err("The original selected Job identity file changed".into());
                }
                Ok(())
            } else {
                write_private(&path, &encoded(&result["expected_identity"])?)
            }
        });
        match identity_file {
            Ok(()) => result["expected_identity_path"] = json!(path),
            Err(error) => {
                let detail = format!("The original Job identity is returned, but its trusted local identity file could not be verified or saved: {error}. Retain the returned identity for exact recovery.");
                result["apply_status"] = json!("stopped");
                result["apply_stopped_reason"] = json!(detail);
                result["next_action"] = json!({"code":"retain_package_identity","summary":detail});
            }
        }
    }
    Ok(result)
}
