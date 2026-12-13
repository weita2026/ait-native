from __future__ import annotations

from importlib.metadata import PackageNotFoundError, metadata
import importlib.util
import json
from pathlib import Path
import tomllib

import pytest

import ait_py
import ait_python
from ait_python import _version, contract


ROOT = Path(__file__).parents[1]


def _normalize_commit_pin(value: object, *, canonical: bool = False) -> str | None:
    prefixes = ("CMT-",) if canonical else ("CMT-", "SNP-")
    if (
        isinstance(value, str)
        and len(value) == 16
        and value.startswith(prefixes)
        and all(ch in "0123456789ABCDEF" for ch in value[4:])
    ):
        return "CMT-" + value[4:]
    return None


def _resolve_external_pin(mapping: dict[str, object], label: str) -> str:
    has_commit = "commit" in mapping
    has_legacy_commit = "snapshot" in mapping
    commit_id = _normalize_commit_pin(mapping.get("commit"), canonical=True) if has_commit else None
    legacy_commit_id = _normalize_commit_pin(mapping.get("snapshot")) if has_legacy_commit else None
    if has_commit and commit_id is None:
        raise AssertionError(f"{label} has invalid 'commit': {mapping.get('commit')!r}")
    if has_legacy_commit and legacy_commit_id is None:
        raise AssertionError(f"{label} has invalid 'snapshot': {mapping.get('snapshot')!r}")
    if has_commit and has_legacy_commit and commit_id != legacy_commit_id:
        raise AssertionError(f"{label} has conflicting 'commit' and 'snapshot'")
    if commit_id is not None:
        return commit_id
    if legacy_commit_id is not None:
        return legacy_commit_id
    raise AssertionError(f"{label} is missing 'commit' or 'snapshot'")


def _resolve_external_branch(mapping: dict[str, object], label: str) -> str:
    has_branch = "branch" in mapping
    has_legacy_branch = "line" in mapping
    branch = mapping.get("branch") if has_branch else None
    legacy_branch = mapping.get("line") if has_legacy_branch else None
    if has_branch and (not isinstance(branch, str) or not branch.strip()):
        raise AssertionError(f"{label} has invalid 'branch': {branch!r}")
    if has_legacy_branch and (not isinstance(legacy_branch, str) or not legacy_branch.strip()):
        raise AssertionError(f"{label} has invalid 'line': {legacy_branch!r}")
    if has_branch and has_legacy_branch and branch != legacy_branch:
        raise AssertionError(f"{label} has conflicting 'branch' and 'line'")
    if has_branch:
        assert isinstance(branch, str)
        return branch
    if has_legacy_branch:
        assert isinstance(legacy_branch, str)
        return legacy_branch
    raise AssertionError(f"{label} is missing 'branch' or 'line'")


def test_package_builds_the_pinned_pyo3_extension() -> None:
    pyproject = tomllib.loads(
        (ROOT / "pyproject.toml").read_text(encoding="utf-8")
    )

    assert pyproject["build-system"]["build-backend"] == "build_backend"
    assert pyproject["build-system"]["backend-path"] == ["release"]
    assert pyproject["build-system"]["requires"] == ["maturin==1.13.3"]
    assert pyproject["project"]["scripts"] == {"ait": "ait_python.cli:main"}
    assert pyproject["project"]["dependencies"] == []
    assert (
        pyproject["tool"]["maturin"]["manifest-path"]
        == ".ait-external/ait-core/rust/crates/ait-py/Cargo.toml"
    )
    assert pyproject["tool"]["maturin"]["module-name"] == "ait_py"
    assert pyproject["tool"]["maturin"]["features"] == [
        "pyo3/abi3-py311"
    ]
    assert pyproject["tool"]["maturin"]["python-packages"] == [
        "ait_py",
        "ait_python",
    ]
    assert "config" not in pyproject["tool"]["maturin"]

    cargo_config_path = ROOT / ".cargo" / "config.toml"
    cargo_config_text = cargo_config_path.read_text(encoding="utf-8")
    cargo_config = tomllib.loads(cargo_config_text)
    target_dir = Path(cargo_config["build"]["target-dir"])
    build_dir = Path(cargo_config["build"]["build-dir"])

    if cargo_config_text.startswith("# AIT source policy:"):
        assert target_dir.parts[-2:] == (".ait", "cargo-target")
        assert "cargo-build" in build_dir.parts
        assert "{workspace-path-hash}" in build_dir.parts
    else:
        assert cargo_config_text.startswith(
            "# Managed by ait: workspace-isolated final artifacts and intermediates."
        )
        worktree = json.loads(
            (ROOT / ".ait-worktree.json").read_text(encoding="utf-8")
        )
        worktree_name = worktree["worktree_name"]
        assert target_dir.parts[-3] == "cargo-target"
        assert target_dir.parts[-2] == "task-workspaces"
        assert target_dir.name == worktree_name
        assert any(
            part in {"cargo-build", "cargo-build-ssd"}
            for part in build_dir.parts
        )
        assert build_dir.parts[-2] == "task-workspaces"
        assert build_dir.name == worktree_name != "main-seed"
        assert target_dir != build_dir


def test_package_declares_the_current_apache_identity() -> None:
    pyproject = tomllib.loads(
        (ROOT / "pyproject.toml").read_text(encoding="utf-8")
    )
    project = pyproject["project"]
    expected_version = _version.resolve_version(ROOT / "pyproject.toml")

    assert isinstance(expected_version, str) and expected_version
    assert "version" not in project and project["dynamic"] == ["version"]
    assert ait_python.__version__ == expected_version
    assert project["license"] == "Apache-2.0"
    assert project["license-files"] == ["LICENSE", "NOTICE"]
    assert "Apache License" in (ROOT / "LICENSE").read_text(encoding="utf-8")
    notice = (ROOT / "NOTICE").read_text(encoding="utf-8")
    assert "ait-python" in notice
    assert "native `ait_py` extension" in notice
    assert notice.count(
        "----- BEGIN GENERATED THIRD-PARTY NOTICES -----"
    ) == 1
    assert "/.cargo/registry/" not in notice
    assert "/Users/" not in notice
    assert "/Volumes/" not in notice

    core_lock = tomllib.loads(
        (
            ROOT / ".ait-external" / "ait-core" / "rust" / "Cargo.lock"
        ).read_text(encoding="utf-8")
    )
    notice_lines = notice.splitlines()
    for package in core_lock["package"]:
        if "source" not in package:
            continue
        prefix = f"{package['name']}\t{package['version']}\t"
        assert any(line.startswith(prefix) for line in notice_lines), (
            f"NOTICE is missing {package['name']} {package['version']}"
        )

    generator = (ROOT / "ci" / "generate_notice.sh").read_text(
        encoding="utf-8"
    )
    assert ".ait-external/ait-core/ci/generate_rust_notice.sh" in generator
    assert ".ait-external/ait-core/rust/Cargo.toml" in generator

    installed = metadata("ait-python")
    assert installed["Version"] == expected_version
    assert installed["License-Expression"] == "Apache-2.0"
    assert installed.get_all("License-File") == ["LICENSE", "NOTICE"]


def test_version_resolution_rejects_distribution_drift_and_reads_source_cargo(
    monkeypatch: pytest.MonkeyPatch,
) -> None:
    expected = _version.resolve_version(ROOT / "pyproject.toml")
    assert _version.resolve_version() == expected
    monkeypatch.setattr(_version, "_installed_versions", lambda: [("ait-python", expected + "-injected-drift")])
    assert _version.resolve_version(ROOT / "pyproject.toml") == expected
    with pytest.raises(RuntimeError, match="drift"):
        _version.resolve_version()


def test_materialized_core_matches_the_external_lock() -> None:
    declaration = tomllib.loads(
        (ROOT / "ait-external.toml").read_text(encoding="utf-8")
    )["external"][0]
    lock = tomllib.loads(
        (ROOT / "ait-external.lock").read_text(encoding="utf-8")
    )
    marker = json.loads(
        (
            ROOT
            / ".ait-external"
            / "ait-core"
            / ".ait-external-marker.json"
        ).read_text(encoding="utf-8")
    )
    node = lock["node"][0]

    assert "version" not in declaration
    assert "version" not in node
    assert node["repository_index"] == 0
    assert (
        _resolve_external_pin(declaration, "ait-external.toml")
        == _resolve_external_pin(node, "ait-external.lock")
        == _resolve_external_pin(marker, ".ait-external-marker.json")
    )
    assert (
        _resolve_external_branch(declaration, "ait-external.toml")
        == _resolve_external_branch(node, "ait-external.lock")
        == _resolve_external_branch(marker, ".ait-external-marker.json")
    )
    assert marker["format"] == "ait.external.materialized"
    assert marker["name"] == node["name"] == "ait-core"
    assert marker["repo_name"] == node["repo_name"] == "ait-core"
    assert marker["repository_index"] == node["repository_index"]
    assert marker["materialize_to"] == node["materialize_to"]
    assert (
        ROOT
        / ".ait-external"
        / "ait-core"
        / "rust"
        / "crates"
        / "ait-py"
        / "Cargo.toml"
    ).is_file()


def test_external_pin_helper_rejects_conflicting_dual_keys() -> None:
    with pytest.raises(AssertionError, match="conflicting 'commit' and 'snapshot'"):
        _resolve_external_pin(
            {"commit": "CMT-111111111111", "snapshot": "SNP-222222222222"},
            "fixture",
        )
    with pytest.raises(AssertionError, match="conflicting 'branch' and 'line'"):
        _resolve_external_branch(
            {"branch": "main", "line": "other"},
            "fixture",
        )


def test_patchset_ci_keeps_dependent_build_steps_in_one_workspace() -> None:
    catalog = json.loads(
        (ROOT / "ci" / "patch_ci.json").read_text(encoding="utf-8")
    )
    commands = catalog["suites"][0]["runner"]["commands"]

    assert commands == ["./ci/run.sh patchset"]

    entrypoint = (ROOT / "ci" / "run.sh").read_text(encoding="utf-8")
    assert "patchset | repo | all" in entrypoint
    assert "PIP_NO_CACHE_DIR=1" in entrypoint
    assert "PYTHONPYCACHEPREFIX" in entrypoint
    assert "CARGO_TARGET_DIR" in entrypoint
    assert "python\" -m pytest -p no:cacheprovider" in entrypoint
    assert "python\" -m pip check" in entrypoint


def test_windows_ci_entrypoint_mirrors_the_attempt_owned_contract() -> None:
    entrypoint = (ROOT / "ci" / "run.ps1").read_text(encoding="utf-8")

    assert '@("patchset", "repo", "all")' in entrypoint
    assert "AIT_RUNNER_ATTEMPT_ROOT" in entrypoint
    assert '"ait-python-ci." + [Guid]::NewGuid()' in entrypoint
    assert "PIP_NO_CACHE_DIR" in entrypoint
    assert "PYTHONPYCACHEPREFIX" in entrypoint
    assert "CARGO_TARGET_DIR" in entrypoint
    assert '"Scripts/python.exe"' in entrypoint
    assert '"-m", "pytest", "-p", "no:cacheprovider"' in entrypoint
    assert '"-m", "pip", "check"' in entrypoint
    assert "Remove-Item -LiteralPath $ciRoot -Recurse -Force" in entrypoint
    assert "Invoke-Expression" not in entrypoint
    assert "cmd.exe" not in entrypoint


def test_runtime_source_has_no_process_api_relay() -> None:
    source = "\n".join(
        path.read_text(encoding="utf-8")
        for path in sorted((ROOT / "src").rglob("*.py"))
    )

    assert "subprocess" not in source
    assert "os.exec" not in source
    assert (ROOT / "src" / "ait_python" / "cli.py").is_file()
    assert not (ROOT / "src" / "ait_python" / "bundle.py").exists()


def test_removed_task_publish_operation_is_not_exported() -> None:
    assert hasattr(ait_py, "task_workflow_task_finish")
    # Keep the published SDK alias without exposing an admission bypass.
    assert hasattr(ait_py, "task_workflow_task_land")
    assert not hasattr(ait_py, "task_workflow_task_finish_apply_direct")
    assert not hasattr(ait_py, "task_workflow_task_land_apply_direct")
    assert not hasattr(ait_py, "task_workflow_task_publish")


def test_standalone_agent_api_is_absent_from_installed_package() -> None:
    assert importlib.util.find_spec("ait_python.agent") is None
    for name in ("AgentClient", "AgentCapabilities", "AGENT_CAPABILITIES_CONTRACT"):
        assert not hasattr(ait_python, name)
        assert name not in ait_python.__all__
    for name in ("AGENT_CAPABILITIES_CONTRACT", "CHAT_RETIREMENT_MESSAGE", "SUPPORTED_TRANSPORTS"):
        assert not hasattr(contract, name)
    for name in ("agent_capabilities", "agent_management", "agent_worker_transaction"):
        assert not hasattr(ait_python.NativeRuntime, name)
    for name in (
        "ait_agent_worker_capabilities",
        "ait_agent_management",
        "ait_agent_worker_transaction",
        "ait_agent_web_runtime_execute",
        "ait_agent_env_file_load",
        "ait_agent_telegram_workflow_notification_format",
        "ait_agent_telegram_turn_input_plan",
        "ait_agent_telegram_message_delivery_execute",
        "ait_agent_telegram_workflow_query_plan",
    ):
        assert not hasattr(ait_py, name)


def test_task_quick_is_absent_from_installed_binding() -> None:
    assert callable(ait_py.cli_task_start)
    assert callable(ait_py.task_start_operation)
    for name in ("cli_task_quick", "task_quick_operation", "format_task_quick"):
        assert not hasattr(ait_py, name)
