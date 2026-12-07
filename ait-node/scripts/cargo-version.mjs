import { spawnSync } from "node:child_process";
import { lstatSync, realpathSync } from "node:fs";
import path from "node:path";
import { validatePackageVersion } from "../src/contract.js";

// Build-time only. Cargo resolves workspace inheritance; installed packages
// read their materialized package.json without invoking Cargo.
export function readCargoPackageVersion(manifestPath) {
  const manifest = path.resolve(manifestPath);
  if (!lstatSync(manifest).isFile() || lstatSync(manifest).isSymbolicLink()) {
    throw new Error("selected Cargo manifest must be a regular file");
  }
  const result = spawnSync("cargo", [
    "metadata", "--offline", "--locked", "--no-deps", "--format-version", "1",
    "--manifest-path", manifest,
  ], { encoding: "utf8", windowsHide: true, maxBuffer: 16 * 1024 * 1024 });
  if (result.error || result.status !== 0) {
    throw new Error(`cannot resolve selected Cargo package version: ${result.error?.message ?? result.stderr.trim()}`);
  }
  const metadata = JSON.parse(result.stdout);
  const selected = metadata.packages?.filter((entry) =>
    entry.name === "ait-napi" && realpathSync(entry.manifest_path) === realpathSync(manifest));
  if (selected?.length !== 1) throw new Error("Cargo metadata must select exactly one ait-napi package");
  return validatePackageVersion(selected[0].version, "selected ait-napi Cargo version");
}
