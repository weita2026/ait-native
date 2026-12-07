"""Resolve Cargo-derived source or installed metadata without importing ait_py."""
from __future__ import annotations

from importlib.metadata import distributions as _distributions
import json
from pathlib import Path
import tomllib

from ._cargo import metadata_error, source_metadata, validate_record

DISTRIBUTIONS = ("ait-native", "ait-python")


def _installed_versions() -> list[tuple[str, str]]:
    module = Path(__file__).resolve()
    owners = []
    for name in DISTRIBUTIONS:
        for distribution in _distributions(name=name):
            if any(file.as_posix() == f"{module.parent.name}/{module.name}"
                   and Path(distribution.locate_file(file)).resolve() == module
                   for file in distribution.files or ()):
                owners.append((name, distribution.version))
    return owners


def resolve_metadata(pyproject_path: Path | None = None) -> dict[str, str]:
    if pyproject_path is not None:
        return source_metadata(pyproject_path)
    package = Path(__file__).resolve().parent
    resource = Path(__file__).with_name("_cargo_metadata.json")
    # RECORD ownership takes precedence over a host project's source layout.
    # Metadata for another installation of the same name cannot own this copy.
    owners = _installed_versions()
    if owners:
        try:
            expected = validate_record(json.loads(resource.read_text(encoding="utf-8")))
        except (OSError, ValueError) as error:
            raise metadata_error("record") from error
        for distribution, installed in owners:
            if installed != expected["python_version"]:
                raise metadata_error("drift", label=distribution, actual=installed, expected=expected["python_version"])
        return expected
    source = package.parents[1] / "pyproject.toml"
    if source.is_file():
        data = tomllib.loads(source.read_text(encoding="utf-8"))
        python_source = data.get("tool", {}).get("maturin", {}).get("python-source")
        if data.get("project", {}).get("name") not in DISTRIBUTIONS or not isinstance(python_source, str) or (source.parent / python_source / package.name).resolve() != package:
            source = None
    else:
        source = None
    if source is not None:
        expected = source_metadata(source)
        if resource.is_file() and validate_record(json.loads(resource.read_text(encoding="utf-8"))) != expected:
            raise metadata_error("drift", label="generated resource", actual="stale", expected=expected["python_version"])
        return expected
    raise metadata_error("record")


def resolve_version(pyproject_path: Path | None = None) -> str:
    return resolve_metadata(pyproject_path)["python_version"]


def resolve_cargo_version(pyproject_path: Path | None = None) -> str:
    return resolve_metadata(pyproject_path)["cargo_version"]
