from __future__ import annotations

import importlib.util
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import time
from types import ModuleType, SimpleNamespace

from packaging.version import Version
import pytest

ROOT = Path(__file__).parents[1]


def load(name, path):
    spec = importlib.util.spec_from_file_location(name, path)
    module = importlib.util.module_from_spec(spec)
    sys.modules[name] = module
    spec.loader.exec_module(module)
    return module


cargo = load("cargo_fixture_reader", ROOT / "src/ait_python/_cargo.py")
backend = load("cargo_fixture_backend", ROOT / "release/build_backend.py")


@pytest.mark.parametrize("raw", [
    "2.3.4", "2.3.4-alpha.1", "2.3.4-beta.2", "2.3.4-rc.3", "2.3.4-dev.4",
    "2.3.4-post.5", "2.3.4-6", "2.3.4-preview", "2.3.4+BUILD.001",
    "2.3.4-alpha.1.post.2.dev.3+Build-004",
])
def test_cargo_normalization_matches_pep440(raw):
    assert cargo.python_version(raw) == str(Version(raw))


@pytest.mark.parametrize("raw", ["2.3", "02.3.4", "2.3.4-beta.01", "2.3.4-experiment", "2.3.4+bad_label", "bad"])
def test_unrepresentable_or_invalid_cargo_versions_fail(raw):
    with pytest.raises(RuntimeError, match="PEP 440"):
        cargo.python_version(raw)


@pytest.fixture
def project(tmp_path):
    manifest = tmp_path / "core/crates/ait-py/Cargo.toml"
    manifest.parent.mkdir(parents=True)
    manifest.write_text('[package]\nname="ait-py"\nversion.workspace=true\n')
    (manifest.parent / "src").mkdir()
    (manifest.parent / "src/lib.rs").write_text("")
    (tmp_path / "core/Cargo.toml").write_text('[workspace]\nmembers=["crates/ait-py"]\n[workspace.package]\nversion="2.3.4-rc.2"\n')
    (tmp_path / "core/Cargo.lock").write_text('version = 4\n[[package]]\nname="ait-py"\nversion="2.3.4-rc.2"\n')
    (tmp_path / "pyproject.toml").write_text('[project]\nname="ait-python"\ndynamic=["version"]\n[tool.maturin]\nmanifest-path="core/crates/ait-py/Cargo.toml"\n')
    package = tmp_path / "src/ait_python"
    package.mkdir(parents=True)
    shutil.copy2(ROOT / "src/ait_python/_cargo.py", package)
    shutil.copytree(ROOT / "src/ait_python/resources", package / "resources")
    return tmp_path


def test_source_reads_selected_cargo_and_rejects_manual_authority(project):
    path = project / "pyproject.toml"
    result = cargo.source_metadata(path)
    assert result["cargo_version"] == "2.3.4-rc.2"
    assert result["python_version"] == "2.3.4rc2"
    path.write_text(path.read_text().replace('dynamic=["version"]', 'version="99.0.0"'))
    with pytest.raises(RuntimeError, match="dynamic"):
        cargo.source_metadata(path)


def test_direct_package_and_explicit_workspace_versions(project):
    manifest = project / "core/crates/ait-py/Cargo.toml"
    manifest.write_text('[package]\nname="ait-py"\nversion="4.5.6+Build.1"\n')
    assert cargo.source_metadata(project / "pyproject.toml")["python_version"] == "4.5.6+build.1"
    manifest.write_text('[package]\nname="ait-py"\nworkspace="../.."\nversion.workspace=true\n')
    assert cargo.source_metadata(project / "pyproject.toml")["python_version"] == "2.3.4rc2"


def stub_cargo(monkeypatch, project, version="2.3.4-rc.2"):
    def run(argv, **kwargs):
        assert argv[:2] == ["cargo", "metadata"] and "--locked" in argv
        assert Path(kwargs["cwd"]) == project
        return SimpleNamespace(stdout=json.dumps({"packages": [{"name": "ait-py", "version": version,
            "manifest_path": str(project / "core/crates/ait-py/Cargo.toml")}]}))
    monkeypatch.setattr(backend.subprocess, "run", run)


def test_backend_stages_and_cleans_independent_resource(project, monkeypatch):
    stub_cargo(monkeypatch, project)
    resource = project / "src/ait_python/_cargo_metadata.json"
    localized = project / "src/ait_python/resources/release_metadata.json"
    before = localized.read_bytes()
    with pytest.raises(ValueError, match="failed build"):
        with backend.staged_metadata(project) as expected:
            assert json.loads(resource.read_text()) == expected
            raise ValueError("failed build")
    assert not resource.exists()
    assert localized.read_bytes() == before


@pytest.mark.parametrize("preexisting", [False, True])
@pytest.mark.parametrize("first_exits_first", [False, True])
def test_overlapping_stages_keep_resource_until_last_exit(project, monkeypatch, preexisting, first_exits_first):
    stub_cargo(monkeypatch, project)
    resource = project / "src/ait_python/_cargo_metadata.json"
    expected = cargo.source_metadata(project / "pyproject.toml")
    original = json.dumps(expected, indent=2).encode() if preexisting else None
    if original is not None:
        resource.write_bytes(original)
    first, second = backend.staged_metadata(project), backend.staged_metadata(project)
    with first:
        assert json.loads(resource.read_bytes()) == expected
        second.__enter__()
        if not first_exits_first:
            second.__exit__(None, None, None)
        assert json.loads(resource.read_bytes()) == expected
    if first_exits_first:
        try:
            assert json.loads(resource.read_bytes()) == expected
        finally:
            second.__exit__(None, None, None)
    assert (resource.read_bytes() if resource.exists() else None) == original


@pytest.mark.parametrize("preexisting", [False, True])
@pytest.mark.parametrize("separate_tmp", [False, True])
def test_build_processes_serialize_their_resource_lifetimes(project, preexisting, separate_tmp):
    resource = project / "src/ait_python/_cargo_metadata.json"
    expected = cargo.source_metadata(project / "pyproject.toml")
    original = json.dumps(expected, indent=2).encode() if preexisting else None
    if original is not None:
        resource.write_bytes(original)
    script = project / "builder.py"
    script.write_text('''import importlib.util, json, sys
from pathlib import Path
spec = importlib.util.spec_from_file_location("backend", sys.argv[1])
backend = importlib.util.module_from_spec(spec)
spec.loader.exec_module(backend)
root = Path(sys.argv[2])
real_cargo = backend.subprocess.run
def cargo(*args, **kwargs):
    result = real_cargo(*args, **kwargs)
    (root / "attempted").touch()
    return result
backend.subprocess.run = cargo
with backend.staged_metadata(root):
    (root / "entered").write_bytes((root / "src/ait_python/_cargo_metadata.json").read_bytes())
''')
    child = None
    environment = os.environ.copy()
    environment["CARGO_NET_OFFLINE"] = "true"
    if separate_tmp:
        directory = project / "child-temp"
        directory.mkdir()
        environment.update(TMPDIR=str(directory), TMP=str(directory), TEMP=str(directory))
    try:
        with backend.staged_metadata(project):
            child = subprocess.Popen([sys.executable, str(script), str(ROOT / "release/build_backend.py"), str(project)],
                                     stdout=subprocess.PIPE, stderr=subprocess.PIPE, env=environment)
            deadline = time.monotonic() + 10
            while not (project / "attempted").exists() and child.poll() is None and time.monotonic() < deadline:
                time.sleep(0.01)
            assert (project / "attempted").exists()
            with pytest.raises(subprocess.TimeoutExpired):
                child.communicate(timeout=0.3)
            assert not (project / "entered").exists()
            assert json.loads(resource.read_bytes()) == expected
        stdout, stderr = child.communicate(timeout=10)
        assert child.returncode == 0, (stdout, stderr)
        assert json.loads((project / "entered").read_bytes()) == expected
        assert (resource.read_bytes() if resource.exists() else None) == original
    finally:
        if child is not None and child.poll() is None:
            child.kill()
            child.communicate()


def test_backend_rejects_cargo_resolution_and_resource_drift(project, monkeypatch):
    stub_cargo(monkeypatch, project, "9.0.0")
    with pytest.raises(RuntimeError, match="Cargo package resolution"):
        with backend.staged_metadata(project):
            pytest.fail("drift reached build")
    stub_cargo(monkeypatch, project)
    resource = project / "src/ait_python/_cargo_metadata.json"
    metadata = cargo.source_metadata(project / "pyproject.toml")
    metadata.update(cargo_version="8.0.0", python_version="8.0.0")
    resource.write_text(json.dumps(metadata))
    with pytest.raises(RuntimeError, match="drift"):
        with backend.staged_metadata(project):
            pytest.fail("stale resource reached build")


def test_pep517_hooks_delegate_with_the_generated_resource(project, monkeypatch):
    stub_cargo(monkeypatch, project)
    monkeypatch.setattr(backend, "ROOT", project)
    calls = []
    def hook(*args):
        calls.append(args)
        assert json.loads((project / "src/ait_python/_cargo_metadata.json").read_text())["python_version"] == "2.3.4rc2"
        return "metadata-output"
    monkeypatch.setitem(sys.modules, "maturin", SimpleNamespace(build_wheel=hook, prepare_metadata_for_build_wheel=hook))
    assert backend.build_wheel("wheels") == "metadata-output"
    assert backend.prepare_metadata_for_build_wheel("metadata") == "metadata-output"
    assert len(calls) == 2
    assert not (project / "src/ait_python/_cargo_metadata.json").exists()


@pytest.mark.parametrize("layout", ["library/site-packages", "vendor", "src"])
@pytest.mark.parametrize("host", ['[tool.pytest.ini_options]\ntestpaths=["tests"]\n',
    '[project]\nname="host-application"\nversion="3.0.0"\n[tool.maturin]\npython-source="src"\n'])
def test_installed_versions_are_checked_against_cargo_without_loading_native(tmp_path, monkeypatch, layout, host):
    package = tmp_path / layout / "version_fixture"
    package.mkdir(parents=True)
    for name in ("_cargo.py", "_version.py"):
        shutil.copy2(ROOT / "src/ait_python" / name, package)
    shutil.copytree(ROOT / "src/ait_python/resources", package / "resources")
    record = {"contract": cargo.CONTRACT, "package": "ait-py", "cargo_version": "2.3.4-rc.2", "python_version": "2.3.4rc2"}
    resource = package / "_cargo_metadata.json"
    resource.write_text(json.dumps(record))
    parent = ModuleType("version_fixture");parent.__path__ = [str(package)]
    monkeypatch.setitem(sys.modules, "version_fixture", parent)
    monkeypatch.delitem(sys.modules, "version_fixture._cargo", raising=False)
    module = load("version_fixture._version", package / "_version.py")
    dist = package.parent / "ait_python-2.3.4rc2.dist-info"
    dist.mkdir()
    (dist / "METADATA").write_text("Metadata-Version: 2.4\nName: ait-python\nVersion: 2.3.4rc2\n")
    (dist / "RECORD").write_text("version_fixture/_version.py,,\n")
    monkeypatch.syspath_prepend(str(package.parent))
    (package.parents[1] / "pyproject.toml").write_text(host)
    assert module.resolve_version() == "2.3.4rc2"
    assert module.resolve_cargo_version() == "2.3.4-rc.2"
    (dist / "METADATA").write_text("Metadata-Version: 2.4\nName: ait-python\nVersion: 9.0.0\n")
    with pytest.raises(RuntimeError, match="drift"):
        module.resolve_version()
    resource.write_text(json.dumps(record | {"python_version": "99.0.0"}))
    with pytest.raises(RuntimeError, match="missing or invalid"):
        module.resolve_version()


def test_source_layout_still_rejects_manual_and_generated_drift(project, monkeypatch):
    package = project / "src/ait_python"
    shutil.copy2(ROOT / "src/ait_python/_version.py", package)
    parent = ModuleType("source_fixture");parent.__path__ = [str(package)]
    monkeypatch.setitem(sys.modules, "source_fixture", parent)
    module = load("source_fixture._version", package / "_version.py")
    project_file = project / "pyproject.toml"
    project_file.write_text(project_file.read_text() + 'python-source="src"\n')
    expected = cargo.source_metadata(project_file)
    assert module.resolve_metadata() == expected
    resource = package / "_cargo_metadata.json"
    resource.write_text(json.dumps(expected | {"cargo_version": "9.0.0", "python_version": "9.0.0"}))
    with pytest.raises(RuntimeError, match="drift"):
        module.resolve_metadata()
    resource.write_text(json.dumps(expected))
    project_file.write_text(project_file.read_text().replace('dynamic=["version"]', 'version="99.0.0"'))
    with pytest.raises(RuntimeError, match="dynamic"):
        module.resolve_metadata()


def test_pep517_rejects_a_version_changed_after_metadata_preparation(project, monkeypatch):
    stub_cargo(monkeypatch, project)
    monkeypatch.setattr(backend, "ROOT", project)
    metadata = project / "prepared.dist-info"
    metadata.mkdir()
    (metadata / "METADATA").write_text("Metadata-Version: 2.4\nVersion: 9.0.0\n")
    monkeypatch.setitem(sys.modules, "maturin", SimpleNamespace(build_wheel=lambda *args: pytest.fail("drift reached build")))
    with pytest.raises(RuntimeError, match="prepared PEP 517 metadata"):
        backend.build_wheel("wheels", metadata_directory=str(metadata))
    assert not (project / "src/ait_python/_cargo_metadata.json").exists()


def test_release_labels_and_requested_version_are_checked_against_cargo(project, monkeypatch):
    adapter = load("release_fixture_adapter", ROOT / "release/release_adapter.py")
    monkeypatch.setattr(adapter, "ROOT", project)
    monkeypatch.setattr(adapter, "PYPROJECT_PATH", project / "pyproject.toml")
    shutil.copy2(ROOT / "ait-release.json", project / "ait-release.json")
    resolved = adapter.release_metadata()
    assert resolved["package"]["version"] == "2.3.4rc2"
    assert all("ait_python-2.3.4rc2-" in row["path"] for row in resolved["components"][0]["artifacts"])
    project_file = project / "pyproject.toml"
    project_file.write_text(project_file.read_text().replace('name="ait-python"', 'name="ait-python"\nlicense="Apache-2.0"\nrequires-python=">=3.11"') + '\n[build-system]\nrequires=["maturin==1.13.3"]\nbuild-backend="build_backend"\nbackend-path=["release"]\n')
    monkeypatch.setattr(adapter, "require_native_target", lambda target: adapter.TARGETS[target])
    with pytest.raises(adapter.ReleaseAdapterError, match="Release version drift"):
        adapter.validate_release_identity("aarch64-apple-darwin", "9.0.0")
    manifest = json.loads((project / "ait-release.json").read_text())
    manifest["components"][0]["artifacts"][0]["path"] = "dist/wheels/ait_python-9.0.0-bad.whl"
    (project / "ait-release.json").write_text(json.dumps(manifest))
    with pytest.raises(adapter.ReleaseAdapterError, match="Artifact label"):
        adapter.release_metadata()


@pytest.mark.parametrize("declared", [None, "9.0.0", "2.3.4-rc.2", "2.3.4rc2"])
def test_adapter_rejects_missing_or_mismatched_json_version_without_overriding_it(project, monkeypatch, declared):
    adapter = load("release_fixture_adapter", ROOT / "release/release_adapter.py")
    monkeypatch.setattr(adapter, "ROOT", project)
    monkeypatch.setattr(adapter, "PYPROJECT_PATH", project / "pyproject.toml")
    template = json.loads((ROOT / "ait-release.json").read_text())
    if declared is None:
        template["package"].pop("version")
    else:
        template["package"]["version"] = declared
    path = project / "ait-release.json"
    path.write_text(json.dumps(template))
    original = path.read_bytes()
    with pytest.raises(adapter.ReleaseAdapterError, match="Package version differs"):
        adapter.release_metadata()
    assert path.read_bytes() == original


def test_adapter_uses_ait_py_own_version_instead_of_other_core_packages(project, monkeypatch):
    adapter = load("release_fixture_adapter", ROOT / "release/release_adapter.py")
    monkeypatch.setattr(adapter, "ROOT", project)
    monkeypatch.setattr(adapter, "PYPROJECT_PATH", project / "pyproject.toml")
    path = project / "ait-release.json"
    shutil.copy2(ROOT / "ait-release.json", path)
    original = path.read_bytes()
    original_project = (project / "pyproject.toml").read_bytes()
    assert adapter.release_metadata()["package"]["version"] == "2.3.4rc2"
    (project / "core/crates/ait-py/Cargo.toml").write_text('[package]\nname="ait-py"\nversion="4.5.6-beta.2"\n')
    for name, version in (("ait-cli", "8.9.0"), ("ait-core", "0.1.0")):
        manifest = project / f"core/crates/{name}/Cargo.toml"
        manifest.parent.mkdir(parents=True)
        manifest.write_text(f'[package]\nname="{name}"\nversion="{version}"\n')
    resolved = adapter.release_metadata()
    assert resolved["package"]["version"] == "4.5.6b2"
    assert all("ait_python-4.5.6b2-" in row["path"] for row in resolved["components"][0]["artifacts"])
    assert path.read_bytes() == original
    assert (project / "pyproject.toml").read_bytes() == original_project


@pytest.mark.parametrize("component", [
    None, {}, {"name": "ait-core", "version": "0.1.0"},
    {"name": "ait-py", "version": "9.0.0"},
    {"name": "ait-py", "version": "2.3.4rc2"},
])
def test_sbom_rejects_missing_or_mismatched_cargo_root(project, component):
    adapter = load("release_fixture_adapter", ROOT / "release/release_adapter.py")
    selected = cargo.source_metadata(project / "pyproject.toml")
    sbom = {"metadata": {"component": component}}
    original = json.dumps(sbom)
    with pytest.raises(adapter.ReleaseAdapterError, match="SBOM root differs"):
        adapter.validate_sbom_cargo_identity(sbom, selected)
    assert json.dumps(sbom) == original


def test_sbom_uses_raw_selected_cargo_version_without_rewriting_other_components(project):
    adapter = load("release_fixture_adapter", ROOT / "release/release_adapter.py")
    selected = cargo.source_metadata(project / "pyproject.toml")
    sbom = {"metadata": {"component": {"name": "ait-py", "version": "2.3.4-rc.2"}},
            "components": [{"name": "ait-core", "version": "0.1.0"}]}
    original = json.dumps(sbom)
    adapter.validate_sbom_cargo_identity(sbom, selected)
    assert json.dumps(sbom) == original
