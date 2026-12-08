#[path = "support/cli_binary.rs"]
mod cli_binary;
#[path = "support/cli_result.rs"]
mod cli_result_contract;
use serde_json::{json, Value};
use std::fs;
use std::path::Path;
use std::process::Command;
use tempfile::TempDir;

fn run_json(root: &Path, args: &[&str]) -> Value {
    let mut command = Command::new(cli_binary::selected(env!("CARGO_BIN_EXE_ait-cli")));
    command.current_dir(root).args(args);
    let output = command.output().expect("ait-cli command executes");
    cli_binary::capture(&command, &output);
    assert!(
        output.status.success(),
        "command failed: {:?}\nstdout:\n{}\nstderr:\n{}",
        args,
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    cli_result_contract::output_data(&output)
}

// Seed imported source content; these tests validate adapter consumption, not
// public Task/worktree authoring (covered by the Task CLI regression suite).
fn seed_adapter_snapshot(root: &Path, message: &str) -> Value {
    use ait_core::local_snapshot::LocalSnapshotWriteStore;
    let repo = ait_cli::runtime::RepoRuntime::discover_from_path(root).unwrap();
    repo.local_snapshot_operation_store::<1>(&repo.workspace_root())
        .unwrap()
        .create_snapshot(
            &repo.repo_name(),
            &repo.current_line_name().unwrap(),
            Some(message),
            false,
        )
        .unwrap()
}

#[test]
fn generic_release_adapter_check_and_build_are_snapshot_derived_without_release_store() {
    for working_directory in [".", "nested component"] {
        assert_real_binary_adapter(working_directory);
    }
}

fn assert_real_binary_adapter(working_directory: &str) {
    let temp = TempDir::new().unwrap();
    let root = temp.path();
    run_json(root, &["init"]);
    let component_root = root.join(working_directory);
    fs::create_dir_all(&component_root).unwrap();

    let output_name = if cfg!(windows) {
        "component-bin.exe"
    } else {
        "component-bin"
    };
    let smoke_path = if cfg!(windows) {
        ".\\component-bin.exe"
    } else {
        "./component-bin"
    };
    let rustc = std::env::var("RUSTC").unwrap_or_else(|_| "rustc".to_string());
    let manifest = json!({
        "schema": "ait.release.adapter/v1",
        "package": {
            "name": "adapter-fixture",
            "version": "1.2.3",
            "license_files": [
                {"path": "LICENSE", "role": "license"},
                {"path": "NOTICE", "role": "notice"}
            ]
        },
        "components": [{
            "id": "component",
            "ecosystem": "rust-fixture",
            "working_directory": working_directory,
            "dependency_files": ["component.rs"],
            "commands": {
                "test": [[rustc, "--version"]],
                "build": [[rustc, "component.rs", "-o", output_name]],
                "smoke": [[smoke_path]]
            },
            "artifacts": [{
                "path": output_name,
                "kind": "native-test-binary"
            }]
        }]
    });
    fs::write(
        root.join("ait-release.json"),
        serde_json::to_vec_pretty(&manifest).unwrap(),
    )
    .unwrap();
    fs::write(
        component_root.join("component.rs"),
        "fn main() { println!(\"adapter smoke ok\"); }\n",
    )
    .unwrap();
    fs::write(root.join("LICENSE"), "fixture license\n").unwrap();
    fs::write(root.join("NOTICE"), "fixture notice\n").unwrap();
    let snapshot = seed_adapter_snapshot(root, "generic adapter fixture");

    let checked = run_json(
        root,
        &[
            "release",
            "adapter",
            "check",
            "--version",
            "1.2.3",
            "--line",
            "main",
        ],
    );
    assert_eq!(checked["contract"], "ait.release.adapter.receipt/v1");
    assert_eq!(checked["status"], "checked");
    assert_eq!(checked["check_summary"]["decision"], "pass");
    assert_eq!(
        checked["commit_id"],
        cli_result_contract::public_id(snapshot["snapshot_id"].as_str().unwrap())
    );
    assert_eq!(checked["authority"]["persistence"], "none");
    assert_eq!(
        checked["authority"]["local_release_authority"],
        "not_activated"
    );

    let built = run_json(
        root,
        &[
            "release",
            "adapter",
            "build",
            "--version",
            "1.2.3",
            "--line",
            "main",
        ],
    );
    assert_eq!(built["release_id"], checked["release_id"]);
    assert_eq!(built["commit_id"], checked["commit_id"]);
    assert_eq!(built["status"], "built");
    assert!(built.get("target").is_none());
    assert_eq!(
        built["next_action"]["code"],
        "promote_with_ecosystem_adapter"
    );
    let artifacts = built["artifacts"].as_array().unwrap();
    assert_eq!(artifacts.len(), 5);
    assert_eq!(
        artifacts
            .iter()
            .filter(|artifact| artifact["role"] == "component-artifact")
            .count(),
        1
    );
    assert_eq!(
        artifacts
            .iter()
            .filter(|artifact| artifact["role"] == "license-material")
            .count(),
        2
    );
    assert_eq!(built["metadata"]["build"]["license_material_count"], 2);
    let commands = built["metadata"]["build"]["components"][0]["commands"]
        .as_array()
        .unwrap();
    let smoke = commands
        .iter()
        .find(|command| command["phase"] == "smoke")
        .unwrap();
    assert_eq!(smoke["declared_argv"], json!([smoke_path]));
    assert_eq!(smoke["argv"], json!([smoke_path]));
    assert_eq!(smoke["status"], "pass");
    assert!(smoke["output"]
        .as_str()
        .unwrap()
        .contains("adapter smoke ok"));
    for artifact in artifacts {
        assert_eq!(artifact["sha256"].as_str().unwrap().len(), 64);
        assert!(artifact["size_bytes"].as_u64().unwrap() > 0);
        assert!(Path::new(artifact["absolute_path"].as_str().unwrap()).is_file());
    }
}

#[test]
fn generic_release_adapter_emits_independent_target_receipts_for_matrix_ci() {
    let temp = TempDir::new().unwrap();
    let root = temp.path();
    run_json(root, &["init"]);

    let first_output = "x86_64-unknown-linux-gnu";
    let second_output = "aarch64-apple-darwin";
    let portable_output = "portable";
    let rustc = std::env::var("RUSTC").unwrap_or_else(|_| "rustc".to_string());
    let manifest = json!({
        "schema": "ait.release.adapter/v1",
        "package": {"name": "adapter-matrix", "version": "1.2.3"},
        "components": [{
            "id": "component",
            "ecosystem": "rust-fixture",
            "working_directory": ".",
            "dependency_files": ["component.rs"],
            "commands": {
                "prepare": [[rustc, "--version"]],
                "test": [[rustc, "--version"]],
                "build": [[rustc, "component.rs", "-o", "$AIT_RELEASE_TARGET"]]
            },
            "artifacts": [
                {
                    "path": first_output,
                    "kind": "native-test-binary",
                    "target": "x86_64-unknown-linux-gnu"
                },
                {
                    "path": second_output,
                    "kind": "native-test-binary",
                    "target": "aarch64-apple-darwin"
                },
                {
                    "path": portable_output,
                    "kind": "portable-metadata"
                }
            ]
        }]
    });
    fs::write(
        root.join("ait-release.json"),
        serde_json::to_vec_pretty(&manifest).unwrap(),
    )
    .unwrap();
    fs::write(root.join("component.rs"), "fn main() {}\n").unwrap();
    seed_adapter_snapshot(root, "matrix adapter fixture");

    let first = run_json(
        root,
        &[
            "release",
            "adapter",
            "build",
            "--version",
            "1.2.3",
            "--target",
            "x86_64-unknown-linux-gnu",
        ],
    );
    let second = run_json(
        root,
        &[
            "release",
            "adapter",
            "build",
            "--version",
            "1.2.3",
            "--target",
            "aarch64-apple-darwin",
        ],
    );
    let portable = run_json(
        root,
        &[
            "release",
            "adapter",
            "build",
            "--version",
            "1.2.3",
            "--target",
            "portable",
        ],
    );
    assert_ne!(first["release_id"], second["release_id"]);
    assert_ne!(first["release_id"], portable["release_id"]);
    assert_eq!(first["target"], "x86_64-unknown-linux-gnu");
    assert_eq!(second["target"], "aarch64-apple-darwin");
    assert!(portable.get("target").is_none());
    assert_eq!(portable["artifact_selection"], "portable");
    for (receipt, target) in [
        (&first, "x86_64-unknown-linux-gnu"),
        (&second, "aarch64-apple-darwin"),
    ] {
        let components = receipt["artifacts"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|artifact| artifact["role"] == "component-artifact")
            .collect::<Vec<_>>();
        assert_eq!(components.len(), 1);
        assert_eq!(components[0]["target"], target);
        assert_eq!(receipt["metadata"]["build"]["declared_artifact_count"], 1);
        let build_command = receipt["metadata"]["build"]["components"][0]["commands"]
            .as_array()
            .unwrap()
            .iter()
            .find(|command| command["phase"] == "build")
            .unwrap();
        assert_eq!(build_command["declared_argv"][3], "$AIT_RELEASE_TARGET");
        assert_eq!(build_command["argv"][3], target);
    }
    let portable_components = portable["artifacts"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|artifact| artifact["role"] == "component-artifact")
        .collect::<Vec<_>>();
    assert_eq!(portable_components.len(), 1);
    assert!(portable_components[0].get("target").is_none());
    assert_eq!(portable_components[0]["kind"], "portable-metadata");
    assert_eq!(
        portable["metadata"]["build"]["components"][0]["commands"][1]["argv"][3],
        "portable"
    );
}

#[test]
fn generic_release_adapter_resolves_dynamic_and_omitted_package_versions() {
    let rustc = std::env::var("RUSTC").unwrap_or_else(|_| "rustc".to_string());
    for declared_version in [Some("$AIT_RELEASE_VERSION"), None] {
        let temp = TempDir::new().unwrap();
        let root = temp.path();
        run_json(root, &["init"]);
        let mut package = serde_json::Map::from_iter([("name".to_string(), json!("adapter-dyn"))]);
        if let Some(version) = declared_version {
            package.insert("version".to_string(), json!(version));
        }
        let manifest = json!({
            "schema": "ait.release.adapter/v1",
            "package": Value::Object(package),
            "components": [{
                "id": "component",
                "ecosystem": "rust-fixture",
                "working_directory": ".",
                "dependency_files": ["component.rs"],
                "commands": {
                    "test": [[rustc, "--version"]],
                    "build": [[rustc, "component.rs", "-o", "component-bin"]]
                },
                "artifacts": [{
                    "path": "component-bin",
                    "kind": "native-test-binary"
                }]
            }]
        });
        fs::write(
            root.join("ait-release.json"),
            serde_json::to_vec_pretty(&manifest).unwrap(),
        )
        .unwrap();
        fs::write(root.join("component.rs"), "fn main() {}\n").unwrap();
        seed_adapter_snapshot(root, "dynamic version fixture");

        let checked = run_json(
            root,
            &[
                "release",
                "adapter",
                "check",
                "--version",
                env!("CARGO_PKG_VERSION"),
            ],
        );
        assert_eq!(checked["version"], env!("CARGO_PKG_VERSION"));
        assert_eq!(checked["package_version"], env!("CARGO_PKG_VERSION"));
        assert_eq!(
            checked["metadata"]["package"]["version"],
            env!("CARGO_PKG_VERSION")
        );
        let built = run_json(
            root,
            &[
                "release",
                "adapter",
                "build",
                "--version",
                env!("CARGO_PKG_VERSION"),
            ],
        );
        assert_eq!(built["version"], env!("CARGO_PKG_VERSION"));
        assert_eq!(
            built["metadata"]["package"]["version"],
            env!("CARGO_PKG_VERSION")
        );
    }
}
