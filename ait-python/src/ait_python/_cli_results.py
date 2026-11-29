"""Read CLI results under an explicitly selected producer contract.

The shared Core contract owns field schemas. These readers retain the original
data and never convert identity fields or recovery instructions between versions.
"""

from __future__ import annotations

from typing import Any

from .errors import NativeProtocolError


def read_result_data(value: Any, *, contract: str | None, command: str | None) -> Any:
    """Use None only for a known historical pre-envelope artifact/operation."""
    if contract is None:
        if not command:
            raise NativeProtocolError("historical CLI data requires its known operation")
        if (isinstance(value, dict) and isinstance(value.get("contract"), str)
                and value["contract"].startswith("ait-cli-result/")):
            raise NativeProtocolError("CLI envelopes require their explicit result contract")
        return value
    if contract not in {"ait-cli-result/v1", "ait-cli-result/v2"}:
        raise NativeProtocolError("unsupported CLI result contract")
    if not isinstance(value, dict) or not {"contract", "command", "outcome", "data"} <= value.keys():
        raise NativeProtocolError("CLI result lacks mandatory envelope fields")
    if value["contract"] != contract:
        raise NativeProtocolError("CLI result does not match the selected producer contract")
    if value["command"] != command or not (command is None or isinstance(command, str)):
        raise NativeProtocolError("CLI result does not match the selected operation")
    if (not isinstance(value["outcome"], str)
            or value["outcome"] not in {"ok", "blocked", "partial", "error"}):
        raise NativeProtocolError("CLI result has an unsupported outcome")
    if not isinstance(value["data"], dict):
        raise NativeProtocolError("CLI result data is not an object")
    return value["data"]
