#!/usr/bin/env node
import { createHash } from "node:crypto";
import { readFile, writeFile } from "node:fs/promises";
import path from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import { resolveNativeManifest, selectedCliMetadata } from "./native-build.mjs";
import { renderCliFrontend } from "./cli-frontend-model.mjs";
import { validateCliMetadata } from "../src/cli-metadata.js";
import { cliGeneratedOutputs } from "./cli-generated-files.mjs";

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");

export async function generateCliFrontend(root = ROOT, { checkOnly = false } = {}) {
  const selected = await resolveNativeManifest(root);
  const { bytes } = await selectedCliMetadata(selected.manifestPath);
  const metadata = validateCliMetadata(JSON.parse(bytes));
  const sourceSha256 = createHash("sha256").update(bytes).digest("hex");
  // This retained wire fixture is owned once by Core. It is test data, never
  // the version authority for the Node package or a live Server assertion.
  const coreRoot = path.resolve(path.dirname(selected.manifestPath), "..", "..", "..");
  const protocolSource = await readFile(path.join(coreRoot, "rust/crates/ait-core/src/plan_http_client/tests.rs"), "utf8");
  const records = [...protocolSource.matchAll(/const LEGACY_READY_HANDSHAKE: &str = r#"([\s\S]*?)"#;/g)];
  if (records.length !== 1) throw new Error("selected Core must declare one retained ready handshake fixture");
  const handshake = JSON.parse(records[0][1]);
  if (handshake.ready !== true || handshake.contract_version !== "ait.agent_server_protocol.v2"
      || handshake.authority_backend !== "binary_v0" || handshake.repository_identity !== "repository_index") {
    throw new Error("selected Core retained ready handshake fixture is invalid");
  }
  const contents = { controls: bytes, frontend: Buffer.from(renderCliFrontend(metadata, sourceSha256)),
    handshake: Buffer.from(`${JSON.stringify(handshake, null, 2)}\n`) };
  const outputs = cliGeneratedOutputs(contents);
  const drifted = [];
  for (const [relative, expected] of outputs) {
    let actual;
    try { actual = await readFile(path.join(root, relative)); }
    catch (error) { if (error.code !== "ENOENT") throw error; }
    if (!actual?.equals(expected)) drifted.push(relative);
  }
  if (checkOnly && drifted.length) throw new Error(`Core-derived CLI frontend drifted: ${drifted.join(", ")}`);
  if (!checkOnly) for (const [relative, expected] of outputs) if (drifted.includes(relative)) await writeFile(path.join(root, relative), expected);
  return { action: checkOnly ? "check" : "generate", status: "ok", source_sha256: sourceSha256, changed: checkOnly ? [] : drifted };
}

if (process.argv[1] && import.meta.url === pathToFileURL(path.resolve(process.argv[1])).href) {
  const args = process.argv.slice(2);
  if (args.length > 1 || args.length === 1 && args[0] !== "--check") throw new Error("usage: node scripts/generate-cli-frontend.mjs [--check]");
  generateCliFrontend(ROOT, { checkOnly: args[0] === "--check" }).then((result) => process.stdout.write(`${JSON.stringify(result)}\n`)).catch((error) => {
    process.stderr.write(`${error.message}\n`); process.exitCode = 1;
  });
}
