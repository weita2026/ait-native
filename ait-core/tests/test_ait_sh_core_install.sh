#!/usr/bin/env bash

set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
TARGET_DIR="$(bash -c 'source "$1"; cargo_target_dir' _ "${ROOT_DIR}/ait.sh")"
BUILD_DIR="$(bash -c 'source "$1"; cargo_build_dir' _ "${ROOT_DIR}/ait.sh")"
PROFILE="${AIT_CORE_BUILD_PROFILE:-release}"
ARTIFACT_DIR="${TARGET_DIR}/${PROFILE}"
TEMP_ROOT="$(mktemp -d)"
trap 'rm -rf -- "${TEMP_ROOT}"' EXIT

artifact_path() {
  local name="$1"
  if [[ -f "${ARTIFACT_DIR}/${name}" ]]; then
    printf '%s\n' "${ARTIFACT_DIR}/${name}"
  else
    printf '%s\n' "${ARTIFACT_DIR}/${name}.exe"
  fi
}

"${ROOT_DIR}/ait.sh" core install --bin-dir "${TEMP_ROOT}/bin" --skip-build

cmp "$(artifact_path ait-cli)" "${TEMP_ROOT}/bin/ait"
cmp "$(artifact_path aitk)" "${TEMP_ROOT}/bin/aitk"
cmp "${BUILD_DIR}/${PROFILE}/ait-cli-metadata.json" "${TEMP_ROOT}/bin/ait-cli-metadata.json"
test -x "${TEMP_ROOT}/bin/ait"
for name in ait-agent ait-agent-worker; do
  test ! -e "${TEMP_ROOT}/bin/${name}"
  test ! -e "${TEMP_ROOT}/bin/${name}.exe"
done
test -x "${TEMP_ROOT}/bin/aitk"
SEMVER_PATTERN='[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.-]+)?'
version_output="$("${TEMP_ROOT}/bin/ait" --version)"
test "$(printf '%s\n' "${version_output}" | wc -l | tr -d ' ')" = 1
printf '%s\n' "${version_output}" | grep -F '"contract":"ait-cli-result/v2"' >/dev/null
printf '%s\n' "${version_output}" | grep -F '"command":"version"' >/dev/null
printf '%s\n' "${version_output}" | grep -Eq "\"program\":\"ait\",\"version\":\"${SEMVER_PATTERN}\""
printf '%s\n' "${version_output}" | grep -F '"outcome":"ok"' >/dev/null
"${TEMP_ROOT}/bin/aitk" --version | grep -Eq "^aitk ${SEMVER_PATTERN}$"

WRONG_BUILD_DIR="${TEMP_ROOT}/wrong-build"
mkdir -p "${WRONG_BUILD_DIR}/${PROFILE}"
source_metadata="${BUILD_DIR}/${PROFILE}/ait-cli-metadata.json"
wrong_metadata="${WRONG_BUILD_DIR}/${PROFILE}/ait-cli-metadata.json"
sed 's|"ait-cli-result/v2"|"ait-cli-result/v9"|g' "${source_metadata}" > "${wrong_metadata}"
test "$(wc -c < "${source_metadata}")" = "$(wc -c < "${wrong_metadata}")"
if cmp -s "${source_metadata}" "${wrong_metadata}"; then
  printf 'The mismatched sidecar fixture must differ from the embedded metadata.\n' >&2
  exit 1
fi
mkdir "${TEMP_ROOT}/unchanged-bin"
printf 'previous executable\n' > "${TEMP_ROOT}/unchanged-bin/ait"
printf 'previous metadata\n' > "${TEMP_ROOT}/unchanged-bin/ait-cli-metadata.json"
if CARGO_TARGET_DIR="${TARGET_DIR}" CARGO_BUILD_BUILD_DIR="${WRONG_BUILD_DIR}" \
  "${ROOT_DIR}/ait.sh" core install --skip-build --bin-dir "${TEMP_ROOT}/unchanged-bin" \
  >"${TEMP_ROOT}/rejected.stdout" 2>"${TEMP_ROOT}/rejected.stderr"; then
  printf 'Mismatched metadata must fail before any installed file changes.\n' >&2
  exit 1
fi
grep -F 'CLI metadata is missing or differs from the selected executable' "${TEMP_ROOT}/rejected.stderr" >/dev/null
cmp <(printf 'previous executable\n') "${TEMP_ROOT}/unchanged-bin/ait"
cmp <(printf 'previous metadata\n') "${TEMP_ROOT}/unchanged-bin/ait-cli-metadata.json"
test ! -e "${TEMP_ROOT}/unchanged-bin/ait-agent"

framed_metadata() {
  printf 'AIT_CLI_METADATA_V1_BEGIN\0'
  cat -- "$1"
  printf '\0AIT_CLI_METADATA_V1_END'
}

FRAME_TARGET="${TEMP_ROOT}/frame-target"
mkdir -p "${FRAME_TARGET}/${PROFILE}"
for name in aitk; do
  artifact="$(artifact_path "${name}")"
  cp -- "${artifact}" "${FRAME_TARGET}/${PROFILE}/${artifact##*/}"
done
cli_artifact="$(artifact_path ait-cli)"
frame_binary="${FRAME_TARGET}/${PROFILE}/${cli_artifact##*/}"
cp -- "${cli_artifact}" "${frame_binary}"

# The selected historical artifacts provide byte evidence for earlier core
# installer copies. A matching name or self-reported version is insufficient.
for name in ait-agent ait-agent-worker; do
  for suffix in '' .exe; do
    printf 'owned retired command fixture %s%s\n' "$name" "$suffix" > "${FRAME_TARGET}/${PROFILE}/${name}${suffix}"
  done
done
mkdir "${TEMP_ROOT}/owned-bin"
cp "${FRAME_TARGET}/${PROFILE}/ait-agent" "${TEMP_ROOT}/owned-bin/ait-agent"
if CARGO_TARGET_DIR="${FRAME_TARGET}" CARGO_BUILD_BUILD_DIR="${WRONG_BUILD_DIR}" \
  "${ROOT_DIR}/ait.sh" core install --skip-build --bin-dir "${TEMP_ROOT}/owned-bin" \
  >"${TEMP_ROOT}/owned-rejected.stdout" 2>"${TEMP_ROOT}/owned-rejected.stderr"; then
  printf 'Mismatched metadata must preserve owned retired commands.\n' >&2
  exit 1
fi
cmp "${FRAME_TARGET}/${PROFILE}/ait-agent" "${TEMP_ROOT}/owned-bin/ait-agent"
for name in ait-agent ait-agent-worker; do
  for suffix in '' .exe; do
    cp "${FRAME_TARGET}/${PROFILE}/${name}${suffix}" "${TEMP_ROOT}/owned-bin/${name}${suffix}"
  done
done
CARGO_TARGET_DIR="${FRAME_TARGET}" CARGO_BUILD_BUILD_DIR="${BUILD_DIR}" \
  "${ROOT_DIR}/ait.sh" core install --skip-build --bin-dir "${TEMP_ROOT}/owned-bin"
for name in ait-agent ait-agent-worker; do
  for suffix in '' .exe; do
    test ! -e "${TEMP_ROOT}/owned-bin/${name}${suffix}"
  done
done

mkdir "${TEMP_ROOT}/unowned-bin"
for name in ait-agent ait-agent-worker; do
  for suffix in '' .exe; do
    printf 'unowned command sentinel\n' > "${TEMP_ROOT}/unowned-bin/${name}${suffix}"
  done
done
CARGO_TARGET_DIR="${FRAME_TARGET}" CARGO_BUILD_BUILD_DIR="${BUILD_DIR}" \
  "${ROOT_DIR}/ait.sh" core install --skip-build --bin-dir "${TEMP_ROOT}/unowned-bin"
for name in ait-agent ait-agent-worker; do
  for suffix in '' .exe; do
    cmp <(printf 'unowned command sentinel\n') "${TEMP_ROOT}/unowned-bin/${name}${suffix}"
  done
done

mkdir "${TEMP_ROOT}/symlink-bin"
ln -s "${FRAME_TARGET}/${PROFILE}/ait-agent" "${TEMP_ROOT}/symlink-bin/ait-agent"
CARGO_TARGET_DIR="${FRAME_TARGET}" CARGO_BUILD_BUILD_DIR="${BUILD_DIR}" \
  "${ROOT_DIR}/ait.sh" core install --skip-build --bin-dir "${TEMP_ROOT}/symlink-bin"
test -L "${TEMP_ROOT}/symlink-bin/ait-agent"

# Exercise .exe suffix selection without needing retired artifacts at all.
EXE_TARGET="${TEMP_ROOT}/exe-target"
mkdir -p "${EXE_TARGET}/${PROFILE}"
cp "${cli_artifact}" "${EXE_TARGET}/${PROFILE}/ait-cli.exe"
cp "$(artifact_path aitk)" "${EXE_TARGET}/${PROFILE}/aitk.exe"
mkdir "${TEMP_ROOT}/no-proof-bin"
cp "${FRAME_TARGET}/${PROFILE}/ait-agent" "${TEMP_ROOT}/no-proof-bin/ait-agent"
CARGO_TARGET_DIR="${EXE_TARGET}" CARGO_BUILD_BUILD_DIR="${BUILD_DIR}" \
  "${ROOT_DIR}/ait.sh" core install --skip-build --bin-dir "${TEMP_ROOT}/no-proof-bin"
cmp "${cli_artifact}" "${TEMP_ROOT}/no-proof-bin/ait.exe"
cmp "$(artifact_path aitk)" "${TEMP_ROOT}/no-proof-bin/aitk.exe"
cmp "${FRAME_TARGET}/${PROFILE}/ait-agent" "${TEMP_ROOT}/no-proof-bin/ait-agent"
test ! -e "${TEMP_ROOT}/no-proof-bin/ait-agent.exe"
test ! -e "${TEMP_ROOT}/no-proof-bin/ait-agent-worker.exe"

conflicting_metadata="${TEMP_ROOT}/conflicting-metadata.json"
cat > "${conflicting_metadata}" <<'JSON'
{
  "schema": "ait.language-cli-inventory/v1",
  "result_contract": "ait-cli-result/v2",
  "source_path": "rust/crates/ait-cli/src/main_app/cli_args.rs",
  "source_sha256": "abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789",
  "commands": [],
  "controls": {"help": {}, "version": {}, "usage": {}}
}
JSON
invalid_metadata="${TEMP_ROOT}/invalid-metadata.json"
printf '{"schema": "ait.language-cli-inventory/v1", invalid}\n' > "${invalid_metadata}"
invalid_inventory="${TEMP_ROOT}/invalid-inventory.json"
sed 's/"commands": \[\]/"commands": {}/' "${conflicting_metadata}" > "${invalid_inventory}"
{
  printf 'AIT_CLI_METADATA_V1_BEGIN is a bare marker.'
  framed_metadata "${invalid_metadata}"
  framed_metadata "${invalid_inventory}"
  printf 'AIT_CLI_METADATA_V1_BEGIN\0{"truncated":'
  framed_metadata "${source_metadata}"
  printf 'AIT_CLI_METADATA_V1_BEGIN\0{"truncated":'
} >> "${frame_binary}"
CARGO_TARGET_DIR="${FRAME_TARGET}" CARGO_BUILD_BUILD_DIR="${BUILD_DIR}" \
  "${ROOT_DIR}/ait.sh" core install --skip-build --bin-dir "${TEMP_ROOT}/duplicate-bin"
cmp "${frame_binary}" "${TEMP_ROOT}/duplicate-bin/ait"
cmp "${source_metadata}" "${TEMP_ROOT}/duplicate-bin/ait-cli-metadata.json"

framed_metadata "${conflicting_metadata}" >> "${frame_binary}"
if CARGO_TARGET_DIR="${FRAME_TARGET}" CARGO_BUILD_BUILD_DIR="${BUILD_DIR}" \
  "${ROOT_DIR}/ait.sh" core install --skip-build --bin-dir "${TEMP_ROOT}/unchanged-bin" \
  >"${TEMP_ROOT}/conflict.stdout" 2>"${TEMP_ROOT}/conflict.stderr"; then
  printf 'Conflicting valid frames must fail before any installed file changes.\n' >&2
  exit 1
fi
grep -F 'The selected executable contains conflicting CLI metadata assets.' "${TEMP_ROOT}/conflict.stderr"
cmp <(printf 'previous executable\n') "${TEMP_ROOT}/unchanged-bin/ait"
cmp <(printf 'previous metadata\n') "${TEMP_ROOT}/unchanged-bin/ait-cli-metadata.json"
test ! -e "${TEMP_ROOT}/unchanged-bin/ait-agent"

if "${ROOT_DIR}/ait.sh" core install --unknown-option >/dev/null 2>&1; then
  printf 'Unknown install options must fail closed.\n' >&2
  exit 1
fi
