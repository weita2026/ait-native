#!/usr/bin/env bash
set -euo pipefail

repo_root=$(CDPATH='' cd -- "$(dirname -- "$0")/.." && pwd)
workflow=${repo_root}/.github/workflows/ait-release-pre-rc-qualification.yml
delta=${repo_root}/ci/release_pre_rc_delta.mjs
test_tmp_parent=$(CDPATH='' cd -- "${TMPDIR:-/tmp}" && pwd -P)
temporary_root=$(mktemp -d "${test_tmp_parent}/ait-pre-rc-qualification-test.XXXXXX")

cleanup() {
  case "${temporary_root}" in
    "${test_tmp_parent}"/ait-pre-rc-qualification-test.*)
      rm -rf -- "${temporary_root}"
      ;;
    *) printf 'refusing to remove unexpected pre-RC test path: %s\n' \
      "${temporary_root}" >&2 ;;
  esac
}
trap cleanup EXIT HUP INT TERM

expect_failure() {
  local label=$1
  shift
  if "$@" >"${temporary_root}/${label}.stdout" \
    2>"${temporary_root}/${label}.stderr"; then
    printf 'expected pre-RC qualification failure: %s\n' "${label}" >&2
    return 1
  fi
  test -s "${temporary_root}/${label}.stderr"
}

test -f "${workflow}"
test -x "${delta}"
node --check "${delta}"

for required in \
  'name: ait pre-RC qualification' \
  'Require an exact untagged repair commit' \
  'core-quality:' \
  'name: Canonical core quality gate' \
  'rustup toolchain install "${toolchain}" --profile minimal --component rustfmt,clippy' \
  'bash ait-core/ci/run.sh all' \
  '- core-quality' \
  "git tag --points-at HEAD | grep -Eq '^v[0-9]'" \
  'runner: windows-11-arm' \
  'target: aarch64-pc-windows-msvc' \
  'runner: windows-2025' \
  'target: x86_64-pc-windows-msvc' \
  'init_cli_creates_then_reinitializes_the_agent_contract' \
  'init_is_idempotent_and_creates_only_an_empty_runtime_root' \
  'direct_start_initializes_then_serves_from_an_explicit_root' \
  'Run native retained-source regressions for the selected family' \
  'node ci/release_windows_retained_source.mjs' \
  'architecture: ${{ matrix.node_arch }}' \
  'Retain original Windows regression diagnostics' \
  'root_command_inventory_is_frozen' \
  'ait.release.pre-rc-qualification/v1' \
  'core_quality: "pass"' \
  'immutable_release_tag_created: false' \
  'release_receipts_created: false' \
  'public_endpoint_writes: false' \
  'ait-pre-rc-qualification-${{ inputs.source_commit }}'; do
  grep -F -- "${required}" "${workflow}" >/dev/null
done

test "$(grep -Fxc '          bash ait-core/ci/run.sh all' "${workflow}")" = 1
test "$(grep -Fxc '          rustup toolchain install "${toolchain}" --profile minimal --component rustfmt,clippy' "${workflow}")" = 1

for forbidden in \
  'contents: write' \
  'packages: write' \
  'id-token: write' \
  'npm publish' \
  'twine upload' \
  'gh release create' \
  'docker push' \
  'cargo clippy' \
  'cargo fmt' \
  'bash ci/release_monorepo_export_test.sh' \
  'git tag -a'; do
  if grep -F -- "${forbidden}" "${workflow}" >/dev/null; then
    printf 'pre-RC qualification gained release authority: %s\n' "${forbidden}" >&2
    exit 65
  fi
done

if grep -F 'installed_run_initializes_then_serves_from_an_explicit_root' "${workflow}" >/dev/null; then
  printf 'pre-RC qualification retained a retired Server startup selector\n' >&2
  exit 65
fi

# Exercise the workflow's actual contract shell in both dispatch modes.
node - "$workflow" "$temporary_root" <<'NODE'
const fs = require("node:fs"), path = require("node:path"), assert = require("node:assert/strict");
const { execFileSync, spawnSync } = require("node:child_process");
const source = fs.readFileSync(process.argv[2], "utf8"), temporary = process.argv[3];
const condition = "    if: " + "$" + "{{ !inputs.windows_qa_only }}";
for (const name of ["core-quality", "qualify"]) {
  const body = source.split("\n  " + name + ":\n")[1].split(/\n  [a-z-]+:\n/)[0];
  assert(body.split("\n").includes(condition), "QA must exclude " + name);
}
const regression = source.split("\n  regression:\n")[1].split("\n  windows-lifecycle:")[0];
assert(regression.includes("Run release-order, export, command, and environment controls\n" + condition.replace(/^    /, "        ")));
assert(regression.includes("Run the single reviewed Unix foreign-owner negative as real root\n        if: " + "$" + "{{ inputs.windows_qa_only }}"));
assert(regression.includes('sudo -n -- "$qa_test_exe" "$qa_case" --ignored --exact'));
const block = source.split("      - name: Reject release authority before qualification\n")[1].split("\n  core-quality:")[0];
const marker = "        run: |\n";
const shell = block.slice(block.indexOf(marker) + marker.length).split("\n").map(line => line.startsWith("          ") ? line.slice(10) : line).join("\n");
const expression = "$" + "{{ inputs.windows_qa_only }}";
const root = path.join(temporary, "qa-contract"), bin = path.join(root, "bin"), calls = path.join(temporary, "qa-node.calls");
fs.mkdirSync(bin, { recursive: true }); fs.mkdirSync(path.join(root, "ci"));
for (const name of ["native_bootstrap_matrix.json", "release_repository_authorities.json"]) {
  fs.writeFileSync(path.join(root, "ci", name), '{"public_publish":false}\n');
}
fs.writeFileSync(path.join(bin, "node"), "#!/bin/sh\nprintf '%s\\n' \"$*\" >> \"$QA_NODE_CALLS\"\n", { mode: 0o755 });
const git = (...args) => execFileSync("git", ["-C", root, ...args], { encoding: "utf8" }).trim();
git("init", "-q"); git("config", "user.name", "QA contract fixture"); git("config", "user.email", "qa@example.invalid");
git("add", ".");
git("-c", "commit.gpgsign=false", "-c", "core.hooksPath=/dev/null", "commit", "--allow-empty", "--quiet", "-m", "QA fixture");
const commit = git("rev-parse", "HEAD");
function run(value, branch) {
  fs.rmSync(calls, { force: true });
  const result = spawnSync("bash", ["-c", shell.replaceAll(expression, value)], {
    cwd: root, encoding: "utf8", env: { ...process.env, PATH: bin + path.delimiter + process.env.PATH,
      QA_NODE_CALLS: calls, AIT_SOURCE_COMMIT: commit, AIT_CONTROL_COMMIT: commit, GITHUB_REF_NAME: branch },
  });
  return { status: result.status, calls: fs.existsSync(calls) ? fs.readFileSync(calls, "utf8").trim().split("\n") : [] };
}
assert.deepEqual(run("true", "qa/native-retained-source-lnat-0021"), { status: 0, calls: [] });
const wrongMode = run("false", "qa/native-retained-source-lnat-0021");
assert.notEqual(wrongMode.status, 0); assert.deepEqual(wrongMode.calls, []);
const full = run("false", "main"); assert.equal(full.status, 0); assert.equal(full.calls.length, 1);
assert.equal(full.calls[0], "build-release.mjs --validate-only --git-commit " + commit);
git("tag", "v0.0.0");
const tagged = run("true", "qa/native-retained-source-lnat-0021");
assert.notEqual(tagged.status, 0); assert.deepEqual(tagged.calls, []);
console.log("Windows QA isolation and exact untagged-source guards: pass");

// Execute the workflow's actual Node block. Successful Cargo exit with zero,
// ignored or wrong-identity output must stop before the next lifecycle case.
const fresh = source.split("      - name: Execute fresh core and server initialization\n")[1]
  .split("\n      - name: Run native retained-source regressions")[0];
assert(fresh.includes("if ($LASTEXITCODE -ne 0)"), "PowerShell must preserve the Node failure");
const script = fresh.split("          @'\n")[1].split("\n          '@ | node --input-type=module")[0]
  .split("\n").map(line => line.slice(10)).join("\n");
const lifecycle = path.join(temporary, "native-initialization"), lifecycleBin = path.join(lifecycle, "bin");
const lifecycleCalls = path.join(lifecycle, "cargo.calls"), stub = path.join(lifecycle, "cargo-stub.cjs");
fs.mkdirSync(lifecycleBin, { recursive: true }); fs.mkdirSync(path.join(lifecycle, "source/ci"), { recursive: true });
fs.copyFileSync(path.join(path.dirname(process.argv[2]), "../../ci/release_windows_retained_source.mjs"),
  path.join(lifecycle, "source/ci/release_windows_retained_source.mjs"));
fs.copyFileSync(path.join(path.dirname(process.argv[2]), "../../ci/release_core_installed_cases.mjs"),
  path.join(lifecycle, "source/ci/release_core_installed_cases.mjs"));
fs.copyFileSync(path.join(path.dirname(process.argv[2]), "../../ci/release_runner_dependency.mjs"),
  path.join(lifecycle, "source/ci/release_runner_dependency.mjs"));
fs.writeFileSync(path.join(lifecycleBin, "cargo"), '#!/bin/sh\nexec "$QA_REAL_NODE" "$QA_CARGO_STUB" "$@"\n', { mode: 0o755 });
fs.writeFileSync(stub, `
const fs = require("node:fs"), args = process.argv.slice(2), name = args[args.indexOf("--") - 1];
fs.appendFileSync(process.env.QA_CARGO_CALLS, JSON.stringify(args) + "\\n");
const mode = name === process.env.QA_FAIL_CASE ? process.env.QA_CASE_MODE : "pass";
if (mode === "failure") { process.stderr.write("compile failure\\n"); process.exit(101); }
if (mode === "zero") process.stdout.write("test result: ok. 0 passed; 0 failed; 0 ignored; 6 filtered out\\n");
else if (mode === "ignored") process.stdout.write("test " + name + " ... ignored\\ntest result: ok. 0 passed; 0 failed; 1 ignored\\n");
else {
  process.stdout.write("test " + (mode === "wrong" ? "another_case" : name) + " ... ok\\n");
  if (mode !== "missing-summary") process.stdout.write("test result: ok. " + (mode === "multiple" ? 2 : 1) +
    " passed; 0 failed; " + (mode === "partial" ? 1 : 0) + " ignored; 0 measured\\n");
  if (mode === "duplicate-summary") process.stdout.write("test result: ok. 0 passed; 0 failed; 1 ignored; 0 measured\\n");
}
`);
function initialize(mode, code = script, cwd = lifecycle,
  failCase = "init_is_idempotent_and_creates_only_an_empty_runtime_root") {
  fs.rmSync(lifecycleCalls, { force: true });
  const result = spawnSync(process.execPath, ["--input-type=module", "-e", code], { cwd, encoding: "utf8",
    env: { ...process.env, PATH: lifecycleBin + path.delimiter + process.env.PATH, QA_REAL_NODE: process.execPath,
      QA_CARGO_STUB: stub, QA_CARGO_CALLS: lifecycleCalls, QA_CASE_MODE: mode, QA_FAIL_CASE: failCase } });
  assert(fs.existsSync(lifecycleCalls), [
    "native lifecycle bootstrap did not reach Cargo",
    `status=${result.status}, signal=${result.signal}`,
    result.error?.stack ?? "",
    `stdout:\n${result.stdout ?? ""}`,
    `stderr:\n${result.stderr ?? ""}`,
  ].join("\n"));
  return { ...result, calls: fs.readFileSync(lifecycleCalls, "utf8").trim().split("\n").map(line => JSON.parse(line)) };
}
const runnerDependency = path.join(lifecycle, "source/ci/release_runner_dependency.mjs");
const runnerDependencyBytes = fs.readFileSync(runnerDependency);
try {
  fs.rmSync(runnerDependency);
  assert.throws(() => initialize("pass"), error => {
    assert.match(error.message, /native lifecycle bootstrap did not reach Cargo/);
    assert.match(error.message, /status=1/);
    assert.match(error.message, /ERR_MODULE_NOT_FOUND/);
    assert.match(error.message, /release_runner_dependency\.mjs/);
    assert.match(error.message, /release_core_installed_cases\.mjs/);
    return true;
  });
  assert.equal(fs.existsSync(lifecycleCalls), false, "missing import must fail before Cargo");
} finally {
  fs.writeFileSync(runnerDependency, runnerDependencyBytes);
}
console.log("Missing imported dependency preserves original bootstrap diagnostics before Cargo: pass");
const initialized = initialize("pass"); assert.equal(initialized.status, 0, initialized.stderr);
assert.deepEqual(initialized.calls.map(args => args[args.indexOf("--") - 1]), [
  "init_cli_creates_then_reinitializes_the_agent_contract",
  "init_is_idempotent_and_creates_only_an_empty_runtime_root",
  "direct_start_initializes_then_serves_from_an_explicit_root",
]);
for (const args of initialized.calls) assert(args.includes("--exact") && args.includes("--locked"));
for (const mode of ["zero", "ignored", "wrong", "failure", "partial", "multiple", "missing-summary", "duplicate-summary"]) {
  const stopped = initialize(mode); assert.notEqual(stopped.status, 0, mode); assert.equal(stopped.calls.length, 2, mode);
}
const inventory = regression.split("          node --input-type=module <<'NODE'\n")[1]
  .split("\n          NODE")[0].split("\n").map(line => line.slice(10)).join("\n");
const inventoried = initialize("pass", inventory, path.join(lifecycle, "source"));
assert.equal(inventoried.status, 0, inventoried.stderr);
assert.deepEqual(inventoried.calls.map(args => args[args.indexOf("--") - 1]), [
  "main_app::tests::root_command_inventory_is_frozen",
]);
assert(inventoried.calls[0].includes("--lib"));
for (const args of inventoried.calls) assert(args.includes("--exact") && args.includes("--locked"));
for (const mode of ["zero", "ignored", "wrong", "failure", "partial", "multiple", "missing-summary", "duplicate-summary"]) {
  const stopped = initialize(mode, inventory, path.join(lifecycle, "source"), "main_app::tests::root_command_inventory_is_frozen");
  assert.notEqual(stopped.status, 0, mode); assert.equal(stopped.calls.length, 1, mode);
}
console.log("Current native single-case filters require actual exact execution and stop on failure: pass");
NODE

fixture=${temporary_root}/fixture
mkdir -p "${fixture}/ait-core" "${fixture}/ci" "${fixture}/component"
git -C "${fixture}" init -q
git -C "${fixture}" config user.name 'AIT pre-RC test'
git -C "${fixture}" config user.email 'pre-rc@localhost'

write_family() {
  local version=$1
  local python_version=$2
  local core_snapshot=$3
  local authority_snapshot=${4:-${core_snapshot}}
  local escaped_version=${version//./\\.}
  jq -S -n --arg version "${version}" --arg python "${python_version}" '
    {
      schema: "ait.release.family/v3",
      family: {
        name: "ait-native",
        version: $version,
        channel: "rc",
        tag: ("v" + $version)
      },
      components: [{id: "ait-python", version: $python}]
    }
  ' >"${fixture}/ait-release-family.json"
  jq -S -n --arg version "${version}" --arg core "${core_snapshot}" '
    {
      schema: "ait.release.monorepo-source/v1",
      family_version: $version,
      family_tag: ("v" + $version),
      subtrees: [
        {source_repository: "ait-core", source_snapshot: $core},
        {source_repository: "ait-node", source_snapshot: "SNP-222222222222"},
        {source_repository: "ait-python", source_snapshot: "SNP-333333333333"},
        {source_repository: "ait-runner", source_snapshot: "SNP-444444444444"},
        {source_repository: "ait-server", source_snapshot: "SNP-555555555555"}
      ]
    }
  ' \
    >"${fixture}/ait-monorepo-source.json"
  jq -S -n --arg version "${version}" \
    '{version: $version, public_publish: false}' \
    >"${fixture}/ci/native_bootstrap_matrix.json"
  jq -S -n --arg version "${version}" \
    '{family_version: $version, public_publish: false}' \
    >"${fixture}/ci/release_repository_authorities.json"
  printf '%s\n' "${version}" >"${fixture}/component/version.txt"
  printf 'version=%s\nregex=%s\nsnapshot=%s\n' \
    "${version}" "${escaped_version}" "${authority_snapshot}" \
    >"${fixture}/component/authority.txt"
}

write_component_authority_family() {
  local version=$1
  local python_version=$2
  local mapping_core_snapshot=$3
  local component_core_snapshot=$4
  local escaped_version=${version//./\\.}
  jq -S -n \
    --arg version "${version}" \
    --arg python "${python_version}" \
    --arg core "${mapping_core_snapshot}" '
    {
      schema: "ait.release.family/v3",
      family: {
        name: "ait-native",
        version: $version,
        channel: "stable",
        tag: ("v" + $version)
      },
      components: [
        {
          id: "ait",
          source_repository: "ait-core",
          source_snapshot: $core,
          version: $version
        },
        {
          id: "ait-node",
          source_repository: "ait-node",
          source_snapshot: "SNP-222222222222",
          version: $version
        },
        {
          id: "ait-python",
          source_repository: "ait-python",
          source_snapshot: "SNP-333333333333",
          version: $python
        },
        {
          id: "ait-runner",
          source_repository: "ait-runner",
          source_snapshot: "SNP-444444444444",
          version: $version
        },
        {
          id: "ait-server",
          source_repository: "ait-server",
          source_snapshot: "SNP-555555555555",
          version: $version
        }
      ]
    }
  ' >"${fixture}/ait-release-family.json"
  jq -S --arg snapshot "${component_core_snapshot}" '
    (.components[] | select(.source_repository == "ait-core") |
      .source_snapshot) = $snapshot
  ' "${fixture}/ait-release-family.json" \
    >"${fixture}/ait-core/ait-release-family.json"
  jq -S -n --arg version "${version}" --arg core "${mapping_core_snapshot}" '
    {
      schema: "ait.release.monorepo-source/v1",
      family_version: $version,
      family_tag: ("v" + $version),
      subtrees: [
        {source_repository: "ait-core", source_snapshot: $core},
        {source_repository: "ait-node", source_snapshot: "SNP-222222222222"},
        {source_repository: "ait-python", source_snapshot: "SNP-333333333333"},
        {source_repository: "ait-runner", source_snapshot: "SNP-444444444444"},
        {source_repository: "ait-server", source_snapshot: "SNP-555555555555"}
      ]
    }
  ' >"${fixture}/ait-monorepo-source.json"
  jq -S -n --arg version "${version}" \
    '{version: $version, public_publish: false}' \
    >"${fixture}/ci/native_bootstrap_matrix.json"
  jq -S -n --arg version "${version}" \
    '{family_version: $version, public_publish: false}' \
    >"${fixture}/ci/release_repository_authorities.json"
  printf '%s\n' "${version}" >"${fixture}/component/version.txt"
  printf 'version=%s\nregex=%s\nmapping_snapshot=%s\ncomponent_snapshot=%s\n' \
    "${version}" "${escaped_version}" "${mapping_core_snapshot}" \
    "${component_core_snapshot}" >"${fixture}/component/authority.txt"
}

write_family 1.2.3-rc.4 1.2.3rc4 SNP-111111111111
printf '\0qualified\n' >"${fixture}/component/blob.bin"
git -C "${fixture}" add -A
git -C "${fixture}" commit -qm 'qualified repair'
qualified_commit=$(git -C "${fixture}" rev-parse HEAD)

write_family 1.2.3-rc.5 1.2.3rc5 SNP-AAAAAAAAAAAA
git -C "${fixture}" add -A
git -C "${fixture}" commit -qm 'version-only release'
release_commit=$(git -C "${fixture}" rev-parse HEAD)

node "${delta}" \
  --repository "${fixture}" \
  --qualified-commit "${qualified_commit}" \
  --release-commit "${release_commit}" >"${temporary_root}/delta.json"
jq -e \
  --arg qualified "${qualified_commit}" \
  --arg release "${release_commit}" '
    .contract == "ait.release.pre-rc-delta/v1" and
    .decision == "pass" and
    .qualified_commit == $qualified and
    .release_commit == $release and
    .qualified_version == "1.2.3-rc.4" and
    .release_version == "1.2.3-rc.5" and
    .authority_snapshot_transitions == [{
      source_repository: "ait-core",
      qualified_snapshot: "SNP-111111111111",
      release_snapshot: "SNP-AAAAAAAAAAAA"
    }] and
    .normalized_version_paths == [
      "component/authority.txt",
      "component/version.txt"
    ]
  ' "${temporary_root}/delta.json" >/dev/null

# Qualification overlays can retain the locked Core while the final tree
# shares that exact source. Verify the real Git delta and receipt handoff.
git -C "${fixture}" checkout -q --detach "${qualified_commit}"
dependency=${fixture}/ait-runner/.ait-external/ait-core
mkdir -p "${dependency}" "${fixture}/ait-core"
write_family 1.2.3-rc.4 1.2.3rc4 SNP-AAAAAAAAAAAA
printf '1.2.3-rc.4\n' >"${fixture}/ait-core/version.txt"
printf '1.2.3-rc.5\n' >"${dependency}/version.txt"
for spec in 'ait-external.toml external' 'ait-external.lock node'; do
  read -r filename table <<<"${spec}"
  printf '[[%s]]\nname = "ait-core"\nrepo_name = "ait-core"\nrepository_index = 0\nsnapshot = "SNP-AAAAAAAAAAAA"\nmaterialize_to = ".ait-external/ait-core"\nlicense = "Apache-2.0"\n' \
    "${table}" >"${fixture}/ait-runner/${filename}"
done
printf '[dependencies]\nait-core = { path = ".ait-external/ait-core/rust/crates/ait-core" }\n' >"${fixture}/ait-runner/Cargo.toml"
jq -n '{contract:"ait.release.source-cache/v1",status:"ready",repo_name:"ait-core",repository_index:0,
  source_snapshot:"SNP-AAAAAAAAAAAA",source_manifest_hash:("a" * 64),source_snapshot_created_at:"1700000000",
  version:"1.2.3-rc.5",materialize_to:".ait-external/ait-core",license:"Apache-2.0",
  source_authority:"ait_remote_snapshot_boundary",workspace_clean:true,remote_coordinates_embedded:false,public_publish:false}' \
  >"${dependency}/source-cache.evidence.json"
runner_layout_map() {
  node --input-type=module - "${repo_root}" "${fixture}" "$1" "$2" "$3" <<'JS'
import { createHash } from 'node:crypto';
import { readFileSync, writeFileSync } from 'node:fs';
import { pathToFileURL } from 'node:url';
const [root, fixture, layout, tree, receipt] = process.argv.slice(2);
const { dependencyTreeDigest } = await import(pathToFileURL(root + '/ci/release_runner_dependency.mjs'));
const path = fixture + '/ait-monorepo-source.json';
const map = JSON.parse(readFileSync(path));
Object.assign(map.subtrees.find(row => row.source_repository === 'ait-core'), {
  path: 'ait-core', source_manifest_hash: 'a'.repeat(64), source_snapshot_created_at: '1700000000',
});
map.subtrees.find(row => row.source_repository === 'ait-runner').core_dependency = {
  layout, content_sha256: dependencyTreeDigest(tree),
  source_cache_evidence_sha256: createHash('sha256').update(readFileSync(receipt)).digest('hex'),
};
writeFileSync(path, JSON.stringify(map));
JS
}
runner_layout_map retained "${dependency}" "${dependency}/source-cache.evidence.json"
git -C "${fixture}" add -A
git -C "${fixture}" commit -qm 'qualify Runner with overlaid top-level Core'
qualified_runner=$(git -C "${fixture}" rev-parse HEAD)
write_family 1.2.3-rc.5 1.2.3rc5 SNP-AAAAAAAAAAAA
mv "${dependency}/source-cache.evidence.json" "${fixture}/ait-runner/source-cache.evidence.json"
mv "${dependency}/version.txt" "${fixture}/ait-core/version.txt"
rmdir "${dependency}" "${fixture}/ait-runner/.ait-external"
printf '[dependencies]\nait-core = { path = "../ait-core/rust/crates/ait-core" }\n' >"${fixture}/ait-runner/Cargo.toml"
runner_layout_map shared "${fixture}/ait-core" "${fixture}/ait-runner/source-cache.evidence.json"
git -C "${fixture}" add -A
git -C "${fixture}" commit -qm 'resolve Runner to its identical shared Core'
release_runner=$(git -C "${fixture}" rev-parse HEAD)
node "${delta}" --repository "${fixture}" --qualified-commit "${qualified_runner}" \
  --release-commit "${release_runner}" >"${temporary_root}/runner-layout-delta.json"
jq -e '.decision == "pass" and (.normalized_version_paths | index("ait-runner/Cargo.toml"))' \
  "${temporary_root}/runner-layout-delta.json" >/dev/null

# Older exports kept identical nested Core bytes even when Cargo used the sibling.
git -C "${fixture}" checkout -q --detach "${qualified_runner}"
git -C "${fixture}" show "${release_runner}:ait-runner/Cargo.toml" >"${fixture}/ait-runner/Cargo.toml"
cp "${dependency}/version.txt" "${fixture}/ait-core/version.txt"
jq 'del(.subtrees[] | select(.source_repository == "ait-runner") | .core_dependency)' \
  "${fixture}/ait-monorepo-source.json" >"${temporary_root}/legacy-runner-map.json"
mv "${temporary_root}/legacy-runner-map.json" "${fixture}/ait-monorepo-source.json"
git -C "${fixture}" add -A
git -C "${fixture}" commit -qm 'qualify Runner with its historical duplicate and sibling Cargo path'
legacy_runner=$(git -C "${fixture}" rev-parse HEAD)
git -C "${fixture}" read-tree --reset -u "${release_runner}"
git -C "${fixture}" commit -qm 'remove the proven duplicate without changing Runner Cargo'
node "${delta}" --repository "${fixture}" --qualified-commit "${legacy_runner}" \
  --release-commit "$(git -C "${fixture}" rev-parse HEAD)" >"${temporary_root}/legacy-runner-layout-delta.json"
jq -e '.decision == "pass" and (.normalized_version_paths | index("ait-runner/Cargo.toml") == null)' \
  "${temporary_root}/legacy-runner-layout-delta.json" >/dev/null

git -C "${fixture}" checkout -q --detach "${qualified_commit}"
mkdir -p "${fixture}/ait-core"
printf '# AIT\nCurrent stable: 1.1.4; 1.2.0 is unreleased.\nRelease source: v1.2.3-rc.4\nInstall ait-native==1.1.4\n' \
  >"${fixture}/README.md"
git -C "${fixture}" add README.md
git -C "${fixture}" commit -qm 'qualified prepublication README'
readme_qualified_commit=$(git -C "${fixture}" rev-parse HEAD)
write_family 1.2.3-rc.5 1.2.3rc5 SNP-AAAAAAAAAAAA
printf '# AIT\nCurrent stable: 1.1.4; 1.2.0 is unreleased.\nRelease source: v1.2.3-rc.5\nInstall ait-native==1.1.4\n' \
  >"${fixture}/README.md"
git -C "${fixture}" add -A
git -C "${fixture}" commit -qm 'release source version with stable README availability'
readme_release_commit=$(git -C "${fixture}" rev-parse HEAD)
node "${delta}" --repository "${fixture}" \
  --qualified-commit "${readme_qualified_commit}" \
  --release-commit "${readme_release_commit}" >"${temporary_root}/readme-delta.json"
jq -e '.decision == "pass" and (.normalized_version_paths | index("README.md") != null)' \
  "${temporary_root}/readme-delta.json" >/dev/null

git -C "${fixture}" checkout -q --detach "${readme_qualified_commit}"
write_family 1.2.3-rc.5 1.2.3rc5 SNP-AAAAAAAAAAAA
printf '# AIT\nCurrent stable: 1.1.4; 1.2.0 is unreleased.\nRelease source: v1.2.3-rc.5\nInstall ait-native==1.2.0\n' \
  >"${fixture}/README.md"
git -C "${fixture}" add -A
git -C "${fixture}" commit -qm 'premature install availability'
readme_premature_commit=$(git -C "${fixture}" rev-parse HEAD)
expect_failure premature-readme-delta node "${delta}" --repository "${fixture}" \
  --qualified-commit "${readme_qualified_commit}" \
  --release-commit "${readme_premature_commit}"
grep -F 'release delta contains non-version changes: README.md' \
  "${temporary_root}/premature-readme-delta.stderr" >/dev/null

git -C "${fixture}" checkout -q --detach "${qualified_commit}"
write_component_authority_family \
  1.2.3 1.2.3 SNP-111111111111 SNP-CCCCCCCCCCCC
git -C "${fixture}" add -A
git -C "${fixture}" commit -qm 'qualified component Snapshot authority'
component_authority_qualified_commit=$(git -C "${fixture}" rev-parse HEAD)

write_component_authority_family \
  1.2.4 1.2.4 SNP-AAAAAAAAAAAA SNP-CCCCCCCCCCCC
git -C "${fixture}" add -A
git -C "${fixture}" commit -qm 'release component Snapshot authority'
component_authority_release_commit=$(git -C "${fixture}" rev-parse HEAD)
node "${delta}" \
  --repository "${fixture}" \
  --qualified-commit "${component_authority_qualified_commit}" \
  --release-commit "${component_authority_release_commit}" \
  >"${temporary_root}/component-authority.json"
jq -e '
  .decision == "pass" and
  .authority_snapshot_transitions == [{
    source_repository: "ait-core",
    qualified_snapshot: "SNP-111111111111",
    release_snapshot: "SNP-AAAAAAAAAAAA"
  }] and
  .component_authority_snapshot_transitions == [{
    source_repository: "ait-core",
    qualified_snapshot: "SNP-CCCCCCCCCCCC",
    release_snapshot: "SNP-AAAAAAAAAAAA"
  }] and
  .normalized_version_paths == [
    "component/authority.txt",
    "component/version.txt"
  ]
' "${temporary_root}/component-authority.json" >/dev/null

git -C "${fixture}" checkout -q --detach \
  "${component_authority_qualified_commit}"
write_component_authority_family \
  1.2.4 1.2.4 SNP-AAAAAAAAAAAA SNP-DDDDDDDDDDDD
git -C "${fixture}" add -A
git -C "${fixture}" commit -qm 'rewritten nested component Snapshot authority'
component_authority_rewrite_commit=$(git -C "${fixture}" rev-parse HEAD)
expect_failure component-authority-rewrite node "${delta}" \
  --repository "${fixture}" \
  --qualified-commit "${component_authority_qualified_commit}" \
  --release-commit "${component_authority_rewrite_commit}"
grep -F 'release nested core family rewrites qualified component' \
  "${temporary_root}/component-authority-rewrite.stderr" >/dev/null

git -C "${fixture}" checkout -q --detach \
  "${component_authority_qualified_commit}"
write_component_authority_family \
  1.2.4 1.2.4 SNP-AAAAAAAAAAAA SNP-CCCCCCCCCCCC
printf 'unbound_snapshot=%s\n' SNP-EEEEEEEEEEEE \
  >>"${fixture}/component/authority.txt"
git -C "${fixture}" add -A
git -C "${fixture}" commit -qm 'unbound component Snapshot token'
component_authority_unbound_commit=$(git -C "${fixture}" rev-parse HEAD)
expect_failure component-authority-unbound node "${delta}" \
  --repository "${fixture}" \
  --qualified-commit "${component_authority_qualified_commit}" \
  --release-commit "${component_authority_unbound_commit}"
grep -F 'release delta contains non-version changes' \
  "${temporary_root}/component-authority-unbound.stderr" >/dev/null

git -C "${fixture}" checkout -q --detach \
  "${component_authority_qualified_commit}"
write_component_authority_family \
  1.2.4 1.2.4 SNP-AAAAAAAAAAAA SNP-CCCCCCCCCCCC
jq '.family.name = "ait-native-drift"' \
  "${fixture}/ait-core/ait-release-family.json" \
  >"${fixture}/ait-core/ait-release-family.tmp"
mv "${fixture}/ait-core/ait-release-family.tmp" \
  "${fixture}/ait-core/ait-release-family.json"
git -C "${fixture}" add -A
git -C "${fixture}" commit -qm 'nested family structural drift'
component_authority_drift_commit=$(git -C "${fixture}" rev-parse HEAD)
expect_failure component-authority-drift node "${delta}" \
  --repository "${fixture}" \
  --qualified-commit "${component_authority_qualified_commit}" \
  --release-commit "${component_authority_drift_commit}"
grep -F 'release nested core family may differ from the root family only' \
  "${temporary_root}/component-authority-drift.stderr" >/dev/null

git -C "${fixture}" checkout -q --detach \
  "${component_authority_qualified_commit}"
write_component_authority_family \
  1.2.4 1.2.4 SNP-AAAAAAAAAAAA SNP-CCCCCCCCCCCC
rm "${fixture}/ait-core/ait-release-family.json"
git -C "${fixture}" add -A
git -C "${fixture}" commit -qm 'one-sided nested family authority'
component_authority_missing_commit=$(git -C "${fixture}" rev-parse HEAD)
expect_failure component-authority-missing node "${delta}" \
  --repository "${fixture}" \
  --qualified-commit "${component_authority_qualified_commit}" \
  --release-commit "${component_authority_missing_commit}"
grep -F 'nested core family authority must be present in both' \
  "${temporary_root}/component-authority-missing.stderr" >/dev/null

git -C "${fixture}" checkout -q --detach "${qualified_commit}"
write_family 1.2.3-rc.5 1.2.3rc5 SNP-AAAAAAAAAAAA
printf 'behavior=changed\n' >>"${fixture}/component/authority.txt"
git -C "${fixture}" add -A
git -C "${fixture}" commit -qm 'forbidden release behavior'
non_version_commit=$(git -C "${fixture}" rev-parse HEAD)
expect_failure non-version node "${delta}" \
  --repository "${fixture}" \
  --qualified-commit "${qualified_commit}" \
  --release-commit "${non_version_commit}"
grep -F 'release delta contains non-version changes' \
  "${temporary_root}/non-version.stderr" >/dev/null

printf 'second generation\n' >>"${fixture}/component/authority.txt"
git -C "${fixture}" add -A
git -C "${fixture}" commit -qm 'non-direct forbidden release behavior'
non_direct_commit=$(git -C "${fixture}" rev-parse HEAD)
expect_failure non-direct node "${delta}" \
  --repository "${fixture}" \
  --qualified-commit "${qualified_commit}" \
  --release-commit "${non_direct_commit}"
grep -F 'release commit must be the single direct child' \
  "${temporary_root}/non-direct.stderr" >/dev/null

git -C "${fixture}" checkout -q --detach "${qualified_commit}"
write_family 1.2.3-rc.5 1.2.3rc5 \
  SNP-AAAAAAAAAAAA SNP-FFFFFFFFFFFF
git -C "${fixture}" add -A
git -C "${fixture}" commit -qm 'unbound Snapshot release behavior'
unbound_snapshot_commit=$(git -C "${fixture}" rev-parse HEAD)
expect_failure unbound-snapshot node "${delta}" \
  --repository "${fixture}" \
  --qualified-commit "${qualified_commit}" \
  --release-commit "${unbound_snapshot_commit}"
grep -F 'release delta contains non-version changes' \
  "${temporary_root}/unbound-snapshot.stderr" >/dev/null

git -C "${fixture}" checkout -q --detach "${qualified_commit}"
write_family 1.2.3-rc.5 1.2.3rc5 SNP-AAAAAAAAAAAA
printf 'added path\n' >"${fixture}/component/added.txt"
git -C "${fixture}" add -A
git -C "${fixture}" commit -qm 'added non-authority release path'
added_path_commit=$(git -C "${fixture}" rev-parse HEAD)
expect_failure added-path node "${delta}" \
  --repository "${fixture}" \
  --qualified-commit "${qualified_commit}" \
  --release-commit "${added_path_commit}"

git -C "${fixture}" checkout -q --detach "${qualified_commit}"
write_family 1.2.3-rc.5 1.2.3rc5 SNP-AAAAAAAAAAAA
printf '\0release\n' >"${fixture}/component/blob.bin"
git -C "${fixture}" add -A
git -C "${fixture}" commit -qm 'changed binary release path'
binary_path_commit=$(git -C "${fixture}" rev-parse HEAD)
expect_failure binary-path node "${delta}" \
  --repository "${fixture}" \
  --qualified-commit "${qualified_commit}" \
  --release-commit "${binary_path_commit}"
grep -F 'release delta changes a binary non-authority path' \
  "${temporary_root}/binary-path.stderr" >/dev/null

git -C "${fixture}" checkout -q --detach "${qualified_commit}"
write_family 1.2.3 1.2.3 SNP-111111111111
git -C "${fixture}" add -A
git -C "${fixture}" commit -qm 'qualified stable base'
stable_base_commit=$(git -C "${fixture}" rev-parse HEAD)

write_family 1.2.4 1.2.4 SNP-AAAAAAAAAAAA
git -C "${fixture}" add -A
git -C "${fixture}" commit -qm 'stable patch release'
stable_patch_commit=$(git -C "${fixture}" rev-parse HEAD)
node "${delta}" \
  --repository "${fixture}" \
  --qualified-commit "${stable_base_commit}" \
  --release-commit "${stable_patch_commit}" >"${temporary_root}/stable-patch.json"
jq -e '
  .decision == "pass" and
  .qualified_version == "1.2.3" and
  .release_version == "1.2.4"
' "${temporary_root}/stable-patch.json" >/dev/null

git -C "${fixture}" checkout -q --detach "${stable_base_commit}"
write_family 1.2.5 1.2.5 SNP-AAAAAAAAAAAA
git -C "${fixture}" add -A
git -C "${fixture}" commit -qm 'stable patch skip'
stable_skip_commit=$(git -C "${fixture}" rev-parse HEAD)
expect_failure stable-skip node "${delta}" \
  --repository "${fixture}" \
  --qualified-commit "${stable_base_commit}" \
  --release-commit "${stable_skip_commit}"
grep -F 'advance a qualified stable base by exactly one patch version' \
  "${temporary_root}/stable-skip.stderr" >/dev/null

git -C "${fixture}" checkout -q --detach "${stable_base_commit}"
printf 'own 1.2.3 dependency 1.2.3 kept\n' >"${fixture}/component/mixed.txt"
git -C "${fixture}" add -A
git -C "${fixture}" commit -qm 'qualified stable base with mixed occurrences'
mixed_base_commit=$(git -C "${fixture}" rev-parse HEAD)
git -C "${fixture}" checkout -q --detach "${mixed_base_commit}"
write_family 1.2.4 1.2.4 SNP-AAAAAAAAAAAA
printf 'own 1.2.4 dependency 1.2.3 kept\n' >"${fixture}/component/mixed.txt"
git -C "${fixture}" add -A
git -C "${fixture}" commit -qm 'stable patch advancing only the family occurrence'
mixed_patch_commit=$(git -C "${fixture}" rev-parse HEAD)
node "${delta}" \
  --repository "${fixture}" \
  --qualified-commit "${mixed_base_commit}" \
  --release-commit "${mixed_patch_commit}" >"${temporary_root}/mixed-patch.json"
jq -e '.decision == "pass"' "${temporary_root}/mixed-patch.json" >/dev/null

git -C "${fixture}" checkout -q --detach "${mixed_base_commit}"
write_family 1.2.4 1.2.4 SNP-AAAAAAAAAAAA
printf 'own 1.2.4 dependency 9.9.9 kept\n' >"${fixture}/component/mixed.txt"
git -C "${fixture}" add -A
git -C "${fixture}" commit -qm 'stable patch with a non-token edit'
mixed_bad_commit=$(git -C "${fixture}" rev-parse HEAD)
expect_failure mixed-non-token node "${delta}" \
  --repository "${fixture}" \
  --qualified-commit "${mixed_base_commit}" \
  --release-commit "${mixed_bad_commit}"
grep -F 'release delta contains non-version changes' \
  "${temporary_root}/mixed-non-token.stderr" >/dev/null

git -C "${fixture}" checkout -q --detach "${stable_base_commit}"
write_family 1.3.0 1.3.0 SNP-AAAAAAAAAAAA
git -C "${fixture}" add -A
git -C "${fixture}" commit -qm 'stable minor release'
stable_minor_ok_commit=$(git -C "${fixture}" rev-parse HEAD)
node "${delta}" \
  --repository "${fixture}" \
  --qualified-commit "${stable_base_commit}" \
  --release-commit "${stable_minor_ok_commit}" >"${temporary_root}/stable-minor-ok.json"
jq -e '
  .decision == "pass" and
  .qualified_version == "1.2.3" and
  .release_version == "1.3.0"
' "${temporary_root}/stable-minor-ok.json" >/dev/null

git -C "${fixture}" checkout -q --detach "${stable_base_commit}"
write_family 1.4.0 1.4.0 SNP-AAAAAAAAAAAA
git -C "${fixture}" add -A
git -C "${fixture}" commit -qm 'stable minor skip'
stable_minor_skip_commit=$(git -C "${fixture}" rev-parse HEAD)
expect_failure stable-minor-skip node "${delta}" \
  --repository "${fixture}" \
  --qualified-commit "${stable_base_commit}" \
  --release-commit "${stable_minor_skip_commit}"

git -C "${fixture}" checkout -q --detach "${stable_base_commit}"
write_family 1.3.1 1.3.1 SNP-AAAAAAAAAAAA
git -C "${fixture}" add -A
git -C "${fixture}" commit -qm 'stable minor with nonzero patch'
stable_minor_patch_commit=$(git -C "${fixture}" rev-parse HEAD)
expect_failure stable-minor-nonzero-patch node "${delta}" \
  --repository "${fixture}" \
  --qualified-commit "${stable_base_commit}" \
  --release-commit "${stable_minor_patch_commit}"

git -C "${fixture}" checkout -q --detach "${stable_base_commit}"
write_family 2.0.0 2.0.0 SNP-AAAAAAAAAAAA
git -C "${fixture}" add -A
git -C "${fixture}" commit -qm 'stable major jump'
stable_major_commit=$(git -C "${fixture}" rev-parse HEAD)
expect_failure stable-major-jump node "${delta}" \
  --repository "${fixture}" \
  --qualified-commit "${stable_base_commit}" \
  --release-commit "${stable_major_commit}"

# An unbound nested Core family (the ait-native template) is admitted on both
# sides of the version-only delta; only the root family binds Snapshots.
git -C "${fixture}" checkout -q --detach "${component_authority_qualified_commit}"
jq -S '.components[].source_snapshot = "unbound"' \
  "${fixture}/ait-core/ait-release-family.json" \
  >"${fixture}/ait-core/ait-release-family.tmp"
mv "${fixture}/ait-core/ait-release-family.tmp" \
  "${fixture}/ait-core/ait-release-family.json"
git -C "${fixture}" add -A
git -C "${fixture}" commit -qm 'unbound nested family template (qualified)'
unbound_qualified_commit=$(git -C "${fixture}" rev-parse HEAD)
write_component_authority_family 1.2.4 1.2.4 SNP-CCCCCCCCCCCC SNP-CCCCCCCCCCCC
jq -S '.components[].source_snapshot = "unbound"' \
  "${fixture}/ait-core/ait-release-family.json" \
  >"${fixture}/ait-core/ait-release-family.tmp"
mv "${fixture}/ait-core/ait-release-family.tmp" \
  "${fixture}/ait-core/ait-release-family.json"
git -C "${fixture}" add -A
git -C "${fixture}" commit -qm 'unbound nested family template (release)'
unbound_release_commit=$(git -C "${fixture}" rev-parse HEAD)
node "${delta}" \
  --repository "${fixture}" \
  --qualified-commit "${unbound_qualified_commit}" \
  --release-commit "${unbound_release_commit}" >"${temporary_root}/unbound-delta.json"
jq -e '
  .decision == "pass" and .component_authority_snapshot_transitions == []
' "${temporary_root}/unbound-delta.json" >/dev/null
git -C "${fixture}" checkout -q --detach "${unbound_qualified_commit}"
write_component_authority_family 1.2.4 1.2.4 SNP-CCCCCCCCCCCC SNP-CCCCCCCCCCCC
jq -S '.components[].source_snapshot = "unbound" |
  (.components[] | select(.id == "ait")).source_snapshot = "SNP-CCCCCCCCCCCC"' \
  "${fixture}/ait-core/ait-release-family.json" \
  >"${fixture}/ait-core/ait-release-family.tmp"
mv "${fixture}/ait-core/ait-release-family.tmp" \
  "${fixture}/ait-core/ait-release-family.json"
git -C "${fixture}" add -A
git -C "${fixture}" commit -qm 'mixed nested family template'
mixed_release_commit=$(git -C "${fixture}" rev-parse HEAD)
expect_failure mixed-nested node "${delta}" \
  --repository "${fixture}" \
  --qualified-commit "${unbound_qualified_commit}" \
  --release-commit "${mixed_release_commit}"
grep -F 'completely bound or completely unbound' \
  "${temporary_root}/mixed-nested.stderr" >/dev/null

git -C "${fixture}" checkout -q --detach "${unbound_qualified_commit}"
immutable_core=${fixture}/ait-runner/.ait-external/ait-core
mkdir -p "${immutable_core}"
printf 'version = "1.2.3"\n' >"${immutable_core}/Cargo.toml"
printf '[package]\nversion = "1.2.3"\n[dependencies]\nait-core = { path = ".ait-external/ait-core/rust/crates/ait-core" }\n' \
  >"${fixture}/ait-runner/Cargo.toml"
git -C "${fixture}" add -A
git -C "${fixture}" commit -qm 'qualified immutable Runner dependency'
immutable_qualified=$(git -C "${fixture}" rev-parse HEAD)
write_component_authority_family 1.2.4 1.2.4 SNP-CCCCCCCCCCCC SNP-CCCCCCCCCCCC
jq -S '.components[].source_snapshot = "unbound"' "${fixture}/ait-core/ait-release-family.json" >"${fixture}/ait-core/family.tmp"
mv "${fixture}/ait-core/family.tmp" "${fixture}/ait-core/ait-release-family.json"
printf '[package]\nversion = "1.2.4"\n[dependencies]\nait-core = { path = ".ait-external/ait-core/rust/crates/ait-core" }\n' \
  >"${fixture}/ait-runner/Cargo.toml"
git -C "${fixture}" add -A
git -C "${fixture}" commit -qm 'version-only pair retains the declared Runner dependency'
retained_release=$(git -C "${fixture}" rev-parse HEAD)
node "${delta}" --repository "${fixture}" --qualified-commit "${immutable_qualified}" \
  --release-commit "${retained_release}" >"${temporary_root}/retained-runner-delta.json"
jq -e '.decision == "pass"' "${temporary_root}/retained-runner-delta.json" >/dev/null
git -C "${fixture}" checkout -q --detach "${immutable_qualified}"
git -C "${fixture}" checkout "${retained_release}" -- .
printf '[package]\nversion = "1.2.4"\n[dependencies]\nait-core = { path = "../ait-core/rust/crates/ait-core" }\n' \
  >"${fixture}/ait-runner/Cargo.toml"
git -C "${fixture}" add -A
git -C "${fixture}" commit -qm 'forbidden non-version Runner dependency path change'
changed_runner_path=$(git -C "${fixture}" rev-parse HEAD)
expect_failure runner-dependency-path node "${delta}" --repository "${fixture}" \
  --qualified-commit "${immutable_qualified}" --release-commit "${changed_runner_path}"
grep -F 'release delta contains non-version changes: ait-runner/Cargo.toml' \
  "${temporary_root}/runner-dependency-path.stderr" >/dev/null
git -C "${fixture}" checkout -q --detach "${immutable_qualified}"
git -C "${fixture}" checkout "${retained_release}" -- .
printf 'version = "1.2.4"\n' >"${immutable_core}/Cargo.toml"
git -C "${fixture}" add -A
git -C "${fixture}" commit -qm 'forbidden version rewrite of immutable dependency'
immutable_release=$(git -C "${fixture}" rev-parse HEAD)
expect_failure immutable-runner-core node "${delta}" --repository "${fixture}" \
  --qualified-commit "${immutable_qualified}" --release-commit "${immutable_release}"
grep -F 'changes immutable Runner Core source' "${temporary_root}/immutable-runner-core.stderr" >/dev/null

git -C "${fixture}" checkout -q --detach "${stable_base_commit}"
write_family 1.2.0 1.2.0 SNP-AAAAAAAAAAAA
inventory_path=ait-core/rust/crates/ait-cli/tests/fixtures/language_cli_inventory.json
inventory=${fixture}/${inventory_path}
conformance_path=ait-core/rust/crates/ait-cli/tests/fixtures/cli_result_conformance.json
conformance=${fixture}/${conformance_path}
node_inventory=${fixture}/ait-node/lib/cli-control-metadata.json
python_inventory=${fixture}/ait-python/src/ait_python/_cli_metadata.json.gz
mkdir -p "$(dirname -- "${inventory}")" "$(dirname -- "${node_inventory}")" "$(dirname -- "${python_inventory}")"
write_inventory_mirrors() {
  cp "${inventory}" "${node_inventory}"
  gzip -n -6 -c "${inventory}" >"${python_inventory}"
}
write_active_core_lock() {
  for package in ait-cli ait-napi ait-py; do
    printf '[[package]]\nname = "%s"\nversion = "%s"\n' "${package}" "$1"
  done >"${fixture}/ait-core/rust/Cargo.lock"
}
jq -S -n '{
  schema: "ait.language-cli-inventory/v1",
  source_path: "rust/crates/ait-cli/src/main_app/cli_args.rs",
  source_sha256: ("ab" * 32), result_contract: "ait-cli-result/v2",
  commands: [{example: {version: "1.2.0"}}],
  controls: {version: {exit_code: 0, result: {
    command: "version", contract: "ait-cli-result/v2", outcome: "ok", data: {program: "ait", version: "1.2.0"}
  }}}
}' >"${inventory}"
jq -S -n '{
  event_contract: "ait-cli-event/v1", result_contract: "ait-cli-result/v2", schema: "ait.cli-result-conformance/v1",
  vectors: [{id:"other",kind:"diagnostic",example:{version:"1.2.0"}}, {
    id:"version",kind:"version",completion:{exit_code:0,result:{
      command:"version",contract:"ait-cli-result/v2",outcome:"ok",data:{program:"ait",version:"1.2.0"}
    }}
  }]
}' >"${conformance}"
write_inventory_mirrors
write_active_core_lock 1.2.0
git -C "${fixture}" add -A
git -C "${fixture}" commit -qm 'qualified Core CLI inventory'
inventory_qualified=$(git -C "${fixture}" rev-parse HEAD)
write_family 1.2.1 1.2.1 SNP-AAAAAAAAAAAA
write_active_core_lock 1.2.1
jq -S '.controls.version.result.data.version = "1.2.1"' "${inventory}" >"${inventory}.tmp"
mv "${inventory}.tmp" "${inventory}"
jq -S '.vectors[1].completion.result.data.version = "1.2.1"' "${conformance}" >"${conformance}.tmp"
mv "${conformance}.tmp" "${conformance}"
write_inventory_mirrors
git -C "${fixture}" add -A
git -C "${fixture}" commit -qm 'advance the Core CLI inventory version field'
inventory_release=$(git -C "${fixture}" rev-parse HEAD)
node "${delta}" --repository "${fixture}" --qualified-commit "${inventory_qualified}" \
  --release-commit "${inventory_release}" >"${temporary_root}/core-cli-delta.json"
jq -e --arg inventory "${inventory_path}" --arg conformance "${conformance_path}" '
  .decision == "pass" and (.normalized_version_paths | index($inventory) != null) and
  (.normalized_version_paths | index($conformance) != null) and
  (.normalized_version_paths | index("ait-node/lib/cli-control-metadata.json") != null) and
  (.normalized_version_paths | index("ait-python/src/ait_python/_cli_metadata.json.gz") != null)
' \
  "${temporary_root}/core-cli-delta.json" >/dev/null

for drift in missing-advance neighboring-example parser-fingerprint; do
  git -C "${fixture}" checkout -q --detach "${inventory_qualified}"
  git -C "${fixture}" checkout "${inventory_release}" -- .
  case "${drift}" in
    missing-advance) expression='.controls.version.result.data.version = "1.2.0"' ;;
    neighboring-example) expression='.commands[0].example.version = "1.2.1"' ;;
    parser-fingerprint) expression='.source_sha256 = ("cd" * 32)' ;;
  esac
  jq -S "${expression}" "${inventory}" >"${inventory}.tmp"
  mv "${inventory}.tmp" "${inventory}"
  git -C "${fixture}" add -A
  git -C "${fixture}" commit -qm "forbidden CLI inventory drift ${drift}"
  expect_failure "${drift}" node "${delta}" --repository "${fixture}" \
    --qualified-commit "${inventory_qualified}" --release-commit "$(git -C "${fixture}" rev-parse HEAD)"
  grep -F 'advance only the Core CLI inventory version field' "${temporary_root}/${drift}.stderr" >/dev/null
done

for drift in conformance-missing-advance conformance-neighboring-vector; do
  git -C "${fixture}" checkout -q --detach "${inventory_qualified}"
  git -C "${fixture}" checkout "${inventory_release}" -- .
  case "${drift}" in
    conformance-missing-advance) expression='.vectors[1].completion.result.data.version = "1.2.0"' ;;
    conformance-neighboring-vector) expression='.vectors[0].example.version = "1.2.1"' ;;
  esac
  jq -S "${expression}" "${conformance}" >"${conformance}.tmp"
  mv "${conformance}.tmp" "${conformance}"
  git -C "${fixture}" add -A
  git -C "${fixture}" commit -qm "forbidden CLI conformance drift ${drift}"
  expect_failure "${drift}" node "${delta}" --repository "${fixture}" \
    --qualified-commit "${inventory_qualified}" --release-commit "$(git -C "${fixture}" rev-parse HEAD)"
  grep -F 'advance only the Core CLI conformance version field' "${temporary_root}/${drift}.stderr" >/dev/null
done

git -C "${fixture}" checkout -q --detach "${inventory_qualified}"
git -C "${fixture}" checkout "${inventory_release}" -- .
printf '' | gzip -n -6 -c >>"${python_inventory}"
git -C "${fixture}" add -A
git -C "${fixture}" commit -qm 'forbidden extra gzip inventory member'
expect_failure extra-inventory-member node "${delta}" --repository "${fixture}" \
  --qualified-commit "${inventory_qualified}" --release-commit "$(git -C "${fixture}" rev-parse HEAD)"
grep -F 'extra gzip data' "${temporary_root}/extra-inventory-member.stderr" >/dev/null

# Mixed-version 1.2.2 -> 1.2.3 BOM with source_commit CMT- IDs and unchanged ait-server/ait-runner at 1.2.1
bom_repo=${temporary_root}/bom-delta-repo
mkdir -p "${bom_repo}/ci" "${bom_repo}/ait-core/rust/crates/ait-cli/tests/fixtures" "${bom_repo}/ait-runner" "${bom_repo}/ait-server" "${bom_repo}/ait-python/src/ait_python" "${bom_repo}/ait-node"
git -C "${bom_repo}" init -q
git -C "${bom_repo}" config user.name 'AIT pre-RC test'
git -C "${bom_repo}" config user.email 'pre-rc@localhost'
write_bom_delta_commit() {
  local fam=$1 core=$2 py=$3 node=$4
  jq -S -n --arg f "$fam" --arg c "$core" --arg p "$py" --arg n "$node" '
    {
      schema: "ait.release.family/v3",
      family: { name: "ait-native", version: $f, channel: "stable", tag: ("v" + $f) },
      components: [
        {id:"ait",source_repository:"ait-core",source_commit:"CMT-111111111111",version_scheme:"component",version:$c},
        {id:"ait-python",source_repository:"ait-python",source_commit:"CMT-222222222222",version_scheme:"component_pep440",version:$p},
        {id:"ait-node",source_repository:"ait-node",source_commit:"CMT-333333333333",version_scheme:"component",version:$n},
        {id:"ait-server",source_repository:"ait-server",source_commit:"CMT-444444444444",version_scheme:"component",version:"1.2.1"},
        {id:"ait-runner",source_repository:"ait-runner",source_commit:"CMT-555555555555",version_scheme:"component",version:"1.2.1"}
      ]
    }' >"${bom_repo}/ait-release-family.json"
  jq -S -n --arg f "$fam" '{schema:"ait.release.monorepo-source/v1",family_version:$f,family_tag:("v"+$f),subtrees:[{source_repository:"ait-core",source_snapshot:"SNP-111111111111"},{source_repository:"ait-python",source_snapshot:"SNP-222222222222"},{source_repository:"ait-node",source_snapshot:"SNP-333333333333"},{source_repository:"ait-server",source_snapshot:"SNP-444444444444"},{source_repository:"ait-runner",source_snapshot:"SNP-555555555555"}]}' >"${bom_repo}/ait-monorepo-source.json"
  jq -S -n --arg f "$fam" '{version:$f}' >"${bom_repo}/ci/native_bootstrap_matrix.json"
  jq -S -n --arg f "$fam" '{family_version:$f}' >"${bom_repo}/ci/release_repository_authorities.json"
  printf 'version = "%s"\n' "${core}" >"${bom_repo}/ait-core/Cargo.toml"
  printf 'version = "%s"\n' "${node}" >"${bom_repo}/ait-node/package.json"
  printf 'version = "1.2.1"\n' >"${bom_repo}/ait-server/Cargo.toml"
  printf 'version = "1.2.1"\n' >"${bom_repo}/ait-runner/Cargo.toml"
  jq -n --arg v "${core}" '{schema:"ait.language-cli-inventory/v1",source_path:"rust/crates/ait-cli/src/main_app/cli_args.rs",source_sha256:("ab"*32),result_contract:"ait-cli-result/v2",commands:[],controls:{version:{exit_code:0,result:{command:"version",contract:"ait-cli-result/v2",data:{program:"ait",version:$v},outcome:"ok"}}}}' >"${bom_repo}/ait-core/rust/crates/ait-cli/tests/fixtures/language_cli_inventory.json"
  printf '{"controls":{"version":{"result":{"command":"version","contract":"ait-cli-result/v2","data":{"program":"ait","version":"1.2.1"},"outcome":"ok"},"exit_code":0}},"schema":"ait.language-cli-inventory/v1","source_path":"rust/crates/ait-cli/src/main_app/cli_args.rs","source_sha256":"%s","result_contract":"ait-cli-result/v2","commands":[]}' "$(printf 'ab%.0s' {1..32})" | gzip -n -c >"${bom_repo}/ait-python/src/ait_python/_cli_metadata.json.gz"
}
write_bom_delta_commit 1.2.2 1.2.2 1.2.1 1.2.2
git -C "${bom_repo}" add -A && git -C "${bom_repo}" commit -qm 'bom 1.2.2'
bom_q=$(git -C "${bom_repo}" rev-parse HEAD)
write_bom_delta_commit 1.2.3 1.2.3 1.2.1 1.2.3
git -C "${bom_repo}" add -A && git -C "${bom_repo}" commit -qm 'bom 1.2.3'
bom_r=$(git -C "${bom_repo}" rev-parse HEAD)
node "${delta}" --repository "${bom_repo}" --qualified-commit "${bom_q}" --release-commit "${bom_r}" >/dev/null
git -C "${bom_repo}" checkout -q "${bom_q}" -- .
write_bom_delta_commit 1.2.3 1.2.3 1.2.1 1.2.3
jq '.components[0] |= (del(.source_commit) + {source_snapshot: "SNP-111111111111"})' "${bom_repo}/ait-release-family.json" >"${bom_repo}/fam.tmp"
mv "${bom_repo}/fam.tmp" "${bom_repo}/ait-release-family.json"
cp "${bom_repo}/ait-release-family.json" "${bom_repo}/ait-core/ait-release-family.json"
git -C "${bom_repo}" add -A && git -C "${bom_repo}" commit -qm 'bom snp reject'
expect_failure bom-delta-snp node "${delta}" --repository "${bom_repo}" --qualified-commit "${bom_q}" --release-commit "$(git -C "${bom_repo}" rev-parse HEAD)"

printf 'pre-RC qualification contract: pass\n'
