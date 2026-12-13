// Required routine coverage. Installed package qualification remains the
// separate installed-smoke entry; selecting a source suite does not claim it.
export const ROUTINE_SELECTION = Object.freeze([
  { file: "test/runtime.test.js", cases: ["the native CLI inventory and packaged Core controls are from the same source"] },
  { file: "test/core.test.js", cases: ["real CLI Task admission preserves native main and independent branch bindings", "real canonical and legacy CLI inputs preserve commits, branches and complete default Git export", "real VCS HTTP negotiation preserves SDK values and refuses invalid handshakes before reads"] },
  { file: "test/api-boundary.test.js", cases: ["published functions have no CLI parser or process transport backdoor", "Finish SDK names retain published aliases and distinct native Task boundaries", "Commit SDK names retain published Snapshot aliases without changing native arguments"] },
  { file: "test/package-inventory.test.js", cases: ["package inventories admit the JS launcher and addon in their own packages", "installed CLI metadata rejects a mismatched or missing generated file"] },
  { file: "test/terminal.test.js", cases: [
    "every Core operation dispatches once to its named completion facade with schema-valid typed parameters",
    "retired VCS options reject before native entry and canonical options retain their values",
    "recorded CLI readers preserve pre-envelope, v1 and explicit v2 values without conversion",
  ] },
  { file: "test/test-runner.test.js", cases: [
    "required suites fail when empty, entirely skipped, todo, or filtered to zero",
    "required suite membership rejects missing and duplicate selections before execution",
    "required case execution rejects missing duplicate skipped and wrong observations",
  ] },
  { file: "test/package.test.js", cases: ["isolated Cargo-only version changes propagate through the actual manifest CLI"] },
  { file: "test/payload-package.test.js", cases: ["the packager accepts historical source spelling and emits canonical commit provenance"] },
  { file: "test/release-adapter.test.js", cases: ["release adapter declares the portable envelope and six native addons"] },
  { file: "test/cli-generation.test.js", cases: [
    "CLI frontend generation follows one changed parser source and checks drift without writes",
    "CLI frontend generation rejects duplicate parser paths and unknown relationships",
    "generated CLI output membership rejects missing duplicate and unscoped records",
  ] },
]);
