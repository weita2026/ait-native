#!/usr/bin/env bash
set -euo pipefail

unset AIT_SHARED_CARGO_TARGET_DIR AIT_SHARED_CARGO_BUILD_DIR CARGO_TARGET_DIR CARGO_BUILD_BUILD_DIR
unset AIT_CARGO_BUILD_MAX_BYTES
repo_root="$(cd "$(dirname "$0")/.." && pwd -P)"
temporary_root="$(mktemp -d)"
temporary_root="$(cd "$temporary_root" && pwd -P)"
trap 'rm -rf -- "$temporary_root"' EXIT HUP INT TERM
source "$repo_root/ait.sh"
ROOT_DIR="$temporary_root/repo"
ram="$temporary_root/ram"
mkdir -p "$ROOT_DIR/.ait" "$ram" "$ROOT_DIR/.cargo"
printf '{"repo_name":"fixture","task_worktree":{"memory_root":{"root":"%s"}}}\n' "$ram" >"$ROOT_DIR/.ait/config.json"
printf '%s\n' "$CANONICAL_CARGO_SOURCE_POLICY_HEADER" '[build]' \
  'target-dir = ".ait/cargo-target"' 'build-dir = ".ait/cargo-build/canonical"' >"$ROOT_DIR/.cargo/config.toml"
primary="$ram/ait-runtime/cargo-build/fixture"
fallback="$ROOT_DIR/.ait/cargo-build-ssd"
test_capacity=8589934592
cargo_available_bytes() {
  [[ "$test_capacity" != unknown ]] || return 1
  printf '%s\n' "$test_capacity"
}

(
  AIT_CARGO_BUILD_MAX_BYTES=0
  test "$(cargo_ram_headroom)" = 4294967296
  test_capacity=1
  test "$(cargo_build_dir)" = "$fallback/canonical"
  test ! -e "$primary"
  test ! -L "$ROOT_DIR/.ait/cargo-build"
  test_capacity=unknown
  test "$(cargo_build_dir)" = "$fallback/canonical"
  test_capacity=8589934592
  AIT_CARGO_BUILD_MAX_BYTES=9663676416
  test "$(cargo_build_dir)" = "$fallback/canonical"
)
(
  test "$(cargo_build_dir)" = "$fallback/canonical"
  test ! -e "$primary"
  # Native bootstrap owns initial RAM link creation.
  mkdir -p "$primary"
  ln -s "$primary" "$ROOT_DIR/.ait/cargo-build"
  test "$(cargo_build_dir)" = "$primary/canonical"
  printf keep >"$primary/other-build"
  test "$(readlink "$ROOT_DIR/.ait/cargo-build")" = "$primary"
  test_capacity=1
  test "$(cargo_build_dir)" = "$fallback/canonical"
  test "$(readlink "$ROOT_DIR/.ait/cargo-build")" = "$primary"
  test "$(cat "$primary/other-build")" = keep
  printf '{"worktree_name":"task-one"}\n' >"$ROOT_DIR/.ait-worktree.json"
  test "$(cargo_build_dir)" = "$fallback/task-workspaces/task-one"
  rm "$ROOT_DIR/.ait-worktree.json"
)
(
  rm "$ROOT_DIR/.ait/cargo-build"
  mkdir -p "$ROOT_DIR/.ait/cargo-build"
  printf keep >"$ROOT_DIR/.ait/cargo-build/keep"
  test_capacity=unknown
  test "$(cargo_build_dir)" = "$ROOT_DIR/.ait/cargo-build/canonical"
  test "$(cat "$ROOT_DIR/.ait/cargo-build/keep")" = keep
  rm -rf "$ROOT_DIR/.ait/cargo-build"
  ln -s "$primary" "$ROOT_DIR/.ait/cargo-build"
)
(
  missing="$temporary_root/missing-ram"
  printf '{"repo_name":"fixture","task_worktree":{"memory_root":{"root":"%s"}}}\n' "$missing" >"$ROOT_DIR/.ait/config.json"
  rm "$ROOT_DIR/.ait/cargo-build"
  ln -s "$missing/ait-runtime/cargo-build/fixture" "$ROOT_DIR/.ait/cargo-build"
  test "$(cargo_build_dir)" = "$fallback/canonical"
  test ! -e "$missing"
  rm "$ROOT_DIR/.ait/cargo-build"
)
# Escaped JSON keys and paths select the same existing configuration authority.
printf '{"repo_name":"fixture","task_worktree":{"memory_root":{"root":"ignored"}},"task_worktree":{"memory_root":{"r\\u006fot":"%s"}}}\n' "$ram" >"$ROOT_DIR/.ait/config.json"
test "$(cargo_memory_root)" = "$ram"
ln -s "$primary" "$ROOT_DIR/.ait/cargo-build"
(
  cargo_memory_mount_available() { return 1; }
  test_capacity=8589934592
  test "$(cargo_build_dir)" = "$fallback/canonical"
  test "$(readlink "$ROOT_DIR/.ait/cargo-build")" = "$primary"
)
(
  mkdir -p "$temporary_root/previous-volume"
  printf keep >"$temporary_root/previous-volume/keep"
  rm "$ROOT_DIR/.ait/cargo-build"
  ln -s "$temporary_root/previous-volume" "$ROOT_DIR/.ait/cargo-build"
  test_capacity=1
  test "$(cargo_build_dir)" = "$fallback/canonical"
  test "$(cat "$temporary_root/previous-volume/keep")" = keep
  rm "$ROOT_DIR/.ait/cargo-build"
  ln -s "$primary" "$ROOT_DIR/.ait/cargo-build"
)
(
  mkdir -p "$temporary_root/foreign"
  ln -s "$temporary_root/foreign" "$fallback"
  test_capacity=1
  if cargo_build_dir; then exit 65; fi
  test "$(readlink "$fallback")" = "$temporary_root/foreign"
  rm "$fallback"
)
(
  test_capacity=1
  CARGO_BUILD_BUILD_DIR="$temporary_root/explicit-ssd"
  CARGO_TARGET_DIR="$temporary_root/explicit-target"
  test "$(cargo_build_dir)" = "$CARGO_BUILD_BUILD_DIR"
  test "$(cargo_target_dir)" = "$CARGO_TARGET_DIR"
)
(
  mkdir -p "$fallback/task-workspaces" "$temporary_root/foreign"
  ln -s "$temporary_root/foreign" "$fallback/task-workspaces/task-one"
  printf '{"worktree_name":"task-one"}\n' >"$ROOT_DIR/.ait-worktree.json"
  test_capacity=1
  if cargo_build_dir; then exit 65; fi
  test -L "$fallback/task-workspaces/task-one"
  rm "$fallback/task-workspaces/task-one" "$ROOT_DIR/.ait-worktree.json"
)
(
  rm "$ROOT_DIR/.ait/cargo-build"
  printf '{"repo_name":"fixture","task_worktree":{"memory_root":{"root":"%s"}}}\n' "$ROOT_DIR" >"$ROOT_DIR/.ait/config.json"
  test_capacity=1
  if cargo_build_dir; then exit 65; fi
  test ! -L "$ROOT_DIR/.ait/cargo-build"
)
printf '{"repo_name":"fixture","task_worktree":{"memory_root":{"root":"%s"}}}\n' "$ram" >"$ROOT_DIR/.ait/config.json"
ln -s "$primary" "$ROOT_DIR/.ait/cargo-build"

mkdir -p "$temporary_root/bin"
cat >"$temporary_root/bin/cargo" <<'CARGO'
#!/usr/bin/env bash
set -euo pipefail
printf '%s|%s|%s|%s\n' "$CARGO_BUILD_BUILD_DIR" "$CARGO_TARGET_DIR" "$*" "${AIT_CARGO_BUILD_MAX_BYTES:-unset}" >>"$TEST_CARGO_LOG"
cargo_command="$1"
# A successful fixture build leaves intermediates and, like build.rs, the CLI
# metadata sidecar in the build dir.
succeed() {
  if [[ "$cargo_command" == build ]]; then
    mkdir -p "$CARGO_BUILD_BUILD_DIR/release/deps"
    if [[ -n "${TEST_CARGO_METADATA:-}" ]]; then
      cp "$TEST_CARGO_METADATA" "$CARGO_BUILD_BUILD_DIR/release/ait-cli-metadata.json"
    fi
    dd if=/dev/zero of="$CARGO_BUILD_BUILD_DIR/release/deps/bulk.rlib" bs=1024 count="${TEST_CARGO_BULK_KIB:-0}" 2>/dev/null
  fi
  exit 0
}
darwin_space_diagnostic() {
  printf 'cargo:warning=write64() failed, returned -1 expected 919616, errno=28\n' >&2
  printf 'ranlib: failed to write archive libzstd.a\n' >&2
}
darwin_space_failure() {
  darwin_space_diagnostic
  exit 28
}
case "$TEST_CARGO_CASE" in
  unrelated) printf 'ordinary test mentions ENOSPC\n'; printf 'error: expected ENOSPC but got another result\n' >&2; exit 23 ;;
  darwin_unrelated_errno) printf 'error: fixture expected errno=28 from write64()\n' >&2; exit 23 ;;
  darwin_other_errno) printf 'cargo:warning=write64() failed, returned -1 expected 919616, errno=5\n' >&2; exit 23 ;;
  darwin_exit28_only) exit 28 ;;
  darwin_errno280) printf 'cargo:warning=write64() failed, returned -1 expected 919616, errno=280\n' >&2; exit 28 ;;
  other_os_error280) printf 'error: failed to write archive (os error 280)\n' >&2; exit 28 ;;
  darwin_success_warning) darwin_space_diagnostic; exit 0 ;;
  both_space) printf 'error: failed to build archive: No space left on device (os error 28)\n' >&2; exit 28 ;;
  darwin_both_space) darwin_space_failure ;;
  darwin_space_then_success)
    case "$CARGO_BUILD_BUILD_DIR" in
      *cargo-build-ssd*) succeed ;;
      *) darwin_space_failure ;;
    esac ;;
  space_then_success)
    case "$CARGO_BUILD_BUILD_DIR" in
      *cargo-build-ssd*) succeed ;;
      *) printf 'error: failed to build archive: No space left on device (os error 28)\n' >&2; exit 28 ;;
    esac ;;
  *) succeed ;;
esac
CARGO
chmod +x "$temporary_root/bin/cargo"
resolve_cargo() { printf '%s\n' "$temporary_root/bin/cargo"; }
resolve_rust_tool() { :; }
export TEST_CARGO_LOG="$temporary_root/cargo.log"
export TEST_CARGO_CASE

for test_case in space_then_success darwin_space_then_success unrelated darwin_unrelated_errno darwin_other_errno darwin_exit28_only darwin_errno280 other_os_error280 darwin_success_warning both_space darwin_both_space; do
  (
    unset CARGO_TARGET_DIR CARGO_BUILD_BUILD_DIR
    export AIT_CARGO_BUILD_MAX_BYTES=0
    TEST_CARGO_CASE="$test_case"
    : >"$TEST_CARGO_LOG"
    status=0
    run_cargo build --profile release --locked || status=$?
    attempts="$(wc -l <"$TEST_CARGO_LOG" | tr -d ' ')"
    case "$test_case" in
      space_then_success|darwin_space_then_success)
        test "$status" = 0
        test "$attempts" = 2
        sed -n '1p' "$TEST_CARGO_LOG" | grep -F "$primary/canonical|" >/dev/null
        sed -n '2p' "$TEST_CARGO_LOG" | grep -F "$fallback/canonical|" >/dev/null
        ;;
      unrelated|darwin_unrelated_errno|darwin_other_errno) test "$status" = 23; test "$attempts" = 1 ;;
      darwin_exit28_only|darwin_errno280|other_os_error280) test "$status" = 28; test "$attempts" = 1 ;;
      darwin_success_warning) test "$status" = 0; test "$attempts" = 1 ;;
      both_space|darwin_both_space) test "$status" = 28; test "$attempts" = 2 ;;
    esac
    test "$(cut -d '|' -f 2- "$TEST_CARGO_LOG" | sort -u | wc -l | tr -d ' ')" = 1
    test "$(readlink "$ROOT_DIR/.ait/cargo-build")" = "$primary"
    test "$(cat "$primary/other-build")" = keep
  )
done
(
  # Both cache roots share the existing repository budget and lock/age policy.
  lsof() { return 1; }
  AIT_CARGO_BUILD_MAX_BYTES=1048576
  AIT_CARGO_BUILD_GC_INTERVAL_SECONDS=0
  mkdir -p "$primary/task-workspaces/old-ram" "$fallback/task-workspaces/old-ssd" "$fallback/unowned"
  dd if=/dev/zero of="$primary/task-workspaces/old-ram/cache" bs=1024 count=900 2>/dev/null
  dd if=/dev/zero of="$fallback/task-workspaces/old-ssd/cache" bs=1024 count=900 2>/dev/null
  printf keep >"$fallback/unowned/keep"
  auto_reclaim_cargo_build_dir "$primary/canonical"
  total_kib="$(du -sk "$primary" "$fallback" | awk '{sum+=$1} END {print sum}')"
  test "$total_kib" -le 1024
  test "$(cat "$fallback/unowned/keep")" = keep
  mkdir -p "$fallback/task-workspaces/task-retained"
  compact_output="$(compact_cargo_targets --dry-run --include-worktrees)"
  printf '%s\n' "$compact_output" | grep -F "$fallback/task-workspaces/task-retained" >/dev/null
)
(
  TEST_CARGO_CASE=darwin_both_space
  CARGO_BUILD_BUILD_DIR="$temporary_root/explicit-ssd"
  : >"$TEST_CARGO_LOG"
  status=0
  run_cargo test --profile ait-ci || status=$?
  test "$status" = 28
  test "$(wc -l <"$TEST_CARGO_LOG" | tr -d ' ')" = 1
  test "$(cut -d '|' -f 4 "$TEST_CARGO_LOG")" = unset
)
# Install fixtures: an executable embedding framed CLI metadata and its sidecar.
metadata_fixture="$temporary_root/ait-cli-metadata.json"
printf '{"schema":"ait.language-cli-inventory/v1","result_contract":"ait-cli-result/v2","source_path":"rust/crates/ait-cli/src/main_app/cli_args.rs","source_sha256":"%s","commands":[],"controls":{"help":{},"version":{},"usage":{}}}' \
  "$(printf '%064d' 0)" >"$metadata_fixture"
executable_fixture="$temporary_root/ait-cli"
{
  printf 'fixture executable\0AIT_CLI_METADATA_V1_BEGIN\0'
  cat "$metadata_fixture"
  printf '\0AIT_CLI_METADATA_V1_END'
} >"$executable_fixture"
write_native_artifacts() {
  mkdir -p "$1/release"
  cp "$executable_fixture" "$1/release/ait-cli"
  printf aitk >"$1/release/aitk"
  printf sidecar >"$1/release/ait-antigravity-sidecar"
}
(
  # Canonical GC after a build must not remove what install --skip-build reads.
  # The default canonical cap is lowered so a small fixture exceeds it.
  unset AIT_CARGO_BUILD_MAX_BYTES
  DEFAULT_CANONICAL_CARGO_BUILD_MAX_BYTES=1048576
  export TEST_CARGO_CASE=success TEST_CARGO_METADATA="$metadata_fixture" TEST_CARGO_BULK_KIB=2048
  write_native_artifacts "$ROOT_DIR/.ait/cargo-target"
  : >"$TEST_CARGO_LOG"
  build_native_core >"$temporary_root/build.out"
  grep -F "Cargo build-dir exceeds 1048576 bytes; reclaiming idle intermediates: $primary/canonical" \
    "$temporary_root/build.out" >/dev/null
  test ! -e "$primary/canonical/release/ait-cli-metadata.json"
  test ! -e "$primary/canonical/release/deps/bulk.rlib"
  cmp "$metadata_fixture" "$ROOT_DIR/.ait/cargo-target/release/ait-cli-metadata.json"
  install_native_core_commands --skip-build --bin-dir "$temporary_root/installed" >/dev/null
  cmp "$executable_fixture" "$temporary_root/installed/ait"
  cmp "$metadata_fixture" "$temporary_root/installed/ait-cli-metadata.json"
  # A stale staged sidecar falls back to a matching build-dir sidecar.
  printf stale >"$ROOT_DIR/.ait/cargo-target/release/ait-cli-metadata.json"
  mkdir -p "$primary/canonical/release"
  cp "$metadata_fixture" "$primary/canonical/release/ait-cli-metadata.json"
  install_native_core_commands --skip-build --bin-dir "$temporary_root/fallback-installed" >/dev/null
  cmp "$metadata_fixture" "$temporary_root/fallback-installed/ait-cli-metadata.json"
  rm "$primary/canonical/release/ait-cli-metadata.json"
  if install_native_core_commands --skip-build --bin-dir "$temporary_root/rejected" 2>"$temporary_root/rejected.err"; then
    exit 65
  fi
  grep -F 'CLI metadata is missing or differs from the selected executable' "$temporary_root/rejected.err" >/dev/null
  test ! -e "$temporary_root/rejected/ait"
)
(
  # Two repositories share one RAM volume. Free space follows actual usage.
  unset AIT_CARGO_BUILD_MAX_BYTES
  export TEST_CARGO_CASE=success TEST_CARGO_BULK_KIB=0
  shared_ram="$temporary_root/shared-ram"
  mib=1048576
  headroom="$(cargo_ram_headroom)"
  test "$headroom" = 4294967296
  shared_capacity=$((headroom + 7 * mib / 2))
  cargo_volume_bytes() { printf '%s\n' "$shared_capacity"; }
  cargo_available_bytes() {
    printf '%s\n' $((shared_capacity - $(du -sk "$shared_ram" | awk '{print $1}') * 1024))
  }
  shared_free() { cargo_available_bytes "$shared_ram"; }
  make_repository() {
    mkdir -p "$temporary_root/$1/.ait" "$temporary_root/$1/.cargo" "$shared_ram/ait-runtime/cargo-build/$1"
    printf '{"repo_name":"%s","task_worktree":{"memory_root":{"root":"%s"}}}\n' "$1" "$shared_ram" \
      >"$temporary_root/$1/.ait/config.json"
    cp "$ROOT_DIR/.cargo/config.toml" "$temporary_root/$1/.cargo/config.toml"
    ln -s "$shared_ram/ait-runtime/cargo-build/$1" "$temporary_root/$1/.ait/cargo-build"
  }
  make_leaf() {
    mkdir -p "$shared_ram/ait-runtime/cargo-build/$1"
    dd if=/dev/zero of="$shared_ram/ait-runtime/cargo-build/$1/cache" bs=1024 count="$2" 2>/dev/null
    touch -t "$3" "$shared_ram/ait-runtime/cargo-build/$1/cache"
  }
  leaf_has_cache() { test -e "$shared_ram/ait-runtime/cargo-build/$1/cache"; }
  leaf_is_cleared() { test ! -e "$shared_ram/ait-runtime/cargo-build/$1/cache"; }
  age_leaf() {
    local entry
    for entry in "$shared_ram/ait-runtime/cargo-build/$1"/* "$shared_ram/ait-runtime/cargo-build/$1"/*/*; do
      [[ ! -e "$entry" ]] || touch -t "$2" "$entry"
    done
  }
  build_in() {
    ROOT_DIR="$temporary_root/$1"
    : >"$TEST_CARGO_LOG"
    run_cargo build --profile release >"$temporary_root/shared.out" 2>"$temporary_root/shared.err"
    cut -d '|' -f 1 "$TEST_CARGO_LOG"
  }
  make_repository alpha
  make_repository beta
  shared_ram="$(cd "$shared_ram" && pwd -P)"

  # alpha is admitted after beta's oldest idle leaf yields; alpha's own leaf
  # stays even though it is older.
  make_leaf alpha/canonical 1024 201901010000
  make_leaf beta/task-workspaces/old 2048 202001010000
  make_leaf beta/canonical 1024 202101010000
  test "$(shared_free)" -lt "$headroom"
  test "$(build_in alpha)" = "$shared_ram/ait-runtime/cargo-build/alpha/canonical"
  grep -F "Reclaiming idle shared RAM Cargo leaf: $shared_ram/ait-runtime/cargo-build/beta/task-workspaces/old" \
    "$temporary_root/shared.out" >/dev/null
  leaf_is_cleared beta/task-workspaces/old
  leaf_has_cache beta/canonical
  leaf_has_cache alpha/canonical
  test "$(shared_free)" -ge "$headroom"

  # beta's build reclaims alpha's oldest idle leaf; alpha's just-used one stays.
  make_leaf alpha/task-workspaces/idle 2048 202201010000
  test "$(shared_free)" -lt "$headroom"
  test "$(build_in beta)" = "$shared_ram/ait-runtime/cargo-build/beta/canonical"
  leaf_is_cleared alpha/task-workspaces/idle
  leaf_has_cache alpha/canonical
  leaf_has_cache beta/canonical
  test "$(shared_free)" -ge "$headroom"

  # Active leaves are kept, and nothing is cleared when idle leaves cannot
  # restore the headroom; the build then uses alpha's SSD fallback.
  make_leaf alpha/task-workspaces/idle 2048 202201010000
  shared_capacity=$((headroom + 3 * mib / 2))
  (
    cargo_cache_in_use() { [[ "$1" == */alpha/task-workspaces/idle ]]; }
    test "$(build_in alpha)" = "$temporary_root/alpha/.ait/cargo-build-ssd/canonical"
    grep -F 'idle leaves of all repositories cannot restore 4294967296 bytes' "$temporary_root/shared.err" >/dev/null
  )
  leaf_has_cache alpha/task-workspaces/idle
  leaf_has_cache beta/canonical
  # AIT_CARGO_BUILD_MAX_BYTES=0 still disables all cache GC, even when idle
  # leaves could restore the headroom.
  test "$(AIT_CARGO_BUILD_MAX_BYTES=0 build_in alpha)" = "$temporary_root/alpha/.ait/cargo-build-ssd/canonical"
  leaf_has_cache alpha/task-workspaces/idle
  leaf_has_cache beta/canonical
  # Headroom larger than the whole volume clears nothing.
  if AIT_CARGO_BUILD_MAX_BYTES=$((shared_capacity + mib)) \
    reclaim_shared_cargo_ram "$shared_ram" "$((shared_capacity + mib))" "" 2>"$temporary_root/shared.err"; then
    exit 65
  fi
  grep -F 'cannot fit the shared RAM volume' "$temporary_root/shared.err" >/dev/null
  leaf_has_cache alpha/task-workspaces/idle
  leaf_has_cache beta/canonical

  # After a RAM build grows its own leaf, idle caches of both repositories
  # yield, oldest first, until the headroom is free again; the leaf just
  # built and newer idle leaves stay.
  shared_capacity=$((headroom + 6 * mib))
  age_leaf beta/canonical 201801010000
  printf '{"worktree_name":"task-one"}\n' >"$temporary_root/alpha/.ait-worktree.json"
  test "$(shared_free)" -ge "$headroom"
  test "$(TEST_CARGO_BULK_KIB=4096 build_in alpha)" = "$shared_ram/ait-runtime/cargo-build/alpha/task-workspaces/task-one"
  test -s "$shared_ram/ait-runtime/cargo-build/alpha/task-workspaces/task-one/release/deps/bulk.rlib"
  leaf_is_cleared beta/canonical
  leaf_is_cleared alpha/task-workspaces/idle
  leaf_has_cache alpha/canonical
  test "$(shared_free)" -ge "$headroom"
  rm "$temporary_root/alpha/.ait-worktree.json"
)
# Exercise the actual launcher in a separate process without filling a volume.
cp "$repo_root/ait.sh" "$ROOT_DIR/ait.sh"
cat >"$temporary_root/bin/df" <<'DF'
#!/usr/bin/env bash
printf 'Filesystem 1024-blocks Used Available Capacity Mounted\nfixture 16777216 0 8388608 0%% /\n'
DF
chmod +x "$temporary_root/bin/df"
write_native_artifacts "$ROOT_DIR/.ait/cargo-target"
rm -f "$ROOT_DIR/.ait/cargo-target/release/ait-cli-metadata.json"
: >"$TEST_CARGO_LOG"
TEST_CARGO_CASE=darwin_space_then_success TEST_CARGO_METADATA="$metadata_fixture" CARGO_HOME="$temporary_root" \
  AIT_CARGO_BUILD_MAX_BYTES=0 bash "$ROOT_DIR/ait.sh" core build
test "$(wc -l <"$TEST_CARGO_LOG" | tr -d ' ')" = 2
cmp "$executable_fixture" "$ROOT_DIR/.ait/cargo-target/release/ait-cli"
cmp "$metadata_fixture" "$ROOT_DIR/.ait/cargo-target/release/ait-cli-metadata.json"
test "$(readlink "$ROOT_DIR/.ait/cargo-build")" = "$primary"
CARGO_HOME="$temporary_root" bash "$ROOT_DIR/ait.sh" core install --skip-build --bin-dir "$temporary_root/launcher-bin" >/dev/null
cmp "$metadata_fixture" "$temporary_root/launcher-bin/ait-cli-metadata.json"
# A build whose sidecar does not match its executable fails and keeps the staged one.
printf mismatch >"$temporary_root/mismatch.json"
status=0
TEST_CARGO_CASE=success TEST_CARGO_METADATA="$temporary_root/mismatch.json" CARGO_HOME="$temporary_root" \
  AIT_CARGO_BUILD_MAX_BYTES=0 bash "$ROOT_DIR/ait.sh" core build >/dev/null 2>"$temporary_root/mismatch.err" || status=$?
test "$status" = 2
grep -F 'CLI metadata is missing or differs from the built executable' "$temporary_root/mismatch.err" >/dev/null
cmp "$metadata_fixture" "$ROOT_DIR/.ait/cargo-target/release/ait-cli-metadata.json"
printf 'ait.sh RAM/SSD Cargo fallback: pass\n'
