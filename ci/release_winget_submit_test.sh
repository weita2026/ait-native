#!/usr/bin/env bash
set -euo pipefail

# The pre-RC workflow calls this script directly and needs both suites.
# Only the Native suite runner selects the submission-only lane.
case "$#:${1-}" in
  0:) run_pre_review=true ;;
  1:--submit-only) run_pre_review=false ;;
  *)
    printf '%s\n' 'usage: release_winget_submit_test.sh [--submit-only]' >&2
    exit 64
    ;;
esac

repo_root=$(CDPATH='' cd -- "$(dirname -- "$0")/.." && pwd)
temporary_parent=$(CDPATH='' cd -- "${TMPDIR:-/tmp}" && pwd)
temporary_root=$(mktemp -d "${temporary_parent}/ait-release-winget.XXXXXX")
cleanup() {
  case "${temporary_root}" in
    "${temporary_parent}"/ait-release-winget.*) rm -rf -- "${temporary_root}" ;;
    *) return 1 ;;
  esac
}
trap cleanup EXIT HUP INT TERM
mkdir -p "${temporary_root}/bin" "${temporary_root}/payload/nested"
manifest_root=${temporary_root}/payload/nested
version=1.2.0
arm64_payload='arm64 release asset'
x64_payload='x64 release asset'
arm64_hash=$(printf '%s' "${arm64_payload}" | shasum -a 256 | awk '{print toupper($1)}')
x64_hash=$(printf '%s' "${x64_payload}" | shasum -a 256 | awk '{print toupper($1)}')

cat >"${manifest_root}/Weita.AitNative.yaml" <<EOF
PackageIdentifier: Weita.AitNative
PackageVersion: ${version}
DefaultLocale: en-US
ManifestType: version
ManifestVersion: 1.12.0
EOF
cat >"${manifest_root}/Weita.AitNative.installer.yaml" <<EOF
PackageIdentifier: Weita.AitNative
PackageVersion: ${version}
InstallerType: zip
Installers:
  - Architecture: arm64
    InstallerUrl: https://github.com/owner/ait-native/releases/download/v${version}/ait-native-${version}-aarch64-pc-windows-msvc.zip
    InstallerSha256: ${arm64_hash}
  - Architecture: x64
    InstallerUrl: https://github.com/owner/ait-native/releases/download/v${version}/ait-native-${version}-x86_64-pc-windows-msvc.zip
    InstallerSha256: ${x64_hash}
ManifestType: installer
ManifestVersion: 1.12.0
EOF
cat >"${manifest_root}/Weita.AitNative.locale.en-US.yaml" <<EOF
PackageIdentifier: Weita.AitNative
PackageVersion: ${version}
PackageLocale: en-US
Publisher: Weita
PackageName: ait-native
License: AGPL-3.0-only AND Apache-2.0
ShortDescription: AIT native CLI
ManifestType: defaultLocale
ManifestVersion: 1.12.0
EOF

cat >"${temporary_root}/bin/gh" <<'GH'
#!/usr/bin/env bash
set -euo pipefail
[[ $1 == api ]]
endpoint=${2:-}
if [[ -n ${TEST_WINGET_API_TRACE:-} ]]; then printf '%s\n' "${endpoint}" >>"${TEST_WINGET_API_TRACE}"; fi
case "${endpoint}" in
  repos/microsoft/winget-pkgs/pulls\?*)
    printf '%s\n' '[{"number":42,"html_url":"https://example.invalid/pull/42","state":"open","merged_at":null}]'
    ;;
  repos/microsoft/winget-pkgs/contents/*)
    name=${endpoint##*/}
    name=${name%%\?*}
    jq -n --arg content "$(base64 <"${TEST_WINGET_MANIFEST_ROOT:?}/${name}" | tr -d '\n')" '{content:$content}'
    ;;
  repos/microsoft/winget-pkgs/pulls/42)
    if [[ ${TEST_WINGET_MERGED:-false} == true ]]; then
      printf '%s\n' '{"number":42,"html_url":"https://example.invalid/pull/42","state":"closed","merged_at":"2026-10-06T00:00:00Z","merge_commit_sha":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"}'
      exit 0
    fi
    printf '%s\n' '{"number":42,"html_url":"https://example.invalid/pull/42","state":"open","merged_at":null}'
    ;;
  *)
    printf 'unexpected fixture endpoint: %s\n' "${endpoint}" >&2
    exit 64
    ;;
esac
GH
chmod +x "${temporary_root}/bin/gh"

export TEST_WINGET_MANIFEST_ROOT=${manifest_root}
prefix="manifests/w/Weita/AitNative/${version}"
jq -n --arg version "${version}" --arg prefix "${prefix}" \
  --arg v "$(shasum -a 256 "${manifest_root}/Weita.AitNative.yaml" | awk '{print $1}')" \
  --arg i "$(shasum -a 256 "${manifest_root}/Weita.AitNative.installer.yaml" | awk '{print $1}')" \
  --arg l "$(shasum -a 256 "${manifest_root}/Weita.AitNative.locale.en-US.yaml" | awk '{print $1}')" '
  {
    contract:"ait.release.winget-submission/v1",version:$version,identity:"Weita.AitNative",
    release_repository:"owner/ait-native",fork:"owner/winget-pkgs",upstream:"microsoft/winget-pkgs",
    branch:("new-package-Weita.AitNative-"+$version),
    manifests:[
      {path:($prefix+"/Weita.AitNative.yaml"),sha256:$v},
      {path:($prefix+"/Weita.AitNative.installer.yaml"),sha256:$i},
      {path:($prefix+"/Weita.AitNative.locale.en-US.yaml"),sha256:$l}
    ],
    pull_request:{number:42,url:"https://example.invalid/pull/42",state:"open"},
    status:"submitted",submitted_at:"2026-09-07T00:00:00Z"
  }
' >"${temporary_root}/receipt.json"

common=(--version "${version}" --manifests "${temporary_root}/payload" \
  --output "${temporary_root}/receipt.json" --release-repository owner/ait-native \
  --fork owner/winget-pkgs --upstream microsoft/winget-pkgs)
PATH="${temporary_root}/bin:${PATH}" node "${repo_root}/ci/release_winget_submit.mjs" probe "${common[@]}"
PATH="${temporary_root}/bin:${PATH}" node "${repo_root}/ci/release_winget_submit.mjs" status "${common[@]}" \
  >"${temporary_root}/status.json"
jq -e '.contract == "ait.release.winget-status/v1" and .status == "submitted" and .pull_request.number == 42' \
  "${temporary_root}/status.json" >/dev/null

original_receipt_sha=$(shasum -a 256 "${temporary_root}/receipt.json")
if PATH="${temporary_root}/bin:${PATH}" node "${repo_root}/ci/release_winget_submit.mjs" status "${common[@]}" --status-output "${temporary_root}/merged.json" >"${temporary_root}/pending.log" 2>&1; then exit 65; else test "$?" = 75; fi
test ! -e "${temporary_root}/merged.json"
test -d "${temporary_root}/winget-observations"
TEST_WINGET_MERGED=true PATH="${temporary_root}/bin:${PATH}" node "${repo_root}/ci/release_winget_submit.mjs" status "${common[@]}" --status-output "${temporary_root}/merged.json" >/dev/null
TEST_WINGET_MERGED=true PATH="${temporary_root}/bin:${PATH}" node "${repo_root}/ci/release_winget_submit.mjs" status "${common[@]}" --status-output "${temporary_root}/merged.json" >/dev/null
jq -e '.status == "merged" and (.submission_sha256 | length == 64)' "${temporary_root}/merged.json" >/dev/null
test "$(shasum -a 256 "${temporary_root}/receipt.json")" = "${original_receipt_sha}"

current=${temporary_root}/current-resume
mkdir -p "${current}/manifests"
for manifest in "${manifest_root}/"*.yaml; do
  sed 's/1\.2\.0/1.2.3/g' "${manifest}" >"${current}/manifests/${manifest##*/}"
done
head=aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa
jq -n --arg head "${head}" '
  {contract:"ait.release.operator.pre-tag-candidate-binding/v1",status:"ready_for_immutable_tag",
   release:{id:"REL-FAM-0123456789ABCDEF",version:"1.2.3",repository:"owner/ait-native",source_commit:$head}}
' >"${current}/candidate.json"
jq -n --arg head "${head}" '
  {contract:"ait.release.winget-pre-review-binding/v1",version:"1.2.3",status:"passed",
   workflow_run_id:123,workflow_run_attempt:1,control_commit:$head,release_id:"REL-FAM-0123456789ABCDEF",
   artifacts:[{architecture:"arm64",artifact_id:201,artifact_digest:("sha256:" + ("a" * 64)),receipt_sha256:("b" * 64)},
              {architecture:"x64",artifact_id:202,artifact_digest:("sha256:" + ("c" * 64)),receipt_sha256:("d" * 64)}]}
' >"${current}/pre-review.json"
jq -n --slurpfile original "${temporary_root}/receipt.json" --slurpfile review "${current}/pre-review.json" \
  --arg v "$(shasum -a 256 "${current}/manifests/Weita.AitNative.yaml" | awk '{print $1}')" \
  --arg i "$(shasum -a 256 "${current}/manifests/Weita.AitNative.installer.yaml" | awk '{print $1}')" \
  --arg l "$(shasum -a 256 "${current}/manifests/Weita.AitNative.locale.en-US.yaml" | awk '{print $1}')" '
  $original[0] | .version="1.2.3" | .branch="new-package-Weita.AitNative-1.2.3" |
  .manifests |= map(.path |= sub("1.2.0";"1.2.3")) |
  .manifests[0].sha256=$v | .manifests[1].sha256=$i | .manifests[2].sha256=$l |
  .pre_review=($review[0]|del(.contract,.version))
' >"${current}/original.json"
resume=(--version 1.2.3 --manifests "${current}/manifests" --output "${current}/receipt.json" \
  --release-repository owner/ait-native --fork owner/winget-pkgs --upstream microsoft/winget-pkgs)
for mutation in 'del(.pre_review)' '.pre_review.workflow_run_id += 1' '.pre_review.workflow_run_attempt += 1' \
  '.pre_review.control_commit = ("f" * 40)' '.pre_review.artifacts[0].artifact_id += 5' \
  '.pre_review.artifacts[1].artifact_digest = ("sha256:" + ("f" * 64))'; do
  jq "${mutation}" "${current}/original.json" >"${current}/receipt.json"
  for entry in probe submit status; do
    if TEST_WINGET_API_TRACE="${current}/api.log" PATH="${temporary_root}/bin:${PATH}" \
      node "${repo_root}/ci/release_winget_submit.mjs" "${entry}" "${resume[@]}" \
      --pre-review-record "${current}/pre-review.json" --release-record "${current}/candidate.json" \
      >"${current}/rejected.log" 2>&1; then
      printf 'WinGet %s accepted a different pre-review binding\n' "${entry}" >&2; exit 65
    fi
    grep -F 'WinGet receipt pre-review differs from the current candidate' "${current}/rejected.log" >/dev/null
    test ! -e "${current}/api.log"
  done
done
cp "${current}/original.json" "${current}/receipt.json"
if TEST_WINGET_API_TRACE="${current}/api.log" PATH="${temporary_root}/bin:${PATH}" \
  node "${repo_root}/ci/release_winget_submit.mjs" probe "${resume[@]}" >/dev/null 2>&1; then
  printf 'WinGet current submission probe ignored its missing bound pre-review\n' >&2; exit 65
fi
test ! -e "${current}/api.log"
for entry in probe submit status; do
  PATH="${temporary_root}/bin:${PATH}" node "${repo_root}/ci/release_winget_submit.mjs" "${entry}" "${resume[@]}" \
    --pre-review-record "${current}/pre-review.json" --release-record "${current}/candidate.json" >/dev/null
  cmp "${current}/original.json" "${current}/receipt.json"
done
jq -e '
  [.phases[].actions[] | select(.id == "submit-winget" or .id == "await-winget-merge") |
    .argv, (.probe.argv // empty)] |
  length == 3 and all(.[];
    index("--pre-review-record") != null and .[index("--pre-review-record")+1] == "{{records_root}}/winget-pre-review.json" and
    index("--release-record") != null and .[index("--release-record")+1] == "{{records_root}}/candidate.json")
' "${repo_root}/release/stable-conductor.recipe.json" >/dev/null
rm "${temporary_root}/receipt.json"
cat >"${temporary_root}/fetch.cjs" <<'JS'
globalThis.fetch = async (url) => {
  const value = String(url);
  const payload = value.includes("aarch64-pc-windows-msvc.zip")
    ? process.env.TEST_ARM64_PAYLOAD
    : value.includes("x86_64-pc-windows-msvc.zip")
      ? process.env.TEST_X64_PAYLOAD
      : null;
  if (payload === null) return { ok: false, arrayBuffer: async () => Buffer.alloc(0) };
  return { ok: true, arrayBuffer: async () => Buffer.from(payload) };
};
JS
cat >"${temporary_root}/bin/gh" <<'GH'
#!/usr/bin/env bash
set -euo pipefail
[[ $1 == api ]]
shift
method=GET
if [[ ${1:-} == -X ]]; then
  method=$2
  shift 2
fi
endpoint=${1:-}
shift || true
body=''
if [[ ${1:-} == --input ]]; then
  body=$(cat)
fi
printf '%s\t%s\t%s\n' "${method}" "${endpoint}" "${body}" >>"${TEST_GH_LOG}"
case "${method} ${endpoint}" in
  "GET repos/owner/ait-native/actions/runs/123")
    printf '%s\n' '{"id":123,"status":"completed","conclusion":"success","event":"workflow_dispatch","path":".github/workflows/ait-release-winget-pre-review.yml","head_sha":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","run_attempt":1}'
    ;;
  "GET repos/owner/ait-native/contents/"*)
    relative=${endpoint#repos/owner/ait-native/contents/}
    relative=${relative%%\?*}
    jq -n --arg content "$(base64 <"${TEST_REPO_ROOT}/${relative}" | tr -d '\n')" '{content:$content}'
    ;;
  "GET repos/owner/ait-native/actions/runs/123/artifacts?per_page=100")
    cat "${TEST_REVIEW_FIXTURES}/artifacts.json"
    ;;
  "GET repos/owner/ait-native/actions/artifacts/1/zip")
    cat "${TEST_REVIEW_FIXTURES}/x64.zip"
    ;;
  "GET repos/owner/ait-native/actions/artifacts/2/zip")
    cat "${TEST_REVIEW_FIXTURES}/arm64.zip"
    ;;
  "GET repos/owner/ait-native/releases/tags/v${TEST_VERSION}")
    jq -n --arg version "${TEST_VERSION}" '{assets:[
      {name:("ait-native-"+$version+"-aarch64-pc-windows-msvc.zip"),browser_download_url:("https://github.com/owner/ait-native/releases/download/v"+$version+"/ait-native-"+$version+"-aarch64-pc-windows-msvc.zip")},
      {name:("ait-native-"+$version+"-x86_64-pc-windows-msvc.zip"),browser_download_url:("https://github.com/owner/ait-native/releases/download/v"+$version+"/ait-native-"+$version+"-x86_64-pc-windows-msvc.zip")}
    ]}'
    ;;
  "GET repos/microsoft/winget-pkgs/pulls?"*)
    printf '%s\n' '[]'
    ;;
  "GET repos/owner/winget-pkgs/git/ref/heads/new-package-Weita.AitNative-${TEST_VERSION}")
    exit 1
    ;;
  "GET repos/owner/winget-pkgs/git/ref/heads/master")
    printf '%s\n' '{"object":{"sha":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"}}'
    ;;
  "GET repos/microsoft/winget-pkgs/git/ref/heads/master")
    printf '%s\n' '{"object":{"sha":"bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"}}'
    ;;
  "GET repos/microsoft/winget-pkgs/compare/aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa...bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb")
    printf '%s\n' '{"status":"ahead"}'
    ;;
  "GET repos/owner/winget-pkgs/git/commits/aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa")
    printf '%s\n' '{"tree":{"sha":"cccccccccccccccccccccccccccccccccccccccc"}}'
    ;;
  "POST repos/owner/winget-pkgs/git/blobs")
    printf '%s\n' '{"sha":"dddddddddddddddddddddddddddddddddddddddd"}'
    ;;
  "POST repos/owner/winget-pkgs/git/trees")
    printf '%s\n' '{"sha":"eeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeee"}'
    ;;
  "POST repos/owner/winget-pkgs/git/commits")
    printf '%s\n' '{"sha":"ffffffffffffffffffffffffffffffffffffffff"}'
    ;;
  "POST repos/owner/winget-pkgs/git/refs")
    printf '%s\n' '{"ref":"refs/heads/new-package-Weita.AitNative-1.2.0"}'
    ;;
  "GET repos/owner/winget-pkgs/contents/"*)
    path=${endpoint%%\?*}
    name=${path##*/}
    encoded=$(base64 <"${TEST_MANIFEST_ROOT}/${name}" | tr -d '\n')
    jq -n --arg content "${encoded}" '{content:$content}'
    ;;
  "POST repos/microsoft/winget-pkgs/pulls")
    printf '%s\n' '{"number":84,"html_url":"https://example.invalid/pull/84","state":"open","merged_at":null}'
    ;;
  *)
    printf 'unexpected fixture request: %s %s\n' "${method}" "${endpoint}" >&2
    exit 64
    ;;
esac
GH
chmod +x "${temporary_root}/bin/gh"

export TEST_ARM64_PAYLOAD=${arm64_payload}
export TEST_X64_PAYLOAD=${x64_payload}
export TEST_GH_LOG=${temporary_root}/gh.log
export TEST_MANIFEST_ROOT=${manifest_root}
export TEST_VERSION=${version}
export TEST_REPO_ROOT=${repo_root}
export TEST_REVIEW_FIXTURES=${temporary_root}/review
mkdir "${TEST_REVIEW_FIXTURES}"
python3 - <<'PYFIXTURE'
import os,json,hashlib,zipfile
from pathlib import Path
r=Path(os.environ['TEST_REVIEW_FIXTURES']); source=Path(os.environ['TEST_REPO_ROOT']);m=Path(os.environ['TEST_MANIFEST_ROOT']);version=os.environ['TEST_VERSION'];sha=lambda b:hashlib.sha256(b).hexdigest()
artifacts=[]
for i,arch in enumerate(['x64','arm64'],1):
 receipt={'contract':'ait.release.winget-pre-review/v1','status':'installed_verified','version':version,'release_id':'REL-FAM-0123456789ABCDEF','architecture':arch,'control_commit':'a'*40,'bootstrap_sha256':sha((source/'ci/release_winget_bootstrap.ps1').read_bytes()),'fresh_host':True,'scope':'user','manifests':{p.name:sha(p.read_bytes()) for p in m.glob('*.yaml')},'commands':[{'name':n,'reported_version':n+' '+version,'sha256':'d'*64} for n in ['ait','ait-server','ait-runner']]}
 with zipfile.ZipFile(r/(arch+'.zip'),'w') as z:z.writestr('winget-pre-review.json',json.dumps(receipt))
 artifacts.append({'id':i,'name':f'ait-winget-pre-review-{version}-{arch}','expired':False,'digest':'sha256:'+sha((r/(arch+'.zip')).read_bytes())})
(r/'artifacts.json').write_text(json.dumps({'artifacts':artifacts}))
PYFIXTURE
# The real mutation entrypoint must refuse a missing gate before any GitHub call.
if NODE_OPTIONS="--require=${temporary_root}/fetch.cjs" PATH="${temporary_root}/bin:${PATH}" \
  node "${repo_root}/ci/release_winget_submit.mjs" submit "${common[@]}" >"${temporary_root}/missing-gate.log" 2>&1; then
  printf 'WinGet submission accepted missing pre-review evidence\n' >&2
  exit 1
fi
test ! -e "${TEST_GH_LOG}"
NODE_OPTIONS="--require=${temporary_root}/fetch.cjs" PATH="${temporary_root}/bin:${PATH}" \
  node "${repo_root}/ci/release_winget_submit.mjs" submit "${common[@]}" \
  --pre-review-run-id 123 --release-id REL-FAM-0123456789ABCDEF \
  >"${temporary_root}/submit.out"
jq -e '.contract == "ait.release.winget-submission/v1" and .status == "submitted" and .pull_request.number == 84' \
  "${temporary_root}/receipt.json" >/dev/null
if grep -q 'merge-upstream' "${temporary_root}/gh.log"; then
  printf 'WinGet submission unexpectedly synchronized the fork\n' >&2
  exit 1
fi
grep -q $'GET\trepos/microsoft/winget-pkgs/compare/aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\.\.\.bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb\t' \
  "${temporary_root}/gh.log"
jq -e '.parents == ["aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"]' \
  < <(awk -F '\t' '$1 == "POST" && $2 == "repos/owner/winget-pkgs/git/commits" {print $3}' "${temporary_root}/gh.log") \
  >/dev/null

# Mixed-version BOM pre-review-dispatch and pre-review-bind coverage (family=1.2.2, ait=1.2.2, ait-server=1.2.1, ait-runner=1.2.1)
bom_root=${temporary_root}/bom
mkdir -p "${bom_root}/manifests" "${bom_root}/review"
bom_version=1.2.2
for f in Weita.AitNative.yaml Weita.AitNative.installer.yaml Weita.AitNative.locale.en-US.yaml; do
  sed "s/${version}/${bom_version}/g" "${manifest_root}/${f}" >"${bom_root}/manifests/${f}"
done
cat >"${temporary_root}/bin/gh" <<'GH_BOM'
#!/usr/bin/env bash
set -euo pipefail
if [[ $1 == workflow && $2 == run ]]; then
  printf '%s\n' "$*" >"${TEST_BOM_DISPATCH_LOG}"
  exit 0
fi
[[ $1 == api ]]
shift
endpoint=${1:-}
case "${endpoint}" in
  "repos/owner/ait-native/git/ref/heads/main")
    printf '%s\n' '{"object":{"sha":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"}}'
    ;;
  "repos/owner/ait-native/actions/runs/456")
    printf '%s\n' '{"id":456,"status":"completed","conclusion":"success","event":"workflow_dispatch","path":".github/workflows/ait-release-winget-pre-review.yml","head_sha":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","run_attempt":1}'
    ;;
  "repos/owner/ait-native/contents/"*)
    relative=${endpoint#repos/owner/ait-native/contents/}
    relative=${relative%%\?*}
    jq -n --arg content "$(base64 <"${TEST_REPO_ROOT}/${relative}" | tr -d '\n')" '{content:$content}'
    ;;
  "repos/owner/ait-native/actions/runs/456/artifacts?per_page=100")
    cat "${TEST_BOM_REVIEW_FIXTURES}/artifacts.json"
    ;;
  "repos/owner/ait-native/actions/artifacts/1/zip")
    cat "${TEST_BOM_REVIEW_FIXTURES}/x64.zip"
    ;;
  "repos/owner/ait-native/actions/artifacts/2/zip")
    cat "${TEST_BOM_REVIEW_FIXTURES}/arm64.zip"
    ;;
  *)
    printf 'unexpected BOM fixture request: %s\n' "${endpoint}" >&2
    exit 64
    ;;
esac
GH_BOM
chmod +x "${temporary_root}/bin/gh"
export TEST_BOM_DISPATCH_LOG=${bom_root}/dispatch.log
export TEST_BOM_REVIEW_FIXTURES=${bom_root}/review
export TEST_BOM_MANIFEST_ROOT=${bom_root}/manifests
python3 - <<'PYBOM'
import os, json, hashlib, zipfile
from pathlib import Path
r = Path(os.environ['TEST_BOM_REVIEW_FIXTURES'])
source = Path(os.environ['TEST_REPO_ROOT'])
m = Path(os.environ['TEST_BOM_MANIFEST_ROOT'])
sha = lambda b: hashlib.sha256(b).hexdigest()
artifacts = []
versions = {'ait': '1.2.2', 'ait-server': '1.2.1', 'ait-runner': '1.2.1'}
for i, arch in enumerate(['x64', 'arm64'], 1):
  receipt = {
    'contract': 'ait.release.winget-pre-review/v1',
    'status': 'installed_verified',
    'version': '1.2.2',
    'release_id': 'REL-FAM-0123456789ABCDEF',
    'architecture': arch,
    'control_commit': 'a' * 40,
    'bootstrap_sha256': sha((source / 'ci/release_winget_bootstrap.ps1').read_bytes()),
    'fresh_host': True,
    'scope': 'user',
    'manifests': {p.name: sha(p.read_bytes()) for p in m.glob('*.yaml')},
    'commands': [{'name': n, 'reported_version': f'{n} {v}', 'sha256': 'd' * 64} for n, v in versions.items()],
  }
  with zipfile.ZipFile(r / (arch + '.zip'), 'w') as z:
    z.writestr('winget-pre-review.json', json.dumps(receipt))
  artifacts.append({'id': i, 'name': f'ait-winget-pre-review-1.2.2-{arch}', 'expired': False, 'digest': 'sha256:' + sha((r / (arch + '.zip')).read_bytes())})
(r / 'artifacts.json').write_text(json.dumps({'artifacts': artifacts}))
PYBOM
cat >"${bom_root}/release-record.json" <<'JSON'
{
  "release": {"id": "REL-FAM-0123456789ABCDEF", "version": "1.2.2"},
  "component_versions": {"ait": "1.2.2", "ait-server": "1.2.1", "ait-runner": "1.2.1"}
}
JSON
bom_common=(--version "${bom_version}" --manifests "${bom_root}/manifests" \
  --output "${bom_root}/binding.json" --release-repository owner/ait-native \
  --fork owner/winget-pkgs --upstream microsoft/winget-pkgs)
PATH="${temporary_root}/bin:${PATH}" node "${repo_root}/ci/release_winget_submit.mjs" pre-review-dispatch \
  "${bom_common[@]}" --release-record "${bom_root}/release-record.json" \
  --head-sha aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa
grep -F 'component_versions_json={"ait":"1.2.2","ait-server":"1.2.1","ait-runner":"1.2.1"}' "${TEST_BOM_DISPATCH_LOG}" >/dev/null
if PATH="${temporary_root}/bin:${PATH}" node "${repo_root}/ci/release_winget_submit.mjs" pre-review-dispatch \
  "${bom_common[@]}" --release-id REL-FAM-0123456789ABCDEF \
  --head-sha aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa \
  --component-versions-json '{"unknown":"1.2.1"}' >"${bom_root}/bad-bom.log" 2>&1; then
  printf 'WinGet pre-review-dispatch accepted invalid component_versions key\n' >&2
  exit 1
fi
PATH="${temporary_root}/bin:${PATH}" node "${repo_root}/ci/release_winget_submit.mjs" pre-review-bind \
  "${bom_common[@]}" --release-record "${bom_root}/release-record.json" --pre-review-run-id 456
jq -e '.contract == "ait.release.winget-pre-review-binding/v1" and .version == "1.2.2" and .status == "passed"' \
  "${bom_root}/binding.json" >/dev/null
if PATH="${temporary_root}/bin:${PATH}" node "${repo_root}/ci/release_winget_submit.mjs" pre-review-bind \
  --version "${bom_version}" --manifests "${bom_root}/manifests" \
  --output "${bom_root}/binding-bad.json" --release-repository owner/ait-native \
  --fork owner/winget-pkgs --upstream microsoft/winget-pkgs \
  --release-id REL-FAM-0123456789ABCDEF --pre-review-run-id 456 \
  --component-versions-json '{"ait":"1.2.2","ait-server":"1.2.2","ait-runner":"1.2.1"}' >"${bom_root}/mismatch.log" 2>&1; then
  printf 'WinGet pre-review-bind accepted mismatched BOM ait-server version\n' >&2
  exit 1
fi

if [[ ${run_pre_review} == true ]]; then
  node "${repo_root}/ci/release_winget_pre_review_test.mjs"
fi
printf 'release WinGet submission tests passed\n'
