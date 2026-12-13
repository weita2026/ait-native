#!/usr/bin/env python3
"""Build and smoke-test exact ait-python release wheels without a shell."""

from __future__ import annotations

import base64
import ast
import configparser
import csv
from dataclasses import dataclass
from datetime import datetime, timezone
import hashlib
import io
import importlib.util
import json
import os
from pathlib import Path, PurePosixPath
import platform
import shutil
import subprocess
import sys
import tomllib
import venv
import zipfile


ROOT = Path(__file__).resolve().parents[1]
PYPROJECT_PATH = ROOT / "pyproject.toml"
INTERNAL_AIT_PY_MANIFEST = (
    ".ait-external/ait-core/rust/crates/ait-py/Cargo.toml"
)
PUBLIC_AIT_PY_MANIFEST = "../ait-core/rust/crates/ait-py/Cargo.toml"
WHEEL_DIRECTORY = ROOT / "dist" / "wheels"
ABI3_FEATURE = "pyo3/abi3-py311"
ABI3_PYTHON_TAG = "cp311"
ABI3_ABI_TAG = "abi3"
MATURIN_VERSION = "1.13.3"
ZIGLANG_VERSION = "0.15.2"
WHEEL_NORMALIZATION_CONTRACT = "ait.python.wheel-normalization.v1"
CANONICAL_SBOM_SOURCE_ROOT = (
    "path+file:///ait-release-source/.ait-external/ait-core"
)
SBOM_SOURCE_ROOT_MARKERS = (
    "/.ait-external/ait-core",
    "/ait-core",
)
ZIP_MIN_YEAR = 1980
ZIP_MAX_YEAR = 2107


class ReleaseAdapterError(RuntimeError):
    """A bounded release-contract violation."""


@dataclass(frozen=True, slots=True)
class TargetSpec:
    platform_tag: str
    compatibility: str
    system: str
    machine: str
    macos_deployment_target: str | None = None


@dataclass(frozen=True, slots=True)
class ReleaseIdentity:
    target: TargetSpec
    manifest_path: Path
    manifest_path_argument: str


TARGETS = {
    "aarch64-apple-darwin": TargetSpec(
        "macosx_11_0_arm64", "pypi", "darwin", "aarch64", "11.0"
    ),
    "x86_64-apple-darwin": TargetSpec(
        "macosx_10_12_x86_64", "pypi", "darwin", "x86_64", "10.12"
    ),
    "aarch64-unknown-linux-gnu": TargetSpec(
        "manylinux_2_28_aarch64", "manylinux_2_28", "linux", "aarch64"
    ),
    "x86_64-unknown-linux-gnu": TargetSpec(
        "manylinux_2_28_x86_64", "manylinux_2_28", "linux", "x86_64"
    ),
    "aarch64-pc-windows-msvc": TargetSpec(
        "win_arm64", "pypi", "windows", "aarch64"
    ),
    "x86_64-pc-windows-msvc": TargetSpec(
        "win_amd64", "pypi", "windows", "x86_64"
    ),
}


def expected_wheel_name(target: str, version: str) -> str:
    spec = target_spec(target)
    return (
        f"ait_python-{version}-{ABI3_PYTHON_TAG}-{ABI3_ABI_TAG}-"
        f"{spec.platform_tag}.whl"
    )


def expected_wheel_path(target: str, version: str) -> Path:
    return WHEEL_DIRECTORY / expected_wheel_name(target, version)


def target_spec(target: str) -> TargetSpec:
    try:
        return TARGETS[target]
    except KeyError as error:
        accepted = ", ".join(sorted(TARGETS))
        raise ReleaseAdapterError(
            f"unsupported release target {target!r}; expected one of: {accepted}"
        ) from error


def normalized_host() -> tuple[str, str]:
    system = platform.system().strip().lower()
    machine = platform.machine().strip().lower()
    machine_aliases = {
        "amd64": "x86_64",
        "arm64": "aarch64",
    }
    return system, machine_aliases.get(machine, machine)


def require_native_target(target: str) -> TargetSpec:
    spec = target_spec(target)
    host = normalized_host()
    expected = (spec.system, spec.machine)
    if host != expected:
        raise ReleaseAdapterError(
            f"target {target} requires native host {expected[0]}/{expected[1]}, "
            f"got {host[0]}/{host[1]}"
        )
    return spec


def read_project() -> dict[str, object]:
    return tomllib.loads(PYPROJECT_PATH.read_text(encoding="utf-8"))


def cargo_release_metadata() -> dict[str, str]:
    spec = importlib.util.spec_from_file_location("_ait_release_cargo", ROOT / "src/ait_python/_cargo.py")
    if spec is None or spec.loader is None:
        raise ReleaseAdapterError("Cargo metadata reader is unavailable")
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    try:
        return module.source_metadata(PYPROJECT_PATH)
    except (OSError, RuntimeError, ValueError) as error:
        raise ReleaseAdapterError(str(error)) from error


def release_metadata() -> dict[str, object]:
    """Resolve the adapter template from Cargo rather than a caller's version."""
    version = cargo_release_metadata()["python_version"]
    template = json.loads((ROOT / "ait-release.json").read_text(encoding="utf-8"))
    package = template.get("package")
    if not isinstance(package, dict) or package.get("version") != "$AIT_RELEASE_VERSION":
        raise ReleaseAdapterError("Package version differs from the required Cargo-derived placeholder")
    package["version"] = version
    for artifact in template["components"][0]["artifacts"]:
        expected = "dist/wheels/" + expected_wheel_name(artifact["target"], version)
        if artifact["path"].replace("$AIT_RELEASE_VERSION", version) != expected:
            raise ReleaseAdapterError("Artifact label differs from Cargo-derived wheel identity")
        artifact["path"] = expected
    return template


def resolve_release_version(requested: str) -> str:
    metadata = cargo_release_metadata()
    if requested not in {metadata["cargo_version"], metadata["python_version"]}:
        raise ReleaseAdapterError(f"Release version drift: requested {requested!r}; Cargo requires {metadata['python_version']!r}")
    return metadata["python_version"]


def normalize_commit_id(value: object) -> str | None:
    """Normalize a typed release or dependency reference to its canonical CMT ID."""
    if (
        isinstance(value, str)
        and len(value) == 16
        and value.startswith(("SNP-", "CMT-"))
        and all(character in "0123456789ABCDEF" for character in value[4:])
    ):
        return "CMT-" + value[4:]
    return None


def _canonical_commit_id(value: object) -> str | None:
    if isinstance(value, str) and value.startswith("CMT-"):
        return normalize_commit_id(value)
    return None


def _resolve_commit_field(
    mapping: dict[str, object],
    canonical_key: str,
    legacy_key: str,
    label: str,
) -> tuple[str | None, str]:
    has_canonical = canonical_key in mapping
    has_legacy = legacy_key in mapping
    canonical_val = _canonical_commit_id(mapping.get(canonical_key)) if has_canonical else None
    legacy_val = normalize_commit_id(mapping.get(legacy_key)) if has_legacy else None
    if has_canonical and has_legacy and (
        canonical_val is None or legacy_val is None or canonical_val != legacy_val
    ):
        raise ReleaseAdapterError(
            f"{label} has conflicting {canonical_key!r} and {legacy_key!r}"
        )
    if has_canonical:
        return canonical_val, canonical_key
    return legacy_val, legacy_key


def _resolve_branch_field(mapping: dict[str, object], label: str) -> tuple[str | None, str]:
    has_branch = "branch" in mapping
    has_legacy_branch = "line" in mapping
    branch_val = mapping.get("branch") if has_branch else None
    legacy_branch = mapping.get("line") if has_legacy_branch else None
    if has_branch and (not isinstance(branch_val, str) or not branch_val.strip()):
        raise ReleaseAdapterError(f"{label} has invalid 'branch'")
    if has_legacy_branch and (not isinstance(legacy_branch, str) or not legacy_branch.strip()):
        raise ReleaseAdapterError(f"{label} has invalid 'line'")
    if has_branch and has_legacy_branch and branch_val != legacy_branch:
        raise ReleaseAdapterError(f"{label} has conflicting 'branch' and 'line'")
    if has_branch:
        return branch_val, "branch"
    if has_legacy_branch:
        return legacy_branch, "line"
    return None, "line"


def read_json_object(path: Path, label: str) -> dict[str, object]:
    if not path.is_file() or path.is_symlink():
        raise ReleaseAdapterError(f"{label} must be a real file")
    try:
        value = json.loads(path.read_text(encoding="utf-8"))
    except (OSError, UnicodeDecodeError, json.JSONDecodeError) as error:
        raise ReleaseAdapterError(f"{label} must contain valid UTF-8 JSON") from error
    if not isinstance(value, dict):
        raise ReleaseAdapterError(f"{label} must contain a JSON object")
    return value


def rows_by_repository(mapping: dict[str, object]) -> dict[str, dict[str, object]]:
    subtrees = mapping.get("subtrees")
    if not isinstance(subtrees, list):
        raise ReleaseAdapterError("public source mapping subtrees must be an array")
    rows: dict[str, dict[str, object]] = {}
    for row in subtrees:
        if not isinstance(row, dict) or not isinstance(
            row.get("source_repository"), str
        ):
            raise ReleaseAdapterError("public source mapping subtree is invalid")
        repository = row["source_repository"]
        if repository in rows:
            raise ReleaseAdapterError(
                f"public source mapping repeats repository {repository!r}"
            )
        rows[repository] = row
    return rows


def component_commit_id(
    family: dict[str, object], component_id: str, repository: str
) -> str:
    components = family.get("components")
    if not isinstance(components, list):
        raise ReleaseAdapterError("public family components must be an array")
    matches = [
        row
        for row in components
        if isinstance(row, dict) and row.get("id") == component_id
    ]
    if len(matches) != 1 or matches[0].get("source_repository") != repository:
        raise ReleaseAdapterError(
            f"public family component {component_id!r} has invalid source authority"
        )
    selected, _ = _resolve_commit_field(
        matches[0],
        "source_commit",
        "source_snapshot",
        f"public family component {component_id!r}",
    )
    if selected is None:
        raise ReleaseAdapterError(
            f"public family component {component_id!r} has invalid commit authority"
        )
    return selected


def validate_public_monorepo_authority(
    mapping: dict[str, object], family: dict[str, object]
) -> None:
    coordinator_commit, _ = _resolve_commit_field(
        mapping,
        "coordinator_commit",
        "coordinator_snapshot",
        "public source mapping",
    )
    if (
        mapping.get("schema") != "ait.release.monorepo-source/v1"
        or mapping.get("public_source_identity") != "weita2026/ait-native"
        or mapping.get("public_publish") is not False
        or coordinator_commit is None
        or family.get("schema") != "ait.release.family/v3"
    ):
        raise ReleaseAdapterError("public monorepo source identity is invalid")
    rows = rows_by_repository(mapping)
    if set(rows) != {
        "ait-core",
        "ait-server",
        "ait-runner",
        "ait-python",
        "ait-node",
    }:
        raise ReleaseAdapterError("public source mapping repository set is invalid")
    core_row = rows["ait-core"]
    python_row = rows["ait-python"]
    if (
        core_row.get("path") != "ait-core"
        or core_row.get("license") != "Apache-2.0"
        or core_row.get("components") != ["ait"]
        or core_row.get("transforms") != []
        or python_row.get("path") != "ait-python"
        or python_row.get("license") != "Apache-2.0"
        or python_row.get("components") != ["ait-python"]
        or python_row.get("transforms") != ["python-core-path/v1"]
    ):
        raise ReleaseAdapterError("public Python/core source mapping is invalid")
    components = family.get("components")
    if not isinstance(components, list) or any(
        isinstance(row, dict)
        and row.get("id") in {"ait-agent", "ait-agent-worker"}
        for row in components
    ):
        raise ReleaseAdapterError("public family contains retired chat components")
    core_commit_id, _ = _resolve_commit_field(
        core_row, "source_commit", "source_snapshot", "public core subtree"
    )
    python_commit_id, _ = _resolve_commit_field(
        python_row, "source_commit", "source_snapshot", "public python subtree"
    )
    if core_commit_id is None or python_commit_id is None:
        raise ReleaseAdapterError("public Python/core commit mapping is invalid")
    public_source = family.get("public_source")
    if not isinstance(public_source, dict) or (
        public_source.get("model") != "release-monorepo"
        or public_source.get("identity") != "weita2026/ait-native"
    ):
        raise ReleaseAdapterError("public family source identity is invalid")
    transforms = public_source.get("transforms")
    expected_transform = {
        "id": "python-core-path/v1",
        "source_repository": "ait-python",
        "path": "pyproject.toml",
        "from": INTERNAL_AIT_PY_MANIFEST,
        "to": PUBLIC_AIT_PY_MANIFEST,
    }
    if not isinstance(transforms, list) or [
        row
        for row in transforms
        if isinstance(row, dict) and row.get("id") == "python-core-path/v1"
    ] != [expected_transform]:
        raise ReleaseAdapterError("public Python core-path transform is invalid")
    if (
        component_commit_id(family, "ait", "ait-core") != core_commit_id
        or component_commit_id(family, "ait-python", "ait-python")
        != python_commit_id
    ):
        raise ReleaseAdapterError(
            "public family component commits differ from the source mapping"
        )


def validate_external_materialization(root: Path, manifest_path: Path) -> None:
    lock_path = root / "ait-external.lock"
    marker_path = (
        root / ".ait-external" / "ait-core" / ".ait-external-marker.json"
    )
    lockfile = tomllib.loads(lock_path.read_text(encoding="utf-8"))
    nodes = lockfile.get("node")
    if not isinstance(nodes, list) or len(nodes) != 1:
        raise ReleaseAdapterError("ait-external.lock must contain exactly one node")
    marker = read_json_object(marker_path, "external materialization marker")
    node = nodes[0]
    if not isinstance(node, dict):
        raise ReleaseAdapterError("external lock node must be an object")
    for field in (
        "name",
        "repo_name",
        "repository_index",
        "materialize_to",
    ):
        if marker.get(field) != node.get(field):
            raise ReleaseAdapterError(
                f"external marker field {field!r} does not match ait-external.lock"
            )
    locked_commit, node_commit_key = _resolve_commit_field(
        node, "commit", "snapshot", "ait-external.lock"
    )
    marker_commit, marker_commit_key = _resolve_commit_field(
        marker, "commit", "snapshot", "external materialization marker"
    )
    commit_field = "commit" if "commit" in (node_commit_key, marker_commit_key) else "snapshot"
    if locked_commit is None or marker_commit != locked_commit:
        raise ReleaseAdapterError(
            f"external marker field {commit_field!r} does not match ait-external.lock"
        )
    node_branch, node_branch_key = _resolve_branch_field(node, "ait-external.lock")
    marker_branch, marker_branch_key = _resolve_branch_field(
        marker, "external materialization marker"
    )
    if (node_branch is not None or marker_branch is not None) and node_branch != marker_branch:
        branch_field = "branch" if "branch" in (node_branch_key, marker_branch_key) else "line"
        raise ReleaseAdapterError(
            f"external marker field {branch_field!r} does not match ait-external.lock"
        )
    if not manifest_path.is_file() or manifest_path.is_symlink():
        raise ReleaseAdapterError("locked ait-py Cargo.toml is missing")


def validate_public_monorepo_materialization(
    root: Path, manifest_path: Path
) -> None:
    if root.name != "ait-python":
        raise ReleaseAdapterError("public Python source subtree name is invalid")
    public_root = root.parent
    mapping = read_json_object(
        public_root / "ait-monorepo-source.json", "public source mapping"
    )
    family = read_json_object(
        public_root / "ait-release-family.json", "public family manifest"
    )
    validate_public_monorepo_authority(mapping, family)
    expected_manifest = public_root / "ait-core" / "rust" / "crates" / "ait-py" / "Cargo.toml"
    if not expected_manifest.is_file() or expected_manifest.is_symlink():
        raise ReleaseAdapterError("public monorepo ait-py Cargo.toml is missing")
    try:
        selected = manifest_path.resolve(strict=True)
        expected = expected_manifest.resolve(strict=True)
    except OSError as error:
        raise ReleaseAdapterError(
            "public monorepo ait-py Cargo.toml cannot be resolved"
        ) from error
    if selected != expected:
        raise ReleaseAdapterError(
            "public monorepo manifest path does not select the mapped ait-core"
        )


def validate_core_source_layout(declared_path: object, root: Path) -> Path:
    if declared_path == INTERNAL_AIT_PY_MANIFEST:
        manifest_path = root / INTERNAL_AIT_PY_MANIFEST
        validate_external_materialization(root, manifest_path)
        return manifest_path
    if declared_path == PUBLIC_AIT_PY_MANIFEST:
        manifest_path = root / PUBLIC_AIT_PY_MANIFEST
        validate_public_monorepo_materialization(root, manifest_path)
        return manifest_path
    raise ReleaseAdapterError("tool.maturin.manifest-path is not locked to ait-core")


def validate_release_identity(target: str, version: str) -> ReleaseIdentity:
    spec = require_native_target(target)
    pyproject = read_project()
    build_system = pyproject.get("build-system")
    project = pyproject.get("project")
    maturin = pyproject.get("tool", {}).get("maturin")
    if (
        not isinstance(build_system, dict)
        or not isinstance(project, dict)
        or not isinstance(maturin, dict)
    ):
        raise ReleaseAdapterError(
            "pyproject.toml lacks build-system, project, or tool.maturin authority"
        )
    if build_system.get("requires") != [f"maturin=={MATURIN_VERSION}"]:
        raise ReleaseAdapterError(
            f"build-system.requires must pin maturin=={MATURIN_VERSION}"
        )
    if sys.version_info < (3, 11):
        raise ReleaseAdapterError("release adapter requires Python 3.11 or newer")
    expected_project = {
        "name": "ait-python",
        "license": "Apache-2.0",
        "requires-python": ">=3.11",
    }
    for field, expected in expected_project.items():
        if project.get(field) != expected:
            raise ReleaseAdapterError(
                f"pyproject project.{field} must be {expected!r}, "
                f"got {project.get(field)!r}"
            )
    resolve_release_version(version)
    if build_system.get("build-backend") != "build_backend" or build_system.get("backend-path") != ["release"]:
        raise ReleaseAdapterError("build-system must use the Cargo metadata delegating backend")
    if maturin.get("features") != [ABI3_FEATURE]:
        raise ReleaseAdapterError(
            f"tool.maturin.features must be exactly [{ABI3_FEATURE!r}]"
        )
    declared_manifest = maturin.get("manifest-path")
    manifest_path = validate_core_source_layout(declared_manifest, ROOT)
    return ReleaseIdentity(spec, manifest_path, str(declared_manifest))


def release_environment(spec: TargetSpec) -> dict[str, str]:
    environment = os.environ.copy()
    environment["PYTHONDONTWRITEBYTECODE"] = "1"
    environment["PIP_DISABLE_PIP_VERSION_CHECK"] = "1"
    if uses_zig_manylinux(spec):
        environment.pop("CARGO_ZIGBUILD_ZIG_PATH", None)
        environment["CARGO_ZIGBUILD_PYTHON_PATH"] = sys.executable
    if spec.macos_deployment_target is not None:
        environment["MACOSX_DEPLOYMENT_TARGET"] = spec.macos_deployment_target
    return environment


def require_tool(name: str) -> None:
    if shutil.which(name) is None:
        raise ReleaseAdapterError(f"required release tool {name!r} is unavailable")


def require_maturin() -> None:
    require_tool("maturin")
    completed = subprocess.run(
        ["maturin", "--version"],
        cwd=ROOT,
        check=True,
        capture_output=True,
        text=True,
    )
    actual = completed.stdout.strip()
    expected = f"maturin {MATURIN_VERSION}"
    if actual != expected:
        raise ReleaseAdapterError(
            f"release requires {expected!r}, got {actual!r}"
        )


def uses_zig_manylinux(spec: TargetSpec) -> bool:
    return spec.system == "linux" and spec.compatibility.startswith("manylinux_")


def require_ziglang() -> None:
    completed = subprocess.run(
        [sys.executable, "-m", "ziglang", "version"],
        cwd=ROOT,
        check=True,
        capture_output=True,
        text=True,
    )
    actual = completed.stdout.strip()
    if actual != ZIGLANG_VERSION:
        raise ReleaseAdapterError(
            f"release requires ziglang {ZIGLANG_VERSION!r}, got {actual!r}"
        )


def maturin_build_command(
    identity: ReleaseIdentity, target: str
) -> list[str]:
    command = [
        sys.executable,
        "release/build_backend.py",
        "build",
        "--release",
        "--locked",
        "--target",
        target,
        "--target-dir",
        ".ait/cargo-target",
        "--features",
        ABI3_FEATURE,
        "--out",
        str(WHEEL_DIRECTORY.relative_to(ROOT)),
        "--compatibility",
        identity.target.compatibility,
    ]
    if uses_zig_manylinux(identity.target):
        command.append("--zig")
    command.extend(["--interpreter", sys.executable])
    return command


def run_command(argv: list[str], environment: dict[str, str]) -> None:
    subprocess.run(argv, cwd=ROOT, env=environment, check=True)


def parse_source_date_epoch(value: str | None) -> tuple[int, datetime]:
    if value is None or not value.isascii() or not value.isdigit():
        raise ReleaseAdapterError(
            "SOURCE_DATE_EPOCH must be a non-negative decimal Unix-seconds integer"
        )
    epoch = int(value)
    try:
        timestamp = datetime.fromtimestamp(epoch, timezone.utc)
    except (OSError, OverflowError, ValueError) as error:
        raise ReleaseAdapterError(
            "SOURCE_DATE_EPOCH is outside the supported UTC datetime range"
        ) from error
    if not ZIP_MIN_YEAR <= timestamp.year <= ZIP_MAX_YEAR:
        raise ReleaseAdapterError(
            "SOURCE_DATE_EPOCH must resolve to a ZIP timestamp from "
            f"{ZIP_MIN_YEAR} through {ZIP_MAX_YEAR}"
        )
    return epoch, timestamp


def require_source_date_epoch() -> tuple[int, datetime]:
    return parse_source_date_epoch(os.environ.get("SOURCE_DATE_EPOCH"))


def canonical_sbom_timestamp(timestamp: datetime) -> str:
    return timestamp.strftime("%Y-%m-%dT%H:%M:%S.000000000Z")


def sbom_source_suffix(value: str) -> str | None:
    normalized = value.replace("\\", "/")
    for marker in SBOM_SOURCE_ROOT_MARKERS:
        marker_index = normalized.find(marker)
        if marker_index < 0:
            continue
        suffix_index = marker_index + len(marker)
        if suffix_index == len(normalized) or normalized[suffix_index] == "/":
            return normalized[suffix_index:]
    return None


def canonical_sbom_reference(value: str) -> tuple[str, bool]:
    if not value.startswith("path+file://"):
        return value, False
    suffix = sbom_source_suffix(value)
    if suffix is None:
        return value, False
    return f"{CANONICAL_SBOM_SOURCE_ROOT}{suffix}", True


def normalize_sbom_value(value: object) -> tuple[object, int]:
    if isinstance(value, dict):
        normalized: dict[str, object] = {}
        matched = 0
        for key, child in value.items():
            normalized_child, child_matched = normalize_sbom_value(child)
            normalized[key] = normalized_child
            matched += child_matched
        return normalized, matched
    if isinstance(value, list):
        normalized_items = []
        matched = 0
        for child in value:
            normalized_child, child_matched = normalize_sbom_value(child)
            normalized_items.append(normalized_child)
            matched += child_matched
        return normalized_items, matched
    if isinstance(value, str):
        normalized, matched = canonical_sbom_reference(value)
        return normalized, int(matched)
    return value, 0


def iter_json_strings(value: object):
    if isinstance(value, dict):
        for child in value.values():
            yield from iter_json_strings(child)
    elif isinstance(value, list):
        for child in value:
            yield from iter_json_strings(child)
    elif isinstance(value, str):
        yield value


def validate_canonical_sbom(sbom: object) -> None:
    if not isinstance(sbom, dict):
        raise ReleaseAdapterError("wheel CycloneDX SBOM must be a JSON object")
    metadata = sbom.get("metadata")
    if not isinstance(metadata, dict) or not isinstance(
        metadata.get("timestamp"), str
    ):
        raise ReleaseAdapterError("wheel CycloneDX SBOM lacks metadata.timestamp")
    local_references = 0
    for value in iter_json_strings(sbom):
        if not value.startswith("path+file://"):
            continue
        if sbom_source_suffix(value) is None:
            continue
        local_references += 1
        if not value.startswith(CANONICAL_SBOM_SOURCE_ROOT):
            raise ReleaseAdapterError(
                "wheel CycloneDX SBOM exposes a non-canonical local source URI"
            )
    if local_references == 0:
        raise ReleaseAdapterError(
            "wheel CycloneDX SBOM lacks the expected ait-core path references"
        )


def validate_sbom_cargo_identity(sbom: object, cargo: dict[str, str]) -> None:
    metadata = sbom.get("metadata") if isinstance(sbom, dict) else None
    component = metadata.get("component") if isinstance(metadata, dict) else None
    if (not isinstance(component, dict) or component.get("name") != cargo["package"]
            or component.get("version") != cargo["cargo_version"]):
        raise ReleaseAdapterError("wheel CycloneDX SBOM root differs from the selected ait-py Cargo identity")


def normalize_sbom_bytes(data: bytes, timestamp: datetime) -> bytes:
    try:
        sbom = json.loads(data.decode("utf-8"))
    except (UnicodeDecodeError, json.JSONDecodeError) as error:
        raise ReleaseAdapterError(
            "wheel CycloneDX SBOM must contain valid UTF-8 JSON"
        ) from error
    normalized, matched = normalize_sbom_value(sbom)
    if not isinstance(normalized, dict) or matched == 0:
        raise ReleaseAdapterError(
            "wheel CycloneDX SBOM lacks normalizable ait-core path references"
        )
    metadata = normalized.get("metadata")
    if not isinstance(metadata, dict):
        raise ReleaseAdapterError("wheel CycloneDX SBOM lacks metadata")
    metadata["timestamp"] = canonical_sbom_timestamp(timestamp)
    validate_canonical_sbom(normalized)
    return (
        json.dumps(
            normalized,
            ensure_ascii=False,
            sort_keys=True,
            separators=(",", ":"),
        ).encode("utf-8")
        + b"\n"
    )


def record_digest(data: bytes) -> str:
    encoded = base64.urlsafe_b64encode(hashlib.sha256(data).digest())
    return "sha256=" + encoded.rstrip(b"=").decode("ascii")


def wheel_record_bytes(
    names: list[str], payloads: dict[str, bytes], record_path: str
) -> bytes:
    output = io.StringIO(newline="")
    writer = csv.writer(output, lineterminator="\n")
    for name in names:
        if name == record_path:
            writer.writerow((name, "", ""))
        else:
            data = payloads[name]
            writer.writerow((name, record_digest(data), str(len(data))))
    return output.getvalue().encode("utf-8")


def validate_wheel_record(
    archive: zipfile.ZipFile, names: list[str], record_path: str
) -> None:
    try:
        record_text = archive.read(record_path).decode("utf-8")
    except UnicodeDecodeError as error:
        raise ReleaseAdapterError("wheel RECORD must be UTF-8") from error
    rows: dict[str, tuple[str, str]] = {}
    for row in csv.reader(io.StringIO(record_text, newline="")):
        if len(row) != 3 or not row[0] or row[0] in rows:
            raise ReleaseAdapterError("wheel RECORD contains a malformed row")
        rows[row[0]] = (row[1], row[2])
    if set(rows) != set(names):
        raise ReleaseAdapterError("wheel RECORD inventory does not match ZIP members")
    for name in names:
        digest, size = rows[name]
        if name == record_path:
            if digest or size:
                raise ReleaseAdapterError(
                    "wheel RECORD must leave its own digest and size empty"
                )
            continue
        data = archive.read(name)
        if digest != record_digest(data) or size != str(len(data)):
            raise ReleaseAdapterError(
                f"wheel RECORD digest or size mismatch for {name!r}"
            )


def validated_wheel_payloads(
    wheel: Path, version: str
) -> tuple[list[zipfile.ZipInfo], dict[str, bytes], str, str]:
    if wheel.is_symlink() or not wheel.is_file():
        raise ReleaseAdapterError(f"wheel must be a regular file: {wheel}")
    dist_info = f"ait_python-{version}.dist-info"
    record_path = f"{dist_info}/RECORD"
    sbom_path = f"{dist_info}/sboms/ait-py.cyclonedx.json"
    with zipfile.ZipFile(wheel) as archive:
        if archive.comment:
            raise ReleaseAdapterError("wheel ZIP archive comment is not admitted")
        infos = archive.infolist()
        names = [info.filename for info in infos]
        if len(names) != len(set(names)):
            raise ReleaseAdapterError("wheel contains duplicate member names")
        if record_path not in names or sbom_path not in names:
            raise ReleaseAdapterError(
                "wheel lacks its exact RECORD or CycloneDX SBOM control member"
            )
        for signature_path in (
            f"{record_path}.jws",
            f"{record_path}.p7s",
        ):
            if signature_path in names:
                raise ReleaseAdapterError(
                    "signed wheel RECORD cannot be rewritten during normalization"
                )
        for info in infos:
            member = PurePosixPath(info.filename)
            if member.is_absolute() or ".." in member.parts:
                raise ReleaseAdapterError(f"unsafe wheel member {info.filename!r}")
            member_type = (info.external_attr >> 16) & 0o170000
            if member_type == 0o120000:
                raise ReleaseAdapterError(
                    f"wheel member {info.filename!r} is a symlink"
                )
            if info.flag_bits & 0x1:
                raise ReleaseAdapterError(
                    f"wheel member {info.filename!r} is encrypted"
                )
            if info.compress_type not in {
                zipfile.ZIP_STORED,
                zipfile.ZIP_DEFLATED,
                zipfile.ZIP_BZIP2,
                zipfile.ZIP_LZMA,
            }:
                raise ReleaseAdapterError(
                    f"wheel member {info.filename!r} uses unsupported compression"
                )
        if archive.testzip() is not None:
            raise ReleaseAdapterError("wheel CRC verification failed")
        payloads = {info.filename: archive.read(info) for info in infos}
    return infos, payloads, record_path, sbom_path


def normalized_zip_info(
    source: zipfile.ZipInfo, timestamp: datetime
) -> zipfile.ZipInfo:
    info = zipfile.ZipInfo(
        filename=source.filename,
        date_time=(
            timestamp.year,
            timestamp.month,
            timestamp.day,
            timestamp.hour,
            timestamp.minute,
            timestamp.second,
        ),
    )
    info.compress_type = source.compress_type
    info.create_system = source.create_system
    info.create_version = source.create_version
    info.extract_version = source.extract_version
    info.internal_attr = source.internal_attr
    info.external_attr = source.external_attr
    info.flag_bits = source.flag_bits & 0x800
    info.extra = b""
    info.comment = b""
    return info


def normalize_wheel(wheel: Path, version: str, timestamp: datetime) -> None:
    infos, payloads, record_path, sbom_path = validated_wheel_payloads(
        wheel, version
    )
    names = [info.filename for info in infos]
    payloads[sbom_path] = normalize_sbom_bytes(payloads[sbom_path], timestamp)
    payloads[record_path] = wheel_record_bytes(names, payloads, record_path)
    temporary = wheel.with_name(f".{wheel.name}.normalize.tmp")
    if temporary.exists() or temporary.is_symlink():
        raise ReleaseAdapterError(
            f"wheel normalization temporary path already exists: {temporary}"
        )
    source_mode = wheel.stat().st_mode & 0o777
    try:
        with zipfile.ZipFile(temporary, mode="x", allowZip64=True) as archive:
            for source in infos:
                info = normalized_zip_info(source, timestamp)
                compresslevel = (
                    9
                    if source.compress_type
                    in {zipfile.ZIP_DEFLATED, zipfile.ZIP_BZIP2}
                    else None
                )
                archive.writestr(
                    info,
                    payloads[source.filename],
                    compress_type=source.compress_type,
                    compresslevel=compresslevel,
                )
        os.chmod(temporary, source_mode)
        os.replace(temporary, wheel)
    finally:
        if temporary.exists() or temporary.is_symlink():
            temporary.unlink()


def check_release(target: str, version: str) -> dict[str, object]:
    version = resolve_release_version(version)
    identity = validate_release_identity(target, version)
    spec = identity.target
    require_tool("cargo")
    require_maturin()
    run_command(
        [
            "cargo",
            "check",
            "--manifest-path",
            identity.manifest_path_argument,
            "--locked",
            "--release",
            "--target",
            target,
            "--target-dir",
            ".ait/cargo-target",
            "--features",
            ABI3_FEATURE,
            "--lib",
        ],
        release_environment(spec),
    )
    return {
        "action": "check",
        "abi": f"{ABI3_PYTHON_TAG}-{ABI3_ABI_TAG}",
        "status": "pass",
        "target": target,
        "version": version,
    }


def build_release(target: str, version: str) -> dict[str, object]:
    version = resolve_release_version(version)
    identity = validate_release_identity(target, version)
    spec = identity.target
    source_date_epoch, release_timestamp = require_source_date_epoch()
    require_maturin()
    if uses_zig_manylinux(spec):
        require_ziglang()
    WHEEL_DIRECTORY.mkdir(parents=True, exist_ok=True)
    existing_wheels = sorted(WHEEL_DIRECTORY.glob("*.whl"))
    if existing_wheels:
        raise ReleaseAdapterError(
            "wheel output directory must start empty: "
            + ", ".join(path.name for path in existing_wheels)
        )
    environment = release_environment(spec)
    environment["SOURCE_DATE_EPOCH"] = str(source_date_epoch)
    run_command(maturin_build_command(identity, target), environment)
    wheel = expected_wheel_path(target, version)
    produced = sorted(WHEEL_DIRECTORY.glob("*.whl"))
    if produced != [wheel]:
        raise ReleaseAdapterError(
            f"Maturin produced {[path.name for path in produced]!r}; "
            f"expected only {wheel.name!r}"
        )
    normalize_wheel(wheel, version, release_timestamp)
    verify_wheel(wheel, target, version)
    return {
        "action": "build",
        "normalization_contract": WHEEL_NORMALIZATION_CONTRACT,
        "sha256": sha256_file(wheel),
        "size_bytes": wheel.stat().st_size,
        "source_date_epoch": source_date_epoch,
        "status": "pass",
        "target": target,
        "version": version,
        "wheel": str(wheel.relative_to(ROOT)),
        "ziglang_version": ZIGLANG_VERSION if uses_zig_manylinux(spec) else None,
    }


def validate_python_frontend(payload: bytes, label: str) -> None:
    try:
        tree = ast.parse(payload.decode("utf-8-sig"))
    except (UnicodeDecodeError, SyntaxError) as error:
        raise ReleaseAdapterError(f"invalid Python frontend {label!r}") from error
    imports: dict[str, str] = {}
    for node in ast.walk(tree):
        if isinstance(node, ast.Import):
            for alias in node.names:
                imports[alias.asname or alias.name.split(".")[0]] = alias.name
        elif isinstance(node, ast.ImportFrom):
            for alias in node.names:
                imports[alias.asname or alias.name] = f"{node.module}.{alias.name}"

    def qualified(node: ast.AST) -> str:
        if isinstance(node, ast.Name):
            return imports.get(node.id, node.id)
        if isinstance(node, ast.Attribute):
            return qualified(node.value) + "." + node.attr
        return ""

    def native_relay_name(name: str) -> bool:
        leaf = name.rsplit(".", 1)[-1].replace("_", "").lower()
        return leaf.endswith(("runcli", "entrywithargs"))
    process_modules = {"subprocess", "multiprocessing", "pty"}
    for target in imports.values():
        if target.split(".")[0] in process_modules:
            raise ReleaseAdapterError(f"Python frontend imports a process relay in {label!r}")
    for node in ast.walk(tree):
        if not isinstance(node, ast.Call):
            continue
        target = qualified(node.func)
        leaf = target.rsplit(".", 1)[-1]
        process = (target in {"os.system", "os.popen", "os.fork"}
                   or target.startswith(("os.exec", "os.spawn", "asyncio.create_subprocess")))
        native_relay = native_relay_name(target)
        if leaf in {"call", "resolve_callable", "__import__", "import_module"} and node.args:
            value = node.args[0]
            if isinstance(value, ast.Constant) and isinstance(value.value, str):
                native_relay |= native_relay_name(value.value) or value.value.split(".")[0] in process_modules
        if process or native_relay:
            raise ReleaseAdapterError(f"Python frontend contains a CLI/process relay in {label!r}")


def _python_cli_script(payload: bytes) -> bool:
    """Recognize a text Python console script; installers create PE launchers."""
    try:
        tree = ast.parse(payload.decode("utf-8-sig"))
    except (UnicodeDecodeError, SyntaxError):
        return False
    names: dict[str, str] = {}
    for node in ast.walk(tree):
        if isinstance(node, ast.Import):
            for alias in node.names:
                if alias.name not in {"sys", "re"}:
                    return False
                names[alias.asname or alias.name] = alias.name
        elif isinstance(node, ast.ImportFrom):
            if node.level or node.module != "ait_python.cli":
                return False
            for alias in node.names:
                if alias.name != "main":
                    return False
                names[alias.asname or alias.name] = "ait_python.cli.main"
    invoked = False
    for node in ast.walk(tree):
        if not isinstance(node, ast.Call):
            continue
        if isinstance(node.func, ast.Name):
            function = names.get(node.func.id)
        elif isinstance(node.func, ast.Attribute) and isinstance(node.func.value, ast.Name):
            function = names.get(node.func.value.id, "") + "." + node.func.attr
        else:
            return False
        if function not in {"ait_python.cli.main", "sys.exit", "re.sub"}:
            return False
        invoked |= function == "ait_python.cli.main"
    return invoked


MACHO_IMAGES = {
    b"\xce\xfa\xed\xfe": ("little", False), b"\xcf\xfa\xed\xfe": ("little", True),
    b"\xfe\xed\xfa\xce": ("big", False), b"\xfe\xed\xfa\xcf": ("big", True),
}
FAT_MACHO_IMAGES = {b"\xca\xfe\xba\xbe", b"\xbe\xba\xfe\xca", b"\xca\xfe\xba\xbf", b"\xbf\xba\xfe\xca"}


class _ImageReader:
    """Read bounded image structures without loading foreign native code."""

    def __init__(self, payload: bytes, order: str = "little") -> None:
        self.payload, self.order = payload, order

    def span(self, start: int, size: int) -> bytes:
        if start < 0 or size < 0 or start + size > len(self.payload):
            raise ReleaseAdapterError("invalid native shared image bounds")
        return self.payload[start:start + size]

    def integer(self, start: int, size: int) -> int:
        return int.from_bytes(self.span(start, size), self.order)

    def table(self, start: int, count: int, stride: int, minimum: int) -> range:
        if not count:
            return range(0)
        if stride < minimum:
            raise ReleaseAdapterError("invalid native shared image table")
        self.span(start, count * stride)
        return range(start, start + count * stride, stride)

    def string(self, start: int, size: int) -> bytes:
        data = self.span(start, size)
        end = data.find(b"\0")
        if end < 0:
            raise ReleaseAdapterError("unterminated native export name")
        return data[:end]

    def uleb(self, start: int, end: int) -> tuple[int, int]:
        value = 0
        for shift in range(0, 70, 7):
            if start >= end:
                break
            byte = self.integer(start, 1)
            start += 1
            if shift == 63 and byte > 1:
                break
            value |= (byte & 0x7f) << shift
            if not byte & 0x80:
                return value, start
        raise ReleaseAdapterError("invalid native export-trie integer")


def _elf_initializer(payload: bytes) -> bool:
    if len(payload) < 16 or payload[4] not in (1, 2) or payload[5] not in (1, 2):
        raise ReleaseAdapterError("invalid native ELF shared image")
    wide = payload[4] == 2
    image = _ImageReader(payload, "little" if payload[5] == 1 else "big")
    image.span(0, 64 if wide else 52)
    if image.integer(16, 2) != 3 or image.integer(24, 8 if wide else 4):
        raise ReleaseAdapterError("expected a native shared extension, not an executable")
    program = image.integer(32 if wide else 28, 8 if wide else 4)
    for entry in image.table(program, image.integer(56 if wide else 44, 2), image.integer(54 if wide else 42, 2), 56 if wide else 32):
        if image.integer(entry, 4) == 3:
            raise ReleaseAdapterError("ELF interpreter identifies an executable")
    sections = image.integer(40 if wide else 32, 8 if wide else 4)
    count = image.integer(60 if wide else 48, 2)
    if not count and sections:
        count = image.integer(sections + (32 if wide else 20), 8 if wide else 4)
    rows = list(image.table(sections, count, image.integer(58 if wide else 46, 2), 64 if wide else 40))
    for section in rows:
        if image.integer(section + 4, 4) != 11:  # SHT_DYNSYM
            continue
        link = image.integer(section + (40 if wide else 24), 4)
        if link >= len(rows):
            raise ReleaseAdapterError("invalid ELF export string-table link")
        strings = rows[link]
        if image.integer(strings + 4, 4) != 3:
            raise ReleaseAdapterError("invalid ELF export string-table section")
        string_start = image.integer(strings + (24 if wide else 16), 8 if wide else 4)
        string_size = image.integer(strings + (32 if wide else 20), 8 if wide else 4)
        image.span(string_start, string_size)
        start = image.integer(section + (24 if wide else 16), 8 if wide else 4)
        size = image.integer(section + (32 if wide else 20), 8 if wide else 4)
        stride = image.integer(section + (56 if wide else 36), 8 if wide else 4)
        if not stride or size % stride:
            raise ReleaseAdapterError("invalid ELF dynamic symbol table")
        for symbol in image.table(start, size // stride, stride, 24 if wide else 16):
            name = image.integer(symbol, 4)
            info = image.integer(symbol + (4 if wide else 12), 1)
            visibility = image.integer(symbol + (5 if wide else 13), 1) & 3
            defined = image.integer(symbol + (6 if wide else 14), 2) != 0
            if defined and info >> 4 in (1, 2) and visibility in (0, 3):
                if name >= string_size:
                    raise ReleaseAdapterError("invalid ELF export name offset")
                if image.string(string_start + name, string_size - name) == b"PyInit_ait_py":
                    return True
    return False


def _macho_trie_initializer(payload: bytes) -> bool:
    image = _ImageReader(payload)
    wanted = b"_PyInit_ait_py"
    pending, seen = [(0, b"")], set()
    while pending:
        node, prefix = pending.pop()
        if node in seen:
            raise ReleaseAdapterError("cyclic native export trie")
        seen.add(node)
        size, cursor = image.uleb(node, len(payload))
        terminal_end = cursor + size
        image.span(cursor, size)
        if prefix == wanted and size:
            flags, data = image.uleb(cursor, terminal_end)
            _, data = image.uleb(data, terminal_end)
            if flags & 8:
                image.string(data, terminal_end - data)
            return True
        count = image.integer(terminal_end, 1)
        cursor = terminal_end + 1
        for _ in range(count):
            edge = image.string(cursor, len(payload) - cursor)
            cursor += len(edge) + 1
            child, cursor = image.uleb(cursor, len(payload))
            if not edge:
                raise ReleaseAdapterError("empty native export-trie edge")
            if wanted.startswith(prefix + edge):
                pending.append((child, prefix + edge))
    return False


def _macho_initializer(payload: bytes) -> bool:
    order, wide = MACHO_IMAGES[payload[:4]]
    image = _ImageReader(payload, order)
    header = 32 if wide else 28
    image.span(0, header)
    if image.integer(12, 4) not in (6, 8):
        raise ReleaseAdapterError("expected a native shared extension, not an executable")
    commands_end = header + image.integer(20, 4)
    image.span(header, commands_end - header)
    cursor, symbols, tries = header, [], []
    for _ in image.table(header, image.integer(16, 4), 8, 8):
        command, size = image.integer(cursor, 4), image.integer(cursor + 4, 4)
        if size < 8 or cursor + size > commands_end:
            raise ReleaseAdapterError("invalid Mach-O load command")
        if command == 2:
            if size < 24:
                raise ReleaseAdapterError("invalid Mach-O symbol command")
            symbols.append(tuple(image.integer(cursor + field, 4) for field in (8, 12, 16, 20)))
        elif command in (0x22, 0x80000022):
            if size < 48:
                raise ReleaseAdapterError("invalid Mach-O dyld command")
            tries.append((image.integer(cursor + 40, 4), image.integer(cursor + 44, 4)))
        elif command == 0x80000033:
            if size < 16:
                raise ReleaseAdapterError("invalid Mach-O export command")
            tries.append((image.integer(cursor + 8, 4), image.integer(cursor + 12, 4)))
        cursor += size
    nonempty_tries = [(start, size) for start, size in tries if size]
    if nonempty_tries:
        return any(_macho_trie_initializer(image.span(start, size)) for start, size in nonempty_tries)
    for start, count, strings, string_size in symbols:
        image.span(strings, string_size)
        for symbol in image.table(start, count, 16 if wide else 12, 16 if wide else 12):
            kind = image.integer(symbol + 4, 1)
            if kind & 0xe0 or not kind & 1 or kind & 0x10 or kind & 0x0e not in (2, 14):
                continue
            name = image.integer(symbol, 4)
            if name >= string_size:
                raise ReleaseAdapterError("invalid Mach-O export name offset")
            if image.string(strings + name, string_size - name) == b"_PyInit_ait_py":
                return True
    return False


def _pe_initializer(payload: bytes) -> bool:
    image = _ImageReader(payload)
    start = image.integer(60, 4)
    if image.span(start, 4) != b"PE\0\0" or not image.integer(start + 22, 2) & 0x2000:
        raise ReleaseAdapterError("expected a native shared extension, not an executable")
    optional = start + 24
    optional_size = image.integer(start + 20, 2)
    image.span(optional, optional_size)
    magic = image.integer(optional, 2)
    if magic not in (0x10b, 0x20b):
        raise ReleaseAdapterError("invalid PE optional header")
    directory = 112 if magic == 0x20b else 96
    if optional_size < directory + 8 or not image.integer(optional + directory - 4, 4):
        return False
    export_rva, export_size = image.integer(optional + directory, 4), image.integer(optional + directory + 4, 4)
    if not export_rva or not export_size:
        return False
    sections = list(image.table(optional + optional_size, image.integer(start + 6, 2), 40, 40))

    def location(rva: int, size: int) -> tuple[int, int]:
        headers = image.integer(optional + 60, 4)
        if rva < headers and rva + size <= headers:
            image.span(rva, size)
            return rva, headers - rva
        for section in sections:
            base, raw_size, raw = (image.integer(section + field, 4) for field in (12, 16, 20))
            delta = rva - base
            if delta >= 0 and delta + size <= raw_size:
                image.span(raw + delta, size)
                return raw + delta, raw_size - delta
        raise ReleaseAdapterError("invalid PE export address")

    exports, _ = location(export_rva, 40)
    functions = image.integer(exports + 20, 4)
    count = image.integer(exports + 24, 4)
    addresses, _ = location(image.integer(exports + 28, 4), functions * 4)
    names, _ = location(image.integer(exports + 32, 4), count * 4)
    ordinals, _ = location(image.integer(exports + 36, 4), count * 2)
    for index in range(count):
        name, maximum = location(image.integer(names + index * 4, 4), 1)
        if image.string(name, maximum) != b"PyInit_ait_py":
            continue
        ordinal = image.integer(ordinals + index * 2, 2)
        if ordinal >= functions:
            raise ReleaseAdapterError("invalid PE export ordinal")
        return image.integer(addresses + ordinal * 4, 4) != 0
    return False


def validate_python_extension_image(payload: bytes) -> None:
    if payload.startswith(b"\x7fELF"):
        found = _elf_initializer(payload)
    elif payload[:4] in MACHO_IMAGES:
        found = _macho_initializer(payload)
    elif payload.startswith(b"MZ"):
        found = _pe_initializer(payload)
    else:
        raise ReleaseAdapterError("invalid native shared extension image")
    if not found:
        raise ReleaseAdapterError("native shared extension does not export PyInit_ait_py")


def _native_image(payload: bytes) -> bool:
    return payload.startswith((b"\x7fELF", b"MZ")) or payload[:4] in MACHO_IMAGES or payload[:4] in FAT_MACHO_IMAGES


def _binding_extension(path: PurePosixPath) -> bool:
    return len(path.parts) == 2 and path.parts[0] == "ait_py" and path.name.startswith("ait_py.") and path.suffix in {".so", ".pyd"}


def validate_language_cli_payload(archive: zipfile.ZipFile, dist_info: str) -> None:
    entry_path = f"{dist_info}/entry_points.txt"
    try:
        entries = configparser.ConfigParser(interpolation=None)
        entries.read_string(archive.read(entry_path).decode("utf-8"))
    except (KeyError, UnicodeDecodeError, configparser.Error) as error:
        raise ReleaseAdapterError("wheel lacks valid Python console entrypoint metadata") from error
    if (not entries.has_section("console_scripts")
            or dict(entries.items("console_scripts")) != {"ait": "ait_python.cli:main"}
            or entries.has_section("gui_scripts")):
        raise ReleaseAdapterError("wheel must expose only the ait Python console command")
    if "ait_python/cli.py" not in archive.namelist():
        raise ReleaseAdapterError("wheel lacks its Python CLI frontend")
    found_extension = False
    for info in archive.infolist():
        path = PurePosixPath(info.filename)
        payload = archive.read(info)
        extension = _binding_extension(path)
        if extension:
            validate_python_extension_image(payload)
            found_extension = True
        if _native_image(payload) and not extension:
            raise ReleaseAdapterError(f"wheel contains a standalone executable or relay: {info.filename!r}")
        if path.parts[0] in {"ait_python", "ait_py"} and path.suffix == ".py":
            validate_python_frontend(payload, info.filename)
        script = any(part.endswith(".data") and path.parts[index + 1:index + 2] == ("scripts",)
                     for index, part in enumerate(path.parts))
        command = path.name.lower() in {"ait", "ait.exe", "ait-server", "ait-server.exe",
                                       "ait-runner", "ait-runner.exe"}
        if script or command:
            if path.name.lower() not in {"ait", "ait-script.py", "ait-script.pyw"} or not _python_cli_script(payload):
                raise ReleaseAdapterError(f"wheel contains a standalone executable or relay: {info.filename!r}")
    if not found_extension:
        raise ReleaseAdapterError("wheel lacks a valid native ait_py extension")


def verify_wheel(wheel: Path, target: str, version: str, *, distribution: str = "ait-python") -> None:
    if distribution not in {"ait-python", "ait-native"}:
        raise ReleaseAdapterError("wheel distribution must be ait-python or ait-native")
    spec = target_spec(target)
    expected = expected_wheel_name(target, version).replace("ait_python-", distribution.replace("-", "_") + "-", 1)
    if wheel.name != expected or not wheel.is_file():
        raise ReleaseAdapterError(f"expected wheel is missing: {wheel}")
    dist_info = f"{distribution.replace('-', '_')}-{version}.dist-info"
    legal_prefix = "ait-python/" if distribution == "ait-native" else ""
    record_path = f"{dist_info}/RECORD"
    sbom_path = f"{dist_info}/sboms/ait-py.cyclonedx.json"
    with zipfile.ZipFile(wheel) as archive:
        infos = archive.infolist()
        names = [info.filename for info in infos]
        if len(names) != len(set(names)):
            raise ReleaseAdapterError("wheel contains duplicate member names")
        for info in infos:
            member = PurePosixPath(info.filename)
            if member.is_absolute() or ".." in member.parts:
                raise ReleaseAdapterError(f"unsafe wheel member {info.filename!r}")
            member_type = (info.external_attr >> 16) & 0o170000
            if member_type == 0o120000:
                raise ReleaseAdapterError(f"wheel member {info.filename!r} is a symlink")
        if archive.testzip() is not None:
            raise ReleaseAdapterError("wheel CRC verification failed")
        if archive.comment or any(info.extra or info.comment for info in infos):
            raise ReleaseAdapterError(
                "normalized wheel must not contain ZIP comments or extra fields"
            )
        if len({info.date_time for info in infos}) != 1:
            raise ReleaseAdapterError(
                "normalized wheel members do not share one release timestamp"
            )
        if any(
            "__pycache__" in name or name.endswith((".pyc", ".pyo"))
            for name in names
        ):
            raise ReleaseAdapterError("wheel contains interpreter-specific bytecode")
        required_members = {
            "ait_py/__init__.py",
            f"{dist_info}/METADATA",
            f"{dist_info}/WHEEL",
            f"{dist_info}/licenses/{legal_prefix}LICENSE",
            f"{dist_info}/licenses/{legal_prefix}NOTICE",
            record_path,
            sbom_path,
        }
        missing = sorted(required_members.difference(names))
        if missing:
            raise ReleaseAdapterError(f"wheel lacks required members: {missing}")
        for legal_name in ("LICENSE", "NOTICE"):
            member = f"{dist_info}/licenses/{legal_prefix}{legal_name}"
            if archive.read(member) != (ROOT / legal_name).read_bytes():
                raise ReleaseAdapterError(
                    f"wheel {legal_name} differs from the repository authority"
                )
        extension_suffix = ".pyd" if spec.system == "windows" else ".so"
        if not any(
            _binding_extension(PurePosixPath(name)) and name.endswith(extension_suffix)
            for name in names
        ):
            raise ReleaseAdapterError("wheel lacks the native ait_py extension")
        metadata = archive.read(f"{dist_info}/METADATA").decode("utf-8")
        wheel_metadata = archive.read(f"{dist_info}/WHEEL").decode("utf-8")
        validate_wheel_record(archive, names, record_path)
        try:
            sbom = json.loads(archive.read(sbom_path).decode("utf-8"))
        except (UnicodeDecodeError, json.JSONDecodeError) as error:
            raise ReleaseAdapterError(
                "wheel CycloneDX SBOM must contain valid UTF-8 JSON"
            ) from error
        validate_canonical_sbom(sbom)
        validate_sbom_cargo_identity(sbom, cargo_release_metadata())
        validate_language_cli_payload(archive, dist_info)
    required_metadata = (
        f"Name: {distribution}",
        f"Version: {version}",
        "License-Expression: Apache-2.0",
        f"License-File: {legal_prefix}LICENSE",
        f"License-File: {legal_prefix}NOTICE",
        "Requires-Python: >=3.11",
    )
    for row in required_metadata:
        if row not in metadata.splitlines():
            raise ReleaseAdapterError(f"wheel METADATA lacks exact row {row!r}")
    expected_tag = f"Tag: {ABI3_PYTHON_TAG}-{ABI3_ABI_TAG}-{spec.platform_tag}"
    if expected_tag not in wheel_metadata.splitlines():
        raise ReleaseAdapterError(f"wheel metadata lacks exact tag {expected_tag!r}")


def installed_smoke_code(version: str, *, distribution: str = "ait-python") -> str:
    return f"""
if not __debug__:
    raise RuntimeError('Python wheel smoke requires assertions; unset PYTHONOPTIMIZE and omit -O')
from importlib.metadata import distribution, version
from pathlib import Path
import sys
import ait_py.ait_py as native
import ait_python
from ait_python._cli_control import metadata as cli_metadata
from ait_python._cargo import python_version
from ait_python._version import resolve_cargo_version

assert version({distribution!r}) == {version!r}
assert ait_python.__version__ == {version!r}
assert Path(native.__file__).is_relative_to(Path(sys.prefix))
assert Path(ait_python.__file__).is_relative_to(Path(sys.prefix))
assert {{entry.name: entry.value for entry in distribution({distribution!r}).entry_points
        if entry.group == 'console_scripts'}} == {{'ait': 'ait_python.cli:main'}}
runtime = ait_python.NativeRuntime()
info = runtime.binding_info()
assert python_version(info['version']) == {version!r}, 'Installed Core version does not match the release'
assert resolve_cargo_version() == info['version'], 'Packaged Cargo metadata does not match installed Core'
assert info['runtime_authority'] == 'rust'
assert info['supported_surfaces'] == ['ait-core']
assert info['process_transport_allowed'] is False
assert cli_metadata() == runtime.call('cli_command_inventory'), 'Packaged CLI metadata does not match installed Core inventory'
assert runtime.call('transport_envelope_ir_version')
assert isinstance(runtime.call('runtime_binding_state_default_payload'), dict)
assert isinstance(runtime.call('worker_manifest_default_config'), dict)
"""


def smoke_release(target: str, version: str) -> dict[str, object]:
    version = resolve_release_version(version)
    identity = validate_release_identity(target, version)
    spec = identity.target
    wheel = expected_wheel_path(target, version)
    verify_wheel(wheel, target, version)
    smoke_root = ROOT / ".ait" / "release-smoke" / target
    if smoke_root.exists():
        raise ReleaseAdapterError(f"smoke environment already exists: {smoke_root}")
    venv.EnvBuilder(with_pip=True).create(smoke_root)
    python = smoke_root / (
        "Scripts/python.exe" if spec.system == "windows" else "bin/python"
    )
    environment = release_environment(spec)
    environment.pop("PYTHONPATH", None)
    environment["PYTHONNOUSERSITE"] = "1"
    run_command(
        [
            str(python),
            "-m",
            "pip",
            "install",
            "--no-cache-dir",
            "--no-index",
            "--no-deps",
            str(wheel),
        ],
        environment,
    )
    smoke_code = installed_smoke_code(version)
    run_command([str(python), "-c", smoke_code], environment)
    console = smoke_root / ("Scripts/ait.exe" if spec.system == "windows" else "bin/ait")
    cli_environment = environment.copy()
    cli_environment["PATH"] = str(console.parent)
    run_command([str(console), "--version"], cli_environment)
    run_command([str(console), "doctor", "plan-authority"], cli_environment)
    run_command([str(python), "-m", "pip", "check"], environment)
    return {
        "action": "smoke",
        "installed_version": version,
        "status": "pass",
        "target": target,
        "wheel": str(wheel.relative_to(ROOT)),
    }


def sha256_file(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as handle:
        for chunk in iter(lambda: handle.read(1024 * 1024), b""):
            digest.update(chunk)
    return digest.hexdigest()


def main(argv: list[str]) -> int:
    if argv[1:] == ["metadata"]:
        try:
            print(json.dumps(release_metadata(), sort_keys=True, separators=(",", ":")))
        except (OSError, ValueError, ReleaseAdapterError) as error:
            print(str(error), file=sys.stderr)
            return 1
        return 0
    if len(argv) != 4 or argv[1] not in {"check", "build", "smoke"}:
        print(
            "usage: release_adapter.py {check|build|smoke} <target> <version>",
            file=sys.stderr,
        )
        return 64
    action, target, version = argv[1:]
    actions = {
        "check": check_release,
        "build": build_release,
        "smoke": smoke_release,
    }
    try:
        result = actions[action](target, version)
    except (
        OSError,
        ReleaseAdapterError,
        subprocess.CalledProcessError,
        zipfile.BadZipFile,
    ) as error:
        print(f"ait-python release adapter failed: {error}", file=sys.stderr)
        return 1
    print(json.dumps(result, sort_keys=True, separators=(",", ":")))
    return 0


if __name__ == "__main__":
    raise SystemExit(main(sys.argv))
