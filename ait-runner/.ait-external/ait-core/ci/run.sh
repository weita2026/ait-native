#!/bin/sh
set -eu

repo_root=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
mode=${1:-patchset}
routine_scope_file=$repo_root/ci/routine_test_exclusions.txt

case "$mode" in
  patchset | repo | all)
    ;;
  *)
    printf '%s\n' "usage: ./ci/run.sh {patchset|repo|all}" >&2
    exit 64
    ;;
esac

if [ ! -r "$routine_scope_file" ]; then
  printf '%s\n' 'CI BLOCKED routine test scope is unavailable' >&2
  exit 1
fi
printf '%s\n' 'CI SCOPE Codex/shared/product; provider diagnostics are excluded, not passed'

ci_failed=0
stage_status=0
failed_stages=
failure_diagnostics=

failure_excerpt() {
  # Only libtest failed-test blocks establish diagnostic ownership. Reset at
  # every suite/file boundary; --show-output also prints passing panic tests.
  excerpt=$(awk '
    FNR == 1 || /^running [0-9]+ tests?$/ || /^test result:/ || /^successes:$/ {
      if (emitting) exit
      failures=block=0
    }
    /^failures:$/ {
      if (emitting) exit
      failures=1; block=0; next
    }
    /^---- .* ----$/ {
      if (emitting) exit
      if (failures) { header=$0; block=1 }
      next
    }
    block && (/panicked at/ || /^Error:/) {
      if (!emitting) print header
      emitting=1
    }
    emitting { print; if (++lines == 24) exit }
  ' "$@" | head -c 768)
  if [ -z "$excerpt" ]; then
    excerpt=$(awk '
      FNR == 1 || /^running [0-9]+ tests?$/ || /^test result:/ {
        if (emitting) exit
        success=0
      }
      /^successes:$/ { if (emitting) exit; success=1; next }
      !success && /^error:|^error\[|^Error:|^Diff in / { emitting=1 }
      emitting { print; if (++lines == 24) exit }
    ' "$@" | head -c 768)
  fi
  if [ -z "$excerpt" ]; then
    excerpt=$(awk '
      FNR == 1 || /^running [0-9]+ tests?$/ || /^test result:/ || /^successes:$/ {
        if (emitting) exit
        failed=0
      }
      /^failures:$/ { failed=1; next }
      failed { emitting=1; print; if (++lines == 24) exit }
    ' "$@" | head -c 768)
  fi
  if [ -z "$excerpt" ]; then
    # Unrecognized process output is context only. Known libtest output with
    # no failed block must not turn a passing panic into a failure excerpt.
    excerpt=$(awk '
      /^running [0-9]+ tests?$/ || /^test result:/ || /^successes:$/ { suite=1 }
      count < 24 { lines[++count]=$0 }
      END { if (!suite) for (i=1; i<=count; i++) print lines[i] }
    ' "$@" | head -c 768)
  fi
  printf '%s' "$excerpt"
}

report_failures() {
  if [ "$ci_failed" -ne 0 ]; then
    # A mode runs at most six failing commands. Reserve 768 bytes for each;
    # the excerpts, headers and fixed stage messages fit the 8192-byte tail.
    printf '\nCI FAILURE SUMMARY\n%s\n' "$failed_stages" >&2
    if [ -n "$failure_diagnostics" ]; then
      printf '%s' "$failure_diagnostics" >&2
    else
      printf '%s\n' 'CI failure output unavailable; original cause unknown' >&2
    fi
    printf '%s\n' 'CI END FAILURE SUMMARY' >&2
  fi
}

collect() {
  stage=$1
  shift
  # Both patchset and exported repo/all use the same exact diagnostic list.
  # Build every target; apply the selection only when a harness actually runs.
  if [ "$#" -ge 2 ] && [ "$1" = cargo ] && [ "$2" = test ]; then
    scope_build_only=0
    scope_has_separator=0
    for scope_arg in "$@"; do
      case "$scope_arg" in
        --no-run) scope_build_only=1 ;;
        --) scope_has_separator=1 ;;
      esac
    done
    if [ "$scope_build_only" -eq 0 ]; then
      if [ "$scope_has_separator" -eq 0 ]; then
        set -- "$@" --
      fi
      while IFS= read -r scope_case || [ -n "$scope_case" ]; do
        case "$scope_case" in '' | \#*) continue ;; esac
        set -- "$@" --skip "$scope_case"
      done < "$routine_scope_file"
    fi
  fi
  printf 'CI RUN %s\n' "$stage"
  stage_stdout=$diagnostic_root/$stage.stdout
  stage_stderr=$diagnostic_root/$stage.stderr
  if ! mkfifo "$stage_stdout.pipe" "$stage_stderr.pipe"; then
    blocked "$stage: diagnostic setup failed"
    stage_status=1
    return
  fi
  # Two readers preserve both live streams. A foreground subshell owns the
  # command's redirections, keeping dash's terminated-child diagnostic off the
  # FIFOs if group cancellation kills their readers before driver traps run.
  # The status remains the command's exit/signal status, not a tee pipeline's.
  tee "$stage_stdout" < "$stage_stdout.pipe" &
  stdout_reader=$!
  tee "$stage_stderr" < "$stage_stderr.pipe" >&2 &
  stderr_reader=$!
  if ("$@" > "$stage_stdout.pipe" 2> "$stage_stderr.pipe"); then
    stage_status=0
  else
    stage_status=$?
  fi
  if ! wait "$stdout_reader"; then
    blocked "$stage: stdout diagnostic capture failed"
  fi
  if ! wait "$stderr_reader"; then
    blocked "$stage: stderr diagnostic capture failed"
  fi
  if [ "$stage_status" -eq 0 ]; then
    printf 'CI PASS %s\n' "$stage"
  else
    ci_failed=1
    failed_stages="${failed_stages}CI FAIL $stage (exit $stage_status)
"
    stage_diagnostic=$(failure_excerpt "$stage_stdout" "$stage_stderr")
    failure_diagnostics="${failure_diagnostics}CI FAILURE OUTPUT $stage (at most 768 bytes)
${stage_diagnostic:-CI failure output unavailable; original cause unknown}
"
    printf 'CI FAIL %s (exit %s)\n' "$stage" "$stage_status" >&2
    if [ "$stage_status" -gt 128 ]; then
      cancel "$stage_status"
    fi
  fi
}

blocked() {
  ci_failed=1
  failed_stages="${failed_stages}CI BLOCKED $1
"
  printf 'CI BLOCKED %s\n' "$1" >&2
}

cancel() {
  # Cancellation is terminal; only the EXIT trap may clean up after it.
  trap '' 1 2 15
  blocked "remaining Cargo stages: cancelled (exit $1)"
  exit "$1"
}

cleanup_owned_root=0
if [ -n "${AIT_RUNNER_ATTEMPT_ROOT:-}" ]; then
  owned_root=$AIT_RUNNER_ATTEMPT_ROOT
else
  if ! temporary_parent=$(cd "${TMPDIR:-/tmp}" && pwd -P) ||
     ! owned_root=$(mktemp -d "$temporary_parent/ait-core-ci.XXXXXX"); then
    blocked "all Cargo stages: temporary root unavailable"
    exit 1
  fi
  cleanup_owned_root=1
fi

cleanup() {
  trap '' 1 2 15
  cleanup_status=0
  if [ "$cleanup_owned_root" -eq 1 ]; then
    cleanup_owned_root=0
    # Fixture seeds can contain readonly directories in this exclusive mktemp tree.
    # Physical find traversal excludes symlinks and leaves their targets unchanged.
    if find "$owned_root" -type d -exec chmod u+rwx {} +; then
      if rm -rf -- "$owned_root"; then
        :
      else
        cleanup_status=$?
      fi
    else
      cleanup_status=$?
    fi
  fi
  if [ "$cleanup_status" -ne 0 ]; then
    blocked "owned-root cleanup (exit $cleanup_status)"
  fi
  report_failures
  return "$cleanup_status"
}
trap cleanup 0
trap 'cancel 129' 1
trap 'cancel 130' 2
trap 'cancel 143' 15

if mkdir -p \
  "$owned_root/tmp" \
  "$owned_root/cargo-target" \
  "$owned_root/cargo-build"; then
  :
else
  blocked "all Cargo stages: filesystem setup failed"
  exit 1
fi

if ! diagnostic_root=$(mktemp -d "$owned_root/ci-diagnostics.XXXXXX"); then
  blocked "all Cargo stages: diagnostic directory unavailable"
  exit 1
fi

export TMPDIR="$owned_root/tmp"
export CARGO_TARGET_DIR="$owned_root/cargo-target"
export CARGO_BUILD_BUILD_DIR="$owned_root/cargo-build/{workspace-path-hash}"
export CARGO_INCREMENTAL=0
# CI links executable binding tests, even if its caller built an extension.
unset PYO3_BUILD_EXTENSION_MODULE

cd "$repo_root"

collect format cargo fmt --manifest-path rust/Cargo.toml --all -- --check

if ! python_file=$(
  find . -type f -name '*.py' \
    -not -path './.ait/*' \
    -not -path './.git/*' \
    -not -path './target/*' \
    -print -quit
); then
  blocked "all test/clippy stages: zero-Python scan failed"
  exit 1
fi
if [ -n "$python_file" ]; then
  printf 'zero-Python boundary violation: %s\n' "$python_file" >&2
  blocked "all test/clippy stages: zero-Python boundary violation"
  exit 1
fi

run_patchset_tests() {
  collect patchset-build cargo test \
    --manifest-path rust/Cargo.toml \
    --profile ait-ci \
    --locked \
    --all-features \
    -p ait-core \
    -p ait-cli \
    -p ait-benchmark \
    -p ait-napi \
    -p ait-py \
    --lib \
    --test server_source_ownership \
    --test patchset_ci_runner \
    --test workflow_recovery_cli \
    --test snapshot_task_binding_cli \
    --test workflow_friction_cli \
    --test plan_cli \
    --test workflow_package_frozen_candidate_cli \
    --test workflow_package_accepted_retry_cli \
    --test team_session_cli \
    --no-run
  if [ "$stage_status" -eq 0 ]; then
    collect patchset-libraries cargo test \
      --manifest-path rust/Cargo.toml \
      --profile ait-ci \
      --locked \
      --all-features \
      -p ait-core \
      -p ait-cli \
      -p ait-benchmark \
      -p ait-napi \
      -p ait-py \
      --lib \
      --no-fail-fast -- --show-output

    collect patchset-integrations cargo test \
      --manifest-path rust/Cargo.toml \
      --profile ait-ci \
      --locked \
      --all-features \
      -p ait-core \
      -p ait-cli \
      --test server_source_ownership \
      --test patchset_ci_runner \
      --test workflow_recovery_cli \
      --test snapshot_task_binding_cli \
      --test workflow_friction_cli \
      --test plan_cli \
      --test workflow_package_frozen_candidate_cli \
      --test workflow_package_accepted_retry_cli \
      --no-fail-fast

    collect team-create cargo test \
      --manifest-path rust/Cargo.toml \
      --profile ait-ci \
      --locked \
      --all-features \
      -p ait-cli \
      --test team_session_cli \
      concurrent_creation_then_retry_does_not_create_duplicate -- --exact
    collect team-recovery cargo test \
      --manifest-path rust/Cargo.toml \
      --profile ait-ci \
      --locked \
      --all-features \
      -p ait-cli \
      --test team_session_cli \
      concurrent_missing_recovery_then_retry_does_not_create_duplicate -- --exact
  else
    blocked "patchset-libraries, patchset-integrations, team-create, team-recovery: patchset-build failed"
  fi

  # Markdown is Plan lineage and is intentionally absent from remote Snapshot
  # materialization. Canonical source still carries the sole protected authority.
  if [ -f "$repo_root/docs/binary_db_v0.md" ]; then
    collect schema-build cargo test \
      --manifest-path rust/Cargo.toml \
      --profile ait-ci \
      --locked \
      -p ait-core \
      --test binary_db_schema_authority \
      --no-run
    if [ "$stage_status" -eq 0 ]; then
      collect schema-tests cargo test \
        --manifest-path rust/Cargo.toml \
        --profile ait-ci \
        --locked \
        -p ait-core \
        --test binary_db_schema_authority
    else
      blocked "schema-tests: schema-build failed"
    fi
  else
    printf '%s\n' "skipping binary_db_schema_authority: lineage-only Markdown is unavailable in this Snapshot"
  fi
}

run_repo_tests() {
  collect repo-build cargo test \
    --manifest-path rust/Cargo.toml \
    --profile ait-ci \
    --workspace \
    --all-targets \
    --all-features \
    --locked \
    --no-run
  if [ "$stage_status" -eq 0 ]; then
    collect repo-tests cargo test \
      --manifest-path rust/Cargo.toml \
      --profile ait-ci \
      --workspace \
      --all-targets \
      --all-features \
      --locked \
      --no-fail-fast
  else
    blocked "repo-tests: repo-build failed"
  fi
}

run_clippy() {
  collect clippy cargo clippy \
    --manifest-path rust/Cargo.toml \
    --workspace \
    --all-targets \
    --all-features \
    --locked \
    -- \
    -D warnings
}

case "$mode" in
  patchset)
    run_patchset_tests
    ;;
  repo)
    run_repo_tests
    ;;
  all)
    run_repo_tests
    run_clippy
    ;;
esac

exit "$ci_failed"
