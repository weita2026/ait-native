#!/usr/bin/env bash
set -euo pipefail

repo_root=$(CDPATH='' cd -- "$(dirname -- "$0")/.." && pwd)
promotion=${repo_root}/ci/release_protected_promotion.sh
endpoint=${repo_root}/ci/release_endpoint_publication.sh
receipts=${repo_root}/.github/workflows/ait-release-component-receipts.yml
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
  ait-release.build.json \
  ait-release.candidate.json \
  ait-release.check.json \
  ait-release.pre-tag-admission.json \
  ait-release.promotion.json \
  frozen \
  packages | LC_ALL=C sort >"${expected_inventory}"
if ! diff -u "${expected_inventory}" "${producer_inventory}"; then
  fail 'component-receipts family dossier inventory is not the expected contract'
fi

consumer_inventory() {
  local script=$1
  awk '
    /printf .%s\\n. \\$/ { count = 0; collecting = 1; next }
    collecting {
      line = $0
      sub(/^[[:space:]]+/, "", line)
      if (line ~ /LC_ALL=C sort >"\$\{expected_top\}"$/) {
        sub(/[[:space:]]*\|.*$/, "", line)
        if (line != "") { buffer[count++] = line }
        for (index_position = 0; index_position < count; index_position++) {
          print buffer[index_position]
        }
        collecting = 0
        count = 0
        next
      }
      if (line !~ /\\$/) { collecting = 0; count = 0; next }
      sub(/[[:space:]]*\\$/, "", line)
      if (line != "") { buffer[count++] = line }
    }
  ' "${script}" | LC_ALL=C sort -u
}

for consumer in "${promotion}" "${endpoint}"; do
  actual=${temporary_root}/consumer-$(basename -- "${consumer}")
  consumer_inventory "${consumer}" >"${actual}"
  test -s "${actual}" ||
    fail "consumer declares no dossier inventory allowlist: ${consumer}"
  if ! diff -u "${producer_inventory}" "${actual}"; then
    fail "dossier inventory allowlist drifted from the producer: ${consumer}"
  fi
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
  [[ -n ${inventory_member} ]] || continue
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

exact_dossier=${temporary_root}/dossier-exact
build_dossier "${exact_dossier}" "${contract_inventory[@]}"
status=$(run_promotion exact "${exact_dossier}")
test "${status}" != 0 ||
  fail 'synthetic dossier must still fail a later protected-promotion gate'
if grep -F "${inventory_message}" "${temporary_root}/exact.stderr" >/dev/null; then
  fail 'the exact contract dossier was rejected by the inventory gate'
fi

node --input-type=module - "${promotion}" <<'PROTECTED_COUNT_TEST'
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { spawnSync } from 'node:child_process';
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
const currentFaults = ['current-mixed-fields', 'current-wrong-branch', 'current-wrong-receipt'];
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
  writeRecord(sourceMapping, current ? { coordinator_commit: commit } : { coordinator_snapshot: snapshot });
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
    frozen_ait: cli, frozen_root: frozen, public_source_root: publicRoot, platform_contract: platform,
    candidate, check, build, promotion, source_mapping: sourceMapping,
    AIT_RELEASE_COORDINATOR_SNAPSHOT: snapshot, AIT_PROMOTION_TEST_CLI: cli, AIT_PROMOTION_TEST_CALLS: calls,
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

printf 'release protected promotion contract: pass\n'
