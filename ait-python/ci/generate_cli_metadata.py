"""Package the selected Core generator output without changing its schemas."""
from __future__ import annotations

import argparse
import gzip
import hashlib
import io
import json
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
INVENTORY = Path("rust/crates/ait-cli/tests/fixtures/language_cli_inventory.json")


def generate(core_root: Path, output: Path) -> bool:
    core_root = core_root.resolve()
    inventory = json.loads((core_root / INVENTORY).read_text(encoding="utf-8"))
    if inventory.get("schema") != "ait.language-cli-inventory/v1" or inventory.get("result_contract") != "ait-cli-result/v2":
        raise ValueError("Selected Core CLI inventory has an unsupported contract")
    if inventory["controls"]["version"]["result"]["data"]["version"] != "$CARGO_PKG_VERSION":
        raise ValueError("Core CLI inventory must retain its Cargo version placeholder")
    sources = dict(inventory.get("native_requests", {}).get("sources", {}))
    sources[inventory["source_path"]] = inventory["source_sha256"]
    for relative, expected in sources.items():
        source = (core_root / relative).resolve()
        if not source.is_relative_to(core_root) or hashlib.sha256(source.read_bytes()).hexdigest() != expected:
            raise ValueError(f"Core CLI inventory does not match declared source {relative}")
    if output.exists():
        try:
            if json.loads(gzip.decompress(output.read_bytes())) == inventory:
                return False
        except (OSError, EOFError, ValueError):
            pass
    encoded = json.dumps(inventory, sort_keys=True, separators=(",", ":"), ensure_ascii=False).encode("utf-8")
    buffer = io.BytesIO()
    with gzip.GzipFile(filename="", mode="wb", fileobj=buffer, mtime=0, compresslevel=9) as stream:
        stream.write(encoded)
    output.write_bytes(buffer.getvalue())
    return True


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("core_root", type=Path, help="Exact verified Core source selected for this package")
    parser.add_argument("--output", type=Path, default=ROOT / "src/ait_python/_cli_metadata.json.gz")
    args = parser.parse_args()
    changed = generate(args.core_root, args.output)
    print(f"{'Updated' if changed else 'Unchanged'} {args.output}")


if __name__ == "__main__":
    main()
