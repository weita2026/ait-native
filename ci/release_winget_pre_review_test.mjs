import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { validatePreReviewReceipt, verifyPreReview } from './release_winget_pre_review_verify.mjs';
const expected={version:'1.1.4',release_id:'REL-FAM-79B1908F60843FE4',architecture:'x64',control_commit:'a'.repeat(40),bootstrap_sha256:'b'.repeat(64),files:['Weita.AitNative.yaml','Weita.AitNative.installer.yaml','Weita.AitNative.locale.en-US.yaml'].map(name=>({name,sha256:'c'.repeat(64)}))};
const receipt={contract:'ait.release.winget-pre-review/v1',status:'installed_verified',...expected,fresh_host:true,scope:'user',manifests:Object.fromEntries(expected.files.map(x=>[x.name,x.sha256])),commands:['ait','ait-server','ait-runner'].map(name=>({name,reported_version:`${name} 1.1.4`,sha256:'d'.repeat(64)}))};
validatePreReviewReceipt(receipt,expected);
for(const [key,value] of Object.entries({status:'pending',version:'1.1.3',release_id:'REL-FAM-0000000000000000',architecture:'arm64',control_commit:'0'.repeat(40),bootstrap_sha256:'0'.repeat(64),fresh_host:false,scope:'machine',commands:[],manifests:{}})) {
 assert.throws(()=>validatePreReviewReceipt({...receipt,[key]:value},expected),undefined,key);
}
assert.throws(()=>verifyPreReview({}),/pre-review-run-id/);
assert.throws(()=>verifyPreReview({runId:'123',releaseId:'REL-FAM-79B1908F60843FE4\n'}),/release-id/);

// Verify both PowerShell control scripts enforce identical fail-closed version checks and canonical reported_version.
const repoRoot = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const preReviewPs1 = readFileSync(path.join(repoRoot, 'ci/release_winget_pre_review.ps1'), 'utf8');
const discoveryYml = readFileSync(path.join(repoRoot, '.github/workflows/ait-release-winget-discovery.yml'), 'utf8');

function extractComponentVersionsBlock(source, label) {
  const match = source.match(/([ \t]*\$expectedComponentVersions = @\{\}[\s\S]*?\$commands = @\(\))/);
  assert.ok(match, `${label} must contain the component versions parsing block`);
  return match[1].split(/\r?\n/).map(line => line.trimStart()).join('\n');
}

function extractVersionCheckBlock(source, label) {
  const match = source.match(/([ \t]*\$expectedCommandVersion = \$env:RELEASE_VERSION[\s\S]*?if \(-not \$versionVerified\) \{ throw "Installed version differs: \$command => \$reportedText" \})/);
  assert.ok(match, `${label} must contain the canonical version verification block`);
  return match[1].split(/\r?\n/).map(line => line.trimStart()).join('\n');
}

const preReviewComponentBlock = extractComponentVersionsBlock(preReviewPs1, 'release_winget_pre_review.ps1');
const discoveryComponentBlock = extractComponentVersionsBlock(discoveryYml, 'ait-release-winget-discovery.yml');
assert.equal(preReviewComponentBlock, discoveryComponentBlock, 'pre-review and discovery component version guards must stay aligned');

const preReviewBlock = extractVersionCheckBlock(preReviewPs1, 'release_winget_pre_review.ps1');
const discoveryBlock = extractVersionCheckBlock(discoveryYml, 'ait-release-winget-discovery.yml');
assert.equal(preReviewBlock, discoveryBlock, 'pre-review and discovery version checks must stay aligned');

for (const snippet of [
  'if (-not [string]::IsNullOrWhiteSpace($env:COMPONENT_VERSIONS_JSON)) {',
  'ConvertFrom-Json -InputObject $env:COMPONENT_VERSIONS_JSON -AsHashtable -NoEnumerate',
  "if (-not ($parsedVersions -is [System.Collections.IDictionary])) { throw 'Invalid component versions map' }",
  "if ($key -cnotin @('ait', 'ait-core', 'ait-server', 'ait-runner', 'ait-python', 'ait-node')) { throw \"Unsupported component version key: $key\" }",
]) {
  assert.ok(preReviewComponentBlock.includes(snippet), `missing PowerShell component guard: ${snippet}`);
}

for (const snippet of [
  '$expectedCommandVersion = $env:RELEASE_VERSION',
  'if ($expectedComponentVersions.ContainsKey($command)) { $expectedCommandVersion = $expectedComponentVersions[$command] }',
  '$canonicalVersion = "$command $expectedCommandVersion"',
  'if ($commandExit -eq 0) {',
  'if ($reportedText -ceq $canonicalVersion) {',
  "elseif ($command -ceq 'ait' -and $reportedText -cmatch '\\A\\{[\\s\\S]*\\}\\z')",
  'ConvertFrom-Json -InputObject $reportedText -AsHashtable -NoEnumerate',
  '$parsed -is [System.Collections.IDictionary]',
  "$parsed.Keys -ccontains 'contract'",
  "$parsed['contract'] -is [string]",
  "$parsed['contract'] -cin @('ait-cli-result/v1', 'ait-cli-result/v2')",
  "$parsed.Keys -ccontains 'command'",
  "$parsed['command'] -is [string]",
  "$parsed['command'] -ceq 'version'",
  "$parsed.Keys -ccontains 'outcome'",
  "$parsed['outcome'] -is [string]",
  "$parsed['outcome'] -ceq 'ok'",
  "$parsed.Keys -ccontains 'data'",
  "$parsed['data'] -is [System.Collections.IDictionary]",
  "$data.Keys -ccontains 'program'",
  "$data['program'] -is [string]",
  "$data['program'] -ceq 'ait'",
  "$data.Keys -ccontains 'version'",
  "$data['version'] -is [string]",
  "$data['version'] -ceq $expectedCommandVersion",
  'throw "Installed version differs: $command => $reportedText"',
]) {
  assert.ok(preReviewBlock.includes(snippet), `missing PowerShell guard: ${snippet}`);
}

assert.match(preReviewPs1, /\$commands \+= @\{name=\$command;reported_version=\$canonicalVersion;sha256=/, 'pre-review must record canonical reported_version');
assert.match(discoveryYml, /\$commands \+= @\{name=\$command;reported_version=\$canonicalVersion;sha256=/, 'discovery must record canonical reported_version');

const braceEnvelopeMatch = preReviewBlock.match(/\$reportedText -cmatch '([^']+)'/);
assert.ok(braceEnvelopeMatch);
assert.equal(braceEnvelopeMatch[1], '\\A\\{[\\s\\S]*\\}\\z');

// Verify raw JSON in reported_version is still rejected by pre-review receipt validation.
assert.throws(() => validatePreReviewReceipt({
  ...receipt,
  commands: receipt.commands.map(row => row.name === 'ait' ? { ...row, reported_version: '{"command":"version","contract":"ait-cli-result/v2","data":{"program":"ait","version":"1.1.4"},"outcome":"ok"}' } : row),
}, expected), /installed command differs: ait/);

// Exercise the version-check decision table matching the PowerShell rules.
const isPlainObject = value => value !== null && typeof value === 'object' && !Array.isArray(value);
const hasOwn = (obj, key) => Object.prototype.hasOwnProperty.call(obj, key);
function evaluateVersionCheck(command, releaseVersion, exitCode, reportedStdout) {
  const reportedText = reportedStdout.trim();
  const canonicalVersion = `${command} ${releaseVersion}`;
  if (exitCode !== 0) throw new Error(`Installed version differs: ${command} => ${reportedText}`);
  if (reportedText === canonicalVersion) return canonicalVersion;
  if (command === 'ait' && /^\{[\s\S]*\}$/.test(reportedText)) {
    let parsed;
    try { parsed = JSON.parse(reportedText); } catch { parsed = null; }
    if (
      isPlainObject(parsed) &&
      hasOwn(parsed, 'contract') && typeof parsed.contract === 'string' &&
      (parsed.contract === 'ait-cli-result/v1' || parsed.contract === 'ait-cli-result/v2') &&
      hasOwn(parsed, 'command') && parsed.command === 'version' &&
      hasOwn(parsed, 'outcome') && parsed.outcome === 'ok' &&
      hasOwn(parsed, 'data') && isPlainObject(parsed.data) &&
      hasOwn(parsed.data, 'program') && parsed.data.program === 'ait' &&
      hasOwn(parsed.data, 'version') && parsed.data.version === releaseVersion
    ) {
      return canonicalVersion;
    }
  }
  throw new Error(`Installed version differs: ${command} => ${reportedText}`);
}

assert.equal(evaluateVersionCheck('ait', '1.2.1', 0, '{"command":"version","contract":"ait-cli-result/v2","data":{"program":"ait","version":"1.2.1"},"outcome":"ok"}\n'), 'ait 1.2.1');
assert.equal(evaluateVersionCheck('ait', '1.2.1', 0, '{"command":"version","contract":"ait-cli-result/v1","data":{"program":"ait","version":"1.2.1"},"outcome":"ok"}'), 'ait 1.2.1');
for (const cmd of ['ait', 'ait-server', 'ait-runner']) {
  assert.equal(evaluateVersionCheck(cmd, '1.2.1', 0, `${cmd} 1.2.1\r\n`), `${cmd} 1.2.1`);
}
for (const [cmd, exitCode, out] of [
  ['ait', 1, '{"command":"version","contract":"ait-cli-result/v2","data":{"program":"ait","version":"1.2.1"},"outcome":"ok"}'],
  ['ait', 1, 'ait 1.2.1'],
  ['ait-server', 0, '{"command":"version","contract":"ait-cli-result/v2","data":{"program":"ait-server","version":"1.2.1"},"outcome":"ok"}'],
  ['ait-runner', 0, '{"command":"version","contract":"ait-cli-result/v2","data":{"program":"ait-runner","version":"1.2.1"},"outcome":"ok"}'],
  ['ait', 0, ''],
  ['ait', 0, '{bad'],
  ['ait', 0, '[]'],
  ['ait', 0, '[{"command":"version","contract":"ait-cli-result/v2","data":{"program":"ait","version":"1.2.1"},"outcome":"ok"}]'],
  ['ait', 0, 'null'],
  ['ait', 0, '"ait 1.2.1"'],
  ['ait', 0, 'warning\n{"command":"version","contract":"ait-cli-result/v2","data":{"program":"ait","version":"1.2.1"},"outcome":"ok"}'],
  ['ait', 0, '{"command":"version","contract":"ait-cli-result/v3","data":{"program":"ait","version":"1.2.1"},"outcome":"ok"}'],
  ['ait', 0, '{"command":"version","contract":"AIT-CLI-RESULT/v2","data":{"program":"ait","version":"1.2.1"},"outcome":"ok"}'],
  ['ait', 0, '{"command":"status","contract":"ait-cli-result/v2","data":{"program":"ait","version":"1.2.1"},"outcome":"ok"}'],
  ['ait', 0, '{"command":"version","contract":"ait-cli-result/v2","data":{"program":"ait","version":"1.2.1"},"outcome":"error"}'],
  ['ait', 0, '{"command":"version","contract":"ait-cli-result/v2","data":{"program":"ait-server","version":"1.2.1"},"outcome":"ok"}'],
  ['ait', 0, '{"command":"version","contract":"ait-cli-result/v2","data":{"program":"ait","version":"1.2.0"},"outcome":"ok"}'],
  ['ait', 0, '{"command":"version","contract":"ait-cli-result/v2","data":{"program":"ait","version":121},"outcome":"ok"}'],
  ['ait', 0, '{"Command":"version","contract":"ait-cli-result/v2","data":{"program":"ait","version":"1.2.1"},"outcome":"ok"}'],
  ['ait', 0, '{"command":"version","contract":"ait-cli-result/v2","data":["ait","1.2.1"],"outcome":"ok"}'],
  ['ait', 0, 'AIT 1.2.1'],
]) {
  assert.throws(() => evaluateVersionCheck(cmd, '1.2.1', exitCode, out), /Installed version differs:/);
}

// Mixed-version BOM pre-review receipt verification (family=1.2.2, ait=1.2.2, ait-server=1.2.1, ait-runner=1.2.1).
const bomExpected = {
  ...expected,
  version: '1.2.2',
  component_versions: { ait: '1.2.2', 'ait-server': '1.2.1', 'ait-runner': '1.2.1' },
};
const bomReceipt = {
  ...receipt,
  version: '1.2.2',
  commands: [
    { name: 'ait', reported_version: 'ait 1.2.2', sha256: 'd'.repeat(64) },
    { name: 'ait-server', reported_version: 'ait-server 1.2.1', sha256: 'd'.repeat(64) },
    { name: 'ait-runner', reported_version: 'ait-runner 1.2.1', sha256: 'd'.repeat(64) },
  ],
};
validatePreReviewReceipt(bomReceipt, bomExpected);
validatePreReviewReceipt(bomReceipt, {
  ...bomExpected,
  component_versions: { 'ait-core': '1.2.2', 'ait-server': '1.2.1', 'ait-runner': '1.2.1' },
});
assert.throws(() => validatePreReviewReceipt({
  ...bomReceipt,
  commands: bomReceipt.commands.map(row => row.name === 'ait-server' ? { ...row, reported_version: 'ait-server 1.2.2' } : row),
}, bomExpected), /installed command differs: ait-server/);
assert.throws(() => validatePreReviewReceipt({
  ...bomReceipt,
  commands: bomReceipt.commands.map(row => row.name === 'ait' ? { ...row, reported_version: 'ait 1.2.1' } : row),
}, bomExpected), /installed command differs: ait/);

console.log('WinGet pre-review binding and fail-closed tests passed');
