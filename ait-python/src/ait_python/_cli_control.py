"""Control results available before the native binding is loaded."""

from __future__ import annotations

from functools import cache
import gzip
import json
from pathlib import Path
import re
from typing import Any, Sequence

from ._version import resolve_cargo_version
from .errors import NativeProtocolError


RESULT_CONTRACT = "ait-cli-result/v2"
VERSION_PLACEHOLDER = "$CARGO_PKG_VERSION"
REMOVED_OPTIONS = frozenset({"--json", "--full", "--include-text"})


class MetadataUnavailable(NativeProtocolError):
    pass


@cache
def metadata() -> dict[str, Any]:
    path = Path(__file__).with_name("_cli_metadata.json.gz")
    try:
        with gzip.open(path, "rt", encoding="utf-8") as stream:
            value = json.load(stream)
        if value["schema"] == "ait.language-cli-inventory/v1" and value["result_contract"] == RESULT_CONTRACT:
            version_data = value["controls"]["version"]["result"]["data"]
            expected_version = resolve_cargo_version()
            stored_version = version_data.get("version")
            if stored_version == VERSION_PLACEHOLDER:
                version_data["version"] = expected_version
            elif stored_version != expected_version:
                raise MetadataUnavailable("Packaged Core CLI metadata version does not match package version.")
            return value
    except MetadataUnavailable:
        raise
    except (OSError, EOFError, ValueError, KeyError, TypeError, RuntimeError) as error:
        raise MetadataUnavailable("Packaged Core CLI metadata is unavailable or invalid.") from error
    raise MetadataUnavailable("Packaged Core CLI metadata is incompatible.")


def encode(result: dict[str, Any]) -> str:
    return json.dumps(result, separators=(",", ":"), ensure_ascii=False, allow_nan=False)


def _failure(command: str | None, code: str, message: str, data: dict[str, Any]) -> dict[str, Any]:
    return {
        "contract": RESULT_CONTRACT, "command": command, "outcome": "error", "data": data,
        "error": {"code": code, "message": message},
    }


def binding_error(command: str | None, message: str, *, entered: bool = False) -> dict[str, Any]:
    if entered:
        return _failure(command, "cli.native_binding_failure", message, {"operation_started": None})
    return _failure(command, "cli.native_binding_unavailable", message, {"operation_started": False})


def metadata_error(command: str | None, message: str) -> dict[str, Any]:
    return _failure(command, "cli.control_metadata_unavailable", message, {"operation_started": False})


def _redact_urls(value: str, replacement: str) -> str:
    return re.sub(r"(://)[^\s/?#\"']+@", lambda match: match[1] + replacement + "@", value)


def _redact_invocation(tokens: Sequence[str], redaction: dict[str, Any]) -> list[str]:
    replacement = redaction["replacement"]
    sensitive_names = (*redaction["sensitive_option_names"], "activation")
    redacted = []
    options = True
    secret_value = False
    for token in tokens:
        name, separator, _ = token.partition("=")
        if secret_value:
            token = replacement
            secret_value = False
        elif options and name.startswith("-") and any(part in name.lower() for part in sensitive_names):
            if separator:
                token = name + separator + replacement
            else:
                secret_value = True
        elif token == "--":
            options = False
        redacted.append(_redact_urls(token, replacement))
    return redacted


def usage_result(kind: str, path: tuple[str, ...], message: str, *, argument: str | None = None,
                 corrected: Sequence[str] | None = None) -> dict[str, Any]:
    controls = metadata()["controls"]
    usage = controls["usage"]
    # The compact v2 usage constructor retains the public code for ordinary syntax errors.
    code = usage["codes"][kind] if kind in usage["codes"] else "USAGE_ERROR"
    command = ".".join(path) if kind == "unavailable_frontend_operation" else None
    result = _failure(command, code, message, {"operation_started": False})
    help_completion = controls["help"].get(".".join(path))
    constraints = help_completion["result"]["data"]["constraints"] if help_completion else []
    details: dict[str, Any] = {"kind": kind, "target_path": list(path), "constraints": constraints}
    if argument is not None:
        details["argument"] = _redact_urls(argument, usage["redaction"]["replacement"])
    if corrected is not None:
        details["corrected_invocation"] = _redact_invocation(corrected, usage["redaction"])
    result["error"]["details"] = details
    return result
