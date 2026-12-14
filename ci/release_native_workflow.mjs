// Consume native workflow results. These checks add no workflow authority.
import { createHash } from "node:crypto";
import { lstatSync, readFileSync, realpathSync, writeFileSync } from "node:fs";
import { isDeepStrictEqual } from "node:util";
import { gzipSync, gunzipSync, inflateRawSync } from "node:zlib";
import { isBomCutoverVersion, nativeCommitId, parseExternalRows, validateExternalRowSchema } from "./release_runner_dependency.mjs";

const SNAPSHOT = /^SNP-[0-9A-F]{12}$/;
const COMMIT = /^CMT-[0-9A-F]{12}$/;
const TASK = /^[A-Z]+T-[0-9]+$/;
const IDENTITY_KEYS = ["repository_index", "package_hash", "worker_job_index", "base_snapshot_id", "revision_snapshot_id"];
const TARGET_KEYS = ["target_line", "target_line_id"];
const PUBLIC_TARGET_KEYS = ["target_branch", "target_branch_id"];
const PUBLIC_PACKAGE_KEYS = ["repository_index", "package_hash", "worker_job_index", "base_commit_id", "revision_commit_id"];
const isVocabularyEnvelope = value => typeof value?.contract === "string" && value.contract.startsWith("ait-cli-result/");
const CLI_METADATA_BEGIN = Buffer.from("AIT_CLI_METADATA_V1_BEGIN\0");
export const CLI_INVENTORY_PATHS = Object.freeze({
  core: "rust/crates/ait-cli/tests/fixtures/language_cli_inventory.json",
  node: "lib/cli-control-metadata.json",
  python: "src/ait_python/_cli_metadata.json.gz",
});
export const CORE_CLI_CONFORMANCE_PATH = "rust/crates/ait-cli/tests/fixtures/cli_result_conformance.json";
export const CLI_INVENTORY_VERSION_MARKER = "$CARGO_PKG_VERSION";
const MAX_CLI_INVENTORY_BYTES = 32 * 1024 * 1024;
const CLI_INVENTORY_UTF8 = new TextDecoder("utf-8", { fatal: true, ignoreBOM: true });

export function cliInventoryText(bytes, compressed) {
  if (!compressed) return CLI_INVENTORY_UTF8.decode(bytes);
  // The packed Python inventory has one gzip member with a fixed header.
  if (bytes.length <= 18 || !bytes.subarray(0, 8).equals(Buffer.from("1f8b080000000000", "hex"))) {
    throw new Error("Python CLI inventory has an unexpected gzip header");
  }
  const payload = bytes.subarray(10, -8);
  const { engine } = inflateRawSync(payload, { info: true, maxOutputLength: MAX_CLI_INVENTORY_BYTES });
  if (engine.bytesWritten !== payload.length) throw new Error("Python CLI inventory has extra gzip data");
  return CLI_INVENTORY_UTF8.decode(gunzipSync(bytes, { maxOutputLength: MAX_CLI_INVENTORY_BYTES }));
}

export function projectCliInventoryAsset(bytes, from, to, compressed) {
  const text = cliInventoryText(bytes, compressed);
  const projected = projectCoreCliInventoryVersion(text, from, to);
  if (projected === text) return bytes;
  if (!compressed) return Buffer.from(projected);
  const encoded = gzipSync(projected, { level: 6 });
  return Buffer.concat([bytes.subarray(0, 10), encoded.subarray(10)]);
}

export function projectCoreCliInventoryVersion(text, from, to) {
  const metadata = JSON.parse(text);
  const control = metadata?.controls?.version;
  const result = control?.result;
  const version = projectCliVersionValue(result, from, to);
  if (metadata?.schema !== "ait.language-cli-inventory/v1" ||
      metadata.source_path !== "rust/crates/ait-cli/src/main_app/cli_args.rs" ||
      !/^[0-9a-f]{64}$/.test(metadata.source_sha256 ?? "") ||
      !Array.isArray(metadata.commands) ||
      control?.exit_code !== 0 || result?.contract !== metadata.result_contract ||
      !["ait-cli-result/v1", "ait-cli-result/v2"].includes(result?.contract) ||
      result.command !== "version" || result.outcome !== "ok" || result.data?.program !== "ait" ||
      version === null) {
    throw new Error("Core CLI inventory version authority differs");
  }
  return projectVersionResult(text, metadata, result, version, "Core CLI inventory");
}

export function projectCoreCliConformanceVersion(text, from, to) {
  const conformance = JSON.parse(text);
  const versions = Array.isArray(conformance?.vectors) ?
    conformance.vectors.filter(vector => vector?.id === "version" || vector?.kind === "version") : [];
  const [version] = versions;
  const result = version?.completion?.result;
  const projectedVersion = projectCliVersionValue(result, from, to);
  if (conformance?.schema !== "ait.cli-result-conformance/v1" ||
      conformance.event_contract !== "ait-cli-event/v1" || conformance.result_contract !== "ait-cli-result/v2" ||
      versions.length !== 1 || version.id !== "version" || version.kind !== "version" || version.completion?.exit_code !== 0 ||
      result?.contract !== conformance.result_contract || result.command !== "version" ||
      result.outcome !== "ok" || result.data?.program !== "ait" || projectedVersion === null) {
    throw new Error("Core CLI conformance version authority differs");
  }
  return projectVersionResult(text, conformance, result, projectedVersion, "Core CLI conformance");
}

function projectCliVersionValue(result, from, to) {
  const version = result?.data?.version;
  if ([from, to].includes(version)) return to;
  if (version === CLI_INVENTORY_VERSION_MARKER && result.contract === "ait-cli-result/v2" &&
      (isBomCutoverVersion(from) || isBomCutoverVersion(to))) return version;
  return null;
}

function projectVersionResult(text, document, result, to, authorityName) {
  // The generated result surrounds the version value with its CLI result
  // contract and program. Replace only these bytes, preserving the asset.
  const authority = /("command"\s*:\s*"version"\s*,\s*"contract"\s*:\s*"ait-cli-result\/v[12]"\s*,\s*"data"\s*:\s*\{\s*"program"\s*:\s*"ait"\s*,\s*"version"\s*:\s*")([^"\\]+)(")/g;
  const matches = [...text.matchAll(authority)];
  if (matches.length !== 1 || matches[0][2] !== result.data.version) {
    throw new Error(`${authorityName} version field is missing or ambiguous`);
  }
  const projected = text.replace(authority, (_match, prefix, _version, suffix) => prefix + to + suffix);
  result.data.version = to;
  if (!isDeepStrictEqual(JSON.parse(projected), document)) {
    throw new Error(`${authorityName} projection changed data outside the version authority`);
  }
  return projected;
}

// Read an explicitly versioned public result without projecting its data or
// changing embedded native objects. Pre-envelope readers remain source-bound.
export function readVocabularyResult(stdout, operation) {
  let result;
  try { result = JSON.parse(stdout); }
  catch { throw new Error("Public CLI output must contain one JSON result"); }
  return validateVocabularyResult(result, operation);
}

function vocabularyOperation(contract, operation) {
  return contract === "ait-cli-result/v1"
    ? operation.replace(/^commit\./, "snapshot.").replace(/^branch\./, "line.") : operation;
}

function validateVocabularyResult(result, operation) {
  if (!["ait-cli-result/v1", "ait-cli-result/v2"].includes(result?.contract)) {
    throw new Error("Unsupported public CLI result contract; retain its original producer");
  }
  if (typeof operation !== "string" || !operation || /^(snapshot|line)\./.test(operation)) {
    throw new Error("Public result reader requires its canonical operation");
  }
  const expected = vocabularyOperation(result.contract, operation);
  if (!result || typeof result !== "object" || Array.isArray(result) ||
      !["ok", "blocked", "partial", "error"].includes(result.outcome) ||
      !result.data || typeof result.data !== "object" || Array.isArray(result.data) ||
      !(result.command === expected || result.command === null && result.outcome === "error")) {
    throw new Error("Public CLI result does not match its versioned operation");
  }
  if ((result.outcome === "error" || Object.hasOwn(result, "error")) &&
      (!result.error || typeof result.error !== "object" || Array.isArray(result.error) ||
       typeof result.error.code !== "string" || !result.error.code || typeof result.error.message !== "string" || !result.error.message)) {
    throw new Error("Public CLI error is missing its native code or message");
  }
  if (result.error?.details !== undefined && (!result.error.details || typeof result.error.details !== "object" || Array.isArray(result.error.details))) {
    throw new Error("Public CLI error details must be an object");
  }
  if (Object.hasOwn(result, "next_action") && (!result.next_action || typeof result.next_action !== "object" || Array.isArray(result.next_action) ||
      typeof result.next_action.code !== "string" || !result.next_action.code ||
      ["command", "message"].some(key => Object.hasOwn(result.next_action, key) && result.next_action[key] !== null && typeof result.next_action[key] !== "string"))) {
    throw new Error("Public CLI next action is invalid");
  }
  return result;
}

export function externalStatus(result) {
  const envelope = isVocabularyEnvelope(result) ? validateVocabularyResult(result, "external.status") : null;
  const data = envelope ? envelope.data : result;
  if (envelope ? envelope.outcome !== "ok" || envelope.error :
    data?.command !== "external status" || Object.hasOwn(data, "contract")) {
    throw new Error("Native external status does not prove source materialization");
  }
  if (!Array.isArray(data.externals) || !Array.isArray(data.lock_drifts)) {
    throw new Error("Native external status has no dependency or lock inventory");
  }
  const current = envelope?.contract === "ait-cli-result/v2";
  // The existing dependency checks use native IDs. Project just the declared
  // row pin for those checks and retain the producer's original capture.
  const externals = data.externals.map(row => {
    if (!row || typeof row !== "object" || Array.isArray(row) || Object.hasOwn(row, current ? "snapshot" : "commit_id")) {
      throw new Error("Native external status mixes versioned pin fields");
    }
    const { snapshot, commit_id, ...fields } = row;
    const pin = nativeCommitId(current ? commit_id : snapshot);
    if (!pin) throw new Error("Native external status contains an invalid dependency pin");
    return { ...fields, snapshot: pin };
  });
  return { externals, lock_drifts: data.lock_drifts };
}

export function verifyRehearsalExternalLock(file, { name, branch, commit, allowRecordedLegacy = false }) {
  if (!COMMIT.test(commit)) throw new Error("Rehearsal external lock requires an expected CMT- commit");
  const direct = parseExternalRows(file, "node", { requireWriterSyntax: true }).filter(row => (row.parent_path ?? "") === "");
  if (direct.length !== 1 || direct[0].name !== name) {
    throw new Error("Rehearsal external lock must contain the one expected direct dependency");
  }
  const row = direct[0];
  const { pin, branch: lockedBranch } = validateExternalRowSchema(row, { context: "Rehearsal external lock" });
  if (!Object.hasOwn(row, "commit") &&
      !(allowRecordedLegacy && Object.hasOwn(row, "line") && SNAPSHOT.test(row.snapshot))) {
    throw new Error("Rehearsal external lock must use canonical branch/commit fields");
  }
  if (lockedBranch !== branch || nativeCommitId(pin) !== nativeCommitId(commit)) {
    throw new Error("Rehearsal external lock branch or commit differs from the selected source");
  }
}

export function cliResultData(value, operation) {
  if (!isVocabularyEnvelope(value)) {
    if (value && Object.hasOwn(value, "contract") &&
        !(value.contract === "ait-agent-action/v1" && value.command === operation &&
          ["status", "task.start", "task.finish"].includes(operation))) {
      throw new Error(`Unsupported ${operation} result contract`);
    }
    return value;
  }
  const result = validateVocabularyResult(value, operation);
  if (result.outcome !== "ok" || result.error) throw new Error(`Public ${operation} did not succeed`);
  return result.data;
}

export function taskShowData(task) {
  return cliResultData(task, "task.show");
}

export function cliCollectionRows(value, operation) {
  const data = cliResultData(value, operation);
  if (!isVocabularyEnvelope(value)) {
    const rows = Array.isArray(data) ? data : operation === "branch.list" ? data?.lines : null;
    if (!Array.isArray(rows)) throw new Error(`Native ${operation} inventory is unavailable`);
    return rows;
  }
  const counts = value.contract === "ait-cli-result/v1" || ["plan.list", "remote.list"].includes(operation)
    ? data.collection : data;
  if (counts?.completeness !== "complete" || !Array.isArray(data.items) ||
      data.items.length !== counts.total || counts.shown !== counts.total) {
    throw new Error(`Native ${operation} inventory is incomplete`);
  }
  return data.items;
}

// Expanded CLI stdout has one explicit protocol. Historical captures retain
// their source-qualified readers below; a version string selects neither form.
export function parseNativeCliResult(stdout, command, stderr = "", contract = null) {
  if (typeof stdout !== "string" || !stdout.endsWith("\n")) {
    throw new Error("Native CLI result is incomplete");
  }
  const document = stdout.endsWith("\r\n") ? stdout.slice(0, -2) : stdout.slice(0, -1);
  if (document.includes("\n") || document.includes("\r")) {
    throw new Error("Native CLI stdout must contain one compact JSON result");
  }
  const value = readVocabularyResult(document, command);
  if (contract && value.contract !== contract) throw new Error("Native CLI result differs from the selected executable's contract");
  const diagnosticCommand = value.command ?? vocabularyOperation(value.contract, command);
  if (typeof stderr !== "string" || stderr && !stderr.endsWith("\n")) throw new Error("Native CLI diagnostics are incomplete");
  for (const line of stderr ? stderr.slice(0, -1).split("\n") : []) {
    let event;
    try { event = JSON.parse(line); }
    catch { throw new Error("Native CLI stderr must contain JSON diagnostic events"); }
    if (event?.contract !== "ait-cli-event/v1" || !(event.command === diagnosticCommand || event.command === null) ||
        !["info", "warning", "error"].includes(event.level) || typeof event.phase !== "string" || typeof event.message !== "string" ||
        Object.hasOwn(event, "details") && (!event.details || typeof event.details !== "object" || Array.isArray(event.details))) {
      throw new Error("Invalid Native CLI diagnostic event");
    }
  }
  return value;
}

export function embeddedCliMetadata(binary) {
  const begin = CLI_METADATA_BEGIN, end = Buffer.from("\0AIT_CLI_METADATA_V1_END");
  let selected = null;
  for (let offset = 0; (offset = binary.indexOf(begin, offset)) !== -1; offset += begin.length) {
    const start = offset + begin.length, stop = binary.indexOf(end, start);
    if (stop === -1) continue;
    const payload = binary.subarray(start, stop);
    let metadata;
    try { metadata = JSON.parse(new TextDecoder("utf-8", { fatal: true }).decode(payload)); }
    catch { continue; }
    if (payload.at(-1) !== 10 || metadata?.schema !== "ait.language-cli-inventory/v1" ||
        !["ait-cli-result/v1", "ait-cli-result/v2"].includes(metadata.result_contract) || metadata.source_path !== "rust/crates/ait-cli/src/main_app/cli_args.rs" ||
        !/^[0-9a-f]{64}$/.test(metadata.source_sha256 ?? "") || !Array.isArray(metadata.commands) ||
        ["help", "version", "usage"].some(key => !metadata.controls?.[key] || typeof metadata.controls[key] !== "object" || Array.isArray(metadata.controls[key]))) continue;
    if (selected && !selected.equals(payload)) throw new Error("Executable has conflicting valid CLI metadata frames");
    selected = Buffer.from(payload);
  }
  if (!selected) throw new Error("Executable has no valid CLI metadata frame");
  return selected;
}

export function embeddedCliContract(binary) {
  return binary.includes(CLI_METADATA_BEGIN) ? JSON.parse(embeddedCliMetadata(binary)).result_contract : null;
}

// Select controls from the bound candidate, never the operator's current CLI.
function sealedCliBytes(input) {
  const executable = input?.executables?.ait;
  if (!executable || !/^[a-f0-9]{64}$/.test(executable.sha256 ?? ""))
    throw new Error("Task controls require the bound candidate CLI digest");
  const stat = lstatSync(executable.path);
  if (!stat.isFile() || stat.isSymbolicLink()) throw new Error("Candidate CLI must be a regular file");
  const bytes = readFileSync(executable.path);
  if (createHash("sha256").update(bytes).digest("hex") !== executable.sha256)
    throw new Error("Task control candidate CLI changed");
  return bytes;
}

export function sealedCliInventory(input) {
  return JSON.parse(embeddedCliMetadata(sealedCliBytes(input)));
}

export function candidateTaskLifecycleCases(input) {
  const bytes = sealedCliBytes(input);
  // The original 1.2.1 candidate predates embedded inventories. Its existing
  // Quick captures belong only to this exact Core/candidate pair. A missing
  // frame on any other candidate is an error, never evidence of retirement.
  if (!bytes.includes(CLI_METADATA_BEGIN) && input.components?.core === "SNP-F6544D8EFE10" &&
      input.executables.ait.sha256 === "de57a5a745e9bafe59f068b2f539fb7efd424fcffceaf0b3b5894abb08467c6c")
    return ["ait.semantic.task.quick", "ait.semantic.task.finish.cleanup"];
  return taskLifecycleCases(JSON.parse(embeddedCliMetadata(bytes)));
}

export function historicalQuickInventory(inventory) {
  // Preserve the archived pre-envelope command table without adding current
  // fields to it. Any changed or unknown legacy table needs its own authority.
  return inventory !== null && typeof inventory === "object" && inventory.result_contract === undefined &&
    createHash("sha256").update(JSON.stringify(inventory)).digest("hex") ===
    "a7a70405c57fea88240fab7516e65fbeab0a370d19e3d1f0618a274741d7c7be";
}

export function taskLifecycleCases(inventory) {
  const historical = historicalQuickInventory(inventory);
  if (inventory?.schema !== "ait.language-cli-inventory/v1" || !Array.isArray(inventory.commands) ||
      (!historical && !["ait-cli-result/v1", "ait-cli-result/v2"].includes(inventory.result_contract)))
    throw new Error("Task controls require the verified Core CLI inventory");
  const available = command => {
    const rows = inventory.commands.filter(row => row.canonical_command === `task.${command}` ||
      JSON.stringify(row.path) === JSON.stringify(["ait", "task", command]));
    if (rows.length > 1 || rows.some(row => (!historical && (row.canonical_command !== `task.${command}` ||
        row.kind !== "command")) || row.hidden !== false ||
        JSON.stringify(row.path) !== JSON.stringify(["ait", "task", command])))
      throw new Error(`Core CLI inventory has an ambiguous task.${command} command`);
    return rows.length === 1;
  };
  if (!available("start") || !available("finish")) throw new Error("Core CLI inventory lacks Task start/finish");
  return [...(available("quick") ? ["ait.semantic.task.quick"] : ["ait.semantic.task.start", "ait.semantic.task.finish"]),
    "ait.semantic.task.finish.cleanup"];
}

export function localFinishReceipt(receipt) {
  if (receipt == null) return null;
  if (typeof receipt !== "object" || Array.isArray(receipt)) throw new Error("Invalid Local finish receipt");
  const publicOrdinal = Object.hasOwn(receipt, "finish_ordinal");
  const historicalOrdinal = Object.hasOwn(receipt, "land_ordinal");
  const ordinal = publicOrdinal ? receipt.finish_ordinal : receipt.land_ordinal;
  if (publicOrdinal && historicalOrdinal ||
      (publicOrdinal || historicalOrdinal) && (!Number.isSafeInteger(ordinal) || ordinal < 0)) {
    throw new Error("Invalid Local finish receipt ordinal");
  }
  const publicFields = ["target_branch", "target_branch_id", "result_commit_id", "pre_finish_target_commit_id"];
  if (!publicFields.some(key => Object.hasOwn(receipt, key))) {
    if (publicOrdinal) throw new Error("Invalid public Local finish receipt identity");
    return receipt;
  }
  const { target_branch, target_branch_id, result_commit_id, pre_finish_target_commit_id, finish_ordinal, ...native } = receipt;
  if (!publicFields.every(key => Object.hasOwn(receipt, key)) ||
      ["target_line", "target_line_id", "landed_snapshot_id", "pre_land_target_snapshot_id"].some(key => Object.hasOwn(native, key)) ||
      typeof target_branch !== "string" || !target_branch.trim() ||
      !(/^LNE-[0-9A-F]{8}$/.test(target_branch_id ?? "") || Number.isSafeInteger(target_branch_id) && target_branch_id >= 0) ||
      typeof result_commit_id !== "string" || !COMMIT.test(result_commit_id) ||
      pre_finish_target_commit_id !== null &&
        (typeof pre_finish_target_commit_id !== "string" || !COMMIT.test(pre_finish_target_commit_id))) {
    throw new Error("Invalid public Local finish receipt identity");
  }
  return { ...native, ...(publicOrdinal ? { land_ordinal: finish_ordinal } : {}),
    target_line: target_branch, target_line_id: target_branch_id,
    landed_snapshot_id: nativeCommitId(result_commit_id), pre_land_target_snapshot_id: nativeCommitId(pre_finish_target_commit_id) };
}

export function localFinishResultReceipt(data) {
  const receipt = localFinishReceipt(data.local_finish);
  if (data.task && Object.hasOwn(data.task, "local_finish") &&
      !isDeepStrictEqual(localFinishReceipt(data.task.local_finish), receipt)) {
    throw new Error("Local finish has conflicting root and Task receipts");
  }
  return receipt;
}

export function originalLocalSnapshot(task, taskId, expected = null) {
  task = taskShowData(task);
  const receipt = localFinishReceipt(task?.local_finish);
  if (task?.task_id !== taskId || task.status !== "completed" ||
      receipt?.task_id !== taskId || receipt.status !== "succeeded" ||
      typeof receipt.target_line !== "string" || !receipt.target_line ||
      !SNAPSHOT.test(receipt.landed_snapshot_id ?? "")) {
    throw new Error(`${taskId}: original successful Local finish receipt is unavailable`);
  }
  if (expected !== null && nativeCommitId(expected) !== receipt.landed_snapshot_id) {
    throw new Error(`${taskId}: original Local finish conflicts with the selected Snapshot`);
  }
  return receipt.landed_snapshot_id;
}

export function packageIdentity(value, { targetBound = false } = {}) {
  const index = n => Number.isSafeInteger(n) && n >= 0 && n <= 0xffffffff;
  const keys = targetBound ? [...IDENTITY_KEYS, ...TARGET_KEYS] : IDENTITY_KEYS;
  if (typeof targetBound !== "boolean" || !value || JSON.stringify(Object.keys(value).sort()) !== JSON.stringify([...keys].sort()) ||
      !index(value.repository_index) || !index(value.worker_job_index) ||
      !/^[0-9a-f]{64}$/.test(value.package_hash ?? "") ||
      !SNAPSHOT.test(value.base_snapshot_id ?? "") || !SNAPSHOT.test(value.revision_snapshot_id ?? "") ||
      targetBound && (typeof value.target_line !== "string" || !value.target_line.trim() || !/^LNE-[0-9A-F]{8}$/.test(value.target_line_id ?? ""))) {
    throw new Error("Native package identity must contain its exact declared candidate and target fields");
  }
  return Object.fromEntries(keys.map(key => [key, value[key]]));
}

export function samePackage(actual, expected, options) {
  return JSON.stringify(packageIdentity(actual, options)) === JSON.stringify(packageIdentity(expected, options));
}

export function repreparedPackageIdentity(previous, nextIdentity, options) {
  const before = packageIdentity(previous, options), after = packageIdentity(nextIdentity, options);
  for (const key of Object.keys(before).filter(key => key !== "worker_job_index")) {
    if (before[key] !== after[key]) throw new Error("Reprepare changed the original sealed package/Repository/base/revision");
  }
  // The verified archive hash includes its sealed manifest and author mode.
  if (before.worker_job_index >= after.worker_job_index) throw new Error("Reprepare must select a new native Job");
  return after;
}

export function workflowEnvelope(result, command, { targetBound = false } = {}) {
  if (!isVocabularyEnvelope(result)) {
    if (result && Object.hasOwn(result, "contract") && result.contract !== "ait-agent-action/v1") {
      throw new Error("Unsupported native workflow result contract");
    }
    return null;
  }
  const operation = command ? `workflow.${command}` : result.command;
  if (operation !== "workflow.ready" && operation !== "workflow.finish") {
    throw new Error("Public CLI result is not a package workflow operation");
  }
  const checked = validateVocabularyResult(result, operation);
  const retainedFinish = targetBound && checked.command === "workflow.finish" && checked.outcome === "error" &&
    checked.data.apply_status === "partial" && checked.data.closeout_status === "partial" &&
    checked.data.completion?.outcome === "confirmed";
  if (!retainedFinish && (checked.outcome === "error" || checked.error)) {
    throw new Error("Failed public workflow output cannot prove package identity");
  }
  return checked;
}

function nativePackageComparison(pin, envelope, options) {
  if (envelope?.contract !== "ait-cli-result/v2") return packageIdentity(pin, options);
  const keys = options.targetBound ? [...PUBLIC_PACKAGE_KEYS, ...PUBLIC_TARGET_KEYS] : PUBLIC_PACKAGE_KEYS;
  if (!pin || JSON.stringify(Object.keys(pin).sort()) !== JSON.stringify([...keys].sort())) {
    throw new Error("Public package pin must contain the exact Repository/hash/Job/base commit/revision commit tuple");
  }
  if (typeof pin.base_commit_id !== "string" || !COMMIT.test(pin.base_commit_id) ||
      typeof pin.revision_commit_id !== "string" || !COMMIT.test(pin.revision_commit_id)) {
    throw new Error("Public package pin requires canonical base and revision commit IDs");
  }
  // Use the existing Native comparison tuple in memory.
  return packageIdentity({
    repository_index: pin.repository_index,
    package_hash: pin.package_hash,
    worker_job_index: pin.worker_job_index,
    base_snapshot_id: nativeCommitId(pin.base_commit_id),
    revision_snapshot_id: nativeCommitId(pin.revision_commit_id),
    ...(options.targetBound ? { target_line: pin.target_branch, target_line_id: pin.target_branch_id } : {}),
  }, options);
}

function nestedPackageComparison(pin, envelope) {
  // Earlier v2 producers projected the outer pin only. Both nested shapes
  // must prove the entire execution tuple, without mixing their fields.
  const publicPin = envelope?.contract === "ait-cli-result/v2" && pin &&
    ["base_commit_id", "revision_commit_id"].some(key => Object.hasOwn(pin, key));
  return nativePackageComparison(pin, publicPin ? envelope : null, { targetBound: false });
}

export function workflowResult(value, command, expected = null, { readonly = false, invocation = null, targetBound = false } = {}) {
  const envelope = workflowEnvelope(value, command, { targetBound });
  if (envelope) value = envelope.data;
  const compact = value?.command === `workflow.${command}`;
  const full = !envelope && (command === "ready" || command === "finish") && value?.mode === "workflow_package" &&
    !Object.hasOwn(value, "command") && invocation;
  if (!value || (!targetBound && !envelope && (value.contract !== "ait-agent-action/v1" || !(compact || full))) ||
      typeof value.next_action?.code !== "string" || !value.next_action.code ||
      !(typeof value.apply_status === "string" && value.apply_status ||
        readonly && (!Object.hasOwn(value, "apply_status") || value.apply_status === null))) {
    throw new Error(`Invalid native workflow.${command} result`);
  }
  if (targetBound && value.package_identity_verified === false) {
    validateReceiptWithoutPacket(value, envelope, expected, invocation);
    // Null holds packet qualification. The proved native receipt remains in
    // value; this is never permission to prepare, rerun CI or apply again.
    return null;
  }
  const options = { targetBound }, identity = nativePackageComparison(value.expected_identity, envelope, options);
  if (targetBound && !packageBinding(value, identity, envelope)) throw new Error("Native workflow target binding differs from its guarded package");
  if (targetBound) validateSourceHistory(value, envelope);
  if (invocation) {
    // The v2 successful guarded finish carries its requested Task and exact
    // selector path. This native payload omits the separately supplied remote.
    const guardedFinish = envelope?.contract === "ait-cli-result/v2" && envelope.outcome === "ok" &&
      command === "finish" && value.mode === "workflow_package" && value.native_contract === "ait-agent-action/v1" &&
      !Object.hasOwn(value, "remote_name") && value.requested_reference === invocation.task &&
      value.expected_identity_path === invocation.pinPath;
    const remote = targetBound ? value.binding?.remote_name ?? value.remote_name : value.remote_name;
    const conflictingRemote = Object.hasOwn(value, "remote_name") && value.remote_name !== invocation.remote ||
      value.binding && Object.hasOwn(value.binding, "remote_name") && value.binding.remote_name !== invocation.remote;
    if (value.task_id !== invocation.task || conflictingRemote || !guardedFinish && remote !== invocation.remote ||
        full && value.expected_identity_path !== invocation.pinPath ||
        Object.hasOwn(value, "expected_identity_path") && value.expected_identity_path !== invocation.pinPath) {
      throw new Error("Native workflow capture belongs to another invocation or selector path");
    }
    const original = packageIdentity(invocation.expectedIdentity, options);
    if (!samePackage(identity, original, options)) {
      if (command !== "ready") throw new Error("Native finish changed the original package/Job identity");
      repreparedPackageIdentity(original, identity, options);
    }
  }
  if (expected && !samePackage(identity, expected, options)) throw new Error("Native workflow changed the selected package identity");
  if (value.package_execution &&
      !samePackage(nestedPackageComparison(value.package_execution.expected_identity, envelope), nativePackageIdentity(identity, options))) {
    throw new Error("Native execution belongs to another package/Job");
  }
  return identity;
}

const executableDigest = file => createHash("sha256").update(readFileSync(file)).digest("hex");

export function writePinnedReadyLaunch(log, argv, cwd) {
  const pinPath = argv[argv.indexOf("--expected-identity") + 1];
  const canonicalPin = realpathSync(pinPath);
  const launch = { argv, cwd: realpathSync(cwd), executable_sha256: executableDigest(argv[0]), canonical_pin: canonicalPin,
    expected_identity: packageIdentity(JSON.parse(readFileSync(canonicalPin, "utf8")), { targetBound: true }) };
  writeFileSync(log + ".argv", JSON.stringify(launch) + "\n", { flag: "wx", mode: 0o600 });
  return launch;
}

// The retained compact result can omit both invocation labels. Its original
// argv and selector, captured before launch, bind it to the native readbacks.
export function capturedPinnedReady(result, invocation, options, launch = null) {
  const envelope = workflowEnvelope(result, "ready", options);
  const data = envelope?.data;
  const omitsCompactPin = options.targetBound && envelope?.contract === "ait-cli-result/v2" &&
    !Object.hasOwn(data, "expected_identity_path");
  if (omitsCompactPin && !launch) throw new Error("Captured Ready without a selector path requires its original launch record");
  let original = invocation.expectedIdentity;
  if (launch) {
    const argv = [invocation.ait, "workflow", "ready", invocation.task, "--apply", "--remote", invocation.remote,
      "--expected-identity", invocation.pinPath];
    if (!Array.isArray(launch.argv) || launch.argv.length !== argv.length || !argv.every((arg, index) => launch.argv[index] === arg) ||
        launch.cwd !== realpathSync(invocation.cwd) || launch.executable_sha256 !== executableDigest(invocation.ait) ||
        launch.canonical_pin !== realpathSync(invocation.pinPath)) {
      throw new Error("Captured Ready launch differs from the selected executable, workspace, remote or pin path");
    }
    original = packageIdentity(launch.expected_identity, options);
  }
  if (launch && options.targetBound && envelope?.contract === "ait-cli-result/v2" &&
      data.mode === "workflow_package" && data.native_contract === "ait-agent-action/v1" &&
      data.task_id === invocation.task && data.requested_reference === invocation.task &&
      !["remote_name", "binding"].some(key => Object.hasOwn(data, key)) &&
      (omitsCompactPin || data.expected_identity_path === launch.canonical_pin)) {
    const selected = workflowResult(result, "ready", null, options);
    if (!selected) throw new Error("Captured Ready has no verified package");
    if (!samePackage(selected, original, options)) repreparedPackageIdentity(original, selected, options);
    return selected;
  }
  return workflowResult(result, "ready", null, {
    ...options, invocation: { ...invocation, pinPath: launch?.canonical_pin ?? invocation.pinPath, expectedIdentity: original },
  });
}

function nativePackageIdentity(identity, options) {
  const guarded = packageIdentity(identity, options);
  return Object.fromEntries(IDENTITY_KEYS.map(key => [key, guarded[key]]));
}

function packageBinding(value, identity, envelope) {
  const binding = value.binding;
  const vocabulary = envelope?.contract === "ait-cli-result/v2";
  if (!Object.hasOwn(value, "binding")) {
    return vocabulary && value.mode === "workflow_package" && value.native_contract === "ait-agent-action/v1" &&
      TASK.test(value.task_id ?? "") && value.requested_reference === value.task_id;
  }
  if (!binding) return false;
  if (vocabulary && ["target_line", "target_line_id", "base_snapshot_id"].some(key => Object.hasOwn(binding, key))) return false;
  return (vocabulary ? binding.target_branch : binding.target_line) === identity.target_line &&
    (vocabulary ? binding.target_branch_id : binding.target_line_id) === identity.target_line_id &&
    (vocabulary ? nativeCommitId(binding.base_commit_id) : binding.base_snapshot_id) === identity.base_snapshot_id &&
    typeof binding.remote_name === "string" && !!binding.remote_name &&
    (value.remote_name === undefined || value.remote_name === binding.remote_name) &&
    ["worktree", "local_receipt", "package_manifest", "remote_receipt"].includes(binding.binding_source);
}

export function packageSourceHistory(result) {
  const envelope = workflowEnvelope(result);
  return validateSourceHistory(envelope?.data ?? result, envelope);
}

function validateSourceHistory(value, envelope) {
  const history = value.source_history;
  const reason = value.source_history_error;
  if (Object.hasOwn(value, "source_history_error") && (typeof reason !== "string" || !reason.trim())) {
    throw new Error("Native unavailable source membership has no actionable reason");
  }
  if (history === null) {
    if (typeof reason !== "string" || !reason.trim()) throw new Error("Native unavailable source membership has no actionable reason");
    return null;
  }
  if (!Array.isArray(history)) throw new Error("Native package source membership must be an array or explicit null with its native reason");
  const projected = envelope?.contract === "ait-cli-result/v2" &&
    history.some(entry => entry && Object.hasOwn(entry, "commits"));
  const members = projected ? "commits" : "snapshots";
  const otherMembers = projected ? "snapshots" : "commits";
  const memberId = projected ? "commit_id" : "snapshot_id";
  const otherId = projected ? "snapshot_id" : "commit_id";
  const pattern = projected ? COMMIT : SNAPSHOT;
  const tasks = new Set();
  for (const entry of history) {
    if (!entry || !TASK.test(entry.local_task_id ?? "") || tasks.has(entry.local_task_id) ||
        !Array.isArray(entry[members]) || Object.hasOwn(entry, otherMembers)) {
      throw new Error("Native sealed source membership has invalid Task entries");
    }
    tasks.add(entry.local_task_id);
    for (const member of entry[members]) {
      const change = member?.local_change_ref;
      if (!member || typeof member[memberId] !== "string" || !pattern.test(member[memberId]) || Object.hasOwn(member, otherId) ||
          Object.hasOwn(member, "local_change_ref") && change !== null &&
          !(typeof change === "string" && change.startsWith(entry.local_task_id + "/") &&
            /^\/C-(0[1-9]|[1-5][0-9]|6[0-4])$/.test(change.slice(entry.local_task_id.length)))) {
        throw new Error("Native sealed source membership has invalid Snapshot provenance");
      }
    }
  }
  // Keep the producer's order, omitted no-Change fields and relevant nulls.
  // Completion mappings and later repository state supply no missing members.
  if (!projected) return history;
  return history.map(({ commits, ...entry }) => ({ ...entry,
    snapshots: commits.map(({ commit_id, ...member }) => ({ ...member, snapshot_id: nativeCommitId(commit_id) })),
  }));
}

function validateReceiptWithoutPacket(value, envelope, expected = null, invocation = null) {
  const receipt = value.native_receipt, native = value.native_expected_identity;
  const formalKeys = ["repository_index", "patchset_id", "base_snapshot_id", "revision_snapshot_id"];
  const index = n => Number.isSafeInteger(n) && n >= 0 && n <= 0xffffffff;
  if (value.expected_identity !== null || value.package_identity_verified !== false ||
      typeof value.package_identity_error !== "string" || !value.package_identity_error.trim() ||
      value.apply_status !== "partial" || value.closeout_status !== "partial" || !TASK.test(value.task_id ?? "")) {
    throw new Error("Native receipt-only result cannot supply a verified package identity");
  }
  validateSourceHistory(value, envelope);
  if (value.source_history !== null) throw new Error("Unavailable packet identity cannot certify sealed membership");
  if (invocation && (value.task_id !== invocation.task || Object.hasOwn(value, "remote_name") && value.remote_name !== invocation.remote ||
      Object.hasOwn(value, "expected_identity_path") && value.expected_identity_path !== invocation.pinPath)) {
    throw new Error("Native receipt-only readback belongs to another invocation");
  }
  if (expected && invocation?.expectedIdentity && !samePackage(expected, invocation.expectedIdentity, { targetBound: true })) {
    throw new Error("Native receipt-only invocation has conflicting supplied contexts");
  }
  const context = expected ?? invocation?.expectedIdentity;
  if (!Object.hasOwn(value, "native_receipt") && !Object.hasOwn(value, "native_expected_identity")) {
    const completion = value.completion;
    const pin = nestedPackageComparison(completion?.expected_identity, envelope);
    const patchset = /^([A-Z]+T-[0-9]+)\/P-(0[1-9]|[1-5][0-9]|6[0-4])$/.exec(completion?.patchset_id ?? "");
    const land = /^([A-Z]+T-[0-9]+)\/L-(0[1-9]|[1-5][0-9]|6[0-4])$/.exec(completion?.submission_id ?? "");
    if (completion.outcome !== "incomplete" || !Array.isArray(completion.entries) || completion.entries.length ||
        !patchset || !land || patchset[1] !== land[1] || patchset[1] === value.task_id ||
        ((envelope?.contract !== "ait-cli-result/v2" || Object.hasOwn(value, "remote_task_id")) &&
          value.remote_task_id !== patchset[1]) || value.patchset_id !== completion.patchset_id ||
        value.submission_id !== completion.submission_id || value.requested_reference !== value.task_id ||
        value.native_contract !== "ait-agent-action/v1" || value.mode !== "workflow_package" ||
        typeof value.expected_identity_path !== "string" || !value.expected_identity_path ||
        context && !samePackage(pin, nativePackageIdentity(context, { targetBound: true }))) {
      throw new Error("Native accepted readback has inconsistent supplied identity or formal references");
    }
    // The nested tuple echoes the request. It supplies no packet or target
    // proof and never authorizes preparation, mapping recovery or another apply.
    return completion;
  }
  if (!receipt || typeof receipt !== "object" || Array.isArray(receipt) || !native ||
      JSON.stringify(Object.keys(native).sort()) !== JSON.stringify(formalKeys.sort()) ||
      !index(native.repository_index) || typeof native.base_snapshot_id !== "string" || typeof native.revision_snapshot_id !== "string") {
    throw new Error("Native receipt-only result cannot supply a verified package identity");
  }
  const patchset = /^([A-Z]+T-[0-9]+)\/P-(0[1-9]|[1-5][0-9]|6[0-4])$/.exec(native.patchset_id ?? "");
  const land = /^([A-Z]+T-[0-9]+)\/L-(0[1-9]|[1-5][0-9]|6[0-4])$/.exec(receipt.submission_id ?? "");
  const strings = ["task_id", "patchset_id", "submission_id", "target_line", "base_snapshot_id", "revision_snapshot_id", "landed_snapshot_id", "created_at", "updated_at"];
  if (!patchset || !land || patchset[1] !== land[1] || !strings.every(key => typeof receipt[key] === "string") ||
      receipt.task_id !== patchset[1] || receipt.task_id === value.task_id || receipt.status !== "succeeded" ||
      !["direct", "merge", "ff-only"].includes(receipt.mode) || !receipt.target_line ||
      !Number.isSafeInteger(receipt.target_line_index) || receipt.target_line_index < 0 ||
      !["change_id", "change_ref", "pre_land_target_snapshot_id"].every(key => Object.hasOwn(receipt, key) && (receipt[key] === null || typeof receipt[key] === "string")) ||
      formalKeys.some(key => receipt[key] !== native[key]) ||
      value.remote_task_id !== receipt.task_id || value.patchset_id !== receipt.patchset_id || value.submission_id !== receipt.submission_id) {
    throw new Error("Native receipt-only readback has inconsistent formal acceptance facts");
  }
  if (context) {
    const selected = packageIdentity(context, { targetBound: true });
    if (["repository_index", "base_snapshot_id", "revision_snapshot_id"].some(key => selected[key] !== native[key]) || selected.target_line !== receipt.target_line) {
      throw new Error("Native formal readback differs from the selected request context");
    }
  }
  // Native formal facts remain in place. No packet hash, Job, guarded pin,
  // publication mapping or timestamp is reconstructed from this readback.
  return receipt;
}

export function packageReadiness(value, options) {
  const envelope = workflowEnvelope(value, "ready", options);
  if (envelope) {
    if (!workflowResult(envelope, "ready", null, { readonly: true, ...options })) return false;
    if (envelope.outcome !== "ok") return false;
    value = envelope.data;
  }
  const execution = value.package_execution;
  return value.apply_status === "done" && value.next_action.code === "done" &&
    execution?.ci_state === "passed" && execution.availability === "available" && execution.recoverable === true;
}

export function packageAcceptance(value, identity, sourceTask, options) {
  const envelope = workflowEnvelope(value, undefined, options);
  if (envelope) {
    workflowResult(envelope, envelope.command.slice("workflow.".length), identity, { readonly: true, ...options });
    value = envelope.data;
  }
  if (options?.targetBound && value.package_identity_verified === false) {
    validateReceiptWithoutPacket(value, envelope, identity);
    if (value.task_id !== sourceTask) throw new Error("Native receipt-only readback belongs to another Local Task");
    return !Object.hasOwn(value, "native_receipt") && value.completion
      ? { completion: value.completion, complete: false } : null;
  }
  const completion = value.completion;
  if (!completion) return null;
  if (options?.targetBound && !packageBinding(value, packageIdentity(identity, options), envelope)) throw new Error("Native completion target differs from its guarded package");
  if (options?.targetBound) validateSourceHistory(value, envelope);
  if (!samePackage(nestedPackageComparison(completion.expected_identity, envelope), nativePackageIdentity(identity, options)) ||
      !["confirmed", "incomplete", "unknown"].includes(completion.outcome) || !Array.isArray(completion.entries)) {
    throw new Error("Native completion does not match the selected package");
  }
  const paired = typeof completion.patchset_id === "string" && typeof completion.submission_id === "string";
  if (!paired) {
    if (completion.patchset_id !== null || completion.submission_id !== null ||
        completion.outcome === "confirmed" || completion.entries.length !== 0) {
      throw new Error("Native completion has inconsistent formal acceptance evidence");
    }
    return null;
  }
  const patchset = /^([A-Z]+T-[0-9]+)\/P-(0[1-9]|[1-5][0-9]|6[0-4])$/.exec(completion.patchset_id);
  const submission = /^([A-Z]+T-[0-9]+)\/L-(0[1-9]|[1-5][0-9]|6[0-4])$/.exec(completion.submission_id);
  if (completion.outcome === "unknown" || !patchset || !submission || patchset[1] !== submission[1]) {
    throw new Error("Native completion formal references have conflicting owners");
  }
  if (completion.outcome === "incomplete") {
    if (completion.entries.length !== 0) throw new Error("Incomplete native completion cannot supply inferred mappings");
    return { completion, complete: false };
  }
  const local = new Set(), remote = new Set();
  for (const row of completion.entries) {
    if (!TASK.test(row.local_task_id ?? "") || !TASK.test(row.remote_task_id ?? "") ||
        local.has(row.local_task_id) || remote.has(row.remote_task_id) || !Array.isArray(row.changes)) {
      throw new Error("Native completion has invalid or duplicate Task mappings");
    }
    local.add(row.local_task_id); remote.add(row.remote_task_id);
    const changes = new Set(), remoteChanges = new Set();
    for (const change of row.changes) {
      const owned = (ref, owner) => typeof ref === "string" && ref.startsWith(`${owner}/`) &&
        /^\/C-(0[1-9]|[1-5][0-9]|6[0-4])$/.test(ref.slice(owner.length));
      if (!owned(change.local_change_ref, row.local_task_id) || !owned(change.remote_change_ref, row.remote_task_id) ||
          changes.has(change.local_change_ref) || remoteChanges.has(change.remote_change_ref)) {
        throw new Error("Native completion has conflicting Change mappings");
      }
      changes.add(change.local_change_ref); remoteChanges.add(change.remote_change_ref);
    }
  }
  const final = completion.entries.at(-1);
  if (final?.local_task_id !== sourceTask || final.remote_task_id !== patchset[1] ||
      (value.remote_task_id !== undefined && value.remote_task_id !== final.remote_task_id) ||
      (value.patchset_id !== undefined && value.patchset_id !== completion.patchset_id) ||
      (value.submission_id !== undefined && value.submission_id !== completion.submission_id)) {
    throw new Error("Native acceptance does not map the original final source Task");
  }
  return { completion, remote_task_id: final.remote_task_id,
    complete: (!envelope || envelope.outcome === "ok") && value.apply_status === "done" &&
      value.next_action.code === "done" && value.closeout_status === "complete" };
}

export function pendingPackageAcceptance(value, identity, sourceTask, options) {
  const accepted = packageAcceptance(value, identity, sourceTask, options);
  if (isVocabularyEnvelope(value)) value = value.data;
  if (value.task_id !== sourceTask || !accepted || accepted.complete || accepted.completion.outcome !== "incomplete" ||
      accepted.completion.entries.length !== 0 || value.apply_status !== "partial" ||
      value.closeout_status !== "partial" || value.next_action?.code !== "restore_publication_mappings") {
    throw new Error("Native accepted retry must retain honest pending mappings and cleanup");
  }
  const completion = accepted.completion;
  const owner = completion.patchset_id.split("/")[0];
  if (value.remote_task_id !== undefined && value.remote_task_id !== owner ||
      value.patchset_id !== undefined && value.patchset_id !== completion.patchset_id ||
      value.submission_id !== undefined && value.submission_id !== completion.submission_id) {
    throw new Error("Native accepted retry changed the original formal references");
  }
  return completion;
}
