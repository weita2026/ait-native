from __future__ import annotations

import gzip
import hashlib
import json
from pathlib import Path
import runpy

import pytest

GENERATE = runpy.run_path(str(Path(__file__).parents[1] / "ci/generate_cli_metadata.py"))["generate"]


@pytest.fixture
def selected_core(tmp_path):
    parser = tmp_path / "rust/parser.rs"
    parser.parent.mkdir()
    parser.write_text("// generated inventory source fixture\n")
    sdk = tmp_path / "rust/sdk.rs"
    sdk.write_text("// SDK request fixture\n")
    value = {
        "schema": "ait.language-cli-inventory/v1", "result_contract": "ait-cli-result/v2",
        "source_path": "rust/parser.rs", "source_sha256": hashlib.sha256(parser.read_bytes()).hexdigest(),
        "native_requests": {"sources": {"rust/sdk.rs": hashlib.sha256(sdk.read_bytes()).hexdigest()}},
        "controls": {"version": {"result": {"data": {"version": "$CARGO_PKG_VERSION"}}}},
        "commands": [{"canonical_command": "task.finish"}],
        "result_schemas": {"task.finish": {"successful_finish": None, "result_commit_id": "CMT-111111111111"}},
    }
    inventory = tmp_path / "rust/crates/ait-cli/tests/fixtures/language_cli_inventory.json"
    inventory.parent.mkdir(parents=True)
    inventory.write_text(json.dumps(value))
    return tmp_path, inventory, value


def test_generated_finish_inventory_is_preserved_and_reproducible(selected_core, tmp_path):
    root, _, value = selected_core
    output = tmp_path / "first.gz"
    other = tmp_path / "second.gz"
    assert GENERATE(root, output)
    assert GENERATE(root, other)
    assert output.read_bytes() == other.read_bytes()
    assert json.loads(gzip.decompress(output.read_bytes())) == value
    assert not GENERATE(root, output)


def test_identical_existing_inventory_keeps_its_original_bytes(selected_core, tmp_path):
    root, _, value = selected_core
    output = tmp_path / "existing.gz"
    original = gzip.compress(json.dumps(value, indent=2).encode(), mtime=123)
    output.write_bytes(original)
    assert not GENERATE(root, output)
    assert output.read_bytes() == original


def test_verified_source_can_regenerate_a_damaged_resource(selected_core, tmp_path):
    root, _, value = selected_core
    output = tmp_path / "damaged.gz"
    output.write_bytes(b"damaged resource")
    assert GENERATE(root, output)
    assert json.loads(gzip.decompress(output.read_bytes())) == value


@pytest.mark.parametrize("drift", ["parser", "sdk", "version", "contract"])
def test_unverified_inventory_cannot_replace_the_resource(selected_core, tmp_path, drift):
    root, inventory, value = selected_core
    output = tmp_path / "existing.gz"
    original = gzip.compress(b"{}", mtime=0)
    output.write_bytes(original)
    if drift == "parser":
        (root / value["source_path"]).write_text("// changed parser\n")
    elif drift == "sdk":
        (root / "rust/sdk.rs").write_text("// changed SDK request\n")
    elif drift == "version":
        value["controls"]["version"]["result"]["data"]["version"] = "2.3.4"
    else:
        value["schema"] = "unsupported"
    inventory.write_text(json.dumps(value))
    with pytest.raises(ValueError):
        GENERATE(root, output)
    assert output.read_bytes() == original
