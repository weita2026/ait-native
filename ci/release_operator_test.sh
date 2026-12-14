#!/usr/bin/env bash
set -euo pipefail

repo_root=$(CDPATH='' cd -- "$(dirname -- "$0")/.." && pwd)
operator=${repo_root}/ci/release_operator.sh
candidate_promote=${repo_root}/ci/release_candidate_promote.sh
operator_test_tmp_parent=$(CDPATH='' cd -- "${TMPDIR:-/tmp}" && pwd -P)
temporary_root=$(mktemp -d \
  "${operator_test_tmp_parent}/ait-release-operator-test.XXXXXX")
git_global_config=${temporary_root}/global.gitconfig
touch "${git_global_config}"
export GIT_CONFIG_GLOBAL="${git_global_config}"
export GIT_CONFIG_NOSYSTEM=1

configure_git_identity() {
  local repository=$1
  git -C "${repository}" config user.name 'AIT release operator test'
  git -C "${repository}" config user.email 'release-operator@localhost'
}

cleanup() {
  case "${temporary_root}" in
    "${operator_test_tmp_parent}"/ait-release-operator-test.*)
      rm -rf -- "${temporary_root}"
      ;;
    *) printf 'refusing to remove unexpected release-operator test path: %s\n' \
      "${temporary_root}" >&2 ;;
  esac
}
trap cleanup EXIT HUP INT TERM

sha256_file() {
  if command -v sha256sum >/dev/null 2>&1; then
    sha256sum "$1" | awk '{print $1}'
  else
    shasum -a 256 "$1" | awk '{print $1}'
  fi
}

write_inventory() {
  local root=$1
  local name=$2
  find "${root}" -type f ! -name "${name}" -print | LC_ALL=C sort |
    while IFS= read -r file; do
      printf '%s  %s\n' "$(sha256_file "${file}")" "${file#"${root}/"}"
    done >"${root}/${name}"
}

expect_failure() {
  local label=$1
  shift
  if "$@" >"${temporary_root}/${label}.stdout" \
    2>"${temporary_root}/${label}.stderr"; then
    printf 'expected release-operator failure: %s\n' "${label}" >&2
    return 1
  fi
  test -s "${temporary_root}/${label}.stderr"
}

test -x "${operator}"
test -x "${candidate_promote}"
bash -n "${operator}"

source_root=${temporary_root}/public-source
mkdir -p "${source_root}/ci" "${source_root}/component"
jq -n '
  {
    schema: "ait.release.family/v3",
    family: {
      name: "ait-native",
      version: "1.2.3-rc.4",
      channel: "rc",
      tag: "v1.2.3-rc.4"
    },
    public_source: {
      model: "release-monorepo",
      identity: "weita2026/ait-native",
      product_document: "docs/distribution.md",
      subtrees: [
        {source_repository: "ait-core"},
        {source_repository: "ait-server"},
        {source_repository: "ait-runner"},
        {source_repository: "ait-python"},
        {source_repository: "ait-node"}
      ]
    },
    components: [
      {id: "ait", source_repository: "ait-core", version: "1.2.3-rc.4"},
      {id: "ait-server", source_repository: "ait-server", version: "1.2.3-rc.4"},
      {id: "ait-runner", source_repository: "ait-runner", version: "1.2.3-rc.4"},
      {id: "ait-python", source_repository: "ait-python", version: "1.2.3rc4"},
      {id: "ait-node", source_repository: "ait-node", version: "1.2.3-rc.4"}
    ],
    distributions: [
      {
        channel: "homebrew", role: "product", identity: "ait-native",
        components: ["ait", "ait-server", "ait-runner"]
      },
      {
        channel: "apt", role: "product", identity: "ait-native",
        components: ["ait", "ait-server", "ait-runner"]
      },
      {
        channel: "apt", role: "standalone", identity: "ait-runner",
        components: ["ait-runner"]
      },
      {
        channel: "winget", role: "product", identity: "Weita.AitNative",
        components: ["ait", "ait-server", "ait-runner"]
      }
    ]
  }
' >"${source_root}/ait-release-family.json"
family_sha=$(sha256_file "${source_root}/ait-release-family.json")
jq -n --arg family_sha "${family_sha}" '
  {
    schema: "ait.release.monorepo-source/v1",
    public_source_identity: "weita2026/ait-native",
    coordinator_commit: "CMT-ABCDEF123456",
    family_version: "1.2.3-rc.4",
    family_tag: "v1.2.3-rc.4",
    family_manifest_sha256: $family_sha,
    subtrees: [
      {source_repository: "ait-core", source_commit: "CMT-111111111111"},
      {source_repository: "ait-node", source_commit: "CMT-222222222222"},
      {source_repository: "ait-python", source_commit: "CMT-333333333333"},
      {source_repository: "ait-runner", source_commit: "CMT-444444444444"},
      {source_repository: "ait-server", source_commit: "CMT-555555555555"}
    ],
    git_commit_created: false,
    public_publish: false
  }
' >"${source_root}/ait-monorepo-source.json"
jq -n '{family_version: "1.2.3-rc.4", public_publish: false}' \
  >"${source_root}/ci/release_repository_authorities.json"
jq -n '{version: "1.2.3-rc.4", public_publish: false}' \
  >"${source_root}/ci/native_bootstrap_matrix.json"
printf '1.2.3-rc.4\n' >"${source_root}/component/version.txt"
printf '%s\n' \
  '#!/usr/bin/env node' \
  'if (!process.argv.includes("--validate-only")) process.exit(64);' \
  >"${source_root}/build-release.mjs"
chmod 0755 "${source_root}/build-release.mjs"
git -C "${source_root}" init -q
configure_git_identity "${source_root}"
git -C "${source_root}" add -A
git -C "${source_root}" commit -qm 'qualified repair source'
qualified_commit=$(git -C "${source_root}" rev-parse HEAD)

qualification_evidence=${temporary_root}/qualification-evidence
mkdir "${qualification_evidence}"
jq -S -n --arg commit "${qualified_commit}" '
  {
    contract: "ait.release.pre-rc-qualification/v1",
    status: "qualified",
    source: {
      repository: "weita2026/ait-native",
      git_commit: $commit,
      workflow_control_commit: $commit,
      release_tags_at_qualification: []
    },
    gates: {
      core_quality: "pass",
      release_controls: "pass",
      command_inventory: "pass",
      environment_inventory: "pass",
      windows: {
        "aarch64-pc-windows-msvc": {
          core_init: "pass",
          server_init: "pass",
          server_run: "pass"
        },
        "x86_64-pc-windows-msvc": {
          core_init: "pass",
          server_init: "pass",
          server_run: "pass"
        }
      }
    },
    immutable_release_tag_created: false,
    release_receipts_created: false,
    public_endpoint_writes: false
  }
' >"${qualification_evidence}/ait-release.pre-rc-qualification.json"

missing_core_quality_evidence=${temporary_root}/missing-core-quality-evidence
mkdir "${missing_core_quality_evidence}"
jq 'del(.gates.core_quality)' \
  "${qualification_evidence}/ait-release.pre-rc-qualification.json" \
  >"${missing_core_quality_evidence}/ait-release.pre-rc-qualification.json"
qualification_run=${temporary_root}/qualification-run.json
qualification_artifact=${temporary_root}/qualification-artifact.json
jq -S -n --arg commit "${qualified_commit}" \
  --arg name "AIT pre-RC qualification / ${qualified_commit}" '
  {
    id: 90,
    run_attempt: 1,
    name: $name,
    display_title: $name,
    path: ".github/workflows/ait-release-pre-rc-qualification.yml",
    event: "workflow_dispatch",
    status: "completed",
    conclusion: "success",
    head_sha: $commit
  }
' >"${qualification_run}"
jq -S -n --arg name "ait-pre-rc-qualification-${qualified_commit}" '
  {
    id: 190,
    name: $name,
    digest: "sha256:9999999999999999999999999999999999999999999999999999999999999999",
    expired: false,
    workflow_run: {id: 90}
  }
' >"${qualification_artifact}"

expect_bad_qualification_run() {
  local label=$1
  local filter=$2
  local expected_error=$3
  local record=${temporary_root}/${label}-run.json
  jq --arg commit "${qualified_commit}" "${filter}" \
    "${qualification_run}" >"${record}"
  expect_failure "${label}" "${operator}" bind-qualification \
    --source-root "${source_root}" \
    --run-record "${record}" \
    --artifact-record "${qualification_artifact}" \
    --evidence-root "${qualification_evidence}" \
    --output "${temporary_root}/${label}-qualification.json"
  grep -F "${expected_error}" "${temporary_root}/${label}.stderr" >/dev/null
}

run_rejection="workflow run 90 is not the exact successful AIT pre-RC qualification / ${qualified_commit} run"
expect_bad_qualification_run retained-source-qa \
  '.name = ("Native retained-source QA / " + $commit)' "${run_rejection}"
expect_bad_qualification_run old-static-name \
  '.name = "ait pre-RC qualification"' "${run_rejection}"
expect_bad_qualification_run wrong-name-commit \
  '.name = ("AIT pre-RC qualification / " + ("0" * 40))' "${run_rejection}"
expect_bad_qualification_run wrong-workflow-path \
  '.path = ".github/workflows/other.yml"' "${run_rejection}"
expect_bad_qualification_run incomplete-qualification \
  '.status = "in_progress"' "${run_rejection}"
expect_bad_qualification_run failed-qualification \
  '.conclusion = "failure"' "${run_rejection}"
expect_bad_qualification_run invalid-run-attempt \
  '.run_attempt = 0' "${run_rejection}"
expect_bad_qualification_run wrong-control-commit \
  '.head_sha = ("0" * 40)' \
  'pre-RC qualification workflow did not run from the repair commit'

wrong_qualification_artifact=${temporary_root}/wrong-qualification-artifact.json
jq '.workflow_run.id = 91' "${qualification_artifact}" \
  >"${wrong_qualification_artifact}"
expect_failure wrong-qualification-artifact "${operator}" bind-qualification \
  --source-root "${source_root}" \
  --run-record "${qualification_run}" \
  --artifact-record "${wrong_qualification_artifact}" \
  --evidence-root "${qualification_evidence}" \
  --output "${temporary_root}/wrong-qualification-artifact-output.json"
grep -F 'workflow artifact 190 is not the exact' \
  "${temporary_root}/wrong-qualification-artifact.stderr" >/dev/null

wrong_control_evidence=${temporary_root}/wrong-control-evidence
mkdir "${wrong_control_evidence}"
jq '.source.workflow_control_commit = ("0" * 40)' \
  "${qualification_evidence}/ait-release.pre-rc-qualification.json" \
  >"${wrong_control_evidence}/ait-release.pre-rc-qualification.json"
expect_failure wrong-control-evidence "${operator}" bind-qualification \
  --source-root "${source_root}" \
  --run-record "${qualification_run}" \
  --artifact-record "${qualification_artifact}" \
  --evidence-root "${wrong_control_evidence}" \
  --output "${temporary_root}/wrong-control-evidence-qualification.json"
grep -F 'pre-RC qualification evidence is incomplete or inconsistent' \
  "${temporary_root}/wrong-control-evidence.stderr" >/dev/null

expect_failure missing-core-quality "${operator}" bind-qualification \
  --source-root "${source_root}" \
  --run-record "${qualification_run}" \
  --artifact-record "${qualification_artifact}" \
  --evidence-root "${missing_core_quality_evidence}" \
  --output "${temporary_root}/missing-core-quality-qualification.json"
grep -F 'pre-RC qualification evidence is incomplete or inconsistent' \
  "${temporary_root}/missing-core-quality.stderr" >/dev/null

tagged_repair=${temporary_root}/tagged-repair
git clone -q "${source_root}" "${tagged_repair}"
configure_git_identity "${tagged_repair}"
git -C "${tagged_repair}" tag -a v1.2.3-rc.4 -m 'premature repair tag'
expect_failure tagged-repair "${operator}" bind-qualification \
  --source-root "${tagged_repair}" \
  --run-record "${qualification_run}" \
  --artifact-record "${qualification_artifact}" \
  --evidence-root "${qualification_evidence}" \
  --output "${temporary_root}/tagged-repair-qualification.json"
grep -F 'qualified repair commit already has a release tag' \
  "${temporary_root}/tagged-repair.stderr" >/dev/null

qualification=${temporary_root}/qualification.json
"${operator}" bind-qualification \
  --source-root "${source_root}" \
  --run-record "${qualification_run}" \
  --artifact-record "${qualification_artifact}" \
  --evidence-root "${qualification_evidence}" \
  --output "${qualification}" >/dev/null
jq -e --arg commit "${qualified_commit}" '
  .contract == "ait.release.operator.qualification-binding/v1" and
  .status == "qualified_for_version_only_release" and
  .source.git_commit == $commit and
  .source.release_tag_present == false and
  .gates.core_quality == "pass" and
  ([.gates[]] | all(. == "pass")) and
  ([.mutation[]] | all(. == false))
' "${qualification}" >/dev/null

q_provider=${temporary_root}/qualification-provider
mkdir -p "${q_provider}/bin"
jq '. + {head_branch: "main", repository: {full_name: "weita2026/ait-native"}}' \
  "${qualification_run}" >"${q_provider}/original.json"
jq '.run_attempt = 2' "${q_provider}/original.json" >"${q_provider}/newer.json"
cp "${q_provider}/newer.json" "${q_provider}/latest.json"
(cd "${qualification_evidence}" && zip -q "${q_provider}/artifact.zip" ait-release.pre-rc-qualification.json)
jq --arg digest "sha256:$(sha256_file "${q_provider}/artifact.zip")" \
  '{artifacts: [. + {digest: $digest}]}' "${qualification_artifact}" >"${q_provider}/listing.json"
cat >"${q_provider}/bin/gh" <<'QUALIFICATION_GH'
#!/usr/bin/env bash
set -euo pipefail
fixture=${AIT_QUALIFICATION_PROVIDER}
if [[ $1 == auth && $2 == status ]]; then exit 0; fi
[[ $1 == api ]] || exit 99
endpoint=${!#}
printf '%s\n' "${endpoint}" >>"${fixture}/calls"
case "${endpoint}" in
  */actions/runs/90/attempts/1)
    if [[ -f ${fixture}/unavailable-once ]]; then rm "${fixture}/unavailable-once"; exit 7; fi
    cat "${fixture}/original.json"
    ;;
  */actions/runs/90) cat "${fixture}/latest.json" ;;
  */actions/runs/90/artifacts\?per_page=100) cat "${fixture}/listing.json" ;;
  */actions/artifacts/190/zip)
    if [[ -f ${fixture}/advance-on-download ]]; then cp "${fixture}/newer.json" "${fixture}/latest.json"; fi
    cat "${fixture}/artifact.zip"
    ;;
  *) exit 99 ;;
esac
QUALIFICATION_GH
chmod +x "${q_provider}/bin/gh"
bind_original_qualification() {
  PATH="${q_provider}/bin:${PATH}" AIT_QUALIFICATION_PROVIDER="${q_provider}" \
    AIT_RELEASE_CI_ATTEMPT=1 AIT_RELEASE_CI_HEAD="${qualified_commit}" \
    "${operator}" bind-qualification --source-root "${source_root}" --run-id 90 --output "$1"
}

q_recovered=${temporary_root}/original-qualification.json
expect_failure newer-attempt bind_original_qualification "${q_recovered}"
grep -F 'Q artifact attempt is ambiguous' "${temporary_root}/newer-attempt.stderr" >/dev/null
expect_failure newer-attempt-readback bind_original_qualification "${q_recovered}"
test ! -e "${q_recovered}"
if grep -F '/artifacts' "${q_provider}/calls"; then
  printf 'binding must hold before selecting a run-wide artifact after a newer attempt\n' >&2
  exit 65
fi

cp "${q_provider}/original.json" "${q_provider}/latest.json"
touch "${q_provider}/advance-on-download"
expect_failure attempt-advanced-while-downloading bind_original_qualification "${q_recovered}"
grep -F 'Q artifact attempt is ambiguous' "${temporary_root}/attempt-advanced-while-downloading.stderr" >/dev/null
test ! -e "${q_recovered}"
rm "${q_provider}/advance-on-download"

# An unavailable original attempt can recover when its original artifact is unambiguous.
cp "${q_provider}/original.json" "${q_provider}/latest.json"
touch "${q_provider}/unavailable-once"
expect_failure attempt-temporarily-unavailable bind_original_qualification "${q_recovered}"
grep -F 'original Q attempt readback is unavailable' "${temporary_root}/attempt-temporarily-unavailable.stderr" >/dev/null
test ! -e "${q_recovered}"
bind_original_qualification "${q_recovered}" >/dev/null
jq -e --arg head "${qualified_commit}" --arg digest "sha256:$(sha256_file "${q_provider}/artifact.zip")" '
  .source.git_commit == $head and .workflow.control_commit == $head and
  .workflow.run_id == 90 and .workflow.run_attempt == 1 and
  .workflow.artifact_id == 190 and .workflow.artifact_digest == $digest
' "${q_recovered}" >/dev/null

expect_failure unadvanced-release "${operator}" admit \
  --source-root "${source_root}" \
  --qualification "${qualification}" \
  --output "${temporary_root}/unadvanced-admission.json"

jq '
  .family.version = "1.2.3-rc.5" |
  .family.tag = "v1.2.3-rc.5" |
  .components |= map(
    if .id == "ait-python" then .version = "1.2.3rc5"
    else .version = "1.2.3-rc.5" end
  )
' "${source_root}/ait-release-family.json" >"${temporary_root}/release-family.json"
mv "${temporary_root}/release-family.json" "${source_root}/ait-release-family.json"
family_sha=$(sha256_file "${source_root}/ait-release-family.json")
jq --arg family_sha "${family_sha}" '
  .family_version = "1.2.3-rc.5" |
  .family_tag = "v1.2.3-rc.5" |
  .family_manifest_sha256 = $family_sha
' "${source_root}/ait-monorepo-source.json" >"${temporary_root}/source-mapping.json"
mv "${temporary_root}/source-mapping.json" "${source_root}/ait-monorepo-source.json"
jq '.family_version = "1.2.3-rc.5"' \
  "${source_root}/ci/release_repository_authorities.json" \
  >"${temporary_root}/release-authorities.json"
mv "${temporary_root}/release-authorities.json" \
  "${source_root}/ci/release_repository_authorities.json"
jq '.version = "1.2.3-rc.5"' \
  "${source_root}/ci/native_bootstrap_matrix.json" \
  >"${temporary_root}/native-platforms.json"
mv "${temporary_root}/native-platforms.json" \
  "${source_root}/ci/native_bootstrap_matrix.json"
printf '1.2.3-rc.5\n' >"${source_root}/component/version.txt"
git -C "${source_root}" add -A
git -C "${source_root}" commit -qm 'version-only release source'
source_commit=$(git -C "${source_root}" rev-parse HEAD)

tagged_before_admission=${temporary_root}/tagged-before-admission
git clone -q "${source_root}" "${tagged_before_admission}"
configure_git_identity "${tagged_before_admission}"
git -C "${tagged_before_admission}" tag -a v1.2.3-rc.5 -m 'premature tag'
expect_failure tagged-before-admission "${operator}" admit \
  --source-root "${tagged_before_admission}" \
  --qualification "${qualification}" \
  --output "${temporary_root}/tagged-before-admission.json"
grep -F 'release tag exists before pre-tag admission' \
  "${temporary_root}/tagged-before-admission.stderr" >/dev/null

tagged_qualified_after_binding=${temporary_root}/tagged-qualified-after-binding
git clone -q "${source_root}" "${tagged_qualified_after_binding}"
configure_git_identity "${tagged_qualified_after_binding}"
git -C "${tagged_qualified_after_binding}" tag -a v1.2.3-rc.4 \
  "${qualified_commit}" -m 'late repair tag'
expect_failure tagged-qualified-after-binding "${operator}" admit \
  --source-root "${tagged_qualified_after_binding}" \
  --qualification "${qualification}" \
  --output "${temporary_root}/tagged-qualified-after-binding.json"
grep -F 'qualified repair commit gained a release tag after qualification' \
  "${temporary_root}/tagged-qualified-after-binding.stderr" >/dev/null

missing_runner_before_tag=${temporary_root}/missing-runner-before-tag
git clone -q "${source_root}" "${missing_runner_before_tag}"
configure_git_identity "${missing_runner_before_tag}"
jq '
  .distributions |= map(
    if .role == "product" and
      (.channel == "homebrew" or .channel == "apt" or .channel == "winget")
    then .components = ["ait", "ait-server"]
    else . end
  )
' "${missing_runner_before_tag}/ait-release-family.json" \
  >"${temporary_root}/missing-runner-family.json"
mv "${temporary_root}/missing-runner-family.json" \
  "${missing_runner_before_tag}/ait-release-family.json"
missing_runner_family_sha=$(sha256_file \
  "${missing_runner_before_tag}/ait-release-family.json")
jq --arg family_sha "${missing_runner_family_sha}" \
  '.family_manifest_sha256 = $family_sha' \
  "${missing_runner_before_tag}/ait-monorepo-source.json" \
  >"${temporary_root}/missing-runner-mapping.json"
mv "${temporary_root}/missing-runner-mapping.json" \
  "${missing_runner_before_tag}/ait-monorepo-source.json"
git -C "${missing_runner_before_tag}" add -A
git -C "${missing_runner_before_tag}" commit -qm 'remove runner bundle before tag'
expect_failure missing-runner-before-tag "${operator}" admit \
  --source-root "${missing_runner_before_tag}" \
  --qualification "${qualification}" \
  --output "${temporary_root}/missing-runner-before-tag.json"
grep -F 'pre-tag admission requires exact ait, ait-server, and ait-runner product bundles' \
  "${temporary_root}/missing-runner-before-tag.stderr" >/dev/null

admission=${temporary_root}/admission.json
"${operator}" admit \
  --source-root "${source_root}" \
  --qualification "${qualification}" \
  --output "${admission}" >/dev/null
jq -e --arg qualified "${qualified_commit}" --arg release "${source_commit}" '
  .contract == "ait.release.operator.pre-tag-admission/v1" and
  .status == "ready_for_component_receipts" and
  .qualification.source_commit == $qualified and
  .release.source_commit == $release and
  .tag == {created: false, verified: false} and
  ([.mutation[]] | all(. == false))
' "${admission}" >/dev/null

stable_root=${temporary_root}/stable-release
git clone -q "${source_root}" "${stable_root}"
configure_git_identity "${stable_root}"
git -C "${stable_root}" checkout -qb stable-release "${qualified_commit}"
jq '
  .family.version = "1.2.3" |
  .family.channel = "stable" |
  .family.tag = "v1.2.3" |
  .components |= map(.version = "1.2.3")
' "${stable_root}/ait-release-family.json" >"${temporary_root}/stable-family.json"
mv "${temporary_root}/stable-family.json" "${stable_root}/ait-release-family.json"
stable_family_sha=$(sha256_file "${stable_root}/ait-release-family.json")
jq --arg family_sha "${stable_family_sha}" '
  .family_version = "1.2.3" |
  .family_tag = "v1.2.3" |
  .family_manifest_sha256 = $family_sha
' "${stable_root}/ait-monorepo-source.json" >"${temporary_root}/stable-mapping.json"
mv "${temporary_root}/stable-mapping.json" "${stable_root}/ait-monorepo-source.json"
jq '.family_version = "1.2.3"' \
  "${stable_root}/ci/release_repository_authorities.json" \
  >"${temporary_root}/stable-authorities.json"
mv "${temporary_root}/stable-authorities.json" \
  "${stable_root}/ci/release_repository_authorities.json"
jq '.version = "1.2.3"' \
  "${stable_root}/ci/native_bootstrap_matrix.json" \
  >"${temporary_root}/stable-platforms.json"
mv "${temporary_root}/stable-platforms.json" \
  "${stable_root}/ci/native_bootstrap_matrix.json"
printf '1.2.3\n' >"${stable_root}/component/version.txt"
git -C "${stable_root}" add -A
git -C "${stable_root}" commit -qm 'stable version-only release source'
stable_commit=$(git -C "${stable_root}" rev-parse HEAD)
stable_admission=${temporary_root}/stable-admission.json
"${operator}" admit \
  --source-root "${stable_root}" \
  --qualification "${qualification}" \
  --output "${stable_admission}" >/dev/null
jq -e --arg qualified "${qualified_commit}" --arg release "${stable_commit}" '
  .contract == "ait.release.operator.pre-tag-admission/v1" and
  .status == "ready_for_component_receipts" and
  .release.version == "1.2.3" and
  .release.channel == "stable" and
  .release.python_version == "1.2.3" and
  .release.tag == "v1.2.3" and
  .qualification.source_commit == $qualified and
  .release.source_commit == $release and
  .tag == {created: false, verified: false} and
  ([.mutation[]] | all(. == false))
' "${stable_admission}" >/dev/null

prepare=${temporary_root}/prepare.json
"${operator}" prepare \
  --source-root "${source_root}" \
  --admission "${admission}" \
  --prior-version 1.2.3-rc.4 \
  --prior-python-version 1.2.3rc4 \
  --output "${prepare}" >/dev/null
jq -e --arg commit "${source_commit}" '
  .contract == "ait.release.operator.prepare/v3" and
  .status == "ready_for_component_receipts" and
  .release.version == "1.2.3-rc.5" and .release.channel == "rc" and
  .release.python_version == "1.2.3rc5" and .release.source_commit == $commit and
  .pre_rc_admission.release_commit_untagged == true and
  .pre_rc_admission.qualification_workflow_run_id == 90 and
  .prior_release == {version: "1.2.3-rc.4", python_version: "1.2.3rc4"} and
  .receipt_dispatch.inputs.coordinator_commit == "CMT-ABCDEF123456" and
  (.receipt_dispatch.inputs | has("coordinator_snapshot") | not) and
  .receipt_dispatch.inputs.pre_tag_admission_sha256 ==
    .pre_rc_admission.admission_sha256 and
  (.receipt_dispatch.inputs.pre_tag_admission_b64 | test("^[A-Za-z0-9+/=]+$")) and
  .receipt_dispatch.requested == false and
  ([.mutation[]] | all(. == false))
' "${prepare}" >/dev/null

# This also runs against the actual exported operator in the monorepo suite.
# Its dispatch runtime must retain the original acknowledgement and owner.
dispatch_operation=${temporary_root}/dispatch-operation
mkdir -p "${dispatch_operation}/bin"
jq -n --arg root "${dispatch_operation}" --arg head "${source_commit}" --arg operator "${operator}" \
  --arg source "${source_root}" --arg admission "${admission}" --slurpfile record "${prepare}" '
  {contract:"ait.release.conductor-plan/v1",release:$record[0].release,records_root:$root,
   phases:[{id:"component_receipts",actions:[{id:"receipts",type:"github_workflow",repository:$record[0].release.repository,
     workflow:$record[0].receipt_dispatch.workflow,head_sha:$head,cwd:$root,
     dispatch_argv:[$operator,"prepare","--source-root",$source,"--admission",$admission,"--prior-version","1.2.3-rc.4",
       "--prior-python-version","1.2.3rc4","--output",($root+"/prepare.json"),"--dispatch"]}]}]}' >"${dispatch_operation}/plan.json"
jq -n --arg head "${source_commit}" --slurpfile record "${prepare}" '
  {id:909,run_attempt:1,repository:{full_name:$record[0].release.repository},path:(".github/workflows/"+$record[0].receipt_dispatch.workflow),
   head_sha:$head,event:"workflow_dispatch",status:"queued",conclusion:null,
   html_url:("https://github.com/"+$record[0].release.repository+"/actions/runs/909")}' >"${dispatch_operation}/run.json"
cat >"${dispatch_operation}/bin/gh" <<'DISPATCH_GH'
#!/usr/bin/env bash
set -euo pipefail
if [[ $1 == auth && $2 == status ]]; then exit 0
elif [[ $1 == workflow && $2 == run && $3 == ait-release-component-receipts.yml ]]; then
  printf 'dispatched\n' >"${AIT_OPERATOR_DISPATCH_ROOT}/ack"
  jq -r '.html_url' "${AIT_OPERATOR_DISPATCH_ROOT}/run.json"
elif [[ $1 == api && $2 == */actions/runs/909 ]]; then cat "${AIT_OPERATOR_DISPATCH_ROOT}/run.json"
else exit 99; fi
DISPATCH_GH
chmod +x "${dispatch_operation}/bin/gh"
AIT_OPERATOR_DISPATCH_ROOT="${dispatch_operation}" \
AIT_RELEASE_REVIEWER_SESSION=11111111-2222-3333-4444-555555555555 AIT_RELEASE_CI_CHECK_AT=2099-01-01T00:00:00Z \
AIT_RELEASE_CI_PLAN="${dispatch_operation}/plan.json" AIT_RELEASE_CI_STATE="${dispatch_operation}/state.json" AIT_RELEASE_CI_ACTION=receipts \
PATH="${dispatch_operation}/bin:${PATH}" "${operator}" prepare --source-root "${source_root}" --admission "${admission}" \
  --prior-version 1.2.3-rc.4 --prior-python-version 1.2.3rc4 --output "${dispatch_operation}/prepare.json" --dispatch >/dev/null
test -f "${dispatch_operation}/ack"
jq -e '.ci_result_owner.reviewer_session == "11111111-2222-3333-4444-555555555555" and .phases[0].actions[0].run_id == 909' "${dispatch_operation}/state.json" >/dev/null

version_drift=${temporary_root}/version-drift
git clone -q "${source_root}" "${version_drift}"
jq '.family.version = "1.2.3-rc.6"' \
  "${version_drift}/ait-release-family.json" >"${temporary_root}/version-drift.json"
mv "${temporary_root}/version-drift.json" "${version_drift}/ait-release-family.json"
expect_failure version-drift "${operator}" prepare \
  --source-root "${version_drift}" --admission "${admission}" \
  --prior-version 1.2.3-rc.4 --prior-python-version 1.2.3rc4 \
  --output "${temporary_root}/version-drift-output.json"
grep -F 'family identity is inconsistent' "${temporary_root}/version-drift.stderr" >/dev/null
expect_failure relative-output "${operator}" prepare \
  --source-root "${source_root}" --admission "${admission}" \
  --prior-version 1.2.3-rc.4 --prior-python-version 1.2.3rc4 \
  --output relative.json

expect_failure missing-admission "${operator}" prepare \
  --source-root "${source_root}" \
  --prior-version 1.2.3-rc.4 --prior-python-version 1.2.3rc4 \
  --output "${temporary_root}/missing-admission-output.json"

lightweight_tag=${temporary_root}/lightweight-tag
git clone -q "${source_root}" "${lightweight_tag}"
git -C "${lightweight_tag}" tag v1.2.3-rc.5
expect_failure lightweight-tag "${operator}" prepare \
  --source-root "${lightweight_tag}" \
  --admission "${admission}" \
  --prior-version 1.2.3-rc.4 --prior-python-version 1.2.3rc4 \
  --output "${temporary_root}/lightweight-tag-output.json"
grep -F 'public release tag exists before candidate qualification' \
  "${temporary_root}/lightweight-tag.stderr" >/dev/null

dossier=${temporary_root}/dossier
mkdir -p "${dossier}/frozen" "${dossier}/packages"
cp "${source_root}/ait-monorepo-source.json" "${dossier}/ait-monorepo-source.json"
cp "${admission}" "${dossier}/ait-release.pre-tag-admission.json"
control_commit=${source_commit}
jq -n --arg commit "${source_commit}" --arg control "${control_commit}" \
  --arg mapping_sha "$(sha256_file "${dossier}/ait-monorepo-source.json")" '
  {
    contract: "ait.release.public-git-source/v1",
    status: "ready",
    public_source_identity: "weita2026/ait-native",
    git_commit: $commit,
    workflow_control_commit: $control,
    coordinator_commit: "CMT-ABCDEF123456",
    mapping_sha256: $mapping_sha,
    registry_write: false,
    public_publish: false
  }
' >"${dossier}/ait-public-git-source.evidence.json"
jq -n --arg family_sha "${family_sha}" '
  {
    contract: "ait.release.family.candidate/v1",
    release_id: "REL-FAM-0123456789ABCDEF",
    version: "1.2.3-rc.5",
    channel: "rc",
    tag: "v1.2.3-rc.5",
    commit_id: "CMT-ABCDEF123456",
    branch: "main",
    family_manifest_sha256: $family_sha
  }
' >"${dossier}/ait-release.candidate.json"
jq -n '
  {
    contract: "ait.release.family.promotion/v1",
    release_id: "REL-FAM-0123456789ABCDEF",
    version: "1.2.3-rc.5",
    channel: "rc",
    tag: "v1.2.3-rc.5",
    commit_id: "CMT-ABCDEF123456",
    branch: "main",
    status: "ready_for_protected_ci",
    authorization: {required: true, granted: false},
    mutation: {performed: false, registry_write: false}
  }
' >"${dossier}/ait-release.promotion.json"
jq -n --slurpfile source_mapping "${dossier}/ait-monorepo-source.json" '
  {
    contract: "ait.release.family.frozen/v1",
    release_id: "REL-FAM-0123456789ABCDEF",
    version: "1.2.3-rc.5",
    channel: "rc",
    tag: "v1.2.3-rc.5",
    commit_id: "CMT-ABCDEF123456",
    branch: "main",
    component_receipts: ($source_mapping[0].subtrees | map({repo_name: .source_repository, source_commit})),
    promotion: {authorized: false, registry_write: false}
  }
' >"${dossier}/frozen/ait-release-family.manifest.json"
printf '%064d  fixture.bin\n' 0 >"${dossier}/frozen/SHA256SUMS"
for package_channel in apt homebrew npm pypi winget; do
  package_root=${dossier}/packages/${package_channel}
  mkdir -p "${package_root}"
  jq -S -n --arg channel "${package_channel}" '{
    contract: "ait.release.package/v1",
    channel: $channel,
    artifacts: [{name: ($channel + "-fixture"), sha256: ("1" * 64)}]
  }' >"${package_root}/ait-release.package.json"
  printf '%064d  %s-fixture\n' 1 "${package_channel}" \
    >"${package_root}/SHA256SUMS"
done

receipt_run=${temporary_root}/receipt-run.json
receipt_artifact=${temporary_root}/receipt-artifact.json
jq -n --arg head "${control_commit}" '
  {
    id: 101,
    run_attempt: 1,
    name: "ait release component receipts",
    path: ".github/workflows/ait-release-component-receipts.yml",
    event: "workflow_dispatch",
    status: "completed",
    conclusion: "success",
    head_sha: $head
  }
' >"${receipt_run}"
jq -n '
  {
    id: 201,
    name: "ait-family-dossier-REL-FAM-0123456789ABCDEF",
    digest: "sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
    expired: false,
    workflow_run: {id: 101}
  }
' >"${receipt_artifact}"

receipts=${temporary_root}/receipts.json
"${operator}" bind-receipts \
  --prepare "${prepare}" \
  --run-record "${receipt_run}" \
  --artifact-record "${receipt_artifact}" \
  --dossier-root "${dossier}" \
  --output "${receipts}" >/dev/null
jq -e '
  .contract == "ait.release.operator.receipt-binding/v2" and
  .status == "ready_for_pre_tag_qualification" and
  .release.id == "REL-FAM-0123456789ABCDEF" and
  .release.coordinator_commit == "CMT-ABCDEF123456" and
  (.release | has("coordinator_snapshot") | not) and
  .candidate_authority.record.release.coordinator_commit == .release.coordinator_commit and
  .source_dossier.workflow_run_id == 101 and
  .source_dossier.artifact_id == 201 and
  .candidate_authority.record.status == "ready_for_pre_tag_clean_host" and
  .candidate_authority.record.tag_authority.required_state == "absent" and
  .candidate_authority.record.prior_release.version == "1.2.3-rc.4" and
  .pre_tag_qualification_dispatch.inputs.prior_version == "1.2.3-rc.4" and
  .pre_tag_qualification_dispatch.requested == false and
  ([.mutation[]] | all(. == false))
' "${receipts}" >/dev/null

invalid_dossier=${temporary_root}/dossier-invalid
cp -R "${dossier}" "${invalid_dossier}"
for projection in \
  '.commit_id = "CMT-111111111111"' \
  '.commit_id = "SNP-ABCDEF123456"' \
  '.snapshot_id = "SNP-ABCDEF123456"' \
  'del(.branch)' \
  '.branch = "other"'; do
  jq "${projection}" "${dossier}/ait-release.candidate.json" >"${invalid_dossier}/ait-release.candidate.json"
  expect_failure invalid-family-commit "${operator}" bind-receipts \
    --prepare "${prepare}" --run-record "${receipt_run}" --artifact-record "${receipt_artifact}" \
    --dossier-root "${invalid_dossier}" --output "${temporary_root}/invalid-family-commit.json"
  grep -F 'family dossier candidate differs from preparation' "${temporary_root}/invalid-family-commit.stderr" >/dev/null
done
cp "${dossier}/ait-release.candidate.json" "${invalid_dossier}/ait-release.candidate.json"
for projection in \
  '.snapshot_id = "SNP-ABCDEF123456" | del(.commit_id, .branch)' \
  '.component_receipts[0].source_commit = "CMT-999999999999"' \
  '.component_receipts[0].snapshot_id = "SNP-111111111111"' \
  '.component_receipts |= .[1:]'; do
  jq "${projection}" "${dossier}/frozen/ait-release-family.manifest.json" \
    >"${invalid_dossier}/frozen/ait-release-family.manifest.json"
  expect_failure invalid-frozen-commit "${operator}" bind-receipts \
    --prepare "${prepare}" --run-record "${receipt_run}" --artifact-record "${receipt_artifact}" \
    --dossier-root "${invalid_dossier}" --output "${temporary_root}/invalid-frozen-commit.json"
  grep -F 'frozen family manifest differs from preparation' "${temporary_root}/invalid-frozen-commit.stderr" >/dev/null
done

jq '.head_sha = ("b" * 40)' "${receipt_run}" >"${temporary_root}/detached-unreviewed-d-run.json"
expect_failure detached-unreviewed-d "${operator}" bind-receipts \
  --prepare "${prepare}" --run-record "${temporary_root}/detached-unreviewed-d-run.json" \
  --artifact-record "${receipt_artifact}" --dossier-root "${dossier}" \
  --output "${temporary_root}/detached-unreviewed-d.json"
grep -F 'a detached assembly dossier requires its reviewed continuation' \
  "${temporary_root}/detached-unreviewed-d.stderr" >/dev/null
jq '.id = 999' "${receipt_run}" >"${temporary_root}/wrong-run.json"
expect_failure wrong-run "${operator}" bind-receipts \
  --prepare "${prepare}" \
  --run-record "${temporary_root}/wrong-run.json" \
  --artifact-record "${receipt_artifact}" \
  --dossier-root "${dossier}" \
  --output "${temporary_root}/wrong-run-output.json"
jq '.workflow_run.id = 999' "${receipt_artifact}" \
  >"${temporary_root}/wrong-artifact.json"
expect_failure wrong-artifact "${operator}" bind-receipts \
  --prepare "${prepare}" \
  --run-record "${receipt_run}" \
  --artifact-record "${temporary_root}/wrong-artifact.json" \
  --dossier-root "${dossier}" \
  --output "${temporary_root}/wrong-artifact-output.json"
jq '.mutation.registry_write = true' "${prepare}" \
  >"${temporary_root}/mutating-prepare.json"
expect_failure mutating-prepare "${operator}" bind-receipts \
  --prepare "${temporary_root}/mutating-prepare.json" \
  --run-record "${receipt_run}" \
  --artifact-record "${receipt_artifact}" \
  --dossier-root "${dossier}" \
  --output "${temporary_root}/mutating-prepare-output.json"

candidate_root=${temporary_root}/pre-tag-candidate
aggregate_root=${temporary_root}/pre-tag-aggregate
mkdir -p "${candidate_root}/assets" "${candidate_root}/oci-archives" \
  "${aggregate_root}/rows"
jq -S '.candidate_authority.record' "${receipts}" \
  >"${candidate_root}/ait-release.endpoints.authority.json"
printf 'pre-tag endpoint materialization\n' \
  >"${candidate_root}/ait-release.endpoint-publication.json"
printf 'fixture asset\n' >"${candidate_root}/assets/fixture.bin"
printf '%s  fixture.bin\n' \
  "$(sha256_file "${candidate_root}/assets/fixture.bin")" \
  >"${candidate_root}/assets/SHA256SUMS"
for component in ait-server ait-runner; do
  for architecture in amd64 arm64; do
    printf '%s-%s\n' "${component}" "${architecture}" \
      >"${candidate_root}/oci-archives/${component}-${architecture}.docker.tar"
  done
done
candidate_oci=${temporary_root}/candidate-oci.json
jq -S -n --arg root "${candidate_root}" '
  reduce ["ait-server", "ait-runner"][] as $component ({};
    reduce ["amd64", "arm64"][] as $architecture (.;
      ($component + "-" + $architecture + ".docker.tar") as $archive |
      .[$component][$architecture] = {
        archive: $archive,
        sha256: null,
        reference: ("ait-prepublish/" + $component + ":1.2.3-rc.5-" + $architecture),
        image_id: ("sha256:" + (if $component == "ait-server" then
          (if $architecture == "amd64" then "2" else "3" end)
        else
          (if $architecture == "amd64" then "4" else "5" end)
        end) * 64)
      }
    ))
' >"${candidate_oci}"
for component in ait-server ait-runner; do
  for architecture in amd64 arm64; do
    archive=${component}-${architecture}.docker.tar
    jq --arg component "${component}" --arg architecture "${architecture}" \
      --arg digest "$(sha256_file "${candidate_root}/oci-archives/${archive}")" \
      '.[$component][$architecture].sha256 = $digest' "${candidate_oci}" \
      >"${candidate_oci}.new"
    mv "${candidate_oci}.new" "${candidate_oci}"
  done
done
candidate_stage=${candidate_root}/ait-release.prepublish-stage.json
jq -S -n --slurpfile oci "${candidate_oci}" \
  --arg release_id REL-FAM-0123456789ABCDEF \
  --arg source_commit "${source_commit}" \
  --arg config_sha "$(sha256_file "${candidate_root}/ait-release.endpoints.authority.json")" \
  --arg endpoint_sha "$(sha256_file "${candidate_root}/ait-release.endpoint-publication.json")" \
  --arg assets_sha "$(sha256_file "${candidate_root}/assets/SHA256SUMS")" '
  {
    contract: "ait.release.prepublish.stage/v1",
    status: "frozen_candidate_staged",
    release: {
      id: $release_id,
      version: "1.2.3-rc.5",
      tag: "v1.2.3-rc.5",
      source_commit: $source_commit
    },
    qualification_stage: "pre_tag",
    tag_state: "absent",
    authority: {
      endpoint_config_sha256: $config_sha,
      endpoint_stage_receipt_sha256: $endpoint_sha,
      assets_checksum_sha256: $assets_sha
    },
    oci: $oci[0],
    mutation: {
      artifact_rebuild: false,
      component_rebuild: false,
      registry_write: false,
      endpoint_write: false,
      github_release_write: false,
      tag_write: false,
      service_start: false
    }
  }
' >"${candidate_stage}"
candidate_status=${candidate_root}/ait-release.prepublish-candidate.json
jq -S -n --slurpfile oci "${candidate_oci}" \
  --arg release_id REL-FAM-0123456789ABCDEF \
  --arg source_commit "${source_commit}" \
  --arg stage_sha "$(sha256_file "${candidate_stage}")" '
  {
    contract: "ait.release.prepublish.candidate/v1",
    status: "frozen_candidate_pending_clean_host",
    release: {
      id: $release_id,
      version: "1.2.3-rc.5",
      tag: "v1.2.3-rc.5",
      source_commit: $source_commit
    },
    qualification_stage: "pre_tag",
    tag_state: "absent",
    candidate: {stage_receipt_sha256: $stage_sha, oci: $oci[0]},
    public_endpoint_writes: false
  }
' >"${candidate_status}"
write_inventory "${candidate_root}" PREPUBLISH_SHA256SUMS

for ordinal in $(seq 1 32); do
  printf '{"row":%s}\n' "${ordinal}" \
    >"${aggregate_root}/rows/row-$(printf '%02d' "${ordinal}").json"
done
cp "${candidate_status}" \
  "${aggregate_root}/ait-release.prepublish-candidate.json"
candidate_zip=${temporary_root}/candidate-fixture.zip
(cd "${candidate_root}" && zip -q -r "${candidate_zip}" .)
candidate_artifact_digest="sha256:$(sha256_file "${candidate_zip}")"
jq -S -n \
  --arg release_id REL-FAM-0123456789ABCDEF \
  --arg artifact_digest "${candidate_artifact_digest}" \
  --arg status_sha "$(sha256_file "${candidate_status}")" \
  --arg stage_sha "$(sha256_file "${candidate_stage}")" \
  --arg source_commit "${source_commit}" '
  {
    contract: "ait.release.clean-host.aggregate/v1",
    status: "qualified",
    release: {
      id: $release_id,
      version: "1.2.3-rc.5",
      tag: "v1.2.3-rc.5",
      source_commit: $source_commit,
      verification_stage: "pre_tag",
      channel: "rc",
      candidate_artifact_digest: $artifact_digest,
      candidate_stage_receipt_sha256: $stage_sha,
      operator_status_sha256: $status_sha
    },
    matrix: {expected_rows: 32, admitted_rows: 32, evidence_files: 32},
    failures: [],
    promotion: {allowed: true, retry_same_candidate: false, terminal_for_release: false}
  }
' >"${aggregate_root}/ait-release.clean-host-status.json"
write_inventory "${aggregate_root}" SHA256SUMS
aggregate_zip=${temporary_root}/aggregate-fixture.zip
(cd "${aggregate_root}" && zip -q -r "${aggregate_zip}" .)

candidate_run=${temporary_root}/candidate-run.json
candidate_artifact=${temporary_root}/candidate-artifact.json
aggregate_artifact=${temporary_root}/aggregate-artifact.json
candidate_control=dddddddddddddddddddddddddddddddddddddddd
jq -S -n --arg head "${candidate_control}" '{
  id: 104,
  run_attempt: 1,
  name: "ait release pre-tag candidate qualification",
  path: ".github/workflows/ait-release-pre-tag-qualification.yml",
  event: "workflow_dispatch",
  status: "completed",
  conclusion: "success",
  head_sha: $head
}' >"${candidate_run}"
jq -S -n --arg digest "${candidate_artifact_digest}" '{
  id: 204,
  name: "ait-pre-tag-candidate-REL-FAM-0123456789ABCDEF",
  digest: $digest,
  expired: false,
  workflow_run: {id: 104}
}' >"${candidate_artifact}"
jq -S -n --arg digest "sha256:$(sha256_file "${aggregate_zip}")" '{
  id: 205,
  name: "ait-pre-tag-clean-host-REL-FAM-0123456789ABCDEF",
  digest: $digest,
  expired: false,
  workflow_run: {id: 104}
}' >"${aggregate_artifact}"

candidate_binding=${temporary_root}/candidate-binding.json
"${operator}" bind-candidate \
  --source-root "${source_root}" \
  --receipts "${receipts}" \
  --run-record "${candidate_run}" \
  --candidate-artifact-record "${candidate_artifact}" \
  --candidate-root "${candidate_root}" \
  --aggregate-artifact-record "${aggregate_artifact}" \
  --aggregate-root "${aggregate_root}" \
  --output "${candidate_binding}" >/dev/null
jq -e '
  .contract == "ait.release.operator.pre-tag-candidate-binding/v1" and
  .status == "ready_for_immutable_tag" and
  .release.prior_version == "1.2.3-rc.4" and
  .qualification.clean_host_rows == 32 and
  .qualification.tag_state_at_closeout == "absent" and
  .tag == {created: false, verified: false} and
  ([.mutation[]] | all(. == false))
' "${candidate_binding}" >/dev/null

family_provider=${temporary_root}/exact-family-provider
mkdir -p "${family_provider}/bin"
(cd "${dossier}" && zip -q -r "${family_provider}/201.zip" .)
cp "${candidate_zip}" "${family_provider}/204.zip"
cp "${aggregate_zip}" "${family_provider}/205.zip"
for workflow_run in 101 104; do
  file=${receipt_run}
  if [[ ${workflow_run} == 104 ]]; then file=${candidate_run}; fi
  jq '.repository.full_name = "weita2026/ait-native" | .head_branch = "main"' \
    "${file}" >"${family_provider}/run-${workflow_run}.json"
done
jq --arg digest "sha256:$(sha256_file "${family_provider}/201.zip")" \
  '{artifacts: [(.digest = $digest)]}' "${receipt_artifact}" >"${family_provider}/artifacts-101.json"
jq -s --arg head "${candidate_control}" '{artifacts: map(.workflow_run.head_sha = $head)}' \
  "${candidate_artifact}" "${aggregate_artifact}" >"${family_provider}/artifacts-104.json"
cat >"${family_provider}/bin/gh" <<'FAMILY_GH'
#!/usr/bin/env bash
set -euo pipefail
if [[ ${1:-} == auth && ${2:-} == status ]]; then exit 0; fi
root=${AIT_TEST_FAMILY_PROVIDER:?}
endpoint=${!#}
case "${endpoint}" in
  */runs/101/attempts/1|*/runs/104/attempts/1)
    id=${endpoint%/attempts/1}; cat "${root}/run-${id##*/}.json"
    ;;
  */runs/101|*/runs/104)
    jq --argjson attempt "${AIT_TEST_LATEST_ATTEMPT:-1}" '.run_attempt = $attempt' "${root}/run-${endpoint##*/}.json"
    ;;
  */runs/101/artifacts*|*/runs/104/artifacts*)
    id=${endpoint%/artifacts*}; cat "${root}/artifacts-${id##*/}.json"
    ;;
  */artifacts/201/zip|*/artifacts/204/zip|*/artifacts/205/zip)
    id=${endpoint%/zip}; id=${id##*/}
    cat "${root}/${id}.zip"
    if [[ ${AIT_TEST_BAD_ZIP:-} == "${id}" ]]; then printf '%s' corrupted; fi
    ;;
  *) printf 'unexpected fixture request: %s\n' "${endpoint}" >&2; exit 99 ;;
esac
FAMILY_GH
chmod +x "${family_provider}/bin/gh"
family_env=(env "PATH=${family_provider}/bin:${PATH}" "AIT_TEST_FAMILY_PROVIDER=${family_provider}" AIT_RELEASE_CI_ATTEMPT=1)
d_live=("${operator}" bind-receipts --prepare "${prepare}" --run-id 101)
"${family_env[@]}" "AIT_RELEASE_CI_HEAD=${control_commit}" "${d_live[@]}" \
  --output "${temporary_root}/bound-actual-d.zip.json" >/dev/null
jq -e --arg sha "sha256:$(sha256_file "${family_provider}/201.zip")" \
  '.source_dossier.workflow_run_attempt == 1 and .source_dossier.artifact_id == 201 and .source_dossier.artifact_digest == $sha' \
  "${temporary_root}/bound-actual-d.zip.json" >/dev/null
expect_failure d-later-attempt "${family_env[@]}" "AIT_RELEASE_CI_HEAD=${control_commit}" AIT_TEST_LATEST_ATTEMPT=2 \
  "${d_live[@]}" --output "${temporary_root}/d-later-attempt.json"
grep -F 'does not uniquely own this artifact inventory' "${temporary_root}/d-later-attempt.stderr" >/dev/null
expect_failure d-bad-zip "${family_env[@]}" "AIT_RELEASE_CI_HEAD=${control_commit}" AIT_TEST_BAD_ZIP=201 \
  "${d_live[@]}" --output "${temporary_root}/d-bad-zip.json"
grep -F 'bytes differ from the selected digest' "${temporary_root}/d-bad-zip.stderr" >/dev/null

e_live=("${operator}" bind-candidate --source-root "${source_root}" --receipts "${receipts}" --run-id 104)
"${family_env[@]}" "AIT_RELEASE_CI_HEAD=${candidate_control}" "${e_live[@]}" \
  --output "${temporary_root}/bound-actual-e.zip.json" \
  --candidate-root "${temporary_root}/exact-candidate-cache" --aggregate-root "${temporary_root}/exact-aggregate-cache" >/dev/null
cmp "${candidate_binding}" "${temporary_root}/bound-actual-e.zip.json"
cmp "${family_provider}/204.zip" "${temporary_root}/exact-candidate-cache/artifact.zip"
cmp "${family_provider}/205.zip" "${temporary_root}/exact-aggregate-cache/artifact.zip"
cmp "${temporary_root}/exact-candidate-cache/run.json" "${temporary_root}/exact-aggregate-cache/run.json"
jq -e '.artifact_id == 204 and .workflow_run_id == 104' "${temporary_root}/exact-candidate-cache/cache.json" >/dev/null
jq -e '.artifact_id == 205 and .workflow_run_id == 104' "${temporary_root}/exact-aggregate-cache/cache.json" >/dev/null
expect_failure e-wrong-head "${family_env[@]}" "AIT_RELEASE_CI_HEAD=${control_commit}" \
  "${e_live[@]}" --output "${temporary_root}/e-wrong-head.json"
grep -F 'does not uniquely own this artifact inventory' "${temporary_root}/e-wrong-head.stderr" >/dev/null
expect_failure e-aggregate-zip "${family_env[@]}" "AIT_RELEASE_CI_HEAD=${candidate_control}" AIT_TEST_BAD_ZIP=205 \
  "${e_live[@]}" --output "${temporary_root}/e-aggregate-zip.json" \
  --candidate-root "${temporary_root}/bad-candidate-cache" --aggregate-root "${temporary_root}/bad-aggregate-cache"
grep -F 'bytes differ from the selected digest' "${temporary_root}/e-aggregate-zip.stderr" >/dev/null
test ! -e "${temporary_root}/e-aggregate-zip.json"
test ! -e "${temporary_root}/bad-candidate-cache"
test ! -e "${temporary_root}/bad-aggregate-cache"

if [[ -f ${repo_root}/ci/release_web_applicability.mjs ]]; then
  node --input-type=module - "${repo_root}" "${temporary_root}" "${source_root}" "${receipts}" <<'REVIEWED_CACHES'
import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import path from 'node:path';
import { pathToFileURL } from 'node:url';
const [root, temporary, source, receipts] = process.argv.slice(2);
const { runReceiptTransaction, digest } = await import(pathToFileURL(path.join(root, 'ci/release_receipt_transaction.mjs')).href);
const { verifyQualificationCache } = await import(pathToFileURL(path.join(root, 'ci/release_web_applicability.mjs')).href);
const read = file => JSON.parse(readFileSync(file, 'utf8'));
const write = (file, value) => writeFileSync(file, JSON.stringify(value) + '\n');
const sha = file => createHash('sha256').update(readFileSync(file)).digest('hex');
const test = path.join(temporary, 'reviewed-cache-test'), original = path.join(test, 'records');
const records = path.join(test, 'successor-e-103-1');
for (const directory of [original, records, path.join(test, 'bin')]) mkdirSync(directory, { recursive: true });
const planFile = path.join(records, 'conductor-plan.json'), stateFile = path.join(records, 'conductor-state.json');
const repository = read(receipts).release.repository;
const run = { ...read(path.join(temporary, 'candidate-run.json')), head_branch: 'main', repository: { full_name: repository },
  html_url: `https://github.com/${repository}/actions/runs/104` };
write(path.join(test, 'run.json'), run);
const artifacts = ['candidate', 'aggregate'].map(kind => {
  const artifact = read(path.join(temporary, `${kind}-artifact.json`));
  return { ...artifact, workflow_run: { ...artifact.workflow_run, head_sha: run.head_sha } };
});
write(path.join(test, 'artifacts.json'), { artifacts });
writeFileSync(path.join(test, 'bin', 'gh'), `#!/usr/bin/env bash
set -eu
case "$*" in
  "auth status") exit 0 ;;
  "api repos/${repository}/actions/runs/104") cat "$CACHE_TEST/run.json" ;;
  "api --paginate repos/${repository}/actions/runs/104/artifacts?per_page=100") cat "$CACHE_TEST/artifacts.json" ;;
  *"/actions/artifacts/204/zip") echo candidate >> "$CACHE_TEST/downloads"; cat "$CACHE_FIXTURES/candidate-fixture.zip" ;;
  *"/actions/artifacts/205/zip") echo aggregate >> "$CACHE_TEST/downloads"; cat "$CACHE_FIXTURES/aggregate-fixture.zip" ;;
  *) exit 66 ;;
esac
`, { mode: 0o700 });
const actionId = 'qualify-frozen-candidate', reviewer = '11111111-2222-3333-4444-555555555555';
const outputs = ['candidate.json', 'candidate-cache', 'aggregate-cache'].map(file => path.join(records, file));
const workflow = { id: actionId, repository, workflow: 'ait-release-pre-tag-qualification.yml', head_sha: run.head_sha, head_branch: 'main' };
write(planFile, { records_root: records, source: { control_files: {}, reviewed_control: { original_records_root: original,
  reviewer_session: reviewer, head: run.head_sha, receipts: { run: 103, attempt: 1 } } }, phases: [{ actions: [workflow] }] });
const context = { action: workflow, plan_sha256: sha(planFile), release: { version: '1.2.3-rc.5' }, replacements: { '{run_id}': 104 } };
write(stateFile, { plan_sha256: context.plan_sha256, ci_result_owner: { reviewer_session: reviewer },
  phases: [{ actions: [{ id: actionId, head_sha: run.head_sha, run_id: 104, run_attempt: 1 }] }],
  ci_result_handoffs: { [actionId]: { dispatch: { phase: 'bound', run_id: 104, attempt: 1,
    identity: { head_sha: run.head_sha, record: receipts, record_sha256: sha(receipts) } } } } });
Object.assign(process.env, { CACHE_TEST: test, CACHE_FIXTURES: temporary, PATH: `${test}/bin:${process.env.PATH}` });
const command = { cwd: source, outputs, argv: ['env', `AIT_RELEASE_CI_PLAN=${planFile}`, `AIT_RELEASE_CI_STATE=${stateFile}`,
  path.join(root, 'ci/release_operator.sh'), 'bind-candidate', '--source-root', source, '--receipts', receipts,
  '--run-id', '{run_id}', '--output', outputs[0], '--candidate-root', outputs[1], '--aggregate-root', outputs[2]] };
const output = path.join(records, 'bind.log');
const result = runReceiptTransaction(records, actionId, context, command, context.replacements, output);
assert.equal(result.status, 0, readFileSync(output, 'utf8'));
const bound = read(outputs[0]);
assert.notEqual(bound.release.source_commit, bound.qualification.workflow_control_commit);
verifyQualificationCache(outputs[1], bound, 'distribution', repository, workflow.head_sha);
verifyQualificationCache(outputs[2], bound, 'aggregate', repository, workflow.head_sha);
const saved = outputs.map(digest);
const recovery = runReceiptTransaction(records, actionId, context, command, context.replacements, output);
assert.equal(recovery.status, 0);
assert.deepEqual(outputs.map(digest), saved);
assert.equal(readFileSync(path.join(test, 'downloads'), 'utf8'), 'candidate\naggregate\n');
REVIEWED_CACHES
fi

expect_failure authorize-before-tag "${operator}" authorize \
  --source-root "${source_root}" \
  --candidate "${candidate_binding}" \
  --output "${temporary_root}/authorize-before-tag.json"
grep -F 'qualified public release tag must be an annotated tag object' \
  "${temporary_root}/authorize-before-tag.stderr" >/dev/null

git -C "${source_root}" tag -a v1.2.3-rc.5 -m 'qualified fixture release tag'
tag_binding=${temporary_root}/tag-binding.json
"${operator}" authorize \
  --source-root "${source_root}" \
  --candidate "${candidate_binding}" \
  --output "${tag_binding}" >/dev/null
jq -e '
  .contract == "ait.release.operator.tag-binding/v1" and
  .status == "ready_for_protected_authorization" and
  .tag == {created: true, verified: true, annotated: true} and
  .qualification.clean_host_rows == 32 and
  .protected_dispatch.inputs.qualification_run_id == "104" and
  .protected_dispatch.inputs.coordinator_commit == "CMT-ABCDEF123456" and
  (.protected_dispatch.inputs | has("coordinator_snapshot") | not) and
  .protected_dispatch.requested == false and
  ([.mutation[]] | all(. == false))
' "${tag_binding}" >/dev/null

protected_run=${temporary_root}/protected-run.json
protected_artifact=${temporary_root}/protected-artifact.json
protected_evidence=${temporary_root}/protected-evidence.json
protected_control=cccccccccccccccccccccccccccccccccccccccc
jq -n --arg head "${protected_control}" '
  {
    id: 102,
    run_attempt: 2,
    name: "ait release protected promotion",
    path: ".github/workflows/ait-release-protected-promotion.yml",
    event: "workflow_dispatch",
    status: "completed",
    conclusion: "success",
    head_sha: $head
  }
' >"${protected_run}"
jq -n '
  {
    id: 202,
    name: "ait-protected-promotion-REL-FAM-0123456789ABCDEF",
    digest: "sha256:dddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddd",
    expired: false,
    workflow_run: {id: 102}
  }
' >"${protected_artifact}"
jq -n \
  --slurpfile receipts "${tag_binding}" \
  --arg protected_control "${protected_control}" '
  ($receipts[0]) as $r |
  {
    contract: "ait.release.family.protected-promotion/v1",
    status: "authorized_for_explicit_endpoint_promotion",
    release_id: $r.release.id,
    version: $r.release.version,
    channel: $r.release.channel,
    tag: $r.release.tag,
    commit_id: $r.release.coordinator_commit,
    public_source: {
      repository: $r.release.repository,
      git_commit: $r.release.source_commit,
      anonymous_tag_readback: true,
      commit_tree_equal: true,
      archived_source_equal: true,
      status: "verified"
    },
    dossier: {
      source_run_id: ($r.source_dossier.workflow_run_id | tostring),
      source_run_attempt: ($r.source_dossier.workflow_run_attempt | tostring),
      source_workflow_sha: $r.source_dossier.workflow_control_commit,
      artifact_id: ($r.source_dossier.artifact_id | tostring),
      artifact_digest: $r.source_dossier.artifact_digest,
      frozen_manifest_sha256: $r.release.frozen_manifest_sha256,
      checksum_sha256: $r.release.frozen_checksums_sha256,
      native_promotion_readback_equal: true,
      admission_replay: {
        model: "immutable-tag-native-admission/v1",
        rust_toolchain: "1.96.0",
        cargo_lock_sha256: "1111111111111111111111111111111111111111111111111111111111111111",
        family_packages_sha256: "2222222222222222222222222222222222222222222222222222222222222222",
        family_release_sha256: "3333333333333333333333333333333333333333333333333333333333333333"
      }
    },
    pre_tag_qualification: {
      workflow_run_id: ($r.qualification.workflow_run_id | tostring),
      workflow_run_attempt: ($r.qualification.workflow_run_attempt | tostring),
      workflow_control_commit: $r.qualification.workflow_control_commit,
      candidate_artifact_id: ($r.qualification.candidate_artifact_id | tostring),
      candidate_artifact_digest: $r.qualification.candidate_artifact_digest,
      candidate_status_sha256: $r.qualification.candidate_status_sha256,
      aggregate_artifact_id: ($r.qualification.aggregate_artifact_id | tostring),
      aggregate_artifact_digest: $r.qualification.aggregate_artifact_digest,
      aggregate_status_sha256: $r.qualification.aggregate_status_sha256,
      clean_host_rows: 32,
      tag_state_at_closeout: "absent"
    },
    authorization: {
      required: true,
      granted: true,
      exact_digest_approval: true,
      boundary: "github_protected_environment",
      protected_environment: "rc-promotion",
      workflow_run_id: "102",
      workflow_run_attempt: "2",
      workflow_sha: $protected_control
    },
    mutation: {
      artifact_rebuild: false,
      component_rebuild: false,
      registry_credentials_loaded: false,
      registry_write: false,
      github_release_write: false,
      tag_write: false,
      ait_remote_release_activation: false,
      service_mutation: false
    }
  }
' >"${protected_evidence}"

endpoint_config=${temporary_root}/endpoint-config.json
"${operator}" bind-authorization \
  --receipts "${tag_binding}" \
  --run-record "${protected_run}" \
  --artifact-record "${protected_artifact}" \
  --protected-evidence "${protected_evidence}" \
  --output "${endpoint_config}" >/dev/null
"${operator}" validate-config --config "${endpoint_config}" \
  --expected-release-id REL-FAM-0123456789ABCDEF >/dev/null
jq -e '
  .release.channel == "rc" and .release.python_version == "1.2.3rc5" and
  .protected_authorization.workflow_run_id == 102 and
  .protected_authorization.artifact_id == 202 and
  .endpoints.github.prerelease == true and
  .endpoints.npm.dist_tag == "rc" and
  .endpoints.homebrew.formula_path == "Formula/ait-native-rc.rb" and
  .endpoints.apt.suite == "testing" and
  .endpoints.winget == {
    identity: "Weita.AitNative",
    route: "validation",
    community_manifest_submission: false
  } and
  .endpoints.oci.immutable_tag == "1.2.3-rc.5" and
  .endpoints.oci.moving_tag == "rc"
' "${endpoint_config}" >/dev/null

promoted_candidate=${temporary_root}/promoted-candidate
cp -R "${candidate_root}" "${promoted_candidate}"
payload_sha_before=$(sha256_file "${promoted_candidate}/assets/fixture.bin")
"${candidate_promote}" \
  "${endpoint_config}" "${protected_evidence}" "${aggregate_root}" \
  "${promoted_candidate}" >/dev/null
test "$(sha256_file "${promoted_candidate}/assets/fixture.bin")" = \
  "${payload_sha_before}"
jq -e '
  .status == "ready_for_authenticated_endpoint_preflight" and
  .pre_tag_qualification.clean_host_rows == 32 and
  .pre_tag_qualification.payload_rebuilt == false and
  .mutation.artifact_rebuild == false and
  .mutation.component_rebuild == false
' "${promoted_candidate}/ait-release.endpoint-publication.json" >/dev/null

jq '.release_id = "REL-FAM-FFFFFFFFFFFFFFFF"' "${protected_evidence}" \
  >"${temporary_root}/altered-evidence.json"
expect_failure altered-evidence "${operator}" bind-authorization \
  --receipts "${tag_binding}" \
  --run-record "${protected_run}" \
  --artifact-record "${protected_artifact}" \
  --protected-evidence "${temporary_root}/altered-evidence.json" \
  --output "${temporary_root}/altered-evidence-output.json"

stable_receipts=${temporary_root}/stable-receipts.json
jq '
  .release.version = "1.2.3" |
  .release.channel = "stable" |
  .release.python_version = "1.2.3" |
  .release.tag = "v1.2.3" |
  .protected_dispatch.inputs.channel = "stable" |
  .protected_dispatch.inputs.tag = "v1.2.3"
' "${tag_binding}" >"${stable_receipts}"
stable_evidence=${temporary_root}/stable-evidence.json
jq '
  .version = "1.2.3" |
  .channel = "stable" |
  .tag = "v1.2.3" |
  .authorization.protected_environment = "stable-promotion"
' "${protected_evidence}" >"${stable_evidence}"
stable_config=${temporary_root}/stable-config.json
"${operator}" bind-authorization \
  --receipts "${stable_receipts}" \
  --run-record "${protected_run}" \
  --artifact-record "${protected_artifact}" \
  --protected-evidence "${stable_evidence}" \
  --output "${stable_config}" >/dev/null
jq -e '
  .release.channel == "stable" and .release.python_version == "1.2.3" and
  .endpoints.npm.dist_tag == "latest" and
  .endpoints.homebrew.formula_path == "Formula/ait-native.rb" and
  .endpoints.apt.suite == "stable" and
  .endpoints.winget == {
    identity: "Weita.AitNative",
    route: "community",
    community_manifest_submission: true
  } and
  .endpoints.oci.moving_tag == "latest"
' "${stable_config}" >/dev/null

evidence_root=${temporary_root}/endpoint-evidence
mkdir "${evidence_root}"
server_digest=sha256:4444444444444444444444444444444444444444444444444444444444444444
runner_digest=sha256:5555555555555555555555555555555555555555555555555555555555555555
jq -n --arg server "${server_digest}" --arg runner "${runner_digest}" \
  --arg config_sha "$(sha256_file "${endpoint_config}")" \
  --arg source_commit "$(jq -er '.release.source_commit' "${endpoint_config}")" '
  {
    contract: "ait.release.family.endpoint-readback/v2",
    status: "published_after_prepublish_qualification",
    release: {
      id: "REL-FAM-0123456789ABCDEF",
      version: "1.2.3-rc.5",
      python_version: "1.2.3rc5",
      channel: "rc",
      tag: "v1.2.3-rc.5",
      source_commit: $source_commit,
      endpoint_config_sha256: $config_sha
    },
    endpoints: {
      github: "published_and_read_back",
      pypi: "published_and_read_back",
      npm: "published_and_read_back",
      homebrew: "published_and_read_back",
      apt: "published_signed_and_read_back",
      winget: "validation_assets_published_no_community_submission",
      oci: {
        server: $server,
        runner: $runner,
        immutable_tag: "1.2.3-rc.5",
        moving_tag: "rc"
      }
    },
    prepublication: {
      status: "qualified",
      candidate_artifact_digest: "sha256:6666666666666666666666666666666666666666666666666666666666666666",
      aggregate_artifact_digest: "sha256:7777777777777777777777777777777777777777777777777777777777777777",
      aggregate_status_sha256: "8888888888888888888888888888888888888888888888888888888888888888",
      clean_host_rows: 32
    },
    mutation: {
      artifact_rebuild: false,
      component_rebuild: false,
      registry_write: true,
      github_release_write: true,
      endpoint_repository_write: true,
      tag_write: false
    },
    next_action: "promote_mutable_aliases"
  }
' >"${evidence_root}/ait-release.endpoint-readback.json"
for name in github pypi npm homebrew; do
  jq -n --arg name "${name}" '{contract: $name}' >"${evidence_root}/${name}.json"
done
jq -n '
  {
    contract: "ait.release.endpoint.apt/v1",
    release_id: "REL-FAM-0123456789ABCDEF",
    status: "published_signed_and_read_back",
    signature_readback: true,
    package_digest_readback: true,
    apt_cache_search: true
  }
' >"${evidence_root}/apt.json"
jq -n --arg server "${server_digest}" --arg runner "${runner_digest}" '
  {
    contract: "ait.release.endpoint.oci-state/v1",
    images: {
      "ait-server": {digest: $server},
      "ait-runner": {digest: $runner}
    }
  }
' >"${evidence_root}/oci-state.json"
endpoint_run=${temporary_root}/endpoint-run.json
endpoint_artifact=${temporary_root}/endpoint-artifact.json
jq -n '
  {
    id: 103,
    run_attempt: 1,
    name: "ait release endpoint publication",
    path: ".github/workflows/pypi-publish.yml",
    event: "workflow_dispatch",
    status: "completed",
    conclusion: "success",
    head_sha: "eeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeee"
  }
' >"${endpoint_run}"
jq -n '
  {
    id: 203,
    name: "ait-endpoint-publication-REL-FAM-0123456789ABCDEF",
    digest: "sha256:ffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff",
    expired: false,
    workflow_run: {id: 103}
  }
' >"${endpoint_artifact}"
status_output=${temporary_root}/status.json
"${operator}" status \
  --config "${endpoint_config}" \
  --run-record "${endpoint_run}" \
  --artifact-record "${endpoint_artifact}" \
  --evidence-root "${evidence_root}" \
  --output "${status_output}" >/dev/null
jq -e '
  .contract == "ait.release.operator.status/v2" and
  .status == "published_readback_complete" and
  .release.id == "REL-FAM-0123456789ABCDEF" and
  .publication_workflow.run_id == 103 and
  .publication_workflow.run_attempt == 1 and
  .prepublication.status == "qualified" and
  .prepublication.clean_host_rows == 32 and
  .endpoint_publication.platforms.apt == "published_signed_and_read_back" and
  .endpoint_publication.platforms.winget == "validation_assets_published_no_community_submission" and
  .promotion_allowed == true and
  .terminal_for_release == false and
  .next_action == "promote_mutable_aliases"
' "${status_output}" >/dev/null

# Exercise the scoped count through the actual existing commands, using only
# isolated fixture records and a fresh local Git authority.
node --input-type=module - "${repo_root}" "${temporary_root}" <<'SCOPED_OPERATOR_TEST'
import assert from 'node:assert/strict';
import { cpSync, existsSync, mkdirSync, readFileSync, readdirSync, rmSync, writeFileSync } from 'node:fs';
import { createHash } from 'node:crypto';
import { spawnSync } from 'node:child_process';
import { pathToFileURL } from 'node:url';
import path from 'node:path';
const [root, temporary] = process.argv.slice(2);
const scope = path.join(temporary, 'stable-120'); mkdirSync(scope);
const read = file => JSON.parse(readFileSync(file, 'utf8'));
const run = (command, args, expected = 0) => {
  const result = spawnSync(command, args, { encoding: 'utf8' });
  if (expected === 0) assert.equal(result.status, 0, result.stderr);
  else assert.notEqual(result.status, 0, 'expected rejection');
  return result.stdout.trim();
};
const json = (file, value) => {
  const encoded = spawnSync('jq', ['-S', '.'], { input: JSON.stringify(value), encoding: 'utf8' });
  assert.equal(encoded.status, 0, encoded.stderr); writeFileSync(file, encoded.stdout);
};
const sha = file => createHash('sha256').update(readFileSync(file)).digest('hex');
const files = directory => readdirSync(directory, { withFileTypes: true }).flatMap(entry =>
  entry.isDirectory() ? files(path.join(directory, entry.name)) : [path.join(directory, entry.name)]);
const inventory = (directory, name) => writeFileSync(path.join(directory, name), files(directory)
  .filter(file => path.basename(file) !== name).sort().map(file => `${sha(file)}  ${path.relative(directory, file)}\n`).join(''));
const operator = path.join(root, 'ci/release_operator.sh');
const source = path.join(scope, 'source'); mkdirSync(source);
run('git', ['-C', source, 'init', '-q']);
run('git', ['-C', source, 'config', 'user.name', 'scoped fixture']);
run('git', ['-C', source, 'config', 'user.email', 'fixture@localhost']);
run('git', ['-C', source, 'commit', '-q', '--allow-empty', '-m', 'isolated release authority']);
const commit = run('git', ['-C', source, 'rev-parse', 'HEAD']);
const release = value => ({ ...value, version: '1.2.0', python_version: '1.2.0', channel: 'stable', tag: 'v1.2.0', source_commit: commit });
const receipts = read(path.join(temporary, 'receipts.json'));
receipts.release = release(receipts.release);
const authority = receipts.candidate_authority.record;
authority.release = release(authority.release);
receipts.prior_release = { version: '1.1.4', python_version: '1.1.4' };
authority.prior_release = { ...receipts.prior_release };
const defaults = read(path.join(root, 'release/endpoint-publication.defaults.json'));
authority.endpoints = {
  github: { ...defaults.endpoints.github, prerelease: false }, pypi: defaults.endpoints.pypi,
  npm: { ...defaults.endpoints.npm, dist_tag: 'latest' },
  homebrew: { ...authority.endpoints.homebrew, formula_path: defaults.endpoints.homebrew.formula_paths.stable },
  apt: { ...authority.endpoints.apt, suite: defaults.endpoints.apt.suites.stable },
  winget: { identity: defaults.endpoints.winget.identity, ...defaults.endpoints.winget.routes.stable },
  oci: { ...defaults.endpoints.oci, immutable_tag: '1.2.0', moving_tag: 'latest' },
};
const candidate = path.join(scope, 'candidate'), aggregate = path.join(scope, 'aggregate');
cpSync(path.join(temporary, 'pre-tag-candidate'), candidate, { recursive: true });
cpSync(path.join(temporary, 'pre-tag-aggregate'), aggregate, { recursive: true });
const configFile = path.join(candidate, 'ait-release.endpoints.authority.json'); json(configFile, authority);
receipts.candidate_authority.sha256 = sha(configFile);
const receiptsFile = path.join(scope, 'receipts.json'); json(receiptsFile, receipts);
const stageFile = path.join(candidate, 'ait-release.prepublish-stage.json'), stage = read(stageFile);
stage.release = { id: authority.release.id, version: '1.2.0', tag: 'v1.2.0', source_commit: commit };
stage.authority.endpoint_config_sha256 = sha(configFile);
for (const component of Object.values(stage.oci)) for (const row of Object.values(component)) row.reference = row.reference.replace('1.2.3-rc.5', '1.2.0');
json(stageFile, stage);
const statusFile = path.join(candidate, 'ait-release.prepublish-candidate.json'), status = read(statusFile);
status.release = stage.release; status.candidate.stage_receipt_sha256 = sha(stageFile); status.candidate.oci = stage.oci;
json(statusFile, status); inventory(candidate, 'PREPUBLISH_SHA256SUMS');
const aggregateFile = path.join(aggregate, 'ait-release.clean-host-status.json'), result = read(aggregateFile);
result.release = { ...result.release, ...authority.release, operator_status_sha256: sha(statusFile), candidate_stage_receipt_sha256: sha(stageFile) };
result.matrix = { ...result.matrix, expected_rows: 24, admitted_rows: 24, evidence_files: 24 };
for (const name of readdirSync(path.join(aggregate, 'rows')).sort().slice(24)) rmSync(path.join(aggregate, 'rows', name));
json(aggregateFile, result); cpSync(statusFile, path.join(aggregate, 'ait-release.prepublish-candidate.json')); inventory(aggregate, 'SHA256SUMS');
const bindingFile = path.join(scope, 'candidate.json');
const bindArgs = ['bind-candidate', '--source-root', source, '--receipts', receiptsFile,
  '--run-record', path.join(temporary, 'candidate-run.json'), '--candidate-artifact-record', path.join(temporary, 'candidate-artifact.json'),
  '--candidate-root', candidate, '--aggregate-artifact-record', path.join(temporary, 'aggregate-artifact.json'), '--aggregate-root', aggregate];
run(operator, [...bindArgs, '--output', bindingFile]);
assert.equal(read(bindingFile).qualification.clean_host_rows, 24);
assert.equal(read(bindingFile).release.prior_version, '1.1.4');
assert.equal(Object.hasOwn(receipts.release, 'prior_version'), false, 'the receipt keeps its existing prior_release authority');
for (const [label, change] of [
  ['missing-prior', value => { delete value.prior_release; }],
  ['different-prior', value => { value.prior_release.version = '1.1.3'; }],
  ['conflicting-release-prior', value => { value.release.prior_version = '1.1.3'; }],
  ['release-prior-without-authority', value => { value.release.prior_version = '1.1.4'; delete value.prior_release; }],
  ['missing-authority-prior', value => { delete value.candidate_authority.record.prior_release; }],
  ['invalid-transition', value => { value.prior_release = value.candidate_authority.record.prior_release = { version: '1.2.0', python_version: '1.2.0' }; }],
]) {
  const rejected = structuredClone(receipts); change(rejected);
  const authorityFile = path.join(scope, `${label}-authority.json`); json(authorityFile, rejected.candidate_authority.record);
  rejected.candidate_authority.sha256 = sha(authorityFile);
  const rejectedReceipts = path.join(scope, `${label}-receipts.json`); json(rejectedReceipts, rejected);
  const rejectedArgs = [...bindArgs]; rejectedArgs[rejectedArgs.indexOf('--receipts') + 1] = rejectedReceipts;
  const rejectedOutput = path.join(scope, `${label}-candidate.json`);
  run(operator, [...rejectedArgs, '--output', rejectedOutput], 1);
  assert.equal(existsSync(rejectedOutput), false);
}

// The local Native control tree includes Web orchestration. The public
// monorepo export runs the existing operator checks without that local scope.
if (existsSync(path.join(root, 'ci/release_web_admission.sh'))) {
  // Carry a real bind-candidate result through the actual input producer, full
  // operation validator and existing admission status/preflight. The Plan has
  // its own release role; no candidate field is supplied by a shared fixture.
  const { validateWebOperation } = await import(pathToFileURL(path.join(root, 'ci/release_web_controls.mjs')).href);
  const { digest } = await import(pathToFileURL(path.join(root, 'ci/release_receipt_transaction.mjs')).href);
  const webRoot = path.join(scope, 'web'), webOutput = path.join(scope, 'web-admission');
  mkdirSync(path.join(webRoot, 'acceptance/manifests'), { recursive: true }); mkdirSync(webOutput);
  writeFileSync(path.join(webRoot, 'acceptance/manifests/ait-command-matrix.tsv'), 'fixture\n');
  const native = path.join(scope, 'web-ait.mjs'), service = path.join(scope, 'web-service'), dispatched = path.join(scope, 'unexpected-dispatch');
  const webSnapshot = 'SNP-CCCCCCCCCCCC';
  const config = { repo_name: 'ait-web-test', repository_index: 23, id_namespace_prefix: { value: 'WT' },
    workflow_default_scope: Object.fromEntries(['workflow', 'task', 'change'].map(key => [key, { value: 'local', source: 'fixture' }])),
    agent_teams: false, sprint: { value: 'off', enabled: false, source: 'fixture' } };
  const webStatus = { current_line: 'main', workspace_dirty: false, worktree_name: null, head_snapshot_id: webSnapshot,
    worktree_hygiene: { manual_review_candidate_count: 0, stale_count: 0 }, reconciliation: { total_finding_count: 0 } };
  const queue = { summary: { attention_required_count: 0, dirty_worktree_count: 0 }, remote: { reviewer_inbox: { count: 0 } } };
  const remote = { repository: { repository_index: 23, repository_name: 'ait-web-test', namespace: 'WT', tombstoned: false } };
  const communityRoot = path.join(scope, 'community'); mkdirSync(communityRoot);
  const communityStatus = { repo_name: 'ait-web-community', line_name: 'main', head_snapshot_id: webSnapshot,
    worktree: null, workspace: { dirty: false, changed_count: 0 } };
  writeFileSync(native, `#!/usr/bin/env node\nimport fs from 'node:fs';const rows=${JSON.stringify({ config, status: webStatus, queue, worktree: [], repo: remote })};if(!(process.argv[2] in rows))process.exit(99);console.log(JSON.stringify(process.cwd()===fs.realpathSync(${JSON.stringify(communityRoot)})&&process.argv[2]==='status'?${JSON.stringify(communityStatus)}:rows[process.argv[2]]));\n`, { mode: 0o755 });
  writeFileSync(service, `#!/usr/bin/env node\nrequire('node:fs').writeFileSync(${JSON.stringify(dispatched)},'unexpected service or acceptance launch');process.exit(99);\n`, { mode: 0o755 });
  const componentsFile = path.join(scope, 'web-components.json');
  json(componentsFile, Object.fromEntries(['core', 'server', 'runner', 'python', 'node', 'web_test', 'community'].map(key => [key, webSnapshot])));
  const webInput = path.join(webOutput, 'qualification-input.json');
  const initArgs = [path.join(root, 'ci/release_web_admission_init.mjs'), '--candidate', bindingFile, '--components', componentsFile,
    '--repository', webRoot, '--ait', native, '--server-bin', service, '--community-root', communityRoot, '--community-bin', service, '--community-cli-bin', service,
    '--server-url', 'http://127.0.0.1:8088/', '--seed', '42', '--output', webInput];
  const isolated = { ...process.env, AIT_RELEASE_OPERATION_ROOT: '', AIT_RELEASE_OPERATION_TOKEN: '' };
  const initialized = spawnSync(process.execPath, initArgs, { encoding: 'utf8', env: isolated });
  assert.equal(initialized.status, 0, initialized.stderr);
  const webInputRecord = read(webInput), boundCandidate = read(bindingFile);
  assert.deepEqual(webInputRecord.release, boundCandidate.release);
  assert.equal(webInputRecord.candidate_authority_sha256, receipts.candidate_authority.sha256);
  const webPlanRelease = { channel: 'stable', prior_version: '1.1.4', version: '1.2.0', tag: 'v1.2.0' };
  const plan = { contract: 'ait.release.conductor-plan/v1', records_root: scope, release: webPlanRelease,
    phases: [{ id: 'web_admission', actions: [{ id: 'bind-web-admission-input', type: 'command', argv: [process.execPath, ...initArgs], outputs: [webInput] }] }] };
  const planFile = path.join(scope, 'conductor-plan.json'), stateFile = path.join(scope, 'conductor-state.json');
  json(planFile, plan);
  json(stateFile, { contract: 'ait.release.conductor-state/v1', plan_sha256: sha(planFile), release: webPlanRelease,
    phases: [{ id: 'web_admission', actions: [{ id: 'bind-web-admission-input', status: 'complete', outputs: { [webInput]: digest(webInput) } }] }] });
  validateWebOperation(webInput, webInputRecord, webRoot);
  const preflight = spawnSync('bash', [path.join(root, 'ci/release_web_admission.sh'), 'status', '--input', webInput,
    '--repository', webRoot, '--ait', native, '--server-bin', service, '--server-data', scope,
    '--community-bin', service, '--community-cli-bin', service, '--server-url', 'http://127.0.0.1:8088/',
    '--chrome', service, '--output-dir', webOutput], { encoding: 'utf8', env: isolated });
  assert.equal(preflight.status, 0, preflight.stderr);
  for (const step of ['foundation', 'solo_local', 'solo_remote', 'randomized_3000', 'closeout']) assert(preflight.stdout.includes(`${step}: pending`));
  assert.equal(existsSync(dispatched), false);
  assert.equal(readdirSync(path.join(webOutput, 'receipts')).length, 0);
}
const failedRun = path.join(scope, 'failed-run.json'); json(failedRun, { ...read(path.join(temporary, 'candidate-run.json')), conclusion: 'failure' });
const failedArgs = [...bindArgs]; failedArgs[failedArgs.indexOf('--run-record') + 1] = failedRun;
run(operator, [...failedArgs, '--output', path.join(scope, 'rejected-failed-e.json')], 1);
run('git', ['-C', source, 'tag', '-a', 'v1.2.0', '-m', 'isolated fixture tag']);
const tagFile = path.join(scope, 'tag.json');
run(operator, ['authorize', '--source-root', source, '--candidate', bindingFile, '--output', tagFile]);
assert.equal(read(tagFile).qualification.clean_host_rows, 24);
const protectedFile = path.join(scope, 'protected.json'), protectedRecord = read(path.join(temporary, 'protected-evidence.json'));
Object.assign(protectedRecord, { version: '1.2.0', channel: 'stable', tag: 'v1.2.0' });
protectedRecord.public_source.git_commit = commit;
protectedRecord.authorization.protected_environment = 'stable-promotion';
protectedRecord.pre_tag_qualification = { ...read(bindingFile).qualification };
for (const key of ['workflow_run_id', 'workflow_run_attempt', 'candidate_artifact_id', 'aggregate_artifact_id'])
  protectedRecord.pre_tag_qualification[key] = String(protectedRecord.pre_tag_qualification[key]);
json(protectedFile, protectedRecord);
const endpointFile = path.join(scope, 'endpoints.json');
run(operator, ['bind-authorization', '--receipts', tagFile, '--run-record', path.join(temporary, 'protected-run.json'),
  '--artifact-record', path.join(temporary, 'protected-artifact.json'), '--protected-evidence', protectedFile, '--output', endpointFile]);
run(operator, ['validate-config', '--config', endpointFile]);
assert.equal(read(endpointFile).pre_tag_qualification.clean_host_rows, 24);
assert.equal(read(endpointFile).endpoints.npm.packages.length, 7);
const payloadSha = sha(path.join(candidate, 'assets/fixture.bin'));
run(path.join(root, 'ci/release_candidate_promote.sh'), [endpointFile, protectedFile, aggregate, candidate]);
assert.equal(read(path.join(candidate, 'ait-release.endpoint-publication.json')).pre_tag_qualification.clean_host_rows, 24);
assert.equal(sha(path.join(candidate, 'assets/fixture.bin')), payloadSha);
const evidence = path.join(scope, 'evidence'); cpSync(path.join(temporary, 'endpoint-evidence'), evidence, { recursive: true });
const readbackFile = path.join(evidence, 'ait-release.endpoint-readback.json'), readback = read(readbackFile);
readback.release = { ...readback.release, version: '1.2.0', python_version: '1.2.0', channel: 'stable', tag: 'v1.2.0', source_commit: commit, endpoint_config_sha256: sha(endpointFile) };
readback.endpoints.winget = 'community_manifest_assets_published_submission_required';
readback.endpoints.oci.immutable_tag = '1.2.0'; readback.endpoints.oci.moving_tag = 'latest';
readback.prepublication.clean_host_rows = 24; json(readbackFile, readback);
const published = path.join(scope, 'published.json');
run(operator, ['status', '--config', endpointFile, '--run-record', path.join(temporary, 'endpoint-run.json'),
  '--artifact-record', path.join(temporary, 'endpoint-artifact.json'), '--evidence-root', evidence, '--output', published]);
assert.equal(read(published).prepublication.clean_host_rows, 24);

// Mixed-version BOM (family=1.2.2, ait-server/ait-runner=1.2.1) config validation
const bomConfig = read(endpointFile);
bomConfig.release = { ...bomConfig.release, version: '1.2.2', python_version: '1.2.2', channel: 'stable', tag: 'v1.2.2' };
bomConfig.pre_tag_qualification.clean_host_rows = 32;
bomConfig.endpoints.oci.immutable_tag = '1.2.2';
bomConfig.component_versions = { 'ait-core': '1.2.2', 'ait-node': '1.2.2', 'ait-python': '1.2.2', 'ait-server': '1.2.1', 'ait-runner': '1.2.1' };
bomConfig.prior_component_versions = { 'ait-core': '1.2.1', 'ait-node': '1.2.1', 'ait-python': '1.2.1', 'ait-server': '1.2.1', 'ait-runner': '1.2.1' };
const bomConfigFile = path.join(scope, 'bom-endpoints.json'); json(bomConfigFile, bomConfig);
run(operator, ['validate-config', '--config', bomConfigFile]);
bomConfig.component_versions = { 'ait-core': '1.2.2' }; json(bomConfigFile, bomConfig);
run(operator, ['validate-config', '--config', bomConfigFile], 1);
// Both consumers enforce the same stable and RC coordinator cutover.
const stableEndpoint = read(endpointFile);
const rcEndpoint = read(path.join(temporary, 'endpoint-config.json'));
const rcAuthority = read(path.join(temporary, 'pre-tag-candidate/ait-release.endpoints.authority.json'));
for (const [version, priorVersion, legacyAccepted] of [
  ['1.2.1', '1.2.0', true],
  ['1.2.2', '1.2.1', false],
  ['1.2.2-rc.2', '1.2.2-rc.1', false],
  ['1.2.3', '1.2.2', false],
  ['1.2.3-rc.2', '1.2.3-rc.1', false],
]) {
  const rc = version.includes('-rc.');
  for (const [command, template] of [
    ['validate-candidate-config', rc ? rcAuthority : authority],
    ['validate-config', rc ? rcEndpoint : stableEndpoint],
  ]) {
    const config = structuredClone(template);
    Object.assign(config.release, { version, tag: `v${version}`, python_version: version.replace('-rc.', 'rc') });
    config.endpoints.oci.immutable_tag = version;
    if (config.pre_tag_qualification) config.pre_tag_qualification.clean_host_rows = 32;
    if (config.prior_release) config.prior_release = { version: priorVersion, python_version: priorVersion.replace('-rc.', 'rc') };
    const configPath = path.join(scope, `${command}-${version}.json`);
    const args = [command, '--config', configPath];
    json(configPath, config);
    run(operator, args);
    const { coordinator_commit } = config.release;
    delete config.release.coordinator_commit;
    config.release.coordinator_snapshot = coordinator_commit.replace(/^CMT-/, 'SNP-');
    json(configPath, config);
    const rejected = spawnSync(operator, args, { encoding: 'utf8' });
    assert.equal(rejected.status, legacyAccepted ? 0 : 65, rejected.stderr);
    if (!legacyAccepted) assert.match(rejected.stderr, /invalid or conflicting coordinator identity/);
  }
}

SCOPED_OPERATOR_TEST

printf 'release operator contract: pass\n'
