"""Stage Cargo-derived runtime metadata, then delegate packaging to pinned Maturin."""
from __future__ import annotations

from contextlib import contextmanager
import errno
import importlib.util
import json
from pathlib import Path
import subprocess
import sys
import threading

ROOT = Path(__file__).resolve().parents[1]


class _Stage:
    def __init__(self):
        self.lock = threading.RLock()
        self.users = 0


_STAGES = {}
_STAGES_LOCK = threading.Lock()


@contextmanager
def _process_lock(root):
    # The canonical source root determines the lock, independent of TMPDIR.
    # Keep its inode in the ignored build area so all waiters share one lock.
    directory = root / ".ait" / "python-build"
    directory.mkdir(parents=True, exist_ok=True)
    path = directory / "cargo-metadata.lock"
    with path.open("a+b") as handle:
        if sys.platform == "win32":
            import msvcrt
            import time
            if path.stat().st_size == 0:
                handle.write(b"\0")
                handle.flush()
            handle.seek(0)
            while True:
                try:
                    msvcrt.locking(handle.fileno(), msvcrt.LK_NBLCK, 1)
                    break
                except OSError as error:
                    if error.errno not in {errno.EACCES, errno.EAGAIN}:
                        raise
                    time.sleep(0.1)
            try:
                yield
            finally:
                handle.seek(0)
                msvcrt.locking(handle.fileno(), msvcrt.LK_UNLCK, 1)
        else:
            import fcntl
            fcntl.flock(handle.fileno(), fcntl.LOCK_EX)
            try:
                yield
            finally:
                fcntl.flock(handle.fileno(), fcntl.LOCK_UN)


def cargo_reader(root: Path = ROOT):
    spec = importlib.util.spec_from_file_location("_ait_python_cargo", root / "src/ait_python/_cargo.py")
    if spec is None or spec.loader is None:
        raise RuntimeError("Cargo metadata reader is unavailable")
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


@contextmanager
def staged_metadata(root: Path = ROOT):
    import tomllib
    reader = cargo_reader(root)
    metadata = reader.source_metadata(root / "pyproject.toml")
    data = tomllib.loads((root / "pyproject.toml").read_text(encoding="utf-8"))
    manifest = (root / data["tool"]["maturin"]["manifest-path"]).resolve()
    try:
        result = subprocess.run(["cargo", "metadata", "--manifest-path", str(manifest), "--locked", "--no-deps", "--format-version", "1"],
                                cwd=root, capture_output=True, text=True, check=True)
    except subprocess.CalledProcessError as error:
        raise reader.metadata_error("cargo", detail=error.stderr.strip()) from error
    packages = [p for p in json.loads(result.stdout)["packages"] if Path(p["manifest_path"]).resolve() == manifest]
    if len(packages) != 1 or packages[0]["name"] != "ait-py" or packages[0]["version"] != metadata["cargo_version"]:
        raise reader.metadata_error("cargo", detail="Cargo package resolution differs from selected manifest")
    resource = (root / "src/ait_python/_cargo_metadata.json").resolve()
    with _STAGES_LOCK:
        stage = _STAGES.setdefault(resource, _Stage())
    with stage.lock:
        if stage.users == 0:
            process_lock = _process_lock(root.resolve())
            process_lock.__enter__()
        writing = False
        try:
            previous = resource.read_bytes() if resource.exists() else None
            if previous is not None and reader.validate_record(json.loads(previous)) != metadata:
                raise reader.metadata_error("drift", label="generated resource", actual="stale", expected=metadata["python_version"])
            if stage.users == 0:
                writing = True
                resource.write_text(json.dumps(metadata, sort_keys=True, separators=(",", ":")) + "\n", encoding="utf-8")
                stage.previous = previous
                stage.process_lock = process_lock
            stage.users += 1
        except BaseException:
            if stage.users == 0:
                try:
                    if writing:
                        if previous is None:
                            resource.unlink(missing_ok=True)
                        else:
                            resource.write_bytes(previous)
                finally:
                    process_lock.__exit__(*sys.exc_info())
            raise
    try:
        yield metadata
    finally:
        with stage.lock:
            stage.users -= 1
            if stage.users == 0:
                try:
                    if stage.previous is None:
                        resource.unlink(missing_ok=True)
                    else:
                        resource.write_bytes(stage.previous)
                finally:
                    stage.process_lock.__exit__(None, None, None)


def _delegate(name, *args, **kwargs):
    import maturin
    with staged_metadata(ROOT) as metadata:
        if name in {"build_wheel", "build_editable"} and len(args) > 2 and args[2] is not None:
            from email.parser import Parser
            prepared = Path(args[2]) / "METADATA"
            version = Parser().parsestr(prepared.read_text(encoding="utf-8")).get("Version")
            if version != metadata["python_version"]:
                raise cargo_reader(ROOT).metadata_error("drift", label="prepared PEP 517 metadata", actual=version, expected=metadata["python_version"])
        return getattr(maturin, name)(*args, **kwargs)


def build_wheel(wheel_directory, config_settings=None, metadata_directory=None):
    return _delegate("build_wheel", wheel_directory, config_settings, metadata_directory)


def build_editable(wheel_directory, config_settings=None, metadata_directory=None):
    return _delegate("build_editable", wheel_directory, config_settings, metadata_directory)


def build_sdist(sdist_directory, config_settings=None):
    return _delegate("build_sdist", sdist_directory, config_settings)


def prepare_metadata_for_build_wheel(metadata_directory, config_settings=None):
    return _delegate("prepare_metadata_for_build_wheel", metadata_directory, config_settings)


prepare_metadata_for_build_editable = prepare_metadata_for_build_wheel


def get_requires_for_build_wheel(config_settings=None):
    import maturin
    return maturin.get_requires_for_build_wheel(config_settings)


get_requires_for_build_editable = get_requires_for_build_wheel


def get_requires_for_build_sdist(config_settings=None):
    import maturin
    return maturin.get_requires_for_build_sdist(config_settings)


if __name__ == "__main__":
    with staged_metadata(ROOT):
        subprocess.run(["maturin", *sys.argv[1:]], cwd=ROOT, check=True)
