import { readFileSync } from "node:fs";
import { PACKAGE_VERSION } from "./contract.js";
import { NativeResolutionError } from "./errors.js";

const METADATA_URL = new URL("../lib/cli-control-metadata.json", import.meta.url);
let cached;

function record(value) {
  return value !== null && typeof value === "object" && !Array.isArray(value);
}

export function validateCliMetadata(value) {
  const control = (completion, command) => record(completion) && completion.exit_code === 0
    && record(completion.result) && completion.result.contract === "ait-cli-result/v2"
    && completion.result.command === command && completion.result.outcome === "ok" && record(completion.result.data);
  const usage = value?.controls?.usage;
  const versionData = value?.controls?.version?.result?.data;
  const validVersionData =
    record(versionData) &&
    typeof versionData.program === "string" &&
    versionData.program.length > 0 &&
    (versionData.version === undefined ||
      (typeof versionData.version === "string" && versionData.version.length > 0));
  if (!record(value) || value.schema !== "ait.language-cli-inventory/v1" ||
      value.result_contract !== "ait-cli-result/v2" ||
      value.source_path !== "rust/crates/ait-cli/src/main_app/cli_args.rs" ||
      !/^[a-f0-9]{64}$/.test(value.source_sha256) || !Array.isArray(value.commands) ||
      !record(value.controls?.help) || !control(value.controls.version, "version") ||
      !validVersionData ||
      !control(value.controls.help[""], "help") ||
      !Object.values(value.controls.help).every((completion) => control(completion, "help")) ||
      !record(usage) || usage.exit_code !== 2 || !record(usage.codes) || !Array.isArray(usage.kinds) ||
      !Array.isArray(usage.removed_output_options) || !Array.isArray(usage.redaction?.sensitive_option_names) ||
      typeof usage.redaction?.replacement !== "string" || !record(value.native_requests?.napi) ||
      !record(value.native_requests.sources)) {
    throw new NativeResolutionError("Core-generated CLI control metadata has an unsupported contract");
  }
  return value;
}

export function loadCliMetadata() {
  if (cached !== undefined) return cached;
  let value;
  try {
    value = JSON.parse(readFileSync(METADATA_URL, "utf8"));
  } catch (cause) {
    throw new NativeResolutionError("Core-generated CLI control metadata is unavailable; reinstall the matching package", { cause });
  }
  cached = validateCliMetadata(value);
  return cached;
}

export function cliCommandDescriptor(path) {
  if (["snapshot", "line"].includes(path[0])) return undefined;
  const target = path;
  return loadCliMetadata().commands.find((entry) =>
    entry.path[0] === "ait" && entry.path.length === target.length + 1 &&
    target.every((part, index) => part === entry.path[index + 1]));
}

export function cliCanonicalPath(path) {
  const target = [...path];
  if (target[0] === "snapshot") {
    target[0] = "commit";
    if (target[1] === "create") target.splice(1, 1);
  }
  if (target[0] === "line") target[0] = "branch";
  return target;
}

export function cliHelpCompletion(path = []) {
  const target = cliCommandDescriptor(path)?.path.slice(1) ?? path;
  const completion = loadCliMetadata().controls.help[target.join(".")];
  if (!record(completion)) throw new NativeResolutionError("Core-generated CLI help target is unavailable");
  return completion;
}

export function resolveCliVersionCompletion(
  versionCompletion = loadCliMetadata().controls.version,
  version = PACKAGE_VERSION,
) {
  return {
    ...versionCompletion,
    result: {
      ...versionCompletion.result,
      data: {
        ...versionCompletion.result.data,
        version,
      },
    },
  };
}

export function resolveCliMetadata(
  metadata = loadCliMetadata(),
  version = PACKAGE_VERSION,
) {
  return {
    ...metadata,
    controls: {
      ...metadata.controls,
      version: resolveCliVersionCompletion(metadata.controls.version, version),
    },
  };
}

export function cliVersionCompletion() {
  return resolveCliVersionCompletion(loadCliMetadata().controls.version, PACKAGE_VERSION);
}

export function redactCliInvocation(tokens) {
  const { sensitive_option_names: sensitive, replacement } = loadCliMetadata().controls.usage.redaction;
  let hideNext = false;
  let options = true;
  return tokens.map((token) => {
    if (hideNext) { hideNext = false; return replacement; }
    if (token === "--") options = false;
    const match = /^--([^=]+)(?:=(.*))?$/.exec(token);
    if (!options || !match || !sensitive.includes(match[1].toLowerCase())) return redactCliText(token);
    if (match[2] !== undefined) return `--${match[1]}=${replacement}`;
    hideNext = true;
    return token;
  });
}

export function redactCliText(text) {
  const { sensitive_option_names: sensitive, replacement } = loadCliMetadata().controls.usage.redaction;
  return text.replace(/(:\/\/)[^\s/?#"']*@/g, `$1${replacement}@`)
    .replace(new RegExp(`(^|[\\s'"\u0060(])(--(?:${sensitive.join("|")}))(=|\\s+)(?:"[^"]*"|'[^']*'|[^\\s'"\u0060]+)`, "gi"),
      (_match, boundary, option, separator) => `${boundary}${option}${separator}${replacement}`);
}

// These are Core's generated parser controls, used before the addon is loadable.
// Domain results are never constructed or projected here.
export function cliUsageCompletion(failure) {
  const usage = loadCliMetadata().controls.usage;
  const invalid = (message) => ({ result: { contract: loadCliMetadata().result_contract,
    command: usage.command, outcome: "error", data: { operation_started: false },
    error: { code: "USAGE_ERROR", message } }, exit_code: usage.exit_code });
  if (!usage.kinds.includes(failure.kind)) return invalid("Unknown native usage failure kind.");
  const unavailable = failure.kind === "unavailable_frontend_operation";
  if (unavailable && cliCommandDescriptor(failure.targetPath)?.facade?.availability.node !== false) {
    return invalid("The requested frontend refusal has no registered unavailable operation.");
  }
  const details = { kind: failure.kind, target_path: failure.targetPath };
  for (const key of ["argument", "value", "constraints"]) {
    if (typeof failure[key] === "string") details[key] = redactCliText(failure[key]);
    else if (failure[key] !== undefined) details[key] = failure[key];
  }
  if (failure.correctedInvocation !== undefined) {
    details.corrected_invocation = redactCliInvocation(failure.correctedInvocation);
  }
  return {
    result: {
      contract: loadCliMetadata().result_contract,
      command: unavailable ? failure.targetPath.join(".") : usage.command,
      outcome: "error",
      data: { operation_started: false },
      // Core's usage completion uses USAGE_ERROR for ordinary parser failures.
      error: { code: usage.codes[failure.kind] ?? "USAGE_ERROR", message: redactCliText(failure.message), details },
    },
    exit_code: usage.exit_code,
  };
}

