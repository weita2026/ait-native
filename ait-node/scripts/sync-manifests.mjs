#!/usr/bin/env node

import { readFile, writeFile } from "node:fs/promises";
import path from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import {
  readCoreBinding,
  readBindingCommit,
} from "../src/contract.js";
import { resolveNativeManifest } from "./native-build.mjs";
import { readCargoPackageVersion } from "./cargo-version.mjs";

const DEFAULT_ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");

export function npmTarballName(packageName, version) {
  const match = /^@([^/]+)\/([^/]+)$/.exec(packageName ?? "");
  if (match === null) {
    throw new Error(`invalid scoped npm package name: ${JSON.stringify(packageName)}`);
  }
  return `${match[1]}-${match[2]}-${version}.tgz`;
}

async function readJsonFile(filePath, label) {
  let raw;
  try {
    raw = await readFile(filePath, "utf8");
  } catch (error) {
    throw new Error(`failed to read ${label} (${filePath}): ${error.message}`, { cause: error });
  }
  let parsed;
  try {
    parsed = JSON.parse(raw);
  } catch (error) {
    throw new Error(`${label} must contain valid JSON: ${error.message}`, { cause: error });
  }
  if (parsed === null || typeof parsed !== "object" || Array.isArray(parsed)) {
    throw new Error(`${label} must contain a JSON object`);
  }
  return { raw, parsed };
}

function validateOptionalDependencies(packageJson, payloads) {
  const expected = Object.fromEntries(
    payloads
      .map((payload) => [payload.package, true])
      .sort(([left], [right]) => left.localeCompare(right)),
  );
  const actual = packageJson.optionalDependencies;
  if (
    actual === null ||
    typeof actual !== "object" ||
    Array.isArray(actual) ||
    JSON.stringify(Object.keys(actual).sort()) !== JSON.stringify(Object.keys(expected)) ||
    Object.keys(expected).length !== 6
  ) {
    throw new Error(
      "package.json optionalDependencies must identify the six platform payloads",
    );
  }
}

export async function syncDerivedManifests(
  rootDir = DEFAULT_ROOT,
  { checkOnly = false } = {},
) {
  const { raw: packageRaw, parsed: packageJson } = await readJsonFile(
    path.join(rootDir, "package.json"),
    "package.json",
  );
  if (typeof packageJson.name !== "string" || packageJson.name.length === 0) {
    throw new Error("package.json name must be a non-empty string");
  }
  const selected = await resolveNativeManifest(rootDir);
  const version = readCargoPackageVersion(selected.manifestPath);
  if (typeof packageJson.description !== "string" || packageJson.description.length === 0) {
    throw new Error("package.json description must be a non-empty string");
  }

  const coreBinding = readCoreBinding(rootDir);
  if (coreBinding.source !== "ait-external.toml") {
    throw new Error("sync-manifests requires ait-external.toml in the repository root");
  }

  const contractPath = path.join(rootDir, "lib", "npm-payload-contract.json");
  const { raw: contractRaw, parsed: contract } = await readJsonFile(
    contractPath,
    "lib/npm-payload-contract.json",
  );
  if (
    contract.schema !== "ait.node.napi-platform-packages/v2" ||
    !Array.isArray(contract.payloads) ||
    contract.payloads.length !== 6
  ) {
    throw new Error("lib/npm-payload-contract.json has an unsupported schema or payload count");
  }
  validateOptionalDependencies(packageJson, contract.payloads);
  for (const [index, payload] of contract.payloads.entries()) {
    readBindingCommit(payload, `npm payload ${index}`);
  }
  const expectedPackage = {
    ...packageJson,
    version,
    optionalDependencies: Object.fromEntries(contract.payloads.map((payload) => [payload.package, version])),
  };

  const nextContract = {
    ...contract,
    family_version: version,
    top_level_package: packageJson.name,
    payloads: contract.payloads.map(({ binding_snapshot, binding_commit, ...payload }) => ({
      ...payload,
      version,
      binding_commit: coreBinding.commit,
    })),
  };

  const payloadByTarget = new Map(
    nextContract.payloads.map((payload) => [payload.target, payload]),
  );

  const releasePath = path.join(rootDir, "ait-release.json");
  const { raw: releaseRaw, parsed: releaseJson } = await readJsonFile(
    releasePath,
    "ait-release.json",
  );
  if (
    releaseJson.schema !== "ait.release.adapter/v1" ||
    !Array.isArray(releaseJson.components) ||
    releaseJson.components.length !== 1 ||
    releaseJson.components[0]?.id !== "ait-node" ||
    !Array.isArray(releaseJson.components[0]?.artifacts)
  ) {
    throw new Error("ait-release.json has an unsupported schema or component structure");
  }

  const component = releaseJson.components[0];
  const nextArtifacts = component.artifacts.map((artifact) => {
    if (artifact.kind === "npm-napi-envelope") {
      return {
        ...artifact,
        path: `dist/${npmTarballName(packageJson.name, version)}`,
      };
    }
    if (artifact.kind === "npm-napi-addon") {
      const payload = payloadByTarget.get(artifact.target);
      if (payload === undefined) {
        throw new Error(`ait-release.json artifact has unsupported target ${artifact.target}`);
      }
      return {
        ...artifact,
        path: `dist/npm-addons/${npmTarballName(payload.package, version)}`,
      };
    }
    throw new Error(`ait-release.json has unsupported artifact kind ${artifact.kind}`);
  });

  const nextReleaseJson = {
    ...releaseJson,
    package: {
      ...releaseJson.package,
      name: packageJson.name,
      version,
      description: packageJson.description,
    },
    components: [
      {
        ...component,
        artifacts: nextArtifacts,
      },
    ],
  };

  const targets = [
    {
      relative: "package.json",
      filePath: path.join(rootDir, "package.json"),
      actual: packageRaw,
      expected: `${JSON.stringify(expectedPackage, null, 2)}\n`,
    },
    {
      relative: "lib/npm-payload-contract.json",
      filePath: contractPath,
      actual: contractRaw,
      expected: `${JSON.stringify(nextContract, null, 2)}\n`,
    },
    {
      relative: "ait-release.json",
      filePath: releasePath,
      actual: releaseRaw,
      expected: `${JSON.stringify(nextReleaseJson, null, 2)}\n`,
    },
  ];

  const drifted = targets
    .filter((entry) => entry.actual !== entry.expected)
    .map((entry) => entry.relative);

  if (checkOnly) {
    if (drifted.length > 0) {
      throw new Error(
        `derived release manifests drifted from selected Cargo / ait-external.toml: ${drifted.join(", ")}`,
      );
    }
    return {
      action: "check",
      status: "ok",
      version,
      binding_commit: coreBinding.commit,
      drifted: [],
    };
  }

  for (const entry of targets) {
    if (entry.actual !== entry.expected) {
      await writeFile(entry.filePath, entry.expected, "utf8");
    }
  }
  return {
    action: "sync",
    status: "ok",
    version,
    binding_commit: coreBinding.commit,
    changed: drifted,
  };
}

async function main() {
  const args = process.argv.slice(2);
  if (args.length > 1 || (args.length === 1 && args[0] !== "--check")) {
    throw new Error("usage: node scripts/sync-manifests.mjs [--check]");
  }
  const checkOnly = args[0] === "--check";
  const result = await syncDerivedManifests(DEFAULT_ROOT, { checkOnly });
  process.stdout.write(`${JSON.stringify(result)}\n`);
}

if (
  process.argv[1] !== undefined &&
  import.meta.url === pathToFileURL(path.resolve(process.argv[1])).href
) {
  main().catch((error) => {
    process.stderr.write(`${error.message}\n`);
    process.exitCode = 1;
  });
}
