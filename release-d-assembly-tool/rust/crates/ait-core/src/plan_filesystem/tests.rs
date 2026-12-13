use super::*;
use crate::external::lockfile::{ExternalLockCodec, ExternalLockfile, TomlExternalLockCodec};
use crate::external::manifest::{
    ExternalDeclaration, ExternalManifest, ExternalManifestCodec, TomlExternalManifestCodec,
};
use crate::external::materializer::{
    ExternalMaterializationOptions, ExternalMaterializer, FilesystemExternalMaterializer,
    FixtureExternalContentSource,
};
use crate::file_io::FileIoResult;
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::fs::File;
use std::io::{Cursor, Write};
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Default)]
struct FakePlanFilesystemFileIoStore {
    files: RefCell<BTreeMap<PathBuf, Vec<u8>>>,
    reads: RefCell<Vec<PathBuf>>,
}

impl FakePlanFilesystemFileIoStore {
    fn insert_file(&self, path: &str, bytes: &[u8]) {
        self.files
            .borrow_mut()
            .insert(PathBuf::from(path), bytes.to_vec());
    }
}

impl FileIoStore for FakePlanFilesystemFileIoStore {
    fn home_dir(&self) -> Option<PathBuf> {
        Some(PathBuf::from("/home/ait"))
    }

    fn path_exists(&self, path: &Path) -> bool {
        self.files.borrow().contains_key(path)
    }

    fn read_bytes(&self, path: &Path) -> FileIoResult<Vec<u8>> {
        self.reads.borrow_mut().push(path.to_path_buf());
        self.files
            .borrow()
            .get(path)
            .cloned()
            .ok_or_else(|| FileIoError::new(FileIoErrorKind::NotFound, "missing fake file"))
    }

    fn read_to_string(&self, path: &Path) -> FileIoResult<String> {
        let bytes = self.read_bytes(path)?;
        String::from_utf8(bytes)
            .map_err(|err| FileIoError::new(FileIoErrorKind::Utf8, err.to_string()))
    }

    fn write_string(&self, _path: &Path, _text: &str) -> FileIoResult<()> {
        Ok(())
    }

    fn write_string_atomically(
        &self,
        _path: &Path,
        _text: &str,
        _publish_label: &str,
    ) -> FileIoResult<()> {
        Ok(())
    }
}

fn temp_dir(prefix: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let path = std::env::temp_dir().join(format!("ait-{}-{}", prefix, nanos));
    fs::create_dir_all(&path).unwrap();
    path
}

#[cfg(unix)]
#[test]
fn workspace_relative_projection_rejects_raw_bytes_before_lossy_aliasing() {
    use std::ffi::OsString;
    use std::os::unix::ffi::OsStringExt;

    let root = Path::new("/workspace");
    let invalid = root.join(OsString::from_vec(b"bad-\xff".to_vec()));
    for path in [invalid.clone(), invalid.join("child.md")] {
        let error = workspace_relative_string(root, &path).unwrap_err();
        let message = format!("{error:?}");
        assert!(message.contains("not valid UTF-8"), "{message}");
        assert!(message.contains("\\\\xFF"), "{message}");
        assert!(!message.contains('\u{fffd}'), "{message}");
    }
    assert_eq!(
        workspace_relative_string(root, &root.join("bad-\u{fffd}")).unwrap(),
        "bad-\u{fffd}"
    );
}

fn direct_external_declaration(
    name: &str,
    repo_name: &str,
    snapshot: &str,
    materialize_to: &str,
) -> ExternalDeclaration {
    ExternalDeclaration {
        name: name.to_string(),
        repo_name: repo_name.to_string(),
        repository_index: 0,
        remote: "origin".to_string(),
        line: "main".to_string(),
        snapshot: snapshot.to_string(),
        materialize_to: materialize_to.to_string(),
        license: "Apache-2.0".to_string(),
        version: None,
        bindings: Default::default(),
    }
}

fn materialize_direct_external_fixture(root: &Path, materialize_to: &str) -> ExternalLockfile {
    let manifest = ExternalManifest {
        externals: vec![direct_external_declaration(
            "ait-db",
            "ait-db",
            "SNP-DB-DIRECT",
            materialize_to,
        )],
    };
    let lockfile = ExternalLockfile::direct_manifest_lock(&manifest).unwrap();
    fs::write(
        root.join("ait-external.toml"),
        TomlExternalManifestCodec
            .render_manifest(&manifest)
            .unwrap(),
    )
    .unwrap();
    fs::write(
        root.join("ait-external.lock"),
        TomlExternalLockCodec.render_lockfile(&lockfile).unwrap(),
    )
    .unwrap();
    FilesystemExternalMaterializer::new(root, FixtureExternalContentSource)
        .unwrap()
        .materialize_lockfile(&lockfile, &ExternalMaterializationOptions::recursive())
        .unwrap();
    lockfile
}

#[test]
fn markdown_path_helpers_match_expected_shape() {
    assert_eq!(
        normalize_markdown_artifact_path(r"docs\plan.md"),
        "docs/plan.md"
    );
    assert!(is_markdown_artifact_path("docs/PLAN.MD"));
    assert!(is_lineage_only_markdown_artifact_path("docs/plan.md"));
    assert!(is_lineage_only_markdown_artifact_path("README.md"));
    assert!(is_lineage_only_markdown_artifact_path(
        "release/guides/LOCAL_QUICKSTART.md"
    ));
    assert!(path_is_projected_out_for_workspace(
        ".",
        "docs/plan.md",
        false
    ));
    assert!(path_is_projected_out_for_workspace(".", "docs", true));
    assert!(path_is_projected_out_for_workspace(".", "README.md", false));
    assert!(path_is_projected_out_for_workspace(
        ".",
        "release/guides/LOCAL_QUICKSTART.md",
        false
    ));
    assert!(!path_is_projected_out_for_workspace(
        ".",
        "docs/sprints/data.json",
        false
    ));
    assert!(path_is_projected_out_for_workspace(
        ".",
        "docs/sprints/data.json",
        true
    ));
}

#[test]
fn workspace_ignore_and_visible_paths_follow_expected_rules() {
    let root = temp_dir("plan-filesystem-visible");
    fs::create_dir_all(root.join("docs")).unwrap();
    fs::create_dir_all(root.join("generated")).unwrap();
    fs::create_dir_all(root.join(".ait-runtime")).unwrap();
    fs::write(root.join(".aitignore"), "generated/\n").unwrap();
    fs::write(root.join("docs/plan.md"), "# Plan\n").unwrap();
    fs::write(root.join("generated/skip.md"), "skip\n").unwrap();
    fs::write(root.join(".ait-runtime/runtime.txt"), "runtime\n").unwrap();
    fs::write(root.join("alpha.txt"), "alpha\n").unwrap();

    let visible = list_visible_workspace_paths(
        root.to_str().unwrap(),
        None,
        Some(root.join(".ait-runtime").to_str().unwrap()),
    )
    .unwrap();
    assert_eq!(visible, vec![".aitignore", "alpha.txt", "docs/plan.md"]);
    let markdown = list_visible_markdown_artifact_paths(
        root.to_str().unwrap(),
        None,
        Some(root.join(".ait-runtime").to_str().unwrap()),
    )
    .unwrap();
    assert_eq!(markdown, vec!["docs/plan.md"]);
    assert!(workspace_path_is_ignored(root.to_str().unwrap(), "generated/skip.md", None).unwrap());
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn workspace_ignore_directory_rules_prune_directory_entries() {
    let root = temp_dir("plan-filesystem-ignore-dir-prune");
    fs::create_dir_all(root.join("generated/nested")).unwrap();
    fs::write(root.join(".aitignore"), "generated/\n").unwrap();
    fs::write(root.join("generated/nested/skip.txt"), "skip\n").unwrap();
    fs::write(root.join("keep.txt"), "keep\n").unwrap();

    let visible = list_visible_workspace_entries(root.to_str().unwrap(), None, None).unwrap();
    assert_eq!(visible.files, vec![".aitignore", "keep.txt"]);
    assert!(!visible.directories.iter().any(|path| path == "generated"));
    assert!(!visible
        .directories
        .iter()
        .any(|path| path.starts_with("generated/")));
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn tracked_workspace_entries_survive_file_directory_and_self_ignore_rules() {
    let root = temp_dir("plan-filesystem-tracked-ignore");
    fs::create_dir_all(root.join("hidden/nested")).unwrap();
    fs::write(
        root.join(".aitignore"),
        ".aitignore\ntracked.txt\nhidden/\n",
    )
    .unwrap();
    fs::write(root.join("tracked.txt"), "tracked\n").unwrap();
    fs::write(root.join("hidden/nested/kept.txt"), "kept\n").unwrap();
    fs::write(root.join("hidden/new.txt"), "new ignored\n").unwrap();
    let paths = [
        ".aitignore",
        "tracked.txt",
        "hidden/nested/kept.txt",
        "hidden/deleted.txt",
    ]
    .map(str::to_string);
    let entries =
        list_workspace_entries_with_tracked_paths(root.to_str().unwrap(), None, None, &paths)
            .unwrap();
    assert_eq!(
        entries.files,
        vec![".aitignore", "hidden/nested/kept.txt", "tracked.txt"]
    );
    assert!(entries
        .files
        .iter()
        .all(|path| entries.file_metadata.contains_key(path)));
    assert!(
        list_visible_workspace_paths(root.to_str().unwrap(), None, None)
            .unwrap()
            .is_empty()
    );
    fs::remove_dir_all(root).unwrap();
}

#[cfg(unix)]
#[test]
fn tracked_workspace_entries_preserve_operational_and_symlink_directory_boundaries() {
    use std::os::unix::fs::symlink;
    let root = temp_dir("plan-filesystem-tracked-ignore-boundary");
    let outside = temp_dir("plan-filesystem-tracked-ignore-outside");
    fs::create_dir_all(root.join(".ait")).unwrap();
    fs::write(root.join(".ait/state.txt"), "operational").unwrap();
    fs::write(outside.join("private.txt"), "outside").unwrap();
    symlink(&outside, root.join("hidden")).unwrap();
    fs::write(root.join(".aitignore"), "hidden/\n").unwrap();
    let paths = [".ait/state.txt", "hidden/private.txt"].map(str::to_string);
    let entries =
        list_workspace_entries_with_tracked_paths(root.to_str().unwrap(), None, None, &paths)
            .unwrap();
    assert!(!entries.files.iter().any(|path| paths.contains(path)));
    fs::remove_dir_all(root).unwrap();
    fs::remove_dir_all(outside).unwrap();
}

#[cfg(unix)]
#[test]
fn visible_workspace_ignores_operational_directory_symlinks_but_keeps_user_symlinks() {
    use std::os::unix::fs::symlink;

    let root = temp_dir("plan-filesystem-operational-symlink");
    let metadata_root = temp_dir("plan-filesystem-shared-ait-metadata");
    fs::write(metadata_root.join("runtime.json"), "{}\n").unwrap();
    symlink(&metadata_root, root.join(".ait")).unwrap();
    fs::write(root.join("target.txt"), "tracked\n").unwrap();
    symlink("target.txt", root.join("tracked.link")).unwrap();

    let visible = list_visible_workspace_entries(root.to_str().unwrap(), None, None).unwrap();
    assert_eq!(visible.files, vec!["target.txt", "tracked.link"]);

    fs::remove_dir_all(root).unwrap();
    fs::remove_dir_all(metadata_root).unwrap();
}

#[test]
fn workspace_ignore_directory_negation_keeps_descendant_file() {
    let root = temp_dir("plan-filesystem-ignore-dir-negation");
    fs::create_dir_all(root.join("generated")).unwrap();
    fs::write(root.join(".aitignore"), "generated/\n!generated/keep.md\n").unwrap();
    fs::write(root.join("generated/skip.md"), "skip\n").unwrap();
    fs::write(root.join("generated/keep.md"), "keep\n").unwrap();
    fs::write(root.join("README.md"), "readme\n").unwrap();

    let visible = list_visible_workspace_paths(root.to_str().unwrap(), None, None).unwrap();
    assert_eq!(
        visible,
        vec![".aitignore", "README.md", "generated/keep.md"]
    );

    fs::remove_dir_all(root).unwrap();
}

#[test]
fn generated_worktree_cargo_config_stays_out_of_visible_workspace_paths() {
    let root = temp_dir("plan-filesystem-worktree-cargo-config");
    fs::create_dir_all(root.join(".ait")).unwrap();
    fs::create_dir_all(root.join(".cargo")).unwrap();
    fs::write(root.join(WORKTREE_CONFIG_NAME), "{}\n").unwrap();
    fs::write(root.join("README.md"), "base\n").unwrap();
    fs::write(
        root.join(WORKTREE_CARGO_CONFIG_RELATIVE_PATH),
        generated_worktree_cargo_config_text(&root),
    )
    .unwrap();

    let visible = list_visible_workspace_paths(root.to_str().unwrap(), None, None).unwrap();
    assert_eq!(visible, vec!["README.md"]);
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn exact_task_cargo_config_with_aliases_stays_out_of_visible_workspace_paths() {
    let root = temp_dir("plan-filesystem-exact-task-cargo-config");
    fs::create_dir_all(root.join(".ait")).unwrap();
    fs::create_dir_all(root.join(".cargo")).unwrap();
    fs::write(
        root.join(WORKTREE_CONFIG_NAME),
        r#"{"worktree_name":"task-one"}"#,
    )
    .unwrap();
    fs::write(root.join("README.md"), "base\n").unwrap();
    let mut generated = generated_worktree_cargo_config_text(&root);
    generated.push_str("\n[alias]\nmanaged-test = [\"test\", \"--profile\", \"ait-ci\"]\n");
    fs::write(root.join(WORKTREE_CARGO_CONFIG_RELATIVE_PATH), generated).unwrap();

    assert!(worktree_cargo_build_dir(&root).ends_with("task-workspaces/task-one"));
    assert!(worktree_cargo_target_dir(&root).ends_with("task-workspaces/task-one"));
    let visible = list_visible_workspace_paths(root.to_str().unwrap(), None, None).unwrap();
    assert_eq!(visible, vec!["README.md"]);

    fs::write(
        root.join(WORKTREE_CARGO_CONFIG_RELATIVE_PATH),
        format!(
            "{SHARED_FINAL_ARTIFACT_GENERATED_CARGO_CONFIG_HEADER}\n[build]\ntarget-dir = \".ait/cargo-target\"\nbuild-dir = {}\n",
            encoded_cargo_path(&worktree_cargo_build_dir(&root))
        ),
    )
    .unwrap();
    let legacy_visible = list_visible_workspace_paths(root.to_str().unwrap(), None, None).unwrap();
    assert_eq!(legacy_visible, vec!["README.md"]);
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn task_ram_and_ssd_projections_with_aliases_are_capacity_independent() {
    let root = temp_dir("plan-filesystem-task-build-placements");
    fs::create_dir_all(root.join(".ait/cargo-build-ssd")).unwrap();
    fs::create_dir_all(root.join(".cargo")).unwrap();
    fs::write(
        root.join(WORKTREE_CONFIG_NAME),
        r#"{"worktree_name":"task-one"}"#,
    )
    .unwrap();
    let shared = fs::canonicalize(root.join(".ait")).unwrap();
    for leaf in ["cargo-build", "cargo-build-ssd"] {
        let build = shared.join(leaf).join("task-workspaces/task-one");
        fs::write(root.join(WORKTREE_CARGO_CONFIG_RELATIVE_PATH), format!(
            "{GENERATED_CARGO_CONFIG_HEADER}\n[build]\ntarget-dir = {}\nbuild-dir = {}\n\n[alias]\nfixture-test = [\"test\", \"--profile\", \"ait-ci\"]\n",
            encoded_cargo_path(&worktree_cargo_target_dir(&root)), encoded_cargo_path(&build),
        )).unwrap();
        assert!(
            list_visible_workspace_paths(root.to_str().unwrap(), None, None)
                .unwrap()
                .is_empty(),
            "{leaf}"
        );
    }
    // An exact target does not legitimize another Task's SSD build directory.
    fs::write(
        root.join(WORKTREE_CARGO_CONFIG_RELATIVE_PATH),
        format!(
            "{GENERATED_CARGO_CONFIG_HEADER}\n[build]\ntarget-dir = {}\nbuild-dir = {}\n",
            encoded_cargo_path(&worktree_cargo_target_dir(&root)),
            encoded_cargo_path(&shared.join("cargo-build-ssd/task-workspaces/foreign-task")),
        ),
    )
    .unwrap();
    assert_eq!(
        list_visible_workspace_paths(root.to_str().unwrap(), None, None).unwrap(),
        vec![WORKTREE_CARGO_CONFIG_RELATIVE_PATH]
    );
    fs::remove_dir_all(root).unwrap();
}

#[cfg(unix)]
#[test]
fn resolved_ram_and_logical_ram_projections_remain_recognized_with_ssd_present() {
    let root = temp_dir("plan-filesystem-resolved-ram");
    fs::create_dir_all(root.join(".ait/cargo-build-ssd")).unwrap();
    fs::create_dir_all(root.join("ram-cache")).unwrap();
    fs::create_dir_all(root.join(".cargo")).unwrap();
    std::os::unix::fs::symlink(root.join("ram-cache"), root.join(".ait/cargo-build")).unwrap();
    fs::write(
        root.join(WORKTREE_CONFIG_NAME),
        r#"{"worktree_name":"task-one"}"#,
    )
    .unwrap();
    let shared = fs::canonicalize(root.join(".ait")).unwrap();
    for base in [
        shared.join("cargo-build"),
        fs::canonicalize(root.join("ram-cache")).unwrap(),
    ] {
        let build = base.join("task-workspaces/task-one");
        fs::write(root.join(WORKTREE_CARGO_CONFIG_RELATIVE_PATH), format!(
            "{GENERATED_CARGO_CONFIG_HEADER}\n[build]\ntarget-dir = {}\nbuild-dir = {}\n\n[alias]\nfixture-test = \"test\"\n",
            encoded_cargo_path(&worktree_cargo_target_dir(&root)), encoded_cargo_path(&build),
        )).unwrap();
        assert!(
            list_visible_workspace_paths(root.to_str().unwrap(), None, None)
                .unwrap()
                .is_empty()
        );
    }
    fs::remove_dir(root.join(".ait/cargo-build-ssd")).unwrap();
    fs::create_dir_all(root.join("foreign-cache")).unwrap();
    std::os::unix::fs::symlink(
        root.join("foreign-cache"),
        root.join(".ait/cargo-build-ssd"),
    )
    .unwrap();
    let foreign = fs::canonicalize(root.join("foreign-cache"))
        .unwrap()
        .join("task-workspaces/task-one");
    fs::write(
        root.join(WORKTREE_CARGO_CONFIG_RELATIVE_PATH),
        format!(
            "{GENERATED_CARGO_CONFIG_HEADER}\n[build]\ntarget-dir = {}\nbuild-dir = {}\n",
            encoded_cargo_path(&worktree_cargo_target_dir(&root)),
            encoded_cargo_path(&foreign),
        ),
    )
    .unwrap();
    assert_eq!(
        list_visible_workspace_paths(root.to_str().unwrap(), None, None).unwrap(),
        vec![WORKTREE_CARGO_CONFIG_RELATIVE_PATH]
    );
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn canonical_source_cargo_config_remains_visible_in_a_worktree() {
    let root = temp_dir("plan-filesystem-source-cargo-config");
    fs::create_dir_all(root.join(".ait")).unwrap();
    fs::create_dir_all(root.join(".cargo")).unwrap();
    fs::write(
        root.join(WORKTREE_CONFIG_NAME),
        r#"{"worktree_name":"task-one"}"#,
    )
    .unwrap();
    fs::write(
        root.join(WORKTREE_CARGO_CONFIG_RELATIVE_PATH),
        "# AIT source policy: canonical Cargo settings; task worktrees receive a managed projection.\n[build]\ntarget-dir = \".ait/cargo-target\"\nbuild-dir = \".ait/cargo-build/canonical\"\n",
    )
    .unwrap();

    let visible = list_visible_workspace_paths(root.to_str().unwrap(), None, None).unwrap();
    assert_eq!(
        visible,
        vec![WORKTREE_CARGO_CONFIG_RELATIVE_PATH.to_string()]
    );
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn repository_shared_worktree_cargo_config_stays_out_of_visible_workspace_paths() {
    let root = temp_dir("plan-filesystem-repository-shared-cargo-config");
    fs::create_dir_all(root.join(".ait")).unwrap();
    fs::create_dir_all(root.join(".cargo")).unwrap();
    fs::write(root.join(WORKTREE_CONFIG_NAME), "{}\n").unwrap();
    fs::write(root.join("README.md"), "base\n").unwrap();
    let shared_ait_dir = fs::canonicalize(root.join(".ait")).unwrap();
    fs::write(
        root.join(WORKTREE_CARGO_CONFIG_RELATIVE_PATH),
        format!(
            "{REPOSITORY_SHARED_GENERATED_CARGO_CONFIG_HEADER}\n[build]\ntarget-dir = {}\nbuild-dir = {}\n",
            encoded_cargo_path(&shared_ait_dir.join(SHARED_CARGO_TARGET_DIRNAME)),
            encoded_cargo_path(&shared_ait_dir.join(SHARED_CARGO_BUILD_DIRNAME)),
        ),
    )
    .unwrap();

    let visible = list_visible_workspace_paths(root.to_str().unwrap(), None, None).unwrap();
    assert_eq!(visible, vec!["README.md"]);
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn authored_cargo_config_with_managed_prefix_remains_visible_when_paths_do_not_match() {
    let root = temp_dir("plan-filesystem-authored-cargo-config");
    fs::create_dir_all(root.join(".ait")).unwrap();
    fs::create_dir_all(root.join(".cargo")).unwrap();
    fs::write(root.join(WORKTREE_CONFIG_NAME), "{}\n").unwrap();
    fs::write(
        root.join(WORKTREE_CARGO_CONFIG_RELATIVE_PATH),
        format!(
            "{GENERATED_CARGO_CONFIG_HEADER}\n[build]\ntarget-dir = \"custom-target\"\nbuild-dir = \"custom-build\"\n"
        ),
    )
    .unwrap();

    let visible = list_visible_workspace_paths(root.to_str().unwrap(), None, None).unwrap();
    assert_eq!(
        visible,
        vec![WORKTREE_CARGO_CONFIG_RELATIVE_PATH.to_string()]
    );
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn clean_materialized_external_roots_are_projected_out_of_visible_workspace_entries() {
    let root = temp_dir("plan-filesystem-clean-external-projection");
    materialize_direct_external_fixture(&root, ".ait-external/ait-db");
    fs::write(root.join("authored.txt"), "authored\n").unwrap();

    let visible = list_visible_workspace_entries(root.to_str().unwrap(), None, None).unwrap();

    assert_eq!(
        visible.operational_external_roots,
        vec![".ait-external/ait-db"]
    );
    assert_eq!(
        visible.files,
        vec!["ait-external.lock", "ait-external.toml", "authored.txt"]
    );
    assert!(!visible
        .files
        .iter()
        .any(|path| path.starts_with(".ait-external/ait-db/")));
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn dirty_materialized_external_roots_and_orphans_remain_visible() {
    let root = temp_dir("plan-filesystem-dirty-external-visibility");
    materialize_direct_external_fixture(&root, ".ait-external/ait-db");
    fs::write(
        root.join(".ait-external/ait-db/AIT_EXTERNAL_SNAPSHOT"),
        "dirty\n",
    )
    .unwrap();
    fs::create_dir_all(root.join(".ait-external/orphan")).unwrap();
    fs::write(root.join(".ait-external/orphan/orphan.txt"), "orphan\n").unwrap();

    let visible = list_visible_workspace_entries(root.to_str().unwrap(), None, None).unwrap();

    assert!(visible.operational_external_roots.is_empty());
    assert!(visible
        .files
        .iter()
        .any(|path| path.starts_with(".ait-external/ait-db/")));
    assert!(visible
        .files
        .iter()
        .any(|path| path == ".ait-external/orphan/orphan.txt"));
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn file_reads_and_zip_bridge_work() {
    let root = temp_dir("plan-filesystem-read");
    let text_path = root.join("plan.md");
    let json_path = root.join("payload.json");
    let binary_path = root.join("blob.bin");
    fs::write(&text_path, "line one\nline two\n").unwrap();
    fs::write(&json_path, "{\"plan_id\":\"PL-1\"}").unwrap();
    fs::write(&binary_path, b"\x00\x01\x02").unwrap();
    assert_eq!(
        read_utf8_text_file(text_path.to_str().unwrap()).unwrap(),
        "line one\nline two\n"
    );
    assert_eq!(
        read_json_file(json_path.to_str().unwrap()).unwrap()["plan_id"],
        JsonValue::String("PL-1".to_string())
    );
    assert_eq!(
        read_binary_file(binary_path.to_str().unwrap()).unwrap(),
        b"\x00\x01\x02"
    );

    let invalid_utf8_path = root.join("invalid.txt");
    fs::write(&invalid_utf8_path, vec![0xff, 0xfe]).unwrap();
    assert!(matches!(
        read_utf8_text_file(invalid_utf8_path.to_str().unwrap()),
        Err(PlanFilesystemError::Invalid(_))
    ));

    let archive_path = root.join("sample.zip");
    let file = File::create(&archive_path).unwrap();
    let mut writer = zip::ZipWriter::new(file);
    writer
        .start_file("docs/plan.md", zip::write::SimpleFileOptions::default())
        .unwrap();
    writer.write_all(b"# Plan\n").unwrap();
    writer.finish().unwrap();
    assert!(zip_archive_has_member(archive_path.to_str().unwrap(), "docs/plan.md").unwrap());
    assert!(!zip_archive_has_member(archive_path.to_str().unwrap(), "missing.md").unwrap());
    assert_eq!(
        read_zip_archive_member(archive_path.to_str().unwrap(), "docs/plan.md").unwrap(),
        b"# Plan\n"
    );
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn zip_bridge_preserves_legacy_compression_methods() {
    for method in [
        zip::CompressionMethod::Stored,
        zip::CompressionMethod::Deflated,
        zip::CompressionMethod::Bzip2,
        zip::CompressionMethod::Zstd,
    ] {
        let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
        writer
            .start_file(
                "docs/plan.md",
                zip::write::SimpleFileOptions::default()
                    .compression_method(method)
                    .last_modified_time(
                        zip::DateTime::from_date_and_time(1980, 1, 1, 0, 0, 0).unwrap(),
                    ),
            )
            .unwrap();
        writer.write_all(b"# Legacy Plan\r\n").unwrap();
        let bytes = writer.finish().unwrap().into_inner();
        let store = FakePlanFilesystemFileIoStore::default();
        store.insert_file("/home/ait/archive.zip", &bytes);

        assert!(
            zip_archive_has_member_with_file_io_store(&store, "~/archive.zip", "docs/plan.md")
                .unwrap()
        );
        assert_eq!(
            read_zip_archive_member_with_file_io_store(&store, "~/archive.zip", "docs/plan.md")
                .unwrap(),
            b"# Legacy Plan\r\n",
            "legacy compression method {method:?} must preserve exact member bytes"
        );
    }
}

#[test]
fn zip_bridge_rejects_mismatched_local_header_name() {
    let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
    writer
        .start_file(
            "docs/plan.md",
            zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Stored),
        )
        .unwrap();
    writer.write_all(b"# Plan\n").unwrap();
    let mut bytes = writer.finish().unwrap().into_inner();
    assert_eq!(&bytes[..4], b"PK\x03\x04");
    // A ZIP local header has a fixed 30-byte prefix before its member name.
    assert_eq!(&bytes[30..42], b"docs/plan.md");
    bytes[30] = b'e';
    let store = FakePlanFilesystemFileIoStore::default();
    store.insert_file("/home/ait/archive.zip", &bytes);

    assert!(
        !zip_archive_has_member_with_file_io_store(&store, "~/archive.zip", "docs/plan.md")
            .unwrap()
    );
    assert!(
        read_zip_archive_member_with_file_io_store(&store, "~/archive.zip", "docs/plan.md")
            .is_err()
    );
}

#[test]
fn file_reads_use_file_io_store_entrypoints() {
    let store = FakePlanFilesystemFileIoStore::default();
    store.insert_file("/home/ait/docs/plan.md", b"line one\r\nline two\r");
    store.insert_file("/home/ait/payload.json", br#"{"plan_id":"PL-STORE"}"#);
    store.insert_file("/home/ait/blob.bin", b"\x00\x01\x02");
    let mut zip_buffer = Cursor::new(Vec::new());
    {
        let mut writer = zip::ZipWriter::new(&mut zip_buffer);
        writer
            .start_file("docs/plan.md", zip::write::SimpleFileOptions::default())
            .unwrap();
        writer.write_all(b"# Plan\n").unwrap();
        writer.finish().unwrap();
    }
    store.insert_file("/home/ait/archive.zip", &zip_buffer.into_inner());

    assert_eq!(
        read_utf8_text_file_with_file_io_store(&store, "~/docs/plan.md").unwrap(),
        "line one\nline two\n"
    );
    assert_eq!(
        read_json_file_with_file_io_store(&store, "~/payload.json").unwrap()["plan_id"],
        JsonValue::String("PL-STORE".to_string())
    );
    assert_eq!(
        read_binary_file_with_file_io_store(&store, "~/blob.bin").unwrap(),
        b"\x00\x01\x02"
    );
    assert!(
        zip_archive_has_member_with_file_io_store(&store, "~/archive.zip", "docs/plan.md").unwrap()
    );
    assert_eq!(
        read_zip_archive_member_with_file_io_store(&store, "~/archive.zip", "docs/plan.md")
            .unwrap(),
        b"# Plan\n"
    );
    assert_eq!(
        *store.reads.borrow(),
        vec![
            PathBuf::from("/home/ait/docs/plan.md"),
            PathBuf::from("/home/ait/payload.json"),
            PathBuf::from("/home/ait/blob.bin"),
            PathBuf::from("/home/ait/archive.zip"),
            PathBuf::from("/home/ait/archive.zip"),
        ]
    );
}

#[test]
fn resolve_repo_artifact_path_enforces_root_and_runtime_boundaries() {
    let root = temp_dir("plan-filesystem-resolve");
    fs::create_dir_all(root.join(".ait")).unwrap();
    fs::write(root.join("docs.md"), "doc\n").unwrap();

    let payload = resolve_repo_artifact_path(root.to_str().unwrap(), "docs.md", false).unwrap();
    assert_eq!(
        payload["artifact_path"],
        JsonValue::String("docs.md".to_string())
    );
    assert!(resolve_repo_artifact_path(root.to_str().unwrap(), ".ait/config.json", true).is_err());
    assert!(resolve_repo_artifact_path(root.to_str().unwrap(), "../outside.txt", true).is_err());
    fs::remove_dir_all(root).unwrap();
}

#[cfg(unix)]
#[test]
fn resolve_repo_artifact_path_canonicalizes_symlinked_absolute_targets() {
    let root = temp_dir("plan-filesystem-resolve-symlink");
    fs::create_dir_all(root.join(".ait")).unwrap();
    fs::write(root.join("docs.md"), "doc\n").unwrap();
    let alias = root.with_file_name(format!(
        "{}-alias",
        root.file_name().unwrap().to_string_lossy()
    ));
    std::os::unix::fs::symlink(&root, &alias).unwrap();
    let canonical_root = root.canonicalize().unwrap();

    let payload = resolve_repo_artifact_path(
        root.to_str().unwrap(),
        alias.join("docs.md").to_str().unwrap(),
        false,
    )
    .unwrap();
    assert_eq!(
        payload["artifact_path"],
        JsonValue::String("docs.md".to_string())
    );
    assert_eq!(
        payload["resolved_path"],
        JsonValue::String(canonical_root.join("docs.md").to_string_lossy().to_string())
    );

    let missing = resolve_repo_artifact_path(
        root.to_str().unwrap(),
        alias.join("missing.md").to_str().unwrap(),
        true,
    )
    .unwrap();
    assert_eq!(
        missing["artifact_path"],
        JsonValue::String("missing.md".to_string())
    );
    assert_eq!(
        missing["resolved_path"],
        JsonValue::String(
            canonical_root
                .join("missing.md")
                .to_string_lossy()
                .to_string()
        )
    );

    fs::remove_file(alias).unwrap();
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn workspace_recursive_ignore_segments_match_zero_one_and_deep_directories() {
    let rules = parse_workspace_ignore_rules("**/temp\n");
    for path in ["temp", "one/temp", "one/two/temp", "temp/child.txt"] {
        assert!(
            workspace_path_is_ignored_for_rules(Path::new(path), &rules),
            "{path}"
        );
    }
    for path in ["template", "one/temp.txt", "one/prefix-temp"] {
        assert!(
            !workspace_path_is_ignored_for_rules(Path::new(path), &rules),
            "{path}"
        );
    }

    let anchored = parse_workspace_ignore_rules("/build/**/temp\n");
    for path in [
        "build/temp",
        "build/one/temp",
        "build/one/two/temp/file.txt",
    ] {
        assert!(
            workspace_path_is_ignored_for_rules(Path::new(path), &anchored),
            "{path}"
        );
    }
    for path in ["temp", "one/build/temp", "build/template"] {
        assert!(
            !workspace_path_is_ignored_for_rules(Path::new(path), &anchored),
            "{path}"
        );
    }
}

#[test]
fn workspace_other_wildcards_keep_their_existing_path_decisions() {
    for (pattern, path, ignored) in [
        ("/a/*/temp", "a/temp", false),
        ("/a/*/temp", "a/one/two/temp", true),
        ("/a/?/temp", "a/x/temp", true),
        ("/a/?/temp", "a/xx/temp", false),
        ("/a/**tail/temp", "a/temp", false),
        ("/a/**tail/temp", "a/one/tail/temp", true),
        ("/a/***/temp", "a/temp", false),
        ("/a/***/temp", "a/one/temp", true),
        ("/a/**", "a", false),
        ("/a/**", "a/one/two", true),
        ("/literal.[x]/temp", "literal.[x]/temp", true),
        ("/literal.[x]/temp", "literal.ax/temp", false),
    ] {
        let rules = parse_workspace_ignore_rules(pattern);
        assert_eq!(
            workspace_path_is_ignored_for_rules(Path::new(path), &rules),
            ignored,
            "{pattern}: {path}"
        );
    }
}

#[test]
fn workspace_recursive_directory_ignore_preserves_negation_and_file_controls() {
    let root = temp_dir("plan-filesystem-recursive-ignore");
    fs::write(root.join(".aitignore"), "**/temp/\n!**/temp/keep.txt\n").unwrap();
    for directory in ["temp", "one/temp", "one/two/temp", ".ait/private/temp"] {
        fs::create_dir_all(root.join(directory)).unwrap();
        fs::write(root.join(directory).join("keep.txt"), "keep\n").unwrap();
        fs::write(root.join(directory).join("skip.txt"), "skip\n").unwrap();
    }
    fs::create_dir(root.join("files")).unwrap();
    fs::write(root.join("files/temp"), "file control\n").unwrap();
    fs::write(root.join("template"), "name control\n").unwrap();
    assert_eq!(
        list_visible_workspace_paths(root.to_str().unwrap(), None, None).unwrap(),
        vec![
            ".aitignore",
            "files/temp",
            "one/temp/keep.txt",
            "one/two/temp/keep.txt",
            "temp/keep.txt",
            "template"
        ]
    );
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn workspace_ignore_parser_supports_negation_and_anchored_patterns() {
    let rules = parse_workspace_ignore_rules("generated/\n!generated/keep.txt\n/docs/*.md\n");
    let ignored = BTreeSet::from([
        workspace_path_is_ignored_for_rules(Path::new("generated/skip.txt"), &rules),
        workspace_path_is_ignored_for_rules(Path::new("docs/plan.md"), &rules),
    ]);
    assert!(ignored.contains(&true));
    assert!(!workspace_path_is_ignored_for_rules(
        Path::new("generated/keep.txt"),
        &rules
    ));
}

#[test]
fn workspace_ignore_matcher_matches_one_shot_ignore_decisions() {
    let matcher = parse_workspace_ignore_matcher("generated/\n!generated/keep.txt\n/docs/*.md\n");
    assert!(workspace_relative_path_is_ignored_with_matcher(
        "generated/skip.txt",
        &matcher
    ));
    assert!(!workspace_relative_path_is_ignored_with_matcher(
        "generated/keep.txt",
        &matcher
    ));
    assert!(workspace_relative_path_is_ignored_with_matcher(
        "docs/plan.md",
        &matcher
    ));
}
