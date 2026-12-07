import { readFileSync } from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

export const LANGUAGE_BINDING_CONTRACT = "ait.language.binding.v1";

const DEFAULT_ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const SEMVER_PATTERN =
  /^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)(?:-[0-9A-Za-z.-]+)?(?:\+[0-9A-Za-z.-]+)?$/;

// Metadata can be read before the addon loads. Compare only typed source pins.
const SOURCE_COMMIT_ID = /^(?:SNP|CMT)-([0-9a-fA-F]{12})$/;
const CANONICAL_COMMIT_ID = /^CMT-([0-9a-fA-F]{12})$/;

function sourceCommitDigits(value) {
  return typeof value === "string" && value.length === 16
    ? SOURCE_COMMIT_ID.exec(value)?.[1]?.toUpperCase()
    : undefined;
}

export function sameSourceCommit(left, right) {
  const digits = sourceCommitDigits(left);
  return digits !== undefined && digits === sourceCommitDigits(right);
}

export function normalizeCommitId(
  value,
  prefix = "CMT",
  { canonicalOnly = false, label = "commit ID" } = {},
) {
  if (typeof value !== "string" || value.length !== 16) {
    throw new Error(`invalid ${label}: expected 16-character commit ID`);
  }
  const match = (canonicalOnly ? CANONICAL_COMMIT_ID : SOURCE_COMMIT_ID).exec(value);
  if (match === null) {
    throw new Error(`invalid ${label}: ${JSON.stringify(value)}`);
  }
  return `${prefix}-${match[1].toUpperCase()}`;
}

export function resolveDualCommit(
  record,
  { commitKey = "commit", snapshotKey = "snapshot", label = "record" } = {},
) {
  if (record === null || typeof record !== "object" || Array.isArray(record)) {
    throw new Error(`${label} must be an object`);
  }
  const hasCommit = Object.hasOwn(record, commitKey);
  const hasSnapshot = Object.hasOwn(record, snapshotKey);
  if (!hasCommit && !hasSnapshot) {
    throw new Error(`${label} must declare ${commitKey} or ${snapshotKey}`);
  }
  const commitValue = hasCommit
    ? normalizeCommitId(record[commitKey], "CMT", {
        canonicalOnly: true,
        label: `${label}.${commitKey}`,
      })
    : null;
  const snapshotValue = hasSnapshot
    ? normalizeCommitId(record[snapshotKey], "SNP", {
        canonicalOnly: false,
        label: `${label}.${snapshotKey}`,
      })
    : null;
  if (
    commitValue !== null &&
    snapshotValue !== null &&
    !sameSourceCommit(commitValue, snapshotValue)
  ) {
    throw new Error(`${label} has conflicting ${commitKey} and ${snapshotKey}`);
  }
  const selected = commitValue ?? snapshotValue;
  return {
    commit: normalizeCommitId(selected, "CMT", { label }),
    snapshot: normalizeCommitId(selected, "SNP", { label }),
  };
}

export function readBindingCommit(record, label = "binding provenance") {
  return resolveDualCommit(record, {
    commitKey: "binding_commit",
    snapshotKey: "binding_snapshot",
    label,
  }).commit;
}

export function bindingFieldKeys(record) {
  if (record === null || typeof record !== "object") return [];
  return ["binding_commit", "binding_snapshot"].filter((key) => Object.hasOwn(record, key));
}

export function resolveDualBranch(
  record,
  { branchKey = "branch", lineKey = "line", required = true, label = "record" } = {},
) {
  if (record === null || typeof record !== "object" || Array.isArray(record)) {
    throw new Error(`${label} must be an object`);
  }
  const hasBranch = Object.hasOwn(record, branchKey);
  const hasLine = Object.hasOwn(record, lineKey);
  if (!hasBranch && !hasLine) {
    if (required) {
      throw new Error(`${label} must declare ${branchKey} or ${lineKey}`);
    }
    return undefined;
  }
  const requireNonEmpty = (key) => {
    const value = record[key];
    if (typeof value !== "string" || value.trim().length === 0) {
      throw new Error(`${label}.${key} must be a non-empty string`);
    }
    return value;
  };
  const branchValue = hasBranch ? requireNonEmpty(branchKey) : undefined;
  const lineValue = hasLine ? requireNonEmpty(lineKey) : undefined;
  if (
    branchValue !== undefined &&
    lineValue !== undefined &&
    branchValue !== lineValue
  ) {
    throw new Error(`${label} has conflicting ${branchKey} and ${lineKey}`);
  }
  return branchValue ?? lineValue;
}

function stripTomlComment(line) {
  let inString = false;
  let escaped = false;
  for (let index = 0; index < line.length; index += 1) {
    const ch = line[index];
    if (escaped) {
      escaped = false;
      continue;
    }
    if (inString) {
      if (ch === "\\") escaped = true;
      else if (ch === '"') inString = false;
      continue;
    }
    if (ch === '"') {
      inString = true;
    } else if (ch === "#") {
      return line.slice(0, index);
    }
  }
  return line;
}

function parseTomlValue(raw, label) {
  if (raw.startsWith('"')) {
    try {
      const value = JSON.parse(raw);
      if (typeof value === "string") return value;
    } catch {
      // Fall through to explicit error below.
    }
    throw new Error(`invalid TOML string in ${label}: ${raw}`);
  }
  if (/^-?\d+$/.test(raw)) {
    const value = Number(raw);
    if (!Number.isSafeInteger(value)) {
      throw new Error(`integer overflow in ${label}: ${raw}`);
    }
    return value;
  }
  if (raw === "true") return true;
  if (raw === "false") return false;
  throw new Error(`unsupported TOML value in ${label}: ${raw}`);
}

function navigateTomlContainer(root, segments, isArrayTable, label) {
  let current = root;
  for (let index = 0; index < segments.length; index += 1) {
    const key = segments[index];
    const last = index === segments.length - 1;
    if (last) {
      if (isArrayTable) {
        if (!Object.hasOwn(current, key)) {
          current[key] = [];
        } else if (!Array.isArray(current[key])) {
          throw new Error(`${label} redefines table ${segments.join(".")} as array`);
        }
        const entry = {};
        current[key].push(entry);
        return entry;
      }
      if (!Object.hasOwn(current, key)) {
        current[key] = {};
      } else if (Array.isArray(current[key]) || typeof current[key] !== "object") {
        throw new Error(`${label} redefines ${segments.join(".")}`);
      }
      return current[key];
    }
    if (!Object.hasOwn(current, key)) {
      current[key] = {};
    }
    const next = current[key];
    if (Array.isArray(next)) {
      if (next.length === 0) {
        throw new Error(`${label} references empty array table ${key}`);
      }
      current = next[next.length - 1];
    } else if (next !== null && typeof next === "object") {
      current = next;
    } else {
      throw new Error(`${label} traverses non-table ${key}`);
    }
  }
  return current;
}

export function parseTomlDocument(source, label = "TOML document") {
  if (typeof source !== "string") {
    throw new Error(`${label} must be a string`);
  }
  const root = {};
  let current = root;
  for (const rawLine of source.split(/\r?\n/)) {
    const line = stripTomlComment(rawLine).trim();
    if (line.length === 0) continue;
    const arrayMatch = line.match(/^\[\[([A-Za-z0-9_.-]+)\]\]$/);
    if (arrayMatch !== null) {
      const segments = arrayMatch[1].split(".");
      current = navigateTomlContainer(root, segments, true, label);
      continue;
    }
    const tableMatch = line.match(/^\[([A-Za-z0-9_.-]+)\]$/);
    if (tableMatch !== null) {
      const segments = tableMatch[1].split(".");
      current = navigateTomlContainer(root, segments, false, label);
      continue;
    }
    const kvMatch = line.match(/^([A-Za-z0-9_-]+)\s*=\s*(.+)$/);
    if (kvMatch === null) {
      throw new Error(`invalid TOML syntax in ${label}: ${line}`);
    }
    const [, key, rawValue] = kvMatch;
    if (Object.hasOwn(current, key)) {
      throw new Error(`duplicate key ${key} in ${label}`);
    }
    current[key] = parseTomlValue(rawValue.trim(), `${label}.${key}`);
  }
  return root;
}

export function validatePackageVersion(version, label = "package.json version") {
  if (typeof version !== "string" || !SEMVER_PATTERN.test(version)) {
    throw new Error(`${label} must be a non-empty SemVer string`);
  }
  return version;
}

export function readPackageVersion(rootDir = DEFAULT_ROOT) {
  const packagePath = path.join(rootDir, "package.json");
  let pkg;
  try {
    pkg = JSON.parse(readFileSync(packagePath, "utf8"));
  } catch (error) {
    throw new Error(`failed to read ${packagePath}: ${error.message}`, { cause: error });
  }
  if (pkg === null || typeof pkg !== "object" || Array.isArray(pkg)) {
    throw new Error(`${packagePath} must contain a JSON object`);
  }
  return validatePackageVersion(pkg.version, `${packagePath} version`);
}

function readExternalManifestCore(manifestPath) {
  const doc = parseTomlDocument(readFileSync(manifestPath, "utf8"), "ait-external.toml");
  const externals = Array.isArray(doc.external) ? doc.external : [];
  const matches = externals.filter((entry) => entry?.name === "ait-core");
  if (matches.length !== 1) {
    throw new Error("ait-external.toml must declare exactly one ait-core entry");
  }
  const entry = matches[0];
  if (Object.hasOwn(entry, "version")) {
    throw new Error("ait-external.toml ait-core must not declare a version field");
  }
  if (
    entry.repo_name !== "ait-core" ||
    entry.repository_index !== 0 ||
    entry.materialize_to !== ".ait-external/ait-core" ||
    entry.license !== "Apache-2.0"
  ) {
    throw new Error("ait-external.toml ait-core identity fields are invalid");
  }
  const rust = entry.bindings?.rust;
  if (
    rust?.kind !== "cargo-path" ||
    rust?.path !== "rust/crates/ait-napi" ||
    rust?.package !== "ait-napi"
  ) {
    throw new Error("ait-external.toml ait-core rust binding is invalid");
  }
  const { commit, snapshot } = resolveDualCommit(entry, {
    label: "ait-external.toml ait-core",
  });
  const branch = resolveDualBranch(entry, {
    label: "ait-external.toml ait-core",
  });
  return { source: "ait-external.toml", commit, snapshot, branch };
}

function readPayloadContractCore(contractPath) {
  let contract;
  try {
    contract = JSON.parse(readFileSync(contractPath, "utf8"));
  } catch (error) {
    throw new Error(`failed to read ${contractPath}: ${error.message}`, { cause: error });
  }
  if (!Array.isArray(contract?.payloads) || contract.payloads.length === 0) {
    throw new Error(`${contractPath} must declare non-empty payloads`);
  }
  let reference = null;
  for (const [index, payload] of contract.payloads.entries()) {
    const normalized = readBindingCommit(payload, `npm-payload-contract.json payloads[${index}]`);
    if (reference === null) {
      reference = normalized;
    } else if (!sameSourceCommit(reference, normalized)) {
      throw new Error(
        `npm-payload-contract.json payloads[${index}] binding differs from ${reference}`,
      );
    }
  }
  return {
    source: "lib/npm-payload-contract.json",
    commit: normalizeCommitId(reference, "CMT"),
    snapshot: normalizeCommitId(reference, "SNP"),
    branch: null,
  };
}

export function readCoreBinding(rootDir = DEFAULT_ROOT) {
  const manifestPath = path.join(rootDir, "ait-external.toml");
  try {
    readFileSync(manifestPath, "utf8");
  } catch (error) {
    if (error?.code === "ENOENT") {
      return readPayloadContractCore(path.join(rootDir, "lib", "npm-payload-contract.json"));
    }
    throw error;
  }
  return readExternalManifestCore(manifestPath);
}

export const PACKAGE_VERSION = readPackageVersion();
const CORE_BINDING = readCoreBinding();
export const CORE_BINDING_SNAPSHOT = CORE_BINDING.snapshot;
export const CORE_BINDING_COMMIT = CORE_BINDING.commit;
export const CORE_BINDING_BRANCH = CORE_BINDING.branch;
