#!/usr/bin/env node
import { fileURLToPath } from "node:url";
import { existsSync, realpathSync } from "node:fs";
import { createInterface } from "node:readline/promises";

// Map product scenarios to existing decisions. Source/fixture checks support
// these rows; they do not supply current-candidate host/Runner/agent results.
export const REQUIRED_PRODUCT_CHECKS = {
  "A120-01": "source_preflight/public_qualification: native Git-independent lifecycle",
  "A120-02": "public_qualification: four processes, conflict and shared Plan ownership",
  "A120-03": "public_qualification: finish races and original-receipt retry",
  "A120-04": "component_release/public_qualification: frozen package with later Local finish/rebase",
  "A120-05": "component_release/web_admission: sealed mode, restart and actual host roles",
  "A120-06": "component_release/public_qualification: accepted retry and cleanup/mapping separation",
  "A120-07": "public_qualification: Local mapping interruption and ordinary I/O boundaries",
  "A120-08": "public_qualification: actual Server transaction/Job publication failures",
  "A120-09": "clean_host_qualification: six native targets and four repository-language fixtures",
  "A120-10": "web_admission: actual registered agents, independent Reviewer and real Runner",
};

export const OWNER_DEFERRED_WEB = "owner-deferred";

function isOwnerDeferralSupportedVersion(version) {
  const match = typeof version === "string" ? /^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)$/.exec(version) : null;
  if (!match) return false;
  const [, major, minor, patch] = match.map(Number);
  return major > 1 || (major === 1 && (minor > 2 || (minor === 2 && patch >= 1)));
}

export function ownerDeferredWeb(release, disposition) {
  if (disposition === undefined) return false;
  if (disposition !== OWNER_DEFERRED_WEB || !isOwnerDeferralSupportedVersion(release?.version) ||
      release.channel !== "stable" || (release.tag !== undefined && release.tag !== `v${release.version}`)) {
    throw new Error("WT owner deferral is valid only for stable 1.2.1+");
  }
  return true;
}

export function requireProductAcceptance(version, webAdmission) {
  const match = /^(\d+)\.(\d+)\./.exec(version ?? "");
  if (!match) throw new Error("product acceptance requires an exact release version");
  const deferred = ownerDeferredWeb({ version, channel: "stable" }, webAdmission);
  if (Number(match[1]) < 1 || (Number(match[1]) === 1 && Number(match[2]) < 2)) return;
  // The SOP assigns the operator verdict to the normal version card. No
  // executable A120 aggregate verifier exists, so even that verdict cannot
  // release this automatic hold or make legacy 32-row qualification suffice.
  const checks = deferred ? { ...REQUIRED_PRODUCT_CHECKS,
    "A120-05": "independent selected-candidate or verified equivalent evidence of sealed author mode across restart, real Runner CI and actual host roles",
    "A120-10": "independent selected-candidate or verified equivalent evidence of registered agents, independent Reviewer and real Runner",
  } : REQUIRED_PRODUCT_CHECKS;
  throw new Error("Pre-tag operator HOLD: executable current-candidate A120-01..10 verification is unavailable. " +
    "Record Niels's verdict in the normal version coordination card; it does not clear this automatic hold. " +
    Object.entries(checks).map(([id, check]) => `${id}: ${check}`).join("; ") + ". Gate H remains operator-owned.");
}

export function supportsSupervisedTag(version) {
  if (!/^\d+\.\d+\.\d+$/.test(version ?? "")) return false;
  const [major, minor, patch] = version.split(".").map(Number);
  return major > 1 || (major === 1 && (minor > 2 || (minor === 2 && patch >= 3)));
}

export async function confirmSupervisedTag(tag, sourceCommit, candidateDigest) {
  const { stdin, stdout } = process;
  if (!stdin.isTTY || !stdout.isTTY) throw new Error("supervised immutable tag requires an interactive terminal");
  const terminal = createInterface({ input: stdin, output: stdout });
  const interrupted = new AbortController();
  terminal.once("close", () => interrupted.abort());
  terminal.once("SIGINT", () => interrupted.abort());
  try {
    stdout.write(`\nSupervised immutable tag ${tag}\n`);
    stdout.write("The operator and independent reviewer must each use trusted contacts to check the latest PASS, native Plan revision, final Git SHA and candidate digest directly with the original Product owner.\n");
    stdout.write("Check for withdrawal or disagreement and record both checks in the existing handoff. This program checks the technical evidence.\n");
    const answer = await terminal.question(
      "From the confirmed handoff, enter the final Git SHA and candidate artifact digest (sha256:…) separated by a space. Enter nothing to stop.\n> ",
      { signal: interrupted.signal });
    if (answer.trim() !== `${sourceCommit} ${candidateDigest}`) {
      throw new Error("supervised immutable tag stopped: no matching handoff was entered");
    }
  } catch (error) {
    if (interrupted.signal.aborted) throw new Error("supervised immutable tag interrupted; repeat both direct checks before a first write");
    throw error;
  } finally { terminal.close(); }
}

if (process.argv[1] && existsSync(process.argv[1]) && realpathSync(process.argv[1]) === fileURLToPath(import.meta.url)) {
  try { requireProductAcceptance(process.argv[2]); }
  catch (error) { process.stderr.write(error.message + "\n"); process.exit(75); }
}
