export const LANGUAGE_BINDING_CONTRACT = "ait.language.binding.v1";
export const CORE_BINDING_SNAPSHOT = "SNP-674BE8E4539B";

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
