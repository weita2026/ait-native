[CmdletBinding()]
param(
    [ValidateSet("patchset", "repo", "all")]
    [string]$Mode = "patchset"
)

Set-StrictMode -Version Latest
$ErrorActionPreference = "Stop"

$script:ciFailed = $false
$script:stageExitCode = 0
$script:routineExclusions = @()

function Write-Blocked {
    param([string]$Stage)
    $script:ciFailed = $true
    Write-Output "CI BLOCKED $Stage"
}

function Invoke-Collect {
    param(
        [string]$Stage,
        [string]$Program,
        [string[]]$Arguments
    )

    # Native nonzero exits are collected even when the caller enables this setting.
    $PSNativeCommandUseErrorActionPreference = $false
    if ($Program -eq "cargo" -and $Arguments.Count -gt 0 -and
        $Arguments[0] -eq "test" -and $Arguments -notcontains "--no-run") {
        if ($Arguments -notcontains "--") {
            $Arguments += "--"
        }
        foreach ($case in $script:routineExclusions) {
            $Arguments += @("--skip", $case)
        }
    }
    Write-Output "CI RUN $Stage"
    try {
        & $Program @Arguments
        $script:stageExitCode = $LASTEXITCODE
    } catch {
        Write-Output $_
        $script:stageExitCode = 1
    }
    if ($script:stageExitCode -eq 0) {
        Write-Output "CI PASS $Stage"
    } else {
        $script:ciFailed = $true
        Write-Output "CI FAIL $Stage (exit $script:stageExitCode)"
    }
}

$repoRoot = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot "..")).Path
$cleanupOwnedRoot = $false
$ownedRoot = $null
try {
    $scopeFile = Join-Path $repoRoot "ci/routine_test_exclusions.txt"
    $script:routineExclusions = @(Get-Content -LiteralPath $scopeFile |
        Where-Object { $_ -ne "" -and -not $_.StartsWith("#") })
    Write-Output "CI SCOPE Codex/shared/product; provider diagnostics are excluded, not passed"
    if ([string]::IsNullOrWhiteSpace($env:AIT_RUNNER_ATTEMPT_ROOT)) {
        $ownedRoot = Join-Path ([IO.Path]::GetTempPath()) ("ait-core-ci-" + [guid]::NewGuid().ToString("N"))
        New-Item -ItemType Directory -Path $ownedRoot | Out-Null
        $cleanupOwnedRoot = $true
    } else {
        $ownedRoot = $env:AIT_RUNNER_ATTEMPT_ROOT
    }

    $tmpRoot = Join-Path $ownedRoot "tmp"
    $cargoTargetRoot = Join-Path $ownedRoot "cargo-target"
    $cargoBuildRoot = Join-Path $ownedRoot "cargo-build"
    foreach ($path in @($tmpRoot, $cargoTargetRoot, $cargoBuildRoot)) {
        New-Item -ItemType Directory -Force -Path $path | Out-Null
    }

    $env:TMPDIR = $tmpRoot
    $env:TMP = $tmpRoot
    $env:TEMP = $tmpRoot
    $env:CARGO_TARGET_DIR = $cargoTargetRoot
    $env:CARGO_BUILD_BUILD_DIR = Join-Path $cargoBuildRoot "{workspace-path-hash}"
    $env:CARGO_INCREMENTAL = "0"
    # CI links executable binding tests, even if its caller built an extension.
    Remove-Item Env:\PYO3_BUILD_EXTENSION_MODULE -ErrorAction SilentlyContinue

    Set-Location -LiteralPath $repoRoot
    Invoke-Collect "format" "cargo" @("fmt", "--manifest-path", "rust/Cargo.toml", "--all", "--", "--check")

    function Invoke-PatchsetTests {
        Invoke-Collect "patchset-build" "cargo" @(
            "test", "--manifest-path", "rust/Cargo.toml", "--profile", "ait-ci",
            "--locked", "--all-features",
            "-p", "ait-core", "-p", "ait-cli",
            "-p", "ait-benchmark", "-p", "ait-napi",
            "-p", "ait-py",
            "--lib",
            "--test", "server_source_ownership",
            "--test", "binary_db_schema_authority",
            "--test", "patchset_ci_runner", "--test", "workflow_recovery_cli",
            "--test", "commit_task_binding_cli", "--test", "workflow_friction_cli",
            "--test", "plan_cli", "--test", "workflow_package_frozen_candidate_cli",
            "--test", "workflow_package_accepted_retry_cli", "--test", "team_session_cli", "--no-run"
        )
        if ($script:stageExitCode -eq 0) {
            Invoke-Collect "patchset-libraries" "cargo" @(
                "test", "--manifest-path", "rust/Cargo.toml", "--profile", "ait-ci",
                "--locked", "--all-features",
                "-p", "ait-core", "-p", "ait-cli",
                "-p", "ait-benchmark", "-p", "ait-napi",
                "-p", "ait-py", "--lib", "--no-fail-fast"
            )
            # Keep the dependency feature set aligned with the five-package build.
            Invoke-Collect "patchset-integrations" "cargo" @(
                "test", "--manifest-path", "rust/Cargo.toml", "--profile", "ait-ci",
                "--locked", "--all-features",
                "-p", "ait-core", "-p", "ait-cli",
                "-p", "ait-benchmark", "-p", "ait-napi", "-p", "ait-py",
                "--test", "server_source_ownership",
                "--test", "binary_db_schema_authority",
                "--test", "patchset_ci_runner", "--test", "workflow_recovery_cli",
                "--test", "commit_task_binding_cli", "--test", "workflow_friction_cli",
                "--test", "plan_cli", "--test", "workflow_package_frozen_candidate_cli",
                "--test", "workflow_package_accepted_retry_cli", "--no-fail-fast"
            )
            Invoke-Collect "team-create" "cargo" @(
                "test", "--manifest-path", "rust/Cargo.toml", "--profile", "ait-ci",
                "--locked", "--all-features",
                "-p", "ait-core", "-p", "ait-cli",
                "-p", "ait-benchmark", "-p", "ait-napi", "-p", "ait-py",
                "--test", "team_session_cli",
                "concurrent_creation_then_retry_does_not_create_duplicate", "--", "--exact"
            )
            Invoke-Collect "team-recovery" "cargo" @(
                "test", "--manifest-path", "rust/Cargo.toml", "--profile", "ait-ci",
                "--locked", "--all-features",
                "-p", "ait-core", "-p", "ait-cli",
                "-p", "ait-benchmark", "-p", "ait-napi", "-p", "ait-py",
                "--test", "team_session_cli",
                "concurrent_missing_recovery_then_retry_does_not_create_duplicate", "--", "--exact"
            )
        } else {
            Write-Blocked "patchset-libraries, patchset-integrations, team-create, team-recovery: patchset-build failed"
        }
    }

    function Invoke-RepoTests {
        Invoke-Collect "repo-build" "cargo" @(
            "test", "--manifest-path", "rust/Cargo.toml", "--profile", "ait-ci",
            "--workspace", "--all-targets", "--all-features", "--locked", "--no-run"
        )
        if ($script:stageExitCode -eq 0) {
            Invoke-Collect "repo-tests" "cargo" @(
                "test", "--manifest-path", "rust/Cargo.toml", "--profile", "ait-ci",
                "--workspace", "--all-targets", "--all-features", "--locked", "--no-fail-fast"
            )
        } else {
            Write-Blocked "repo-tests: repo-build failed"
        }
    }

    function Invoke-Clippy {
        Invoke-Collect "clippy" "cargo" @(
            "clippy", "--manifest-path", "rust/Cargo.toml",
            "--workspace", "--all-targets", "--all-features", "--locked",
            "--", "-D", "warnings"
        )
    }

    switch ($Mode) {
        "patchset" { Invoke-PatchsetTests }
        "repo" { Invoke-RepoTests }
        "all" {
            Invoke-RepoTests
            Invoke-Clippy
        }
    }
} catch {
    Write-Output $_
    Write-Blocked "remaining Cargo stages: driver setup or execution failed"
} finally {
    if ($cleanupOwnedRoot -and (Test-Path -LiteralPath $ownedRoot)) {
        try {
            Remove-Item -LiteralPath $ownedRoot -Recurse -Force
        } catch {
            Write-Output $_
            $script:ciFailed = $true
        }
    }
}

if ($script:ciFailed) { exit 1 }
exit 0
