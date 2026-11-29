import { NativeProtocolError } from "./errors.js";

function record(value) {
  return value !== null && typeof value === "object" && !Array.isArray(value);
}

// A read boundary for recorded results, not an output converter. The caller
// supplies its known operation contract; native data and user text stay intact.
export function readCliCapture(capture, expected) {
  if (!record(expected)) throw new NativeProtocolError("CLI captures require an explicit producer operation contract");
  const declaredContract = record(capture) && Object.hasOwn(capture, "contract");
  const legacyAction = declaredContract && capture.contract === "ait-agent-action/v1";
  if (!declaredContract || legacyAction) {
    if (typeof expected.legacyOperation !== "string" || expected.legacyOperation.length === 0 || capture === undefined) {
      throw new NativeProtocolError("Pre-envelope CLI captures require their known legacy operation contract");
    }
    if (legacyAction && capture.command !== expected.legacyOperation) {
      throw new NativeProtocolError("CLI capture does not match the expected legacy operation");
    }
    return capture;
  }
  let command;
  switch (capture.contract) {
    case "ait-cli-result/v1": command = expected.v1Command; break;
    case "ait-cli-result/v2": command = expected.v2Command; break;
    default: throw new NativeProtocolError("Unsupported CLI result contract");
  }
  if (command === undefined) throw new NativeProtocolError("This reader does not support the recorded CLI result version");
  if (capture.command !== command) throw new NativeProtocolError("CLI capture does not match the expected versioned operation");
  if (!(command === null || typeof command === "string" && command.length > 0) ||
      !["ok", "blocked", "partial", "error"].includes(capture.outcome) || !record(capture.data)) {
    throw new NativeProtocolError("Malformed versioned CLI result");
  }
  if (capture.error !== undefined && (!record(capture.error) ||
      typeof capture.error.code !== "string" || typeof capture.error.message !== "string" ||
      capture.error.details !== undefined && !record(capture.error.details))) {
    throw new NativeProtocolError("Malformed CLI error");
  }
  if (capture.next_action !== undefined && (!record(capture.next_action) ||
      typeof capture.next_action.code !== "string" ||
      capture.next_action.command !== undefined && typeof capture.next_action.command !== "string" ||
      capture.next_action.message !== undefined && typeof capture.next_action.message !== "string")) {
    throw new NativeProtocolError("Malformed CLI next action");
  }
  return capture;
}
