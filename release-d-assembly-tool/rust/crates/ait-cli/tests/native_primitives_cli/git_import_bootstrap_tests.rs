fn bootstrap_git_source() -> TempDir {
    let source = TempDir::new().unwrap();
    fixture_git(source.path(), &["init", "-b", "main"]);
    fixture_git(source.path(), &["config", "user.name", "Fixture"]);
    fixture_git(
        source.path(),
        &["config", "user.email", "fixture@example.invalid"],
    );
    fs::write(source.path().join("code.txt"), b"code\n").unwrap();
    fs::write(
        source.path().join("README.md"),
        b"exact markdown\r\n\xff\x00",
    )
    .unwrap();
    fixture_git(source.path(), &["add", "."]);
    fixture_git(source.path(), &["commit", "-m", "source"]);
    fixture_git(source.path(), &["tag", "-a", "v1", "-m", "raw tag"]);
    source
}

#[test]
fn native_git_import_partitions_mixed_case_markdown_with_non_markdown_alias() {
    use sha2::{Digest, Sha256};
    let source = TempDir::new().unwrap();
    fixture_git(source.path(), &["init", "-b", "main"]);
    fixture_git(source.path(), &["config", "user.name", "Fixture"]);
    fixture_git(
        source.path(),
        &["config", "user.email", "fixture@example.invalid"],
    );
    let shared = b"exact aliased markdown\r\n\xff\x00";
    fs::write(source.path().join("a-alias.txt"), shared).unwrap();
    fs::write(source.path().join("Guide.MD"), shared).unwrap();
    fs::write(source.path().join("other.txt"), b"ordinary source body").unwrap();
    fixture_git(source.path(), &["add", "."]);
    fixture_git(source.path(), &["commit", "-m", "mixed-case alias"]);
    fixture_git(source.path(), &["tag", "-a", "v1", "-m", "exact tag"]);
    let expected_head = fixture_git(source.path(), &["rev-parse", "HEAD"]);
    let expected_refs = git_ref_map(source.path());
    let ait = init_empty_ait_git_interop_repo();
    let imported = json_output(
        ait.path(),
        &[
            "git",
            "import",
            source.path().to_str().unwrap(),
            "--all-branches-and-tags",
        ],
    );
    assert_eq!(imported["imported_commit_count"], json!(1));
    let digest: [u8; 32] = Sha256::digest(shared).into();
    let blob = ait_core::content_binary_db::blob_id_from_sha256(&digest);
    let packs = fs::read_dir(ait.path().join(".ait/objects/packs")).unwrap();
    let mut matching = 0;
    for pack in packs {
        let path = pack.unwrap().path();
        let index = ait_core::pack_substrate::read_pack_index(path.to_str().unwrap()).unwrap();
        if index["entries"]
            .as_array()
            .unwrap()
            .iter()
            .any(|entry| entry["blob_id"] == json!(blob))
        {
            matching += 1;
            assert_eq!(
                index["chunk_count"],
                json!(2),
                "the tiny raw source batch must separate the aliased .MD Blob from other kinds"
            );
        }
    }
    assert_eq!(matching, 1);
    let target = TempDir::new().unwrap();
    let restored = target.path().join("restored");
    json_output(
        ait.path(),
        &[
            "git",
            "restore",
            "--generation",
            imported["generation_id"].as_str().unwrap(),
            "--git-object",
            &expected_head,
            "--target",
            restored.to_str().unwrap(),
        ],
    );
    assert_eq!(fs::read(restored.join("Guide.MD")).unwrap(), shared);
    assert_eq!(fs::read(restored.join("a-alias.txt")).unwrap(), shared);
    let exported = target.path().join("export.git");
    json_output(
        ait.path(),
        &[
            "git",
            "export",
            exported.to_str().unwrap(),
            "--generation",
            imported["generation_id"].as_str().unwrap(),
        ],
    );
    assert_eq!(git_ref_map(&exported), expected_refs);
    assert_eq!(
        fixture_git(&exported, &["rev-parse", "HEAD"]),
        expected_head
    );
    fixture_git(&exported, &["fsck", "--strict"]);
}

#[test]
fn native_git_import_bootstrap_replay_fills_missing_setup_without_history_rewrite() {
    let source = bootstrap_git_source();
    let oid = fixture_git(source.path(), &["rev-parse", "HEAD"]);
    let refs = git_ref_map(source.path());
    let ait = init_empty_ait_git_interop_repo();
    assert!(!ait.path().join("ci/patch_ci.json").exists());
    for path in [".aitignore", "AGENTS.md", "CLAUDE.md"] {
        fs::remove_file(ait.path().join(path)).unwrap();
    }
    fs::remove_dir(ait.path().join("docs/sprints")).unwrap();
    let report = json_output(
        ait.path(),
        &[
            "git",
            "import",
            source.path().to_str().unwrap(),
            "--all-branches-and-tags",
        ],
    );
    assert_eq!(
        report["workspace_bootstrap"]["created_paths"],
        json!([".aitignore", "AGENTS.md", "CLAUDE.md", "docs/sprints"])
    );
    assert!(!ait.path().join("ci").exists());
    let head = json_output(ait.path(), &["status"])["head_commit_id"].clone();
    let inventory = json_output(
        ait.path(),
        &["commit", "show", head.as_str().unwrap(), "--files"],
    );
    assert!(!inventory["files"]
        .as_array()
        .unwrap()
        .iter()
        .any(|f| f["path"] == json!("ci/patch_ci.json")));
    let mappings_path = "git_commit_mapping.bin";
    let mappings = native_git_bytes(ait.path(), mappings_path);
    let guide = fs::read(ait.path().join("CLAUDE.md")).unwrap();
    let guide_stamp = fs::metadata(ait.path().join("CLAUDE.md"))
        .unwrap()
        .modified()
        .unwrap();
    for path in ["AGENTS.md", ".aitignore"] {
        fs::remove_file(ait.path().join(path)).unwrap();
    }
    let replay = json_output(
        ait.path(),
        &[
            "git",
            "import",
            source.path().to_str().unwrap(),
            "--all-branches-and-tags",
        ],
    );
    assert_eq!(replay["status"], json!("no_op"));
    assert_eq!(replay["mutated"], json!(true));
    assert_eq!(
        replay["workspace_bootstrap"]["source_history_rewritten"],
        json!(false)
    );
    assert_eq!(mappings, native_git_bytes(ait.path(), mappings_path));
    assert_eq!(
        head,
        json_output(ait.path(), &["status",])["head_commit_id"]
    );
    assert_eq!(guide, fs::read(ait.path().join("CLAUDE.md")).unwrap());
    assert_eq!(
        guide_stamp,
        fs::metadata(ait.path().join("CLAUDE.md"))
            .unwrap()
            .modified()
            .unwrap()
    );
    let stable_guide = fs::read(ait.path().join("AGENTS.md")).unwrap();
    let stable_stamp = fs::metadata(ait.path().join("AGENTS.md"))
        .unwrap()
        .modified()
        .unwrap();
    let again = json_output(
        ait.path(),
        &[
            "git",
            "import",
            source.path().to_str().unwrap(),
            "--all-branches-and-tags",
        ],
    );
    assert_eq!(again["mutated"], json!(false));
    assert_eq!(
        stable_guide,
        fs::read(ait.path().join("AGENTS.md")).unwrap()
    );
    assert_eq!(
        stable_stamp,
        fs::metadata(ait.path().join("AGENTS.md"))
            .unwrap()
            .modified()
            .unwrap()
    );
    let restored = TempDir::new().unwrap();
    let restored_path = restored.path().join("tree");
    json_output(
        ait.path(),
        &[
            "git",
            "restore",
            "--generation",
            report["generation_id"].as_str().unwrap(),
            "--git-object",
            &oid,
            "--target",
            restored_path.to_str().unwrap(),
        ],
    );
    assert_eq!(
        fs::read(restored_path.join("README.md")).unwrap(),
        b"exact markdown\r\n\xff\x00"
    );
    assert_eq!(fs::read(restored_path.join("code.txt")).unwrap(), b"code\n");
    assert!(!restored_path.join("ci/patch_ci.json").exists());
    let exported = restored.path().join("export.git");
    json_output(ait.path(), &["git", "export", exported.to_str().unwrap()]);
    assert_eq!(refs, git_ref_map(&exported));
    assert_eq!(oid, fixture_git(&exported, &["rev-parse", "HEAD"]));
    fixture_git(&exported, &["fsck", "--strict"]);
}

#[test]
fn native_git_import_bootstrap_custom_ci_in_source_is_preserved() {
    let source = bootstrap_git_source();
    let bytes = b"{\"schema_version\":1,\"suites\":[{\"schema_version\":1,\"suite_id\":\"custom\",\"plane\":\"patchset\",\"mode\":\"gate\",\"default_blocking\":true,\"runner\":{\"kind\":\"command_bundle\",\"commands\":[\"actual-project-check\"]}}]}\n";
    fs::create_dir(source.path().join("ci")).unwrap();
    fs::write(source.path().join("ci/patch_ci.json"), bytes).unwrap();
    fixture_git(source.path(), &["add", "ci/patch_ci.json"]);
    fixture_git(source.path(), &["commit", "-m", "source CI"]);
    let ait = init_empty_ait_git_interop_repo();
    fs::create_dir(ait.path().join("ci")).unwrap();
    fs::write(ait.path().join("ci/patch_ci.json"), bytes).unwrap();
    let config = fs::read(ait.path().join(".ait/config.json")).unwrap();
    let policy = fs::read(ait.path().join(".ait/policy.yaml")).unwrap();
    let first = json_output(
        ait.path(),
        &["git", "import", source.path().to_str().unwrap()],
    );
    assert_eq!(first["workspace_bootstrap"]["status"], json!("completed"));
    let stamp = fs::metadata(ait.path().join("ci/patch_ci.json"))
        .unwrap()
        .modified()
        .unwrap();
    let again = json_output(
        ait.path(),
        &["git", "import", source.path().to_str().unwrap()],
    );
    assert_eq!(again["workspace_bootstrap"]["mutated"], json!(false));
    assert_eq!(
        bytes,
        fs::read(ait.path().join("ci/patch_ci.json"))
            .unwrap()
            .as_slice()
    );
    assert_eq!(
        stamp,
        fs::metadata(ait.path().join("ci/patch_ci.json"))
            .unwrap()
            .modified()
            .unwrap()
    );
    assert_eq!(
        config,
        fs::read(ait.path().join(".ait/config.json")).unwrap()
    );
    assert_eq!(
        policy,
        fs::read(ait.path().join(".ait/policy.yaml")).unwrap()
    );
}

#[test]
fn native_git_import_bootstrap_dry_run_is_inert_and_invalid_setup_blocks_before_history() {
    let source = bootstrap_git_source();
    let ait = init_empty_ait_git_interop_repo();
    let before = fs::read(ait.path().join(".ait/binary-db/snapshot.bin")).ok();
    let dry = json_output(
        ait.path(),
        &[
            "git",
            "import",
            source.path().to_str().unwrap(),
            "--dry-run",
        ],
    );
    assert_eq!(dry["mutated"], json!(false));
    assert!(!ait.path().join("ci").exists());
    fs::create_dir(ait.path().join("ci")).unwrap();
    fs::write(
        ait.path().join("AGENTS.md"),
        b"custom\n<!-- ait:workflow:start -->\n",
    )
    .unwrap();
    let rejected = command_output_with_env(
        ait.path(),
        &["git", "import", source.path().to_str().unwrap()],
        &[],
    );
    assert!(!rejected.status.success());
    assert!(cli_error_text(&rejected).contains("incomplete ait-managed workflow block"));
    assert_eq!(
        fs::read(ait.path().join("AGENTS.md")).unwrap(),
        b"custom\n<!-- ait:workflow:start -->\n"
    );
    assert_eq!(
        before,
        fs::read(ait.path().join(".ait/binary-db/snapshot.bin")).ok()
    );
    assert!(json_output(ait.path(), &["status",])["head_commit_id"].is_null());
}

#[test]
fn native_git_import_preserves_invalid_unrelated_ci_without_generating_templates() {
    let source = bootstrap_git_source();
    let ait = init_empty_ait_git_interop_repo();
    fs::create_dir(ait.path().join("ci")).unwrap();
    let path = ait.path().join("ci/patch_ci.json");
    fs::write(&path, b"invalid user-owned CI\n").unwrap();
    let stamp = fs::metadata(&path).unwrap().modified().unwrap();
    for _ in 0..2 {
        json_output(
            ait.path(),
            &["git", "import", source.path().to_str().unwrap()],
        );
        assert_eq!(fs::read(&path).unwrap(), b"invalid user-owned CI\n");
        assert_eq!(fs::metadata(&path).unwrap().modified().unwrap(), stamp);
    }
}

#[test]
fn native_git_import_rejected_tag_preserves_published_refs_and_resumes_once() {
    let source = bootstrap_git_source();
    let ait = init_empty_ait_git_interop_repo();
    let root = ait.path();
    let import = [
        "git",
        "import",
        source.path().to_str().unwrap(),
        "--all-branches-and-tags",
    ];
    json_output(root, &import);
    json_output(root, &["tag", "create", "v2", "--message", "local binding"]);
    write_file(&root.join("code.txt"), "dirty local code\n");
    write_file(
        &root.join("README.md"),
        "# Local plan [plan-ref: local/readme]\n",
    );
    json_output(root, &["plan", "sync", "README.md", "--local"]);
    let published_refs = || {
        (
            json_output(root, &["status"])["head_commit_id"].clone(),
            json_output(root, &["branch", "list", "--all"])["items"].clone(),
            json_output(root, &["tag", "list"])["items"].clone(),
        )
    };
    let active_plans = || {
        // Archived Git source revisions belong to the resumable staging area.
        json_output(root, &["plan", "list", "--local"])["items"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|row| row["status"] != "archived")
            .cloned()
            .collect::<Vec<_>>()
    };
    let workspace = || {
        [
            "code.txt",
            "README.md",
            ".ait/config.json",
            ".aitignore",
            "AGENTS.md",
        ]
        .map(|name| fs::read(root.join(name)).unwrap())
    };
    let plans = active_plans();
    let files = workspace();
    let before = published_refs();
    assert!(plans
        .iter()
        .any(|row| row["head_artifact_selector"] == "local/readme"));
    write_file(&source.path().join("code.txt"), "next source code\n");
    write_file(&source.path().join("README.md"), "next source document\n");
    fixture_git(source.path(), &["commit", "-am", "next"]);
    fixture_git(source.path(), &["branch", "early"]);
    fixture_git(source.path(), &["tag", "preview"]);
    fixture_git(source.path(), &["tag", "-a", "v2", "-m", "next tag"]);
    let rejected = command_output_with_env(root, &import, &[]);
    assert!(!rejected.status.success());
    assert!(
        cli_error_text(&rejected).contains("refuses to replace AIT tag v2"),
        "{}",
        cli_error_text(&rejected)
    );
    assert_eq!(published_refs(), before);
    assert_eq!(active_plans(), plans);
    assert_eq!(workspace(), files);

    let staged = || {
        (
            native_git_bytes(root, "git_commit_mapping.bin"),
            ["snapshot.bin", "plan.bin", "plan_revision.bin"]
                .map(|name| fs::read(root.join(".ait/binary-db").join(name)).unwrap()),
        )
    };
    let history = staged();
    json_output(root, &["tag", "delete", "v2"]);
    let resumed = json_output(root, &import);
    assert_eq!(resumed["status"], json!("completed"));
    assert_eq!(resumed["imported_commit_count"], json!(0));
    assert_eq!(resumed["reused_commit_count"], json!(2));
    assert_eq!(history, staged());
    let applied = published_refs();
    assert_ne!(applied.0, before.0);
    assert_eq!(active_plans(), plans);
    assert_eq!(workspace(), files);
    assert_eq!(applied.1.as_array().unwrap().len(), 2);
    assert_eq!(applied.2.as_array().unwrap().len(), 3);
    assert_eq!(
        json_output(root, &["tag", "show", "v2"])["commit_id"],
        applied.0
    );
    let refs = native_git_bytes(root, "git_ref_mapping.bin");
    let tags = fs::read(root.join(".ait/binary-db/tag.bin")).unwrap();
    let replay = json_output(root, &import);
    assert_eq!(replay["status"], json!("no_op"));
    assert_eq!(replay["mutated"], json!(false));
    assert_eq!(applied, published_refs());
    assert_eq!(workspace(), files);
    assert_eq!(history, staged());
    assert_eq!(refs, native_git_bytes(root, "git_ref_mapping.bin"));
    assert_eq!(tags, fs::read(root.join(".ait/binary-db/tag.bin")).unwrap());
    let target = TempDir::new().unwrap();
    let exported = target.path().join("export.git");
    json_output(
        root,
        &[
            "git",
            "export",
            exported.to_str().unwrap(),
            "--generation",
            resumed["generation_id"].as_str().unwrap(),
        ],
    );
    assert_eq!(git_ref_map(&exported), git_ref_map(source.path()));
}

#[test]
fn native_git_import_rejects_normalized_ref_collisions_before_publication() {
    let source = bootstrap_git_source();
    let git = |args: &[&str]| fixture_git(source.path(), args);
    // The same spelling is valid across namespaces. Within each namespace,
    // distinct Git refs can resolve to the same native name even at one OID.
    git(&["branch", "release"]);
    git(&["tag", "release"]);
    let alias = "\u{a0}release";
    git(&["branch", alias]);
    git(&["tag", alias]);

    let ait = init_empty_ait_git_interop_repo();
    let root = ait.path();
    let import = [
        "git",
        "import",
        source.path().to_str().unwrap(),
        "--all-branches-and-tags",
    ];
    let published = || {
        (
            json_output(root, &["status"])["head_commit_id"].clone(),
            json_output(root, &["branch", "list", "--all"])["items"].clone(),
            json_output(root, &["tag", "list"])["items"].clone(),
        )
    };
    let before = published();
    assert!(before.0.is_null());
    let reject = |expected: &str| {
        let failed = command_output_with_env(root, &import, &[]);
        assert!(!failed.status.success());
        assert_eq!(published(), before);
        let error = cli_error_text(&failed);
        assert!(error.contains(expected), "{error}");
    };
    reject("same AIT Branch");
    git(&["branch", "-D", alias]);
    reject("same AIT Tag");
    git(&["tag", "-d", alias]);

    let imported = json_output(root, &import);
    assert_eq!(imported["status"], json!("completed"));
    let applied = published();
    assert!(applied.0.is_string());
    assert_eq!(applied.1.as_array().unwrap().len(), 2);
    assert_eq!(applied.2.as_array().unwrap().len(), 2);
    let mappings = || {
        ["git_commit_mapping.bin", "git_ref_mapping.bin"].map(|name| native_git_bytes(root, name))
    };
    let committed = mappings();
    let replay = json_output(root, &import);
    assert_eq!(replay["mutated"], json!(false));
    assert_eq!(published(), applied);
    assert_eq!(mappings(), committed);
    let target = TempDir::new().unwrap();
    let exported = target.path().join("export.git");
    json_output(
        root,
        &[
            "git",
            "export",
            exported.to_str().unwrap(),
            "--generation",
            imported["generation_id"].as_str().unwrap(),
        ],
    );
    assert_eq!(git_ref_map(&exported), git_ref_map(source.path()));
}
