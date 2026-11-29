export const LANGUAGE_BINDING_CONTRACT = "ait.language.binding.v1";
export const CORE_BINDING_SNAPSHOT = "SNP-6F752A6AD1CC";

// Metadata can be read before the addon loads. Compare only typed source pins.
const SOURCE_COMMIT_ID = /^(?:SNP|CMT)-([0-9a-fA-F]{12})$/;

function sourceCommitDigits(value) {
  return typeof value === "string" && value.length === 16
    ? SOURCE_COMMIT_ID.exec(value)?.[1]
    : undefined;
}

export function sameSourceCommit(left, right) {
  const digits = sourceCommitDigits(left);
  return digits !== undefined && digits === sourceCommitDigits(right);
}

// Legacy chat identifiers remain available for source compatibility only.
export const AGENT_CAPABILITIES_CONTRACT =
  "ait.agent.worker.capabilities.v1";
export const SUPPORTED_TRANSPORTS = Object.freeze([
  "telegram",
  "discord",
  "slack",
  "line",
]);
export const SUPPORTED_WORKER_OPERATIONS = Object.freeze([
  "slack-command",
  "discord-interaction",
  "reply-provider",
]);
