use super::*;

struct Fixture {
    _temp: TempDir,
    root: PathBuf,
    source: PathBuf,
    receipt: PathBuf,
    mapping: JsonValue,
    subtrees: BTreeMap<String, PublicGitSubtreeAuthority>,
}

fn write(path: &Path, bytes: impl AsRef<[u8]>) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, bytes).unwrap();
}

fn core_files(body: &str) -> BTreeMap<String, Vec<u8>> {
    BTreeMap::from([
        (
            "rust/Cargo.lock".into(),
            b"version = 4\n[[package]]\nname = 'ait-core'\nversion = '0.1.0'\n".to_vec(),
        ),
        (
            "rust/crates/ait-core/Cargo.toml".into(),
            b"[package]\nname = 'ait-core'\nversion = '0.1.0'\n".to_vec(),
        ),
        (
            "rust/crates/ait-core/src/lib.rs".into(),
            body.as_bytes().to_vec(),
        ),
        ("tool.sh".into(), b"#!/bin/sh\nexit 0\n".to_vec()),
    ])
}

fn expected_digest(files: &BTreeMap<String, Vec<u8>>) -> String {
    let rows = files
        .iter()
        .map(|(path, bytes)| {
            format!(
                "{}\t{}\t{}\t{path}\n",
                bytes.len(),
                sha256_hex(bytes),
                u8::from(path == "tool.sh")
            )
        })
        .collect::<String>();
    sha256_hex(rows.as_bytes())
}

impl Fixture {
    fn new(shared: bool) -> Self {
        let temp = TempDir::new().unwrap();
        let root = temp.path().join("public source");
        let main = root.join("ait-core");
        let source = if shared {
            main.clone()
        } else {
            root.join("ait-runner").join(RETAINED)
        };
        let receipt = if shared {
            root.join("ait-runner").join(CACHE)
        } else {
            source.join(CACHE)
        };
        for (path, bytes) in core_files("selected Core\n") {
            write(&main.join(path), bytes);
        }
        let files = core_files(if shared {
            "selected Core\n"
        } else {
            "retained Core\n"
        });
        for (path, bytes) in &files {
            write(&source.join(path), bytes);
        }
        let pin = if shared {
            "111111111111"
        } else {
            "333333333333"
        };
        let declaration = format!("name = 'ait-core'\nrepo_name = 'ait-core'\nrepository_index = 0\nremote = 'origin'\nbranch = 'main'\ncommit = 'CMT-{pin}'\nmaterialize_to = '{RETAINED}'\nlicense = 'Apache-2.0'\n");
        write(
            &root.join("ait-runner/ait-external.toml"),
            format!("[[external]]\n{declaration}"),
        );
        write(
            &root.join("ait-runner/ait-external.lock"),
            format!("format = 'ait.external.lock'\n[[node]]\n{declaration}parent_path = ''\n"),
        );
        write(&root.join("ait-runner/Cargo.toml"), format!("[package]\nname = 'ait-runner'\nversion = '0.0.0'\n[dependencies]\nait-core = {{ path = '{}' }}\n", if shared { SHARED_CARGO } else { RETAINED_CARGO }));
        let provenance = json!({
            "contract":"ait.release.source-cache/v1", "status":"ready", "repo_name":"ait-core", "repository_index":0,
            "source_snapshot": format!("SNP-{pin}"), "source_manifest_hash":"a".repeat(64), "source_snapshot_created_at":"1700000000",
            "version":"1.2.2", "license":"Apache-2.0", "materialize_to": RETAINED, "source_authority":"ait_remote_snapshot_boundary",
            "workspace_clean":true, "remote_coordinates_embedded":false, "public_publish":false
        });
        let bytes = encode_value_pretty_to_vec(&provenance, "fixture").unwrap();
        write(&receipt, &bytes);
        let mapping = json!({"subtrees":[{"source_repository":"ait-runner", "core_dependency":{
            "layout":if shared {"shared"} else {"retained"}, "content_sha256":expected_digest(&files),
            "source_cache_evidence_sha256":sha256_hex(&bytes)
        }}]});
        let subtrees = BTreeMap::from([(
            "ait-core".into(),
            PublicGitSubtreeAuthority {
                source_snapshot: "SNP-111111111111".into(),
                source_manifest_hash: "a".repeat(64),
                source_snapshot_created_at: "1700000000".into(),
                path: "ait-core".into(),
                exported_content_sha256: "b".repeat(64),
            },
        )]);
        let fixture = Self {
            _temp: temp,
            root,
            source,
            receipt,
            mapping,
            subtrees,
        };
        #[cfg(windows)]
        {
            fixture.git(&["init", "--quiet"]);
            fixture.git(&["add", "--all", "--force"]);
        }
        fixture.set_executable(&fixture.root.join("ait-core/tool.sh"), true);
        fixture.set_executable(&fixture.source.join("tool.sh"), true);
        fixture
    }

    #[cfg(windows)]
    fn git(&self, args: &[&str]) {
        assert!(Command::new("git")
            .arg("-C")
            .arg(&self.root)
            .args(args)
            .status()
            .unwrap()
            .success());
    }

    fn set_executable(&self, path: &Path, executable: bool) {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(
                path,
                fs::Permissions::from_mode(if executable { 0o755 } else { 0o644 }),
            )
            .unwrap();
        }
        #[cfg(windows)]
        self.git(&[
            "update-index",
            if executable {
                "--chmod=+x"
            } else {
                "--chmod=-x"
            },
            "--",
            &receipt_relative_path(&self.root, path).unwrap(),
        ]);
    }

    fn check(&self) -> Result<(), String> {
        validate(&self.root, &self.mapping, &self.subtrees)
    }
    fn stage_sources(&self) {
        #[cfg(windows)]
        self.git(&["add", "--all", "--force"]);
    }
    fn record(&mut self) -> &mut JsonValue {
        &mut self.mapping["subtrees"][0]["core_dependency"]
    }
    fn edit_evidence(&mut self, edit: impl FnOnce(&mut JsonValue)) {
        let mut value = parse_slice_value(&fs::read(&self.receipt).unwrap(), "fixture").unwrap();
        edit(&mut value);
        let bytes = encode_value_pretty_to_vec(&value, "fixture").unwrap();
        fs::write(&self.receipt, &bytes).unwrap();
        self.record()["source_cache_evidence_sha256"] = json!(sha256_hex(&bytes));
    }
}

#[test]
fn shared_and_retained_source_modes_and_legacy_identity_are_verified() {
    for shared in [false, true] {
        let mut fixture = Fixture::new(shared);
        fixture.check().unwrap();
        for file in ["ait-external.toml", "ait-external.lock"] {
            let path = fixture.root.join("ait-runner").join(file);
            let text = fs::read_to_string(&path)
                .unwrap()
                .replace("branch =", "line =")
                .replace("commit = 'CMT-", "snapshot = 'SNP-");
            fs::write(path, text).unwrap();
        }
        fixture.check().unwrap();
        fixture.mapping["subtrees"][0]
            .as_object_mut()
            .unwrap()
            .remove("core_dependency");
        fixture.check().unwrap();
    }
}

#[test]
fn dependency_record_rejects_unknown_fields_invalid_layout_and_digest() {
    for (field, value) in [
        ("extra", json!(true)),
        ("layout", json!("external")),
        ("layout", json!(null)),
        ("content_sha256", json!("A".repeat(64))),
        ("source_cache_evidence_sha256", json!("0".repeat(64))),
    ] {
        let mut fixture = Fixture::new(false);
        fixture.record()[field] = value;
        assert!(fixture.check().is_err(), "{field}");
    }
}

#[test]
fn matching_receipt_hash_does_not_authorize_wrong_provenance() {
    for (field, value) in [
        ("extra", json!(true)),
        ("repo_name", json!("ait-server")),
        ("repository_index", json!(1)),
        ("source_snapshot", json!("SNP-222222222222")),
        ("source_commit", json!("CMT-222222222222")),
        ("source_manifest_hash", json!("bad")),
        ("source_snapshot_created_at", json!("-1")),
        ("materialize_to", json!("../ait-core")),
        ("workspace_clean", json!(false)),
        ("public_publish", json!(true)),
        ("remote_coordinates_embedded", json!(true)),
        ("license", json!("private")),
        ("version", json!("bad")),
    ] {
        let mut fixture = Fixture::new(false);
        fixture.edit_evidence(|row| row[field] = value);
        assert!(fixture.check().is_err(), "{field}");
    }
    let mut shared = Fixture::new(true);
    shared.edit_evidence(|row| row["source_manifest_hash"] = json!("b".repeat(64)));
    assert!(shared.check().is_err());
}

#[test]
fn source_bytes_modes_paths_and_dependency_owners_remain_bound() {
    for case in [
        "payload",
        "mode",
        "receipt-mode",
        "container",
        "wrong-path",
        "lock-owner",
        "lock-pin",
        "duplicate",
        "operational",
    ] {
        let fixture = Fixture::new(false);
        match case {
            "payload" => write(
                &fixture.source.join("rust/crates/ait-core/src/lib.rs"),
                "changed bytes\n",
            ),
            "mode" => fixture.set_executable(&fixture.source.join("tool.sh"), false),
            "receipt-mode" => fixture.set_executable(&fixture.receipt, true),
            "container" => {
                fs::create_dir(fixture.root.join("ait-runner/.ait-external/another")).unwrap();
            }
            "operational" => {
                fs::create_dir(fixture.source.join(".git")).unwrap();
            }
            "wrong-path" => write(
                &fixture.root.join("ait-runner/Cargo.toml"),
                "[dependencies]\nait-core = {path = '../outside'}\n",
            ),
            "lock-owner" | "lock-pin" => {
                let path = fixture.root.join("ait-runner/ait-external.lock");
                let text = fs::read_to_string(&path).unwrap();
                fs::write(
                    path,
                    if case == "lock-owner" {
                        text.replace("repo_name = 'ait-core'", "repo_name = 'ait-server'")
                    } else {
                        text.replace("CMT-333333333333", "CMT-444444444444")
                    },
                )
                .unwrap();
            }
            "duplicate" => {
                let path = fixture.root.join("ait-runner/ait-external.toml");
                let text = fs::read_to_string(&path).unwrap();
                fs::write(path, text.repeat(2)).unwrap();
            }
            _ => unreachable!(),
        }
        assert!(fixture.check().is_err(), "{case}");
    }
    let shared = Fixture::new(true);
    fs::create_dir(shared.root.join("ait-runner/.ait-external")).unwrap();
    assert!(shared.check().is_err());
}

#[cfg(unix)]
#[test]
fn source_links_and_special_files_are_rejected_without_following_them() {
    use std::os::unix::{fs::symlink, net::UnixListener};
    for directory in [false, true] {
        let fixture = Fixture::new(false);
        if directory {
            let container = fixture.root.join("ait-runner/.ait-external");
            let held = fixture.root.join("held");
            fs::rename(&container, &held).unwrap();
            symlink(&held, &container).unwrap();
        } else {
            let path = fixture.source.join("tool.sh");
            fs::remove_file(&path).unwrap();
            symlink(fixture.root.join("ait-core/tool.sh"), path).unwrap();
        }
        assert!(fixture.check().is_err());
    }
    let fixture = Fixture::new(false);
    let _socket = UnixListener::bind(fixture.source.join("special.sock")).unwrap();
    assert!(fixture.check().is_err());
}

#[test]
fn archived_mapping_metadata_remains_strict_without_a_source_checkout() {
    let mut fixture = Fixture::new(false);
    let unrelated = TempDir::new().unwrap();
    validate_mapping(&fixture.mapping).unwrap();
    assert!(validate(unrelated.path(), &fixture.mapping, &fixture.subtrees).is_err());
    fixture.record()["unrecognized"] = json!(true);
    assert!(validate_mapping(&fixture.mapping).is_err());
}

#[test]
fn canonical_dependency_fields_cannot_mix_with_legacy_aliases() {
    for name in ["ait-external.toml", "ait-external.lock"] {
        for extra in ["snapshot = 'SNP-333333333333'\n", "line = 'main'\n"] {
            let fixture = Fixture::new(false);
            let path = fixture.root.join("ait-runner").join(name);
            let mut bytes = fs::read_to_string(&path).unwrap();
            bytes.push_str(extra);
            fs::write(path, bytes).unwrap();
            assert!(fixture.check().is_err());
        }
    }
}

fn with_retired_packages(names: &[&str]) -> Vec<u8> {
    let mut lock = String::from_utf8(core_files("")["rust/Cargo.lock"].clone()).unwrap();
    for name in names {
        lock.push_str(&format!(
            "\n[[package]]\nname = \"{name}\"\nversion = \"0.0.0\"\n"
        ));
    }
    lock.into_bytes()
}

#[test]
fn partial_retired_pairs_in_main_and_dependency_never_select_the_legacy_route() {
    for main in [false, true] {
        for name in ["ait-agent-core", "ait-agent-worker"] {
            let mut fixture = Fixture::new(false);
            let lock = with_retired_packages(&[name]);
            let root = if main {
                fixture.root.join("ait-core")
            } else {
                fixture.source.clone()
            };
            write(&root.join("rust/Cargo.lock"), &lock);
            if !main {
                let mut files = core_files("retained Core\n");
                files.insert("rust/Cargo.lock".into(), lock);
                fixture.record()["content_sha256"] = json!(expected_digest(&files));
            }
            fixture.stage_sources();
            let error = fixture.check().unwrap_err();
            assert!(
                error.contains("partial retired agent build"),
                "{main}/{name}: {error}"
            );
        }
    }
}

#[test]
fn modern_main_and_dependency_reject_each_retired_source_path() {
    for main in [false, true] {
        for path in [
            "rust/crates/ait-agent-core",
            "rust/crates/ait-agent-worker",
            "rust/crates/ait-cli/src/bin/ait-agent.rs",
            "rust/crates/ait-cli/src/agent_surface",
            "rust/crates/ait-cli/tests/agent_cli.rs",
        ] {
            let mut fixture = Fixture::new(false);
            let root = if main {
                fixture.root.join("ait-core")
            } else {
                fixture.source.clone()
            };
            write(&root.join(path), b"retired source\n");
            if !main {
                let mut files = core_files("retained Core\n");
                files.insert(path.into(), b"retired source\n".to_vec());
                fixture.record()["content_sha256"] = json!(expected_digest(&files));
            }
            fixture.stage_sources();
            let error = fixture.check().unwrap_err();
            assert!(
                error.contains("unexpected source or provenance path"),
                "{main}/{path}: {error}"
            );
        }
    }
}

#[test]
fn complete_historical_pair_keeps_the_native_legacy_route() {
    for shared in [false, true] {
        let mut fixture = Fixture::new(shared);
        let lock = with_retired_packages(&["ait-agent-core", "ait-agent-worker"]);
        write(&fixture.root.join("ait-core/rust/Cargo.lock"), &lock);
        write(
            &fixture
                .root
                .join("ait-core/rust/crates/ait-agent-core/src/lib.rs"),
            b"historic source\n",
        );
        write(&fixture.source.join("rust/Cargo.lock"), &lock);
        write(
            &fixture.source.join("rust/crates/ait-agent-core/src/lib.rs"),
            b"historic source\n",
        );
        let mut files = core_files(if shared {
            "selected Core\n"
        } else {
            "retained Core\n"
        });
        files.insert("rust/Cargo.lock".into(), lock);
        files.insert(
            "rust/crates/ait-agent-core/src/lib.rs".into(),
            b"historic source\n".to_vec(),
        );
        fixture.record()["content_sha256"] = json!(expected_digest(&files));
        fixture.stage_sources();
        fixture.check().unwrap();
    }
}

#[test]
fn missing_lock_has_the_native_modern_path_guards() {
    let fixture = Fixture::new(false);
    fs::remove_file(fixture.root.join("ait-core/rust/Cargo.lock")).unwrap();
    fixture.check().unwrap();
    write(
        &fixture.root.join("ait-core/rust/crates/ait-agent-core"),
        b"stale source\n",
    );
    assert!(fixture
        .check()
        .unwrap_err()
        .contains("unexpected source or provenance path"));
}
