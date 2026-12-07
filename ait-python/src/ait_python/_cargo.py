"""Read Cargo version authority without loading a native binding or a process."""
from __future__ import annotations

import json
from pathlib import Path
import re
import tomllib

CONTRACT = "ait.python.cargo-metadata/v1"


def metadata_error(key: str, **values: object) -> RuntimeError:
    messages = json.loads((Path(__file__).parent / "resources/release_metadata.json").read_text(encoding="utf-8"))
    return RuntimeError(messages[key].format(**values))


def python_version(version: str) -> str:
    """Normalize the Cargo SemVer/PEP 440 intersection, as pinned Maturin does."""
    number = r"(?:0|[1-9][0-9]*)"
    identifiers = r"[0-9A-Za-z-]+(?:\.[0-9A-Za-z-]+)*"
    semver = re.fullmatch(rf"{number}\.{number}\.{number}(?:-({identifiers}))?(?:\+{identifiers})?", version)
    if semver is None or (semver[1] and any(p.isdigit() and len(p) > 1 and p.startswith("0") for p in semver[1].split("."))):
        raise metadata_error("pep440", version=version)
    parsed = re.fullmatch(
        r"(?P<release>[0-9]+\.[0-9]+\.[0-9]+)"
        r"(?:[-.]?(?P<pre>alpha|beta|preview|pre|rc|a|b|c)[-.]?(?P<pre_n>[0-9]+)?)?"
        r"(?:(?:-(?P<post_short>[0-9]+))|(?:[-.]?(?P<post>post|rev|r)[-.]?(?P<post_n>[0-9]+)?))?"
        r"(?:[-.]?(?P<dev>dev)[-.]?(?P<dev_n>[0-9]+)?)?"
        r"(?:\+(?P<local>[0-9A-Za-z]+(?:[-.][0-9A-Za-z]+)*))?", version, re.IGNORECASE,
    )
    if parsed is None:
        raise metadata_error("pep440", version=version)
    value = parsed["release"]
    if parsed["pre"]:
        phase = {"alpha": "a", "beta": "b", "preview": "rc", "pre": "rc", "c": "rc"}.get(parsed["pre"].lower(), parsed["pre"].lower())
        value += phase + str(int(parsed["pre_n"] or "0"))
    if parsed["post"] or parsed["post_short"]:
        value += ".post" + str(int(parsed["post_short"] or parsed["post_n"] or "0"))
    if parsed["dev"]:
        value += ".dev" + str(int(parsed["dev_n"] or "0"))
    if parsed["local"]:
        value += "+" + ".".join(str(int(p)) if p.isdigit() else p.lower() for p in re.split(r"[-.]", parsed["local"]))
    return value


def source_metadata(pyproject_path: Path) -> dict[str, str]:
    project_path = pyproject_path.resolve()
    data = tomllib.loads(project_path.read_text(encoding="utf-8"))
    project = data.get("project", {})
    if not isinstance(project, dict) or "version" in project or not isinstance(project.get("dynamic"), list) or "version" not in project["dynamic"]:
        raise metadata_error("dynamic")
    try:
        manifest = (project_path.parent / data["tool"]["maturin"]["manifest-path"]).resolve()
        package = tomllib.loads(manifest.read_text(encoding="utf-8"))["package"]
        if package["name"] != "ait-py":
            raise ValueError("selected Cargo package is not ait-py")
        version = package["version"]
        if isinstance(version, dict) and version == {"workspace": True}:
            if "workspace" in package:
                candidates = [(manifest.parent / package["workspace"] / "Cargo.toml").resolve()]
            else:
                candidates = [p / "Cargo.toml" for p in manifest.parents]
            workspace = next(tomllib.loads(p.read_text(encoding="utf-8"))["workspace"]
                             for p in candidates if p.is_file() and "workspace" in tomllib.loads(p.read_text(encoding="utf-8")))
            version = workspace["package"]["version"]
        if not isinstance(version, str):
            raise ValueError("package version must be a string or inherited workspace version")
    except (KeyError, OSError, StopIteration, TypeError, ValueError) as error:
        raise metadata_error("cargo", detail=str(error)) from error
    return {"contract": CONTRACT, "package": "ait-py", "cargo_version": version, "python_version": python_version(version)}


def validate_record(record: object) -> dict[str, str]:
    if not isinstance(record, dict) or record.get("contract") != CONTRACT or record.get("package") != "ait-py":
        raise metadata_error("record")
    raw = record.get("cargo_version")
    if not isinstance(raw, str) or record.get("python_version") != python_version(raw):
        raise metadata_error("record")
    return record
