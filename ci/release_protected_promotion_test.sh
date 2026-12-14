#!/usr/bin/env bash
set -euo pipefail

repo_root=$(CDPATH='' cd -- "$(dirname -- "$0")/.." && pwd)
promotion=${repo_root}/ci/release_protected_promotion.sh
endpoint=${repo_root}/ci/release_endpoint_publication.sh
receipts=${repo_root}/.github/workflows/ait-release-component-receipts.yml
inventory=${repo_root}/ci/release_dossier_inventory.sh
temporary_root=$(mktemp -d "${TMPDIR:-/tmp}/ait-protected-promotion-test.XXXXXX")

cleanup() {
  case "${temporary_root}" in
    "${TMPDIR:-/tmp}"/ait-protected-promotion-test.*) rm -rf -- "${temporary_root}" ;;
    *) printf 'refusing to remove unexpected promotion test path: %s\n' \
      "${temporary_root}" >&2 ;;
  esac
}
trap cleanup EXIT HUP INT TERM

fail() {
  printf '%s\n' "$1" >&2
  exit 65
}

for required in "${promotion}" "${endpoint}"; do
  test -x "${required}" || fail "release-control script is not executable: ${required}"
  bash -n "${required}" || fail "release-control script does not parse: ${required}"
done
test -f "${receipts}" ||
  fail 'component-receipts workflow is missing'

# The frozen family dossier inventory is produced by the component-receipts
# workflow and consumed by both protected promotion and endpoint publication.
# Derive the producer inventory and require every consumer allowlist to equal
# it exactly, so a new dossier member can never reach a fail-closed consumer
# that has not been taught about it.
producer_inventory=${temporary_root}/producer-inventory
grep -o '\${dossier}/[A-Za-z0-9._-]\+' "${receipts}" |
  sed 's|^\${dossier}/||' | LC_ALL=C sort -u >"${producer_inventory}"
test -s "${producer_inventory}" ||
  fail 'component-receipts workflow publishes no family dossier member'

expected_inventory=${temporary_root}/expected-inventory
printf '%s\n' \
  ait-monorepo-source.json \
  ait-native-source-tree.tar.gz \
  ait-public-git-source.evidence.json \
  ait-release.assembly-recovery.json \
  ait-release.build.json \
  ait-release.candidate.json \
  ait-release.check.json \
  ait-release.pre-tag-admission.json \
  ait-release.promotion.json \
  ait-release.receipt-matrix.json \
  frozen \
  packages | LC_ALL=C sort >"${expected_inventory}"
if ! diff -u "${expected_inventory}" "${producer_inventory}"; then
  fail 'component-receipts family dossier inventory is not the expected contract'
fi

consumer_inventory=${temporary_root}/consumer-inventory
awk '
  /^  local paths=\(/ { collecting=1; next }
  collecting && /^  \)/ { collecting=0 }
  collecting { print $1 }
  /paths\+=\(ait-release\.assembly-recovery\.json/ {
    sub(/^.*paths\+=\(/, ""); sub(/\).*/, "");
    for (i=1; i<=NF; i++) print $i
  }
' "${inventory}" | LC_ALL=C sort -u >"${consumer_inventory}"
diff -u "${producer_inventory}" "${consumer_inventory}" ||
  fail 'shared dossier inventory allowlist drifted from the producer'
for consumer in "${promotion}" "${endpoint}"; do
  grep -F 'release_dossier_inventory.sh"' "${consumer}" >/dev/null &&
    grep -F 'verify_family_dossier_inventory "${dossier_root}"' "${consumer}" >/dev/null ||
    fail "consumer does not use the shared dossier inventory check: ${consumer}"
done

# The pre-tag admission record must be semantically revalidated, not merely
# admitted into the inventory, and its digest must be bound into the
# protected-promotion evidence that endpoint publication later consumes.
for clause in \
  'ait.release.operator.pre-tag-admission/v1' \
  'ready_for_component_receipts' \
  '.tag == {created: false, verified: false}' \
  '([.mutation[]] | all(. == false))' \
  'pre_tag_admission_sha256: $pre_tag_admission_sha256' \
  'pre_tag_admission_verified: true' \
  'pre-tag admission record does not admit this exact tagged release'; do
  grep -F -- "${clause}" "${promotion}" >/dev/null ||
    fail "protected promotion lost a pre-tag admission clause: ${clause}"
done
for clause in \
  '.dossier.pre_tag_admission_verified == true' \
  '.dossier.pre_tag_admission_sha256' \
  'family dossier pre-tag admission differs from the selected authority'; do
  grep -F -- "${clause}" "${endpoint}" >/dev/null ||
    fail "endpoint publication lost a pre-tag admission clause: ${clause}"
done

# The dossier inventory gate runs after the protected-promotion command
# preflight, so assert that preflight independently and then satisfy it with
# appended stubs. Real tools always win the PATH lookup; the stubs only make
# the behavioural cases below reach the inventory gate on any host.
for required_command in cargo diff find git jq node rustup tar; do
  grep -F -- "for command in cargo diff find git jq node rustup tar; do" \
    "${promotion}" >/dev/null ||
    fail 'protected promotion lost its exact command preflight'
done
stub_bin=${temporary_root}/stub-bin
mkdir -p "${stub_bin}"
for required_command in cargo diff find git jq node rustup tar; do
  command -v "${required_command}" >/dev/null && continue
  printf '#!/usr/bin/env bash\nexit 70\n' >"${stub_bin}/${required_command}"
  chmod +x "${stub_bin}/${required_command}"
done
PATH=${PATH}:${stub_bin}
export PATH

# Behavioural fail-closed coverage for the dossier inventory gate.
export AIT_RELEASE_AUTHORIZATION_REF='weita2026/ait-native/.github/workflows/ait-release-protected-promotion.yml@refs/heads/main'
export AIT_RELEASE_AUTHORIZATION_RUN_ATTEMPT=1
export AIT_RELEASE_AUTHORIZATION_RUN_ID=1
export AIT_RELEASE_AUTHORIZATION_SHA=0123456789abcdef0123456789abcdef01234567
export AIT_RELEASE_CHANNEL=rc
export AIT_RELEASE_CHECKSUM_SHA256=aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa
export AIT_RELEASE_COORDINATOR_SNAPSHOT=SNP-0123456789AB
export AIT_RELEASE_DOSSIER_ARTIFACT_DIGEST=sha256:bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb
export AIT_RELEASE_DOSSIER_ARTIFACT_ID=1
export AIT_RELEASE_FROZEN_MANIFEST_SHA256=cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc
export AIT_RELEASE_GIT_COMMIT=89abcdef0123456789abcdef0123456789abcdef
export AIT_RELEASE_ID=REL-FAM-0123456789ABCDEF
export AIT_RELEASE_QUALIFICATION_RUN_ID=2
export AIT_RELEASE_QUALIFICATION_RUN_ATTEMPT=1
export AIT_RELEASE_QUALIFICATION_CONTROL_COMMIT=1111111111111111111111111111111111111111
export AIT_RELEASE_CANDIDATE_ARTIFACT_ID=2
export AIT_RELEASE_CANDIDATE_ARTIFACT_DIGEST=sha256:2222222222222222222222222222222222222222222222222222222222222222
export AIT_RELEASE_CANDIDATE_STATUS_SHA256=3333333333333333333333333333333333333333333333333333333333333333
export AIT_RELEASE_AGGREGATE_ARTIFACT_ID=3
export AIT_RELEASE_AGGREGATE_ARTIFACT_DIGEST=sha256:4444444444444444444444444444444444444444444444444444444444444444
export AIT_RELEASE_AGGREGATE_STATUS_SHA256=5555555555555555555555555555555555555555555555555555555555555555
export AIT_RELEASE_PROTECTED_ENVIRONMENT=rc-promotion
export AIT_RELEASE_REPOSITORY=weita2026/ait-native
export AIT_RELEASE_SOURCE_CONTROL_SHA=fedcba9876543210fedcba9876543210fedcba98
export AIT_RELEASE_SOURCE_RUN_ATTEMPT=1
export AIT_RELEASE_SOURCE_RUN_ID=1
export AIT_RELEASE_TAG=v1.0.0-rc.99

public_source_root=${temporary_root}/public-source
evidence_parent=${temporary_root}/evidence
mkdir -p "${public_source_root}" "${evidence_parent}"

build_dossier() {
  local root=$1
  shift
  rm -rf -- "${root}"
  mkdir -p "${root}"
  local member
  for member in "$@"; do
    case "${member}" in
      frozen | packages) mkdir -p "${root}/${member}" ;;
      *) printf '{}\n' >"${root}/${member}" ;;
    esac
  done
}

run_promotion() {
  local label=$1
  local dossier=$2
  rm -f -- "${evidence_parent}/${label}.json"
  set +e
  "${promotion}" "${dossier}" "${public_source_root}" \
    "${evidence_parent}/${label}.json" \
    >"${temporary_root}/${label}.stdout" 2>"${temporary_root}/${label}.stderr"
  local status=$?
  set -e
  printf '%s\n' "${status}"
}

inventory_message='family dossier top-level inventory is not exact'
contract_inventory=()
while IFS= read -r inventory_member || [[ -n ${inventory_member} ]]; do
  case ${inventory_member} in
    ''|ait-release.assembly-recovery.json|ait-release.receipt-matrix.json) continue ;;
  esac
  contract_inventory+=("${inventory_member}")
done <"${expected_inventory}"

missing_dossier=${temporary_root}/dossier-missing
build_dossier "${missing_dossier}" \
  ait-monorepo-source.json ait-native-source-tree.tar.gz \
  ait-public-git-source.evidence.json ait-release.build.json \
  ait-release.candidate.json ait-release.check.json \
  ait-release.promotion.json frozen packages
status=$(run_promotion missing "${missing_dossier}")
test "${status}" != 0 ||
  fail 'protected promotion accepted a dossier without the pre-tag admission'
grep -F "${inventory_message}" "${temporary_root}/missing.stderr" >/dev/null ||
  fail 'missing pre-tag admission did not fail the dossier inventory gate'

extra_dossier=${temporary_root}/dossier-extra
build_dossier "${extra_dossier}" "${contract_inventory[@]}" \
  ait-release.unexpected.json
status=$(run_promotion extra "${extra_dossier}")
test "${status}" != 0 ||
  fail 'protected promotion accepted an unknown dossier member'
grep -F "${inventory_message}" "${temporary_root}/extra.stderr" >/dev/null ||
  fail 'unknown dossier member did not fail the dossier inventory gate'

unbound_dossier=${temporary_root}/dossier-unbound
build_dossier "${unbound_dossier}" "${contract_inventory[@]}" ait-release.assembly-recovery.json
status=$(run_promotion unbound "${unbound_dossier}")
[[ ${status} == 65 ]] &&
  grep -F "${inventory_message}" "${temporary_root}/unbound.stderr" >/dev/null ||
  fail 'protected promotion accepted an assembly record without verified candidate authority'

unbound_matrix=${temporary_root}/dossier-unbound-matrix
build_dossier "${unbound_matrix}" "${contract_inventory[@]}" ait-release.receipt-matrix.json
status=$(run_promotion unbound-matrix "${unbound_matrix}")
[[ ${status} == 65 ]] &&
  grep -F "${inventory_message}" "${temporary_root}/unbound-matrix.stderr" >/dev/null ||
  fail 'protected promotion accepted a receipt matrix without verified successor authority'

exact_dossier=${temporary_root}/dossier-exact
build_dossier "${exact_dossier}" "${contract_inventory[@]}"
status=$(run_promotion exact "${exact_dossier}")
test "${status}" != 0 ||
  fail 'synthetic dossier must still fail a later protected-promotion gate'
if grep -F "${inventory_message}" "${temporary_root}/exact.stderr" >/dev/null; then
  fail 'the exact contract dossier was rejected by the inventory gate'
fi

node --input-type=module - "${promotion}" "${repo_root}/ci/release_clean_host.mjs" <<'PROTECTED_COUNT_TEST'
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { spawnSync } from 'node:child_process';
import { pathToFileURL } from 'node:url';
const { requiredCleanHostRows } = await import(pathToFileURL(process.argv[3]));
const source = readFileSync(process.argv[2], 'utf8');
const filter = source.match(/--argjson packages "\$\{packages\}" '([\s\S]*?)\n  ' >"\$\{evidence_output\}"/)[1];
for (const [version, channel, tag, expected] of [
  ['1.2.0', 'stable', 'v1.2.0', 24], ['1.2.1', 'stable', 'v1.2.1', 32],
  ['1.1.4', 'stable', 'v1.1.4', 32], ['1.2.0', 'rc', 'v1.2.0', 32],
  ['1.2.0', 'stable', 'v1.2.1', 32], ['1.2.0', '', 'v1.2.0', 32],
]) {
  const values = { version, channel, tag };
  const args = ['-n'];
  for (const name of new Set([...filter.matchAll(/\$([a-zA-Z_][a-zA-Z_0-9]*)/g)].map(match => match[1]))) {
    if (name === 'packages') args.push('--argjson', name, '[]');
    else if (name === 'admission_tool') args.push('--argjson', name, 'null');
    else if (name === 'clean_host_rows') args.push('--argjson', name, String(requiredCleanHostRows(values)));
    else args.push('--arg', name, values[name] ?? 'fixture');
  }
  const result = spawnSync('jq', [...args, filter], { encoding: 'utf8' });
  assert.equal(result.status, 0, result.stderr);
  assert.equal(JSON.parse(result.stdout).pre_tag_qualification.clean_host_rows, expected);
}
PROTECTED_COUNT_TEST

node --input-type=module - "${repo_root}" "${temporary_root}" <<'PROMOTION_TYPED_TEST'
import assert from 'node:assert/strict';
import { readFileSync, writeFileSync, mkdirSync } from 'node:fs';
import { spawnSync } from 'node:child_process';
import path from 'node:path';
const [root, temporary] = process.argv.slice(2);
const source = readFileSync(path.join(root, 'ci/release_protected_promotion.sh'), 'utf8');
const helpers = source.slice(source.indexOf('sha256_file() {'), source.indexOf('\nrequire_real_directory "${dossier_root}"'));
const nativeRecords = source.slice(source.indexOf('native_records='), source.indexOf('\nversion=${AIT_RELEASE_TAG#v}'));
const body = source.slice(source.indexOf('read_cli_result() {'), source.indexOf('\npackages=$(jq -s'));
const script = path.join(temporary, 'typed-promotion.sh');
writeFileSync(script, '#!/usr/bin/env bash\nset -euo pipefail\n' + helpers + '\n' + nativeRecords + '\n' + body);
assert.equal(spawnSync('bash', ['-n', script]).status, 0);
const cli = path.join(temporary, 'typed-promotion-cli');
writeFileSync(cli, `#!/usr/bin/env node
const fs=require('node:fs'),path=require('node:path'),a=process.argv.slice(2),fault=process.env.AIT_PROMOTION_TEST_FAULT;
fs.appendFileSync(process.env.AIT_PROMOTION_TEST_CALLS,JSON.stringify(a)+'\\n');
if(a.some(x=>['--json','--full','--include-text'].includes(x)))process.exit(2);
const contract=fault==='v2'?'ait-cli-result/v2':'ait-cli-result/v1';
const command=a[0]==='--version'?'version':a[0]==='init'?'init':
  a[0]==='branch'&&contract==='ait-cli-result/v1'?'line.'+a[1]:a.slice(0,2).join('.');
if(command==='version'&&fault==='old-frozen'){console.log('ait 1.2.1');process.exit(0);}
let data=command==='version'?{program:'ait',version:fault==='wrong-built-version'&&path.basename(process.argv[1])==='ait-cli'?'9.9.9':'1.2.1'}:command==='release.promote'?JSON.parse(fs.readFileSync(process.env.AIT_PROMOTION_TEST_EXPECTED)):{};
let value={contract,command,outcome:command==='release.promote'&&fault==='promotion-blocked'?'blocked':'ok',data};
if(command==='init'&&fault==='wrong-init-command')value.command='line.rename';
if(command==='line.rename'&&fault==='partial-rename'){value.outcome='partial';value.data={renamed:true,native_diagnostic:'original partial rename'};}
if(command==='release.promote'&&fault==='domain-error'){value.outcome='error';value.data.native_effect_retained=true;value.error={code:'native.operation_failed',message:'Original promotion failure'};}
if(command==='release.promote'&&fault==='partial-promotion'){value.outcome='partial';value.data.native_effect_retained=true;value.next_action={code:'inspect_original_result',message:'Original partially completed phase'};}
if(command==='release.promote'&&fault==='wrong-promote-command')value.command='release.package';
if(command==='release.promote'&&fault==='different-promotion')value.data.status='different';
console.log(JSON.stringify(value));
if(command==='init'&&fault==='two-init-results')console.log(JSON.stringify(value));
if(command==='init'&&fault==='raw-diagnostic')console.error('raw child output');
else console.error(JSON.stringify({contract:'ait-cli-event/v1',command,level:'info',phase:command,message:'original native diagnostic'}));
if(command==='release.promote'&&fault==='partial-promotion')process.exit(1);
if(value.outcome==='partial'||value.outcome==='error')process.exit(2);
`, { mode: 0o755 });
const tools = path.join(temporary, 'typed-promotion-tools'); mkdirSync(tools);
writeFileSync(path.join(tools, 'git'), '#!/bin/sh\nexit 0\n', { mode: 0o755 });
writeFileSync(path.join(tools, 'rustup'), `#!/usr/bin/env node
const fs=require('node:fs'),path=require('node:path'),a=process.argv.slice(2);
if(a[0]==='run'){const target=a[a.indexOf('--target-dir')+1];fs.mkdirSync(path.join(target,'release'),{recursive:true});fs.copyFileSync(process.env.AIT_PROMOTION_TEST_CLI,path.join(target,'release/ait-cli'));fs.chmodSync(path.join(target,'release/ait-cli'),0o755);}
`, { mode: 0o755 });
const snapshot = 'SNP-ABCDEF123456';
const commit = 'CMT-ABCDEF123456';
const nativeIdentity = { snapshot_id: snapshot, line: 'main' };
const compactIdentity = { commit_id: commit, branch: 'main' };
const writeRecord = (file, record) => writeFileSync(file, JSON.stringify(record, null, 2) + '\n');
const projectionFaults = ['mixed-family', 'wrong-family', 'wrong-component'];
const currentFaults = ['current-mixed-fields', 'current-wrong-branch', 'current-wrong-receipt', 'current-missing-coordinator', 'current-conflicting-coordinator', 'current-wrong-coordinator'];
for (const fault of ['', 'v2', ...projectionFaults, 'current', ...currentFaults, 'promotion-blocked', 'old-frozen', 'wrong-built-version', 'wrong-init-command', 'two-init-results', 'partial-rename', 'partial-promotion', 'raw-diagnostic', 'domain-error', 'wrong-promote-command', 'different-promotion']) {
  const run = path.join(temporary, 'typed-promotion-' + (fault || 'valid')); mkdirSync(run);
  const publicRoot = path.join(run, 'source'), familySource = path.join(publicRoot, 'ait-core/rust/crates/ait-cli/src/release_surface');
  mkdirSync(familySource, { recursive: true });
  for (const name of ['family_packages.rs', 'family_release.rs']) writeFileSync(path.join(familySource, name), 'owned source\n');
  writeFileSync(path.join(publicRoot, 'ait-core/rust/Cargo.lock'), 'owned lock\n');
  const platform = path.join(run, 'platform.json'); writeFileSync(platform, JSON.stringify({ rust_toolchain: '1.90.0' }));
  const compact = fault === 'v2' || projectionFaults.includes(fault);
  const current = fault.startsWith('current');
  const identity = compact || current ? compactIdentity : nativeIdentity;
  const sourceMapping = path.join(run, 'ait-monorepo-source.json');
  const mapping = current ? { coordinator_commit: commit } : { coordinator_snapshot: snapshot };
  if (fault === 'current-missing-coordinator') delete mapping.coordinator_commit;
  if (fault === 'current-conflicting-coordinator') mapping.coordinator_snapshot = snapshot;
  if (fault === 'current-wrong-coordinator') mapping.coordinator_commit = 'CMT-111111111111';
  writeRecord(sourceMapping, mapping);
  const candidate = path.join(run, 'ait-release.candidate.json');
  const check = path.join(run, 'ait-release.check.json');
  const build = path.join(run, 'ait-release.build.json');
  const promotion = path.join(run, 'ait-release.promotion.json');
  writeRecord(candidate, { ...identity, ...(current ? {} : compact ? { branch_name: 'main' } : { line_name: 'main' }),
    ...(['mixed-family', 'current-mixed-fields'].includes(fault) ? { snapshot_id: snapshot } : {}),
    ...(fault === 'current-wrong-branch' ? { branch: 'elsewhere' } : {}) });
  const component = current ? { source_commit: fault === 'current-wrong-receipt' ? 'CMT-111111111111' : commit }
    : compact ? { commit_id: fault === 'wrong-component' ? 'CMT-111111111111' : commit } : { snapshot_id: snapshot };
  writeRecord(check, { ...identity, component_receipts: [component] });
  writeRecord(build, { ...identity, component_receipts: [component],
    ...(fault === 'wrong-family' ? { commit_id: 'CMT-111111111111' } : {}) });
  writeRecord(promotion, { ...identity, contract: 'ait.release.family.promotion/v1', release_id: process.env.AIT_RELEASE_ID,
    status: 'ready_for_protected_ci', authorization: { required: true, granted: false }, native_fact: false });
  const frozen = path.join(run, 'frozen'); mkdirSync(frozen);
  const canonicalBuild = { component_receipts: [{ snapshot_id: snapshot }], line: 'main', snapshot_id: snapshot };
  const frozenBuild = path.join(frozen, 'ait-release.build.json');
  if (compact) writeRecord(frozenBuild, canonicalBuild);
  else if (current) writeRecord(frozenBuild, { ...identity, component_receipts: [{ source_commit: commit }] });
  else writeFileSync(frozenBuild, readFileSync(build));
  const calls = path.join(run, 'calls.jsonl');
  writeFileSync(calls, '');
  const result = spawnSync('bash', [script], { encoding: 'utf8', env: { ...process.env,
    PATH: tools + path.delimiter + process.env.PATH, temporary_root: run, control_root: root, version: '1.2.1',
    admission_model: 'immutable-tag-native-admission/v1',
    frozen_ait: cli, frozen_root: frozen, public_source_root: publicRoot, platform_contract: platform,
    candidate, check, build, promotion, source_mapping: sourceMapping,
    AIT_RELEASE_COORDINATOR_SNAPSHOT: current ? "" : snapshot, AIT_RELEASE_COORDINATOR_COMMIT: current ? commit : "", AIT_PROMOTION_TEST_CLI: cli, AIT_PROMOTION_TEST_CALLS: calls,
    AIT_PROMOTION_TEST_FAULT: fault, AIT_PROMOTION_TEST_EXPECTED: promotion } });
  if (['', 'v2', 'current', 'promotion-blocked'].includes(fault)) {
    assert.equal(result.status, 0, result.stderr);
    assert.deepEqual(JSON.parse(readFileSync(path.join(run, 'promotion-readback.json'))), JSON.parse(readFileSync(promotion)));
    assert.equal(JSON.parse(readFileSync(path.join(run, 'promotion-readback.stdout'))).command, 'release.promote');
    const admitted = path.join(run, 'ait-core', 'dist', process.env.AIT_RELEASE_ID);
    assert.deepEqual(JSON.parse(readFileSync(path.join(admitted, 'ait-release.candidate.json'))),
      current ? compactIdentity : { ...nativeIdentity, line_name: 'main' });
    assert.deepEqual(JSON.parse(readFileSync(path.join(admitted, 'ait-release.check.json'))),
      current ? { ...compactIdentity, component_receipts: [{ source_commit: commit }] } : canonicalBuild);
  } else assert.notEqual(result.status, 0, fault);
  if (fault === 'mixed-family') assert.match(result.stderr, /invalid compact family commit identity/);
  if (['wrong-family', 'wrong-component', 'current-wrong-receipt'].includes(fault)) assert.match(result.stderr, /top-level and frozen family build receipts differ/);
  if (['current-mixed-fields', 'current-wrong-branch'].includes(fault)) assert.match(result.stderr, /family record cannot be read in native form/);
  if (['current-missing-coordinator', 'current-conflicting-coordinator', 'current-wrong-coordinator'].includes(fault)) assert.match(result.stderr, /source mapping coordinator differs/);
  const invoked = readFileSync(calls, 'utf8').trim().split('\n').filter(Boolean).map(line => JSON.parse(line));
  assert(invoked.filter(a => a[0] === 'init').length <= 1, 'never retry initialization for another output format');
  const attemptedPromotion = invoked.filter(a => a[0] === 'release' && a[1] === 'promote');
  assert.equal(attemptedPromotion.length, ['', 'v2', 'current', 'promotion-blocked', 'partial-promotion', 'domain-error', 'wrong-promote-command', 'different-promotion'].includes(fault) ? 1 : 0, 'no mutation retry or unvalidated next phase');
  if (fault === 'partial-rename' || fault === 'domain-error') assert.equal(result.status, 2, 'preserve the native exit');
  if (fault === 'partial-promotion') {
    assert.equal(result.status, 1, 'preserve a distinct native partial exit');
    assert.equal(JSON.parse(readFileSync(path.join(run, 'promotion-readback.stdout'))).data.native_effect_retained, true);
  }
  if (fault === 'partial-rename') assert.equal(JSON.parse(readFileSync(path.join(run, 'admission-line-rename.stdout'))).data.renamed, true);
  if (fault === 'domain-error') assert.equal(JSON.parse(readFileSync(path.join(run, 'promotion-readback.stdout'))).data.native_effect_retained, true);
  if (fault === 'domain-error') assert.match(result.stderr, /Original promotion failure/, 'retain the native actionable failure in the control log');
  if (!fault || fault === 'promotion-blocked') assert.match(result.stderr, /original native diagnostic/, 'keep required diagnostics visible');
}
console.log('Protected promotion typed CLI, diagnostics and native failure fixtures passed');
PROMOTION_TYPED_TEST

node --input-type=module - "${repo_root}" "${temporary_root}" <<'PROTECTED_AUTHORITY_TEST'
import assert from 'node:assert/strict';
import {createHash} from 'node:crypto';
import {readFileSync,writeFileSync,mkdirSync} from 'node:fs';
import {spawnSync} from 'node:child_process';
import path from 'node:path';
const [root,tmp]=process.argv.slice(2);
const shell=readFileSync(path.join(root,'ci/release_protected_promotion.sh'),'utf8');
const workflow=readFileSync(path.join(root,'.github/workflows/ait-release-protected-promotion.yml'),'utf8');
const snapshot='SNP-ABCDEF123456',commit='CMT-ABCDEF123456';
const producer=shell.match(/--argjson packages "\$\{packages\}" '([\s\S]*?)\n  ' >"\$\{evidence_output\}"/)[1];
const consumers=['release_candidate_promote.sh','release_endpoint_publication.sh'].map(file=>{
  const text=readFileSync(path.join(root,'ci',file),'utf8');
  const start=text.indexOf('  .contract == "ait.release.family.protected-promotion/v1"');
  const end=text.indexOf('\n\' "${protected_evidence}"',start);
  assert(start>=0&&end>start);
  return {file,filter:text.slice(start,end),variable:file==='release_candidate_promote.sh'?'endpoint':'config'};
});
const save=(file,value)=>writeFileSync(file,JSON.stringify(value)+'\n');
const check=(consumer,evidence,config,pass,evidenceFile)=>{
  const file=path.join(tmp,'protected-reader-config.json');save(file,config);
  const result=spawnSync('jq',['-e','--slurpfile',consumer.variable,file,consumer.filter,...(evidenceFile?[evidenceFile]:[])],{input:evidenceFile?undefined:JSON.stringify(evidence),encoding:'utf8'});
  assert.equal(result.status===0,pass,consumer.file+': '+result.stderr);
};
for(const [canonical,version] of [[false,'1.2.0'],[false,'1.2.1'],[true,'1.2.2']]){
  const values={version,channel:'stable',tag:'v'+version,
    coordinator_key:canonical?'coordinator_commit':'coordinator_snapshot',coordinator_commit:commit,snapshot,
    repository:'weita2026/ait-native',environment:'stable-promotion',admission_rust_toolchain:'1.96.0',
    admission_model:'immutable-tag-native-admission/v1',
    release_id:'REL-FAM-0123456789ABCDEF',commit:'a'.repeat(40),source_control_sha:'b'.repeat(40),
    qualification_control_commit:'c'.repeat(40),authorization_sha:'d'.repeat(40)};
  const args=['-n'];
  for(const name of new Set([...producer.matchAll(/\$([a-zA-Z_][a-zA-Z_0-9]*)/g)].map(m=>m[1]))){
    if(name==='packages')args.push('--argjson',name,'[]');
    else if(name==='admission_tool')args.push('--argjson',name,'null');
    else if(['source_file_count','executable_mode_count','frozen_checksum_count'].includes(name))args.push('--argjson',name,'1');
    else args.push('--arg',name,values[name]??(name.endsWith('_digest')?'sha256:'+'a'.repeat(64):name.endsWith('_id')||name.endsWith('_attempt')?'1':'a'.repeat(64)));
  }
  const generated=spawnSync('jq',[...args,producer],{encoding:'utf8'});assert.equal(generated.status,0,generated.stderr);
  const evidence=JSON.parse(generated.stdout),key=canonical?'coordinator_commit':'coordinator_snapshot',idKey=canonical?'commit_id':'snapshot_id';
  assert.equal(evidence[idKey],canonical?commit:snapshot);assert(!Object.hasOwn(evidence,canonical?'snapshot_id':'commit_id'));
  const config={release:{id:evidence.release_id,version:values.version,channel:values.channel,tag:values.tag,[key]:evidence[idKey],
    source_commit:evidence.public_source.git_commit,frozen_manifest_sha256:evidence.dossier.frozen_manifest_sha256,frozen_checksums_sha256:evidence.dossier.checksum_sha256},
    publisher:{repository:evidence.public_source.repository},source_dossier:{workflow_run_id:1,workflow_run_attempt:1,
      workflow_control_commit:evidence.dossier.source_workflow_sha,artifact_id:1,artifact_digest:evidence.dossier.artifact_digest},
    pre_tag_qualification:Object.fromEntries(Object.entries(evidence.pre_tag_qualification).map(([k,v])=>[k,['workflow_run_id','workflow_run_attempt','candidate_artifact_id','aggregate_artifact_id'].includes(k)?Number(v):v])),
    protected_authorization:{workflow_run_id:1,workflow_run_attempt:1,workflow_control_commit:evidence.authorization.workflow_sha}};
  const evidenceFile=path.join(tmp,'frozen-protected-'+version+'.json');writeFileSync(evidenceFile,generated.stdout);
  const originalBytes=readFileSync(evidenceFile),evidenceSha=createHash('sha256').update(originalBytes).digest('hex');
  config.protected_authorization.evidence_sha256=evidenceSha;
  for(const consumer of consumers){
    check(consumer,evidence,config,true,evidenceFile);
    const faults=[
      (e,c)=>{delete e[idKey];delete c.release[key];},
      e=>{delete e[idKey];},(e,c)=>{delete c.release[key];},
      e=>{e[idKey]=null;},e=>{e[idKey]=(canonical?'CMT-':'SNP-')+'000000000000';},
      (e,c)=>{c.release[key]=null;},(e,c)=>{c.release[key]='';},
      (e,c)=>{c.release[key]=(canonical?'SNP-':'CMT-')+'ABCDEF123456';},
      e=>{e[canonical?'snapshot_id':'commit_id']=null;},
      (e,c)=>{c.release[canonical?'coordinator_snapshot':'coordinator_commit']=canonical?snapshot:commit;},
      e=>{e.tag='v9.9.9';},e=>{e.dossier.source_run_attempt='2';},
      e=>{e.dossier.artifact_id='2';},e=>{e.dossier.artifact_digest='sha256:'+'b'.repeat(64);},
      e=>{e.authorization.granted=false;},
    ];
    faults.push(e=>{e.pre_tag_qualification.workflow_run_attempt='2';},
      e=>{e.pre_tag_qualification.candidate_artifact_id='2';},e=>{e.pre_tag_qualification.aggregate_artifact_digest='sha256:'+'b'.repeat(64);},
      e=>{e.pre_tag_qualification.clean_host_rows++;},e=>{e.pre_tag_qualification.tag_state_at_closeout='present';},
      e=>{delete e.pre_tag_qualification;});
    for(const mutate of faults){const e=structuredClone(evidence),c=structuredClone(config);mutate(e,c);check(consumer,e,c,false);}
    // Keep the original protected evidence bytes and its valid SHA. Only the
    // endpoint config changes, exactly as in the protected staging entrypoint.
    for(const [field,value] of Object.entries(config.pre_tag_qualification)){
      if(['clean_host_rows','tag_state_at_closeout'].includes(field))continue;
      const c=structuredClone(config);
      c.pre_tag_qualification[field]=typeof value==='number'?value+1:
        field.endsWith('_digest')?'sha256:'+'f'.repeat(64):'f'.repeat(field.endsWith('_commit')?40:64);
      assert.equal(c.protected_authorization.evidence_sha256,evidenceSha);
      check(consumer,evidence,c,false,evidenceFile);
      assert.deepEqual(readFileSync(evidenceFile),originalBytes);
    }
    const missing=structuredClone(config);delete missing.pre_tag_qualification;
    check(consumer,evidence,missing,false,evidenceFile);
    assert.equal(createHash('sha256').update(readFileSync(evidenceFile)).digest('hex'),evidenceSha);
  }
}
// Execute the workflow's actual preflight with a private curl stand-in. The
// latest run is failed attempt 2; the selected, immutable attempt 1 is passed.
const step=workflow.split('      - name: Validate immutable dispatch and source-run authority\n')[1].split('\n      - name:')[0];
const body=step.slice(step.indexOf('        run: |\n')+15).split('\n').map(l=>l.startsWith('          ')?l.slice(10):l).join('\n');
const script=path.join(tmp,'workflow-authority.sh');writeFileSync(script,body);
const bin=path.join(tmp,'authority-tools');mkdirSync(bin);
writeFileSync(path.join(bin,'curl'),`#!${process.execPath}
const fs=require('node:fs'),a=process.argv.slice(2),url=a.find(x=>x.startsWith('https://'));
const route=url.split('/repos/weita2026/ait-native/')[1];
fs.appendFileSync(process.env.PRIVATE_REQUESTS,route+'\\n');
const rows=JSON.parse(fs.readFileSync(process.env.PRIVATE_RECORDS));if(!Object.hasOwn(rows,route))throw Error('unexpected API route '+route);
fs.writeFileSync(a[a.indexOf('--output')+1],JSON.stringify(rows[route]));\n`,{mode:0o755});
const env={...process.env,PATH:bin+path.delimiter+process.env.PATH,AIT_GITHUB_TOKEN:'private-fixture',
  AIT_RELEASE_COORDINATOR_COMMIT:commit,AIT_RELEASE_COORDINATOR_SNAPSHOT:''};
const run=(id,attempt,name,workflowPath,head)=>({id,run_attempt:attempt,name,path:workflowPath,event:'workflow_dispatch',status:'completed',conclusion:attempt===1?'success':'failure',head_sha:head});
const records={
  'actions/runs/1/attempts/1':run(1,1,'ait release component receipts','.github/workflows/ait-release-component-receipts.yml',env.AIT_RELEASE_SOURCE_CONTROL_SHA),
  'actions/runs/2/attempts/1':run(2,1,'ait release pre-tag candidate qualification','.github/workflows/ait-release-pre-tag-qualification.yml',env.AIT_RELEASE_QUALIFICATION_CONTROL_COMMIT),
};
for(const id of [1,2]){records[`actions/runs/${id}`]={...records[`actions/runs/${id}/attempts/1`],run_attempt:2,conclusion:'failure'};records[`actions/runs/${id}/attempts/2`]=records[`actions/runs/${id}`];}
for(const [id,name,digest,runId]of [[1,'ait-family-dossier-',env.AIT_RELEASE_DOSSIER_ARTIFACT_DIGEST,1],
  [2,'ait-pre-tag-candidate-',env.AIT_RELEASE_CANDIDATE_ARTIFACT_DIGEST,2],[3,'ait-pre-tag-clean-host-',env.AIT_RELEASE_AGGREGATE_ARTIFACT_DIGEST,2]])
  records[`actions/artifacts/${id}`]={id,name:name+env.AIT_RELEASE_ID,digest,expired:false,workflow_run:{id:runId}};
let index=0;
const replay=(rows,change,pass)=>{
  const dir=path.join(tmp,'workflow-'+index++);mkdirSync(dir);
  const data=path.join(dir,'records.json'),requests=path.join(dir,'requests');save(data,rows);writeFileSync(requests,'');
  const result=spawnSync('bash',[script],{encoding:'utf8',env:{...env,...change,RUNNER_TEMP:dir,PRIVATE_RECORDS:data,PRIVATE_REQUESTS:requests}});
  assert.equal(result.status===0,pass,JSON.stringify(change)+': '+result.stderr);
  if(pass)assert.deepEqual(readFileSync(requests,'utf8').trim().split('\n'),['actions/runs/1/attempts/1','actions/artifacts/1','actions/runs/2/attempts/1','actions/artifacts/2','actions/artifacts/3']);
  if(Object.hasOwn(change,'AIT_RELEASE_COORDINATOR_COMMIT')||Object.hasOwn(change,'AIT_RELEASE_COORDINATOR_SNAPSHOT')||change.AIT_RELEASE_TAG==='bad-tag') { if(!pass)assert.equal(readFileSync(requests,'utf8'),'','invalid dispatch identity must reject before API reads'); }
};
replay(records,{},true);replay(records,{AIT_RELEASE_COORDINATOR_COMMIT:'',AIT_RELEASE_COORDINATOR_SNAPSHOT:snapshot},true);
for(const change of [{AIT_RELEASE_SOURCE_RUN_ATTEMPT:'2'},{AIT_RELEASE_QUALIFICATION_RUN_ATTEMPT:'2'},
  {AIT_RELEASE_COORDINATOR_COMMIT:''},{AIT_RELEASE_COORDINATOR_SNAPSHOT:snapshot},
  {AIT_RELEASE_COORDINATOR_COMMIT:snapshot},{AIT_RELEASE_TAG:'bad-tag'}])replay(records,change,false);
for(const mutate of [r=>{r['actions/runs/1/attempts/1'].run_attempt=2;},r=>{r['actions/runs/2/attempts/1'].head_sha='0'.repeat(40);},
  r=>{r['actions/artifacts/1'].id=99;},r=>{r['actions/artifacts/2'].digest='sha256:'+'0'.repeat(64);},r=>{r['actions/artifacts/3'].workflow_run.id=1;}]){
  const rows=structuredClone(records);mutate(rows);replay(rows,{},false);
}
// Replay the workflow payload predicate too: neither absent legacy fields nor
// a matching second identity may substitute for the selected coordinator.
const start=workflow.indexOf('              .contract == "ait.release.family.pre-tag-candidate-authority/v1"');
const filter=workflow.slice(start,workflow.indexOf("\n            ' pre-tag-candidate/",start));assert(start>0&&filter.length<4000);
for(const canonical of [false,true]){
  const values={release_id:env.AIT_RELEASE_ID,channel:env.AIT_RELEASE_CHANNEL,tag:env.AIT_RELEASE_TAG,
    source_commit:env.AIT_RELEASE_GIT_COMMIT,coordinator_commit:canonical?commit:'',coordinator_snapshot:canonical?'':snapshot,
    frozen_manifest_sha:env.AIT_RELEASE_FROZEN_MANIFEST_SHA256,frozen_checksums_sha:env.AIT_RELEASE_CHECKSUM_SHA256,
    source_run_id:1,source_run_attempt:1,source_control:env.AIT_RELEASE_SOURCE_CONTROL_SHA,dossier_artifact_id:1,dossier_artifact_digest:env.AIT_RELEASE_DOSSIER_ARTIFACT_DIGEST};
  const key=canonical?'coordinator_commit':'coordinator_snapshot';
  const authority={contract:'ait.release.family.pre-tag-candidate-authority/v1',status:'ready_for_pre_tag_clean_host',
    release:{id:values.release_id,channel:values.channel,tag:values.tag,source_commit:values.source_commit,[key]:values[key],frozen_manifest_sha256:values.frozen_manifest_sha,frozen_checksums_sha256:values.frozen_checksums_sha},
    source_dossier:{workflow_run_id:1,workflow_run_attempt:1,workflow_control_commit:values.source_control,artifact_id:1,artifact_digest:values.dossier_artifact_digest},tag_authority:{required_state:'absent'}};
  const check=(record,pass)=>{
    const args=[];for(const [name,value]of Object.entries(values))args.push(typeof value==='number'?'--argjson':'--arg',name,String(value));
    const result=spawnSync('jq',['-e',...args,filter],{input:JSON.stringify(record),encoding:'utf8'});assert.equal(result.status===0,pass,result.stderr);
  };
  check(authority,true);
  for(const mutate of [a=>{delete a.release[key];},a=>{a.release[key]=null;},a=>{a.release[key]='';},
    a=>{a.release[canonical?'coordinator_snapshot':'coordinator_commit']=null;},a=>{a.source_dossier.workflow_run_attempt=2;},
    a=>{a.source_dossier.artifact_id=2;},a=>{a.release.tag='v9.9.9';}]){const a=structuredClone(authority);mutate(a);check(a,false);}
}
console.log('Protected canonical/legacy authority and original D/E attempt replay passed (private fixtures only)');
PROTECTED_AUTHORITY_TEST

printf 'release protected promotion contract: pass\n'
