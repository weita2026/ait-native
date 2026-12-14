#!/usr/bin/env bash

# The caller verifies the downloaded dossier digest. A reviewed assembly tool
# adds its bound proof and, for the SDK fixture successor, the exact matrix.
verify_family_dossier_inventory() {
  local dossier=$1 scratch=$2 authority=$3 controls=$4
  local expected=${scratch}/expected-top actual=${scratch}/actual-top
  local recovery=${dossier}/ait-release.assembly-recovery.json
  local sdk_fixture_assembly
  local paths=(
    ait-monorepo-source.json
    ait-native-source-tree.tar.gz
    ait-public-git-source.evidence.json
    ait-release.build.json
    ait-release.candidate.json
    ait-release.check.json
    ait-release.pre-tag-admission.json
    ait-release.promotion.json
    frozen
    packages
  )
  sdk_fixture_assembly=$(node "${controls}/ci/release_sdk_fixture_assembly.mjs" selected "${dossier}/ait-monorepo-source.json") || return 65
  if [[ ${sdk_fixture_assembly} == true ]]; then
    paths+=(ait-release.assembly-recovery.json ait-release.receipt-matrix.json)
    node "${controls}/ci/release_sdk_fixture_assembly.mjs" verify "${authority}" "${dossier}" || return 65
  elif [[ -n ${authority} ]] && jq -e 'has("assembly_recovery")' "${authority}" >/dev/null; then
    paths+=(ait-release.assembly-recovery.json)
    node "${controls}/ci/release_d_assembly.mjs" verify-dossier-record "${authority}" "${recovery}" || return 65
  fi
  printf '%s\n' "${paths[@]}" | LC_ALL=C sort >"${expected}"
  find "${dossier}" -mindepth 1 -maxdepth 1 -exec basename {} \; |
    LC_ALL=C sort >"${actual}"
  if ! diff -u "${expected}" "${actual}" >&2; then
    printf 'family dossier top-level inventory is not exact\n' >&2
    return 65
  fi
}
