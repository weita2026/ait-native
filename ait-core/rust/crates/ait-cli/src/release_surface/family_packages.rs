use super::*;
use flate2::read::GzDecoder;
use object::Object as _;
use std::io::{Cursor, Read};
use tar::Archive as TarArchive;
use zip::ZipArchive;

#[cfg(test)]
#[path = "python_wheel_fixture.rs"]
mod python_wheel_fixture;

const FAMILY_PACKAGE_CONTRACT: &str = "ait.release.family.package/v1";
const FAMILY_PACKAGE_CONTENT_CONTRACT: &str = "ait.release.family.package-content/v1";
const PACKAGE_RECEIPT_FILENAME: &str = "ait-release.package.json";
const PACKAGE_CHECKSUM_FILENAME: &str = "SHA256SUMS";
const WINGET_MANIFEST_VERSION: &str = "1.12.0";
const PUBLISHED_LEGACY_NATIVE_BUNDLE_RELEASE_ID: &str = "REL-FAM-FF166951EF44BE33";
const PUBLISHED_LEGACY_NATIVE_BUNDLE_FROZEN_MANIFEST_SHA256: &str =
    "d3b7de529c61c28204559f50aeadc9369a0392a14dc236744047f7bc7ea65e29";
const NPM_TOP_LEVEL_PACKAGE: &str = "@wa120/ait-native";
const NPM_ADDON_PACKAGE_PREFIX: &str = "@wa120/ait-native-";
const NPM_ARCHIVE_PREFIX: &str = "wa120-ait-native";
/// The npm `description` and PyPI `Summary` of families after 1.2.1. It must
/// equal the sentence under `docs/product.md#package-description`; a drift test
/// compares them.
const PRODUCT_DESCRIPTION: &str =
    "AIT is AI-native version control for agent teams: every agent delivery is verifiable and traceable.";
/// Legacy: the frozen npm `description` of published 1.2.1 envelopes, the
/// families through 1.2.1 that carry Core-generated CLI control paths.
const LEGACY_NPM_PRODUCT_DESCRIPTION: &str =
    "AIT is a local-first version control system for teams of coding agents.";
/// Legacy: the frozen PyPI `Summary` of families through 1.2.1 and the npm
/// `description` of their envelopes without CLI control paths.
const LEGACY_PRODUCT_DESCRIPTION: &str =
    "Agent-first, language-neutral workflow for verified repository changes";
const OFFICIAL_WEBSITE: &str = "https://ait-native.dev/";
const OFFICIAL_QUICKSTART: &str = "https://ait-native.dev/local-quickstart/";
const AIT_SERVER_SYSTEMD_UNIT_PATH: &str = "usr/lib/systemd/system/ait-server.service";
const AIT_SERVER_SYSTEMD_UNIT: &str = "[Unit]\nDescription=AIT native server\nDocumentation=https://github.com/weita2026/ait-native\nAfter=network.target\n\n[Service]\nType=simple\nDynamicUser=yes\nStateDirectory=ait-native\nRuntimeDirectory=ait-native\nUMask=0077\nExecStart=/usr/bin/ait-server --data /var/lib/ait-native/server-data --init-if-missing --defer-ci-admission\nRestart=on-failure\nRestartSec=2s\nNoNewPrivileges=yes\nPrivateTmp=yes\nProtectSystem=strict\nProtectHome=yes\nProtectControlGroups=yes\nProtectKernelModules=yes\nProtectKernelTunables=yes\nRestrictAddressFamilies=AF_UNIX AF_INET AF_INET6\nRestrictSUIDSGID=yes\nLockPersonality=yes\nCapabilityBoundingSet=\nAmbientCapabilities=\n\n[Install]\nWantedBy=multi-user.target\n";
const WINGET_SERVER_CONTROLLER_PATH: &str = "ait-server-control.ps1";
const WINGET_SERVER_CONTROLLER: &str = r#"[CmdletBinding()]
param(
    [Parameter(Position = 0)]
    [ValidateSet('init', 'probe', 'start', 'status', 'stop')]
    [string]$Command = 'status',
    [string]$DataRoot = '',
    [string]$Listen = '127.0.0.1:8088'
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

if ([string]::IsNullOrWhiteSpace($env:LOCALAPPDATA)) {
    throw 'LOCALAPPDATA is required for the ait-server user-session controller.'
}
if ([string]::IsNullOrWhiteSpace($DataRoot)) {
    $DataRoot = Join-Path $env:LOCALAPPDATA 'AIT\server-data'
}
if (-not [System.IO.Path]::IsPathRooted($DataRoot)) {
    throw "ait-server data root must be absolute: $DataRoot"
}

$AdjacentServer = Join-Path $PSScriptRoot 'ait-server.exe'
if (Test-Path -LiteralPath $AdjacentServer -PathType Leaf) {
    $Server = (Resolve-Path -LiteralPath $AdjacentServer).Path
} else {
    $ServerCommand = Get-Command 'ait-server.exe' -CommandType Application -ErrorAction Stop
    $Server = $ServerCommand.Source
}

$RuntimeRoot = Join-Path $env:LOCALAPPDATA 'AIT\runtime'
$StatePath = Join-Path $RuntimeRoot 'ait-server-state.json'
$ControllerLockPath = Join-Path $RuntimeRoot 'ait-server-control.lock'
$StdoutPath = Join-Path $RuntimeRoot 'ait-server.stdout.log'
$StderrPath = Join-Path $RuntimeRoot 'ait-server.stderr.log'
$env:AIT_NATIVE_SERVER_DATA = $DataRoot

function Invoke-AitServer {
    param([string[]]$Arguments)
    & $Server @Arguments
    if ($LASTEXITCODE -ne 0) {
        throw "ait-server exited with code $LASTEXITCODE"
    }
}

function Get-ManagedAitServer {
    if (-not (Test-Path -LiteralPath $StatePath -PathType Leaf)) {
        return $null
    }
    $State = Get-Content -LiteralPath $StatePath -Raw | ConvertFrom-Json
    $RawProcessId = [string]$State.pid
    [int]$ManagedProcessId = 0
    if (-not [int]::TryParse($RawProcessId, [ref]$ManagedProcessId) -or $ManagedProcessId -le 0) {
        throw "Invalid ait-server controller state: $StatePath"
    }
    $ManagedProcess = Get-Process -Id $ManagedProcessId -ErrorAction SilentlyContinue
    if ($null -eq $ManagedProcess) {
        Remove-Item -LiteralPath $StatePath -Force
        return $null
    }
    [long]$RecordedStartTicks = $State.started_at_utc_ticks
    $ActualStartTicks = $ManagedProcess.StartTime.ToUniversalTime().Ticks
    if ($RecordedStartTicks -ne $ActualStartTicks) {
        throw "PID $ManagedProcessId was reused; refusing to manage it."
    }
    $ExpectedPath = [System.IO.Path]::GetFullPath([string]$State.executable_path)
    $ActualPath = [System.IO.Path]::GetFullPath($ManagedProcess.Path)
    if (-not [string]::Equals($ExpectedPath, $ActualPath, [System.StringComparison]::OrdinalIgnoreCase)) {
        throw "PID $ManagedProcessId belongs to another executable; refusing to manage it."
    }
    return $ManagedProcess
}

$ControllerExitCode = 0
$ControllerLock = $null
if ($Command -in @('start', 'status', 'stop')) {
    New-Item -ItemType Directory -Path $RuntimeRoot -Force | Out-Null
    try {
        $ControllerLock = [System.IO.File]::Open(
            $ControllerLockPath,
            [System.IO.FileMode]::OpenOrCreate,
            [System.IO.FileAccess]::ReadWrite,
            [System.IO.FileShare]::None
        )
    } catch {
        throw "Another ait-server controller operation is active: $ControllerLockPath"
    }
}

try {
switch ($Command) {
    'init' {
        Invoke-AitServer @('init', '--data', $DataRoot)
    }
    'probe' {
        Invoke-AitServer @('probe', '--data', $DataRoot, '--defer-ci-admission')
    }
    'start' {
        if ($null -ne (Get-ManagedAitServer)) {
            throw "ait-server is already active; state: $StatePath"
        }
        Invoke-AitServer @('init', '--data', $DataRoot)
        $Started = Start-Process -FilePath $Server `
            -ArgumentList @('--data', $DataRoot, '--listen', $Listen, '--init-if-missing', '--defer-ci-admission') `
            -RedirectStandardOutput $StdoutPath `
            -RedirectStandardError $StderrPath `
            -WindowStyle Hidden `
            -PassThru
        Start-Sleep -Milliseconds 500
        $Started.Refresh()
        if ($Started.HasExited) {
            throw "ait-server exited during startup; inspect $StderrPath"
        }
        $State = [ordered]@{
            pid = [int]$Started.Id
            started_at_utc_ticks = [long]$Started.StartTime.ToUniversalTime().Ticks
            executable_path = [string]$Started.Path
        } | ConvertTo-Json -Compress
        [System.IO.File]::WriteAllText(
            $StatePath,
            $State,
            [System.Text.UTF8Encoding]::new($false)
        )
        Write-Output "ait-server started: pid=$($Started.Id) listen=$Listen data=$DataRoot"
    }
    'status' {
        $Managed = Get-ManagedAitServer
        if ($null -eq $Managed) {
            Write-Output "ait-server inactive: data=$DataRoot"
            $ControllerExitCode = 3
        } else {
            Write-Output "ait-server active: pid=$($Managed.Id) listen=$Listen data=$DataRoot"
        }
    }
    'stop' {
        $Managed = Get-ManagedAitServer
        if ($null -eq $Managed) {
            Write-Output 'ait-server already inactive'
        } else {
            Stop-Process -Id $Managed.Id
            $Deadline = [DateTime]::UtcNow.AddSeconds(15)
            do {
                Start-Sleep -Milliseconds 100
                $Managed.Refresh()
            } while (-not $Managed.HasExited -and [DateTime]::UtcNow -lt $Deadline)
            if (-not $Managed.HasExited) {
                throw "ait-server PID $($Managed.Id) did not stop within 15 seconds"
            }
            Remove-Item -LiteralPath $StatePath -Force -ErrorAction SilentlyContinue
            Write-Output 'ait-server stopped'
        }
    }
}
} finally {
    if ($null -ne $ControllerLock) {
        $ControllerLock.Dispose()
    }
}
exit $ControllerExitCode
"#;
const MAX_REGISTRY_ARCHIVE_ENTRIES: usize = 4_096;
const MAX_REGISTRY_ARCHIVE_MEMBER_BYTES: u64 = 256 * 1024 * 1024;
const MAX_REGISTRY_ARCHIVE_TOTAL_BYTES: u64 = 512 * 1024 * 1024;
const REGISTRY_TARGETS: &[&str] = &[
    "aarch64-apple-darwin",
    "x86_64-apple-darwin",
    "aarch64-unknown-linux-gnu",
    "x86_64-unknown-linux-gnu",
    "aarch64-pc-windows-msvc",
    "x86_64-pc-windows-msvc",
];

#[derive(Clone, Debug)]
struct ComponentDefinition {
    id: String,
    source_repository: String,
    source_snapshot: String,
    ecosystem: String,
    license: String,
    version: String,
}

#[derive(Clone, Debug)]
struct DistributionDefinition {
    channel: String,
    role: String,
    identity: String,
    components: Vec<String>,
    targets: Vec<String>,
}

#[derive(Clone, Debug)]
struct FrozenComponentArtifact {
    component: String,
    kind: String,
    target: Option<String>,
    path: String,
    sha256: String,
    size_bytes: u64,
}

#[derive(Clone, Debug)]
struct FrozenLicenseMaterial {
    source_repository: String,
    source_snapshot: String,
    material_role: String,
    declared_path: String,
    path: String,
    sha256: String,
    size_bytes: u64,
}

#[derive(Debug)]
struct FamilyPackageInput {
    release_id: String,
    version: String,
    release_channel: String,
    tag: String,
    snapshot_id: String,
    epoch: u64,
    family_manifest_sha256: String,
    frozen_manifest_sha256: String,
    frozen_checksum_sha256: String,
    components: BTreeMap<String, ComponentDefinition>,
    distributions: Vec<DistributionDefinition>,
    artifacts: Vec<FrozenComponentArtifact>,
    license_material: Vec<FrozenLicenseMaterial>,
}

#[derive(Clone, Debug)]
struct ContentProjection {
    source: FrozenComponentArtifact,
    destination: String,
}

#[derive(Clone, Debug)]
struct MaterialProjection {
    source: FrozenLicenseMaterial,
    destination: String,
}

#[derive(Debug)]
struct GeneratedArtifact {
    relative_path: String,
    bytes: Vec<u8>,
    evidence: JsonValue,
}

type PackageEntries = BTreeMap<String, (Vec<u8>, u32)>;
type NativeDistributionEntries = (
    PackageEntries,
    Vec<ContentProjection>,
    Vec<MaterialProjection>,
);

fn json_array_strings(value: Option<&JsonValue>, context: &str) -> Result<Vec<String>, String> {
    value
        .and_then(JsonValue::as_array)
        .ok_or_else(|| format!("{context} must be an array."))?
        .iter()
        .enumerate()
        .map(|(index, item)| {
            item.as_str()
                .filter(|text| !text.is_empty())
                .map(ToString::to_string)
                .ok_or_else(|| format!("{context}[{index}] must be a non-empty string."))
        })
        .collect()
}

fn required_u64(value: &JsonValue, field: &str, context: &str) -> Result<u64, String> {
    value
        .get(field)
        .and_then(JsonValue::as_u64)
        .ok_or_else(|| format!("{context} is missing unsigned integer {field}."))
}

fn parse_family_package_input(
    repo: &RepoRuntime,
    release_id: &str,
    channel: &str,
    public_source_root: Option<&Path>,
) -> Result<FamilyPackageInput, String> {
    if !matches!(channel, "homebrew" | "apt" | "winget" | "pypi" | "npm") {
        return Err(format!(
            "Unsupported family package channel {channel:?}; expected homebrew, apt, winget, pypi, or npm."
        ));
    }
    let build = super::family_release::validate_existing_family_build(
        repo,
        release_id,
        public_source_root,
    )?;
    let family = build
        .get("family")
        .and_then(JsonValue::as_object)
        .ok_or_else(|| "Frozen family build is missing its family definition.".to_string())?;
    let component_rows = family
        .get("components")
        .and_then(JsonValue::as_array)
        .ok_or_else(|| "Frozen family definition is missing components.".to_string())?;
    let mut components = BTreeMap::new();
    for row in component_rows {
        let component_object = row
            .as_object()
            .ok_or_else(|| "Frozen family component must be an object.".to_string())?;
        let definition = ComponentDefinition {
            id: required_string_field(row, "id")?,
            source_repository: required_string_field(row, "source_repository")?,
            source_snapshot: super::family_release::family_commit_field(
                component_object,
                "Frozen family component",
                "source_commit",
                "source_snapshot",
            )?,
            ecosystem: required_string_field(row, "ecosystem")?,
            license: required_string_field(row, "license")?,
            version: required_string_field(row, "version")?,
        };
        if components
            .insert(definition.id.clone(), definition)
            .is_some()
        {
            return Err("Frozen family definition contains duplicate components.".to_string());
        }
    }

    let distribution_rows = family
        .get("distributions")
        .and_then(JsonValue::as_array)
        .ok_or_else(|| "Frozen family definition is missing distributions.".to_string())?;
    let mut distributions = Vec::new();
    for row in distribution_rows {
        let definition = DistributionDefinition {
            channel: required_string_field(row, "channel")?,
            role: required_string_field(row, "role")?,
            identity: required_string_field(row, "identity")?,
            components: json_array_strings(row.get("components"), "distribution.components")?,
            targets: json_array_strings(row.get("targets"), "distribution.targets")?,
        };
        distributions.push(definition);
    }
    if !distributions
        .iter()
        .any(|distribution| distribution.channel == channel)
    {
        return Err(format!(
            "Frozen family does not declare a {channel} distribution."
        ));
    }

    let build_artifacts = build
        .get("artifacts")
        .and_then(JsonValue::as_array)
        .ok_or_else(|| "Frozen family build is missing artifacts.".to_string())?;
    let mut artifacts = Vec::new();
    let mut license_material = Vec::new();
    let mut frozen_manifest_sha256 = None;
    let mut frozen_checksum_sha256 = None;
    for row in build_artifacts {
        match string_field(row, "role").as_deref() {
            Some("component-artifact") => artifacts.push(FrozenComponentArtifact {
                component: required_string_field(row, "component")?,
                kind: required_string_field(row, "kind")?,
                target: string_field(row, "target"),
                path: required_string_field(row, "path")?,
                sha256: required_string_field(row, "sha256")?,
                size_bytes: required_u64(row, "size_bytes", "Frozen component artifact")?,
            }),
            Some("license-material") => {
                let material_object = row
                    .as_object()
                    .ok_or_else(|| "Frozen license material must be an object.".to_string())?;
                license_material.push(FrozenLicenseMaterial {
                    source_repository: required_string_field(row, "source_repository")?,
                    source_snapshot: super::family_release::family_commit_field(
                        material_object,
                        "Frozen license material",
                        "source_commit",
                        "source_snapshot",
                    )?,
                    material_role: required_string_field(row, "material_role")?,
                    declared_path: required_string_field(row, "declared_path")?,
                    path: required_string_field(row, "path")?,
                    sha256: required_string_field(row, "sha256")?,
                    size_bytes: required_u64(row, "size_bytes", "Frozen license material")?,
                })
            }
            Some("family-manifest") => {
                frozen_manifest_sha256 = Some(required_string_field(row, "sha256")?)
            }
            Some("family-checksum") => {
                frozen_checksum_sha256 = Some(required_string_field(row, "sha256")?)
            }
            _ => {}
        }
    }
    let created_at = required_string_field(&build, "created_at")?;
    let epoch = created_at.parse::<u64>().map_err(|_| {
        "Frozen family build created_at must be a decimal Unix-second Snapshot time.".to_string()
    })?;
    u32::try_from(epoch).map_err(|_| {
        "Frozen family Snapshot time exceeds deterministic gzip timestamp range.".to_string()
    })?;
    Ok(FamilyPackageInput {
        release_id: release_id.to_string(),
        version: required_string_field(&build, "version")?,
        release_channel: required_string_field(&build, "channel")?,
        tag: required_string_field(&build, "tag")?,
        snapshot_id: super::family_release::family_record_commit(&build)?,
        epoch,
        family_manifest_sha256: required_string_field(&build, "family_manifest_sha256")?,
        frozen_manifest_sha256: frozen_manifest_sha256
            .ok_or_else(|| "Frozen family build is missing its manifest digest.".to_string())?,
        frozen_checksum_sha256: frozen_checksum_sha256
            .ok_or_else(|| "Frozen family build is missing its checksum digest.".to_string())?,
        components,
        distributions,
        artifacts,
        license_material,
    })
}

fn safe_relative_path(value: &str, context: &str) -> Result<PathBuf, String> {
    if value.is_empty() || value.contains('\\') {
        return Err(format!(
            "{context} must be a non-empty slash-normalized relative path."
        ));
    }
    let path = Path::new(value);
    if path.is_absolute()
        || path
            .components()
            .any(|part| !matches!(part, std::path::Component::Normal(_)))
    {
        return Err(format!("{context} contains an unsafe path: {value:?}."));
    }
    Ok(path.to_path_buf())
}

fn read_frozen_bytes(
    repo: &RepoRuntime,
    path: &str,
    size_bytes: u64,
    sha256: &str,
    context: &str,
) -> Result<Vec<u8>, String> {
    let relative = safe_relative_path(path, context)?;
    let absolute = repo.workspace_root().join(relative);
    let metadata = fs::symlink_metadata(&absolute).map_err(|error| {
        format!(
            "{context} is unavailable at {}: {error}",
            absolute.display()
        )
    })?;
    if metadata.file_type().is_symlink() || !metadata.is_file() {
        return Err(format!("{context} must be a regular non-symlink file."));
    }
    if metadata.len() != size_bytes {
        return Err(format!("{context} size changed before package assembly."));
    }
    let bytes = fs::read(&absolute).map_err(io_error)?;
    if sha256_hex(&bytes) != sha256 {
        return Err(format!(
            "{context} SHA-256 changed before package assembly."
        ));
    }
    Ok(bytes)
}

fn component_artifact(
    input: &FamilyPackageInput,
    component: &str,
    target: &str,
    kind: &str,
) -> Result<FrozenComponentArtifact, String> {
    let matches = input
        .artifacts
        .iter()
        .filter(|artifact| {
            artifact.component == component
                && artifact.kind == kind
                && artifact.target.as_deref() == Some(target)
        })
        .cloned()
        .collect::<Vec<_>>();
    if matches.len() != 1 {
        return Err(format!(
            "Frozen family must supply exactly one {kind} for {component}/{target}; found {}.",
            matches.len()
        ));
    }
    Ok(matches[0].clone())
}

fn portable_component_artifact(
    input: &FamilyPackageInput,
    component: &str,
    kind: &str,
) -> Result<FrozenComponentArtifact, String> {
    let matches = input
        .artifacts
        .iter()
        .filter(|artifact| {
            artifact.component == component && artifact.kind == kind && artifact.target.is_none()
        })
        .cloned()
        .collect::<Vec<_>>();
    if matches.len() != 1 {
        return Err(format!(
            "Frozen family must supply exactly one portable {kind} for {component}; found {}.",
            matches.len()
        ));
    }
    Ok(matches[0].clone())
}

fn require_registry_targets(distribution: &DistributionDefinition) -> Result<(), String> {
    let actual = distribution
        .targets
        .iter()
        .map(String::as_str)
        .collect::<BTreeSet<_>>();
    let expected = REGISTRY_TARGETS.iter().copied().collect::<BTreeSet<_>>();
    if actual != expected || distribution.targets.len() != REGISTRY_TARGETS.len() {
        return Err(format!(
            "{} distribution {:?} must select the exact six-target registry matrix.",
            distribution.channel, distribution.identity
        ));
    }
    Ok(())
}

fn require_distribution_components(
    distribution: &DistributionDefinition,
    expected: &[&str],
) -> Result<(), String> {
    let actual = distribution
        .components
        .iter()
        .map(String::as_str)
        .collect::<BTreeSet<_>>();
    let expected = expected.iter().copied().collect::<BTreeSet<_>>();
    if actual != expected || distribution.components.len() != expected.len() {
        return Err(format!(
            "{} distribution {:?} has an invalid product component set.",
            distribution.channel, distribution.identity
        ));
    }
    Ok(())
}

fn exact_published_legacy_native_bundle_input(input: &FamilyPackageInput) -> bool {
    input.release_id == PUBLISHED_LEGACY_NATIVE_BUNDLE_RELEASE_ID
        && input.frozen_manifest_sha256 == PUBLISHED_LEGACY_NATIVE_BUNDLE_FROZEN_MANIFEST_SHA256
        && super::family_release::is_exact_published_legacy_native_bundle_source(
            &input.version,
            &input.release_channel,
            &input.tag,
            &input.snapshot_id,
            &input.family_manifest_sha256,
        )
}

fn require_native_product_components(
    input: &FamilyPackageInput,
    distribution: &DistributionDefinition,
) -> Result<bool, String> {
    let includes_runner = distribution
        .components
        .iter()
        .any(|component| component == "ait-runner");
    if includes_runner {
        require_distribution_components(distribution, &["ait", "ait-server", "ait-runner"])?;
    } else {
        require_distribution_components(distribution, &["ait", "ait-server"])?;
        if super::family_release::native_runner_bundle_required(&input.version)?
            && !exact_published_legacy_native_bundle_input(input)
        {
            return Err(format!(
                "{} product distribution {:?} must bundle ait, ait-server, and ait-runner for family version {:?}; the two-command layout is admitted only for 1.0.x and the exact immutable published 1.1.0 family.",
                distribution.channel, distribution.identity, input.version
            ));
        }
    }
    Ok(includes_runner)
}

fn component_command(component: &str, target: &str) -> Result<String, String> {
    let command = match component {
        "ait" => "ait",
        "ait-server" => "ait-server",
        "ait-runner" => "ait-runner",
        _ => {
            return Err(format!(
                "Native channel package does not define an installed command for component {component:?}."
            ))
        }
    };
    Ok(if target.ends_with("windows-msvc") {
        format!("{command}.exe")
    } else {
        command.to_string()
    })
}

fn material_for_components(
    input: &FamilyPackageInput,
    component_ids: &[String],
) -> Result<Vec<FrozenLicenseMaterial>, String> {
    let repositories = component_ids
        .iter()
        .map(|component| {
            input
                .components
                .get(component)
                .map(|definition| definition.source_repository.clone())
                .ok_or_else(|| format!("Distribution references unknown component {component:?}."))
        })
        .collect::<Result<BTreeSet<_>, String>>()?;
    let mut selected = input
        .license_material
        .iter()
        .filter(|material| repositories.contains(&material.source_repository))
        .cloned()
        .collect::<Vec<_>>();
    selected.sort_by(|left, right| {
        (&left.source_repository, &left.material_role)
            .cmp(&(&right.source_repository, &right.material_role))
    });
    for repository in repositories {
        let roles = selected
            .iter()
            .filter(|material| material.source_repository == repository)
            .map(|material| material.material_role.as_str())
            .collect::<BTreeSet<_>>();
        if roles != BTreeSet::from(["license", "notice"]) {
            return Err(format!(
                "Channel package requires exact license and notice material for repository {repository:?}."
            ));
        }
    }
    Ok(selected)
}

fn github_source_identity(input: &FamilyPackageInput) -> Result<&str, String> {
    let rows = input
        .distributions
        .iter()
        .filter(|distribution| distribution.channel == "github")
        .collect::<Vec<_>>();
    if rows.len() != 1 || rows[0].role != "product" {
        return Err(
            "Frozen family must declare exactly one product GitHub release-monorepo distribution."
                .to_string(),
        );
    }
    let identity = rows[0].identity.as_str();
    if identity.split('/').count() != 2 {
        return Err("GitHub distribution identity must use owner/repository form.".to_string());
    }
    Ok(identity)
}

fn public_source_root(input: &FamilyPackageInput) -> Result<String, String> {
    Ok(format!(
        "https://github.com/{}/tree/{}",
        github_source_identity(input)?,
        input.tag
    ))
}

fn public_source_subtree_url(
    input: &FamilyPackageInput,
    source_repository: &str,
) -> Result<String, String> {
    Ok(format!(
        "{}/{source_repository}",
        public_source_root(input)?
    ))
}

fn content_evidence(
    input: &FamilyPackageInput,
    projections: &[ContentProjection],
) -> Result<Vec<JsonValue>, String> {
    projections
        .iter()
        .map(|projection| {
            let component = input
                .components
                .get(&projection.source.component)
                .ok_or_else(|| "Frozen artifact references an unknown component.".to_string())?;
            let source_commit = crate::commit_identity::public_commit_id(&component.source_snapshot);
            Ok(json!({
                "component": component.id,
                "component_version": component.version,
                "source_repository": component.source_repository,
                "source_commit": source_commit.as_ref(),
                "source_tag": input.tag,
                "public_source_url": public_source_subtree_url(input, &component.source_repository)?,
                "source_kind": projection.source.kind,
                "source_target": projection.source.target,
                "source_path": projection.source.path,
                "source_sha256": projection.source.sha256,
                "source_size_bytes": projection.source.size_bytes,
                "installed_path": projection.destination,
            }))
        })
        .collect()
}

fn material_evidence(
    input: &FamilyPackageInput,
    projections: &[MaterialProjection],
) -> Result<Vec<JsonValue>, String> {
    projections
        .iter()
        .map(|projection| {
            let source_commit =
                crate::commit_identity::public_commit_id(&projection.source.source_snapshot);
            Ok(json!({
                "source_repository": projection.source.source_repository,
                "source_commit": source_commit.as_ref(),
                "source_tag": input.tag,
                "public_source_url": public_source_subtree_url(input, &projection.source.source_repository)?,
                "material_role": projection.source.material_role,
                "declared_path": projection.source.declared_path,
                "source_path": projection.source.path,
                "source_sha256": projection.source.sha256,
                "source_size_bytes": projection.source.size_bytes,
                "installed_path": projection.destination,
            }))
        })
        .collect()
}

fn component_version_map(input: &FamilyPackageInput) -> JsonMap<String, JsonValue> {
    input
        .components
        .iter()
        .map(|(id, component)| (id.clone(), json!(component.version)))
        .collect()
}

fn package_provenance(
    input: &FamilyPackageInput,
    distribution: &DistributionDefinition,
    target: Option<&str>,
    content: &[ContentProjection],
    materials: &[MaterialProjection],
) -> Result<Vec<u8>, String> {
    let coordinator_commit = crate::commit_identity::public_commit_id(&input.snapshot_id);
    let payload = json!({
        "contract": FAMILY_PACKAGE_CONTENT_CONTRACT,
        "release_id": input.release_id,
        "version": input.version,
        "release_channel": input.release_channel,
        "distribution_channel": distribution.channel,
        "distribution_role": distribution.role,
        "distribution_identity": distribution.identity,
        "target": target,
        "coordinator_commit": coordinator_commit.as_ref(),
        "component_versions": component_version_map(input),
        "family_manifest_sha256": input.family_manifest_sha256,
        "frozen_manifest_sha256": input.frozen_manifest_sha256,
        "frozen_checksum_sha256": input.frozen_checksum_sha256,
        "component_content": content_evidence(input, content)?,
        "license_material": material_evidence(input, materials)?,
        "server_activation": "inactive",
        "component_rebuild": false,
        "registry_write": false,
    });
    encode_value_pretty_with_newline_error_string(&payload).map(String::into_bytes)
}

fn append_tar_entries<W: Write>(
    tar: &mut TarBuilder<W>,
    entries: &PackageEntries,
    epoch: u64,
) -> Result<(), String> {
    for (path, (bytes, mode)) in entries {
        safe_relative_path(path, "Archive member")?;
        append_tar_bytes(tar, path, bytes, *mode, epoch as i64)?;
    }
    Ok(())
}

fn tar_gz_bytes(entries: &PackageEntries, epoch: u64) -> Result<Vec<u8>, String> {
    let encoder = GzBuilder::new()
        .mtime(epoch as u32)
        .operating_system(255)
        .write(Vec::new(), Compression::default());
    let mut tar = TarBuilder::new(encoder);
    append_tar_entries(&mut tar, entries, epoch)?;
    let encoder = tar.into_inner().map_err(io_error)?;
    encoder.finish().map_err(io_error)
}

fn tar_gz_bytes_with_parent_directories(
    entries: &PackageEntries,
    epoch: u64,
) -> Result<Vec<u8>, String> {
    let mut directories = BTreeSet::new();
    for path in entries.keys() {
        let path = safe_relative_path(path, "Archive member")?;
        let components = path
            .components()
            .map(|component| component.as_os_str().to_string_lossy().into_owned())
            .collect::<Vec<_>>();
        for end in 1..components.len() {
            directories.insert(components[..end].join("/"));
        }
    }

    let encoder = GzBuilder::new()
        .mtime(epoch as u32)
        .operating_system(255)
        .write(Vec::new(), Compression::default());
    let mut tar = TarBuilder::new(encoder);
    for directory in directories {
        if entries.contains_key(&directory) {
            return Err(format!(
                "Archive member {directory:?} cannot be both a regular file and a parent directory."
            ));
        }
        let mut header = tar::Header::new_gnu();
        header.set_entry_type(tar::EntryType::Directory);
        header.set_size(0);
        header.set_mode(0o755);
        header.set_mtime(epoch);
        header.set_uid(0);
        header.set_gid(0);
        header.set_cksum();
        tar.append_data(&mut header, directory, Cursor::new([]))
            .map_err(io_error)?;
    }
    append_tar_entries(&mut tar, entries, epoch)?;
    let encoder = tar.into_inner().map_err(io_error)?;
    encoder.finish().map_err(io_error)
}

fn zip_bytes(entries: &PackageEntries) -> Result<Vec<u8>, String> {
    let cursor = Cursor::new(Vec::new());
    let mut archive = ZipWriter::new(cursor);
    let timestamp = zip::DateTime::from_date_and_time(1980, 1, 1, 0, 0, 0)
        .map_err(|_| "Failed to construct deterministic ZIP timestamp.".to_string())?;
    for (path, (bytes, mode)) in entries {
        safe_relative_path(path, "ZIP member")?;
        let options = FileOptions::default()
            .compression_method(CompressionMethod::Deflated)
            .last_modified_time(timestamp)
            .unix_permissions(*mode);
        archive.start_file(path, options).map_err(zip_error)?;
        archive.write_all(bytes).map_err(io_error)?;
    }
    archive
        .finish()
        .map(|cursor| cursor.into_inner())
        .map_err(zip_error)
}

fn wheel_zip_bytes(entries: &PackageEntries, record_path: &str) -> Result<Vec<u8>, String> {
    if !entries.contains_key(record_path) {
        return Err("Repacked wheel is missing its generated RECORD.".to_string());
    }
    let cursor = Cursor::new(Vec::new());
    let mut archive = ZipWriter::new(cursor);
    let timestamp = zip::DateTime::from_date_and_time(1980, 1, 1, 0, 0, 0)
        .map_err(|_| "Failed to construct deterministic wheel timestamp.".to_string())?;
    let dist_info_prefix = record_path
        .strip_suffix("RECORD")
        .ok_or_else(|| "Wheel RECORD path is malformed.".to_string())?;
    let mut paths = entries
        .keys()
        .filter(|path| path.as_str() != record_path)
        .cloned()
        .collect::<Vec<_>>();
    paths.sort_by_key(|path| (path.starts_with(dist_info_prefix), path.clone()));
    paths.push(record_path.to_string());
    for path in paths {
        safe_relative_path(&path, "Wheel member")?;
        let (bytes, mode) = entries
            .get(&path)
            .ok_or_else(|| format!("Wheel member {path:?} disappeared during assembly."))?;
        let options = FileOptions::default()
            .compression_method(CompressionMethod::Deflated)
            .last_modified_time(timestamp)
            .unix_permissions(*mode);
        archive.start_file(&path, options).map_err(zip_error)?;
        archive.write_all(bytes).map_err(io_error)?;
    }
    archive
        .finish()
        .map(|cursor| cursor.into_inner())
        .map_err(zip_error)
}

fn read_wheel_entries(bytes: &[u8]) -> Result<PackageEntries, String> {
    let mut archive = ZipArchive::new(Cursor::new(bytes))
        .map_err(|error| format!("Frozen Python wheel is not a valid ZIP archive: {error}"))?;
    if archive.is_empty() || archive.len() > MAX_REGISTRY_ARCHIVE_ENTRIES {
        return Err(format!(
            "Frozen Python wheel must contain between 1 and {MAX_REGISTRY_ARCHIVE_ENTRIES} members."
        ));
    }
    if !archive.comment().is_empty() {
        return Err("Frozen Python wheel contains a ZIP comment.".to_string());
    }
    let mut entries = PackageEntries::new();
    let mut total_bytes = 0_u64;
    for index in 0..archive.len() {
        let mut entry = archive
            .by_index_with_options(
                index,
                zip::read::ZipReadOptions::new().enforce_header_consistency(true),
            )
            .map_err(|error| {
                format!("Frozen Python wheel member {index} cannot be opened: {error}")
            })?;
        let path = entry
            .name()
            .map_err(|error| {
                format!("Frozen Python wheel member {index} has an invalid name: {error}")
            })?
            .into_owned();
        if entry.is_dir() {
            return Err(format!(
                "Frozen Python wheel contains directory member {:?}; normalized wheels contain files only.",
                path
            ));
        }
        if entry.name_raw() != path.as_bytes() {
            return Err("Frozen Python wheel contains a non-UTF-8 member name.".to_string());
        }
        safe_relative_path(&path, "Frozen Python wheel member")?;
        if !entry.comment().is_empty() || entry.extra_data().is_some_and(|extra| !extra.is_empty())
        {
            return Err(format!(
                "Frozen Python wheel member {path:?} contains ZIP comment or extra data."
            ));
        }
        if path.contains("/__pycache__/")
            || path.ends_with(".pyc")
            || path.ends_with(".pyo")
            || path.ends_with("/RECORD.jws")
            || path.ends_with("/RECORD.p7s")
        {
            return Err(format!(
                "Frozen Python wheel contains forbidden member {path:?}."
            ));
        }
        if entry.size() > MAX_REGISTRY_ARCHIVE_MEMBER_BYTES {
            return Err(format!(
                "Frozen Python wheel member {path:?} exceeds the per-member size limit."
            ));
        }
        total_bytes = total_bytes
            .checked_add(entry.size())
            .ok_or_else(|| "Frozen Python wheel total size overflowed.".to_string())?;
        if total_bytes > MAX_REGISTRY_ARCHIVE_TOTAL_BYTES {
            return Err("Frozen Python wheel exceeds the uncompressed size limit.".to_string());
        }
        let mode = entry.unix_mode().unwrap_or(0o644);
        let file_type = mode & 0o170000;
        if file_type != 0 && file_type != 0o100000 {
            return Err(format!(
                "Frozen Python wheel member {path:?} is not a regular file."
            ));
        }
        let mut member_bytes = Vec::with_capacity(entry.size() as usize);
        entry.read_to_end(&mut member_bytes).map_err(|error| {
            format!("Frozen Python wheel member {path:?} failed CRC/read validation: {error}")
        })?;
        if entries
            .insert(path.clone(), (member_bytes, mode & 0o777))
            .is_some()
        {
            return Err(format!(
                "Frozen Python wheel contains duplicate member {path:?}."
            ));
        }
    }
    Ok(entries)
}

fn validate_wheel_record(entries: &PackageEntries, record_path: &str) -> Result<(), String> {
    let record = entries
        .get(record_path)
        .ok_or_else(|| "Frozen Python wheel is missing RECORD.".to_string())?;
    let text = std::str::from_utf8(&record.0)
        .map_err(|_| "Frozen Python wheel RECORD must be UTF-8.".to_string())?;
    let mut recorded = BTreeSet::new();
    for (line_index, raw_line) in text.lines().enumerate() {
        let line = raw_line.strip_suffix('\r').unwrap_or(raw_line);
        let fields = line.split(',').collect::<Vec<_>>();
        if fields.len() != 3 || fields[0].contains('"') {
            return Err(format!(
                "Frozen Python wheel RECORD line {} must use the canonical unquoted three-field form.",
                line_index + 1
            ));
        }
        let path = fields[0];
        safe_relative_path(path, "Frozen Python wheel RECORD path")?;
        if !recorded.insert(path.to_string()) {
            return Err(format!(
                "Frozen Python wheel RECORD contains duplicate path {path:?}."
            ));
        }
        let (member_bytes, _) = entries
            .get(path)
            .ok_or_else(|| format!("Frozen Python wheel RECORD references missing {path:?}."))?;
        if path == record_path {
            if !fields[1].is_empty() || !fields[2].is_empty() {
                return Err(
                    "Frozen Python wheel RECORD must leave its own digest and size empty."
                        .to_string(),
                );
            }
            continue;
        }
        let encoded = fields[1]
            .strip_prefix("sha256=")
            .ok_or_else(|| format!("Frozen Python wheel RECORD {path:?} lacks SHA-256."))?;
        let decoded = BASE64_URL_SAFE_NO_PAD
            .decode(encoded)
            .map_err(|_| format!("Frozen Python wheel RECORD {path:?} has invalid SHA-256."))?;
        if decoded.as_slice() != Sha256::digest(member_bytes).as_slice() {
            return Err(format!(
                "Frozen Python wheel RECORD digest differs for {path:?}."
            ));
        }
        let size = fields[2]
            .parse::<usize>()
            .map_err(|_| format!("Frozen Python wheel RECORD {path:?} has invalid size."))?;
        if size != member_bytes.len() {
            return Err(format!(
                "Frozen Python wheel RECORD size differs for {path:?}."
            ));
        }
    }
    if recorded != entries.keys().cloned().collect::<BTreeSet<_>>() {
        return Err("Frozen Python wheel RECORD inventory is not exact.".to_string());
    }
    Ok(())
}

fn generated_wheel_record(entries: &PackageEntries, record_path: &str) -> Result<Vec<u8>, String> {
    let mut rows = Vec::new();
    for (path, (bytes, _)) in entries {
        if path == record_path {
            continue;
        }
        if path.contains(',') || path.contains('"') {
            return Err(format!(
                "Generated wheel path {path:?} cannot use canonical RECORD encoding."
            ));
        }
        rows.push(format!(
            "{path},sha256={},{}",
            BASE64_URL_SAFE_NO_PAD.encode(Sha256::digest(bytes)),
            bytes.len()
        ));
    }
    rows.push(format!("{record_path},,"));
    Ok((rows.join("\n") + "\n").into_bytes())
}

fn read_npm_envelope_entries(bytes: &[u8]) -> Result<PackageEntries, String> {
    let decoder = GzDecoder::new(Cursor::new(bytes));
    let mut archive = TarArchive::new(decoder);
    let mut entries = PackageEntries::new();
    let mut total_bytes = 0_u64;
    let rows = archive
        .entries()
        .map_err(|error| format!("Frozen npm envelope is not a valid tar.gz archive: {error}"))?;
    for row in rows {
        let mut entry = row.map_err(|error| format!("Frozen npm envelope is invalid: {error}"))?;
        if entries.len() >= MAX_REGISTRY_ARCHIVE_ENTRIES {
            return Err("Frozen npm envelope exceeds its member-count limit.".to_string());
        }
        if !entry.header().entry_type().is_file() {
            return Err("Frozen npm envelope may contain regular files only.".to_string());
        }
        let entry_path = entry
            .path()
            .map_err(|error| format!("Frozen npm envelope has an invalid path: {error}"))?;
        let path = entry_path
            .to_str()
            .ok_or_else(|| "Frozen npm envelope has a non-UTF-8 member path.".to_string())?
            .to_string();
        safe_relative_path(&path, "Frozen npm envelope member")?;
        let size = entry.size();
        if size > MAX_REGISTRY_ARCHIVE_MEMBER_BYTES {
            return Err(format!(
                "Frozen npm envelope member {path:?} exceeds the per-member size limit."
            ));
        }
        total_bytes = total_bytes
            .checked_add(size)
            .ok_or_else(|| "Frozen npm envelope total size overflowed.".to_string())?;
        if total_bytes > MAX_REGISTRY_ARCHIVE_TOTAL_BYTES {
            return Err("Frozen npm envelope exceeds the uncompressed size limit.".to_string());
        }
        let mode = entry.header().mode().map_err(io_error)? & 0o777;
        let mut member_bytes = Vec::with_capacity(size as usize);
        entry.read_to_end(&mut member_bytes).map_err(io_error)?;
        if entries.insert(path.clone(), (member_bytes, mode)).is_some() {
            return Err(format!(
                "Frozen npm envelope contains duplicate member {path:?}."
            ));
        }
    }
    if entries.is_empty() {
        return Err("Frozen npm envelope is empty.".to_string());
    }
    Ok(entries)
}

fn github_asset_base(input: &FamilyPackageInput) -> Result<String, String> {
    Ok(format!(
        "https://github.com/{}/releases/download/{}",
        github_source_identity(input)?,
        input.tag
    ))
}

fn json_quoted(value: &str) -> String {
    encode_string_or(value, "\"\"")
}

fn artifact_evidence(
    kind: &str,
    distribution: &DistributionDefinition,
    target: Option<&str>,
    content: &[ContentProjection],
    materials: &[MaterialProjection],
    extra: JsonValue,
    input: &FamilyPackageInput,
) -> Result<JsonValue, String> {
    Ok(json!({
        "role": "channel-package",
        "kind": kind,
        "distribution_channel": distribution.channel,
        "distribution_role": distribution.role,
        "distribution_identity": distribution.identity,
        "target": target,
        "component_content": content_evidence(input, content)?,
        "license_material": material_evidence(input, materials)?,
        "metadata": extra,
    }))
}

fn native_distribution_entries(
    repo: &RepoRuntime,
    input: &FamilyPackageInput,
    distribution: &DistributionDefinition,
    target: &str,
    executable_prefix: &str,
    license_prefix: &str,
    provenance_path: &str,
) -> Result<NativeDistributionEntries, String> {
    let mut entries = BTreeMap::new();
    let mut content = Vec::new();
    for component in &distribution.components {
        let source = component_artifact(input, component, target, "native-executable")?;
        let command = component_command(component, target)?;
        let destination = format!("{executable_prefix}/{command}");
        let bytes = read_frozen_bytes(
            repo,
            &source.path,
            source.size_bytes,
            &source.sha256,
            "Frozen native executable",
        )?;
        if entries
            .insert(destination.clone(), (bytes, 0o755))
            .is_some()
        {
            return Err(format!(
                "Native package destination collides at {destination:?}."
            ));
        }
        content.push(ContentProjection {
            source,
            destination,
        });
    }
    let materials = material_for_components(input, &distribution.components)?;
    let mut material_projections = Vec::new();
    for material in materials {
        let destination = format!(
            "{license_prefix}/{}/{}",
            material.source_repository, material.declared_path
        );
        let bytes = read_frozen_bytes(
            repo,
            &material.path,
            material.size_bytes,
            &material.sha256,
            "Frozen license material",
        )?;
        if entries
            .insert(destination.clone(), (bytes, 0o644))
            .is_some()
        {
            return Err(format!(
                "License-material destination collides at {destination:?}."
            ));
        }
        material_projections.push(MaterialProjection {
            source: material,
            destination,
        });
    }
    let provenance = package_provenance(
        input,
        distribution,
        Some(target),
        &content,
        &material_projections,
    )?;
    entries.insert(provenance_path.to_string(), (provenance, 0o644));
    Ok((entries, content, material_projections))
}

fn documentation_only_distribution_entries(
    repo: &RepoRuntime,
    input: &FamilyPackageInput,
    distribution: &DistributionDefinition,
    target: &str,
    license_prefix: &str,
    provenance_path: &str,
) -> Result<NativeDistributionEntries, String> {
    let mut entries = PackageEntries::new();
    let content = Vec::new();
    let materials = material_for_components(input, &distribution.components)?;
    let mut material_projections = Vec::new();
    for material in materials {
        let destination = format!(
            "{license_prefix}/{}/{}",
            material.source_repository, material.declared_path
        );
        let bytes = read_frozen_bytes(
            repo,
            &material.path,
            material.size_bytes,
            &material.sha256,
            "Frozen license material",
        )?;
        if entries
            .insert(destination.clone(), (bytes, 0o644))
            .is_some()
        {
            return Err(format!(
                "License-material destination collides at {destination:?}."
            ));
        }
        material_projections.push(MaterialProjection {
            source: material,
            destination,
        });
    }
    entries.insert(
        provenance_path.to_string(),
        (
            package_provenance(
                input,
                distribution,
                Some(target),
                &content,
                &material_projections,
            )?,
            0o644,
        ),
    );
    Ok((entries, content, material_projections))
}

fn homebrew_formula_class(name: &str) -> String {
    let mut class_name = String::new();
    let mut capitalize = true;
    for character in name.chars() {
        if character.is_ascii_alphanumeric() {
            if capitalize {
                class_name.push(character.to_ascii_uppercase());
                capitalize = false;
            } else {
                class_name.push(character);
            }
        } else {
            capitalize = true;
        }
    }
    if class_name.is_empty() {
        "AitNative".to_string()
    } else {
        class_name
    }
}

fn homebrew_license_expression(
    input: &FamilyPackageInput,
    distribution: &DistributionDefinition,
) -> Result<String, String> {
    let licenses = distribution
        .components
        .iter()
        .map(|component| {
            input
                .components
                .get(component)
                .map(|definition| definition.license.clone())
                .ok_or_else(|| format!("Unknown distribution component {component:?}."))
        })
        .collect::<Result<BTreeSet<_>, String>>()?;
    if licenses.len() == 1 {
        Ok(json_quoted(licenses.iter().next().unwrap()))
    } else {
        Ok(format!(
            "all_of: [{}]",
            licenses
                .iter()
                .map(|license| json_quoted(license))
                .collect::<Vec<_>>()
                .join(", ")
        ))
    }
}

fn homebrew_arch_block(
    os_name: &str,
    archives: &BTreeMap<String, (String, String)>,
    asset_base: &str,
) -> Result<Option<String>, String> {
    let (arm_target, intel_target) = match os_name {
        "macos" => ("aarch64-apple-darwin", "x86_64-apple-darwin"),
        "linux" => ("aarch64-unknown-linux-gnu", "x86_64-unknown-linux-gnu"),
        _ => return Err(format!("Unsupported Homebrew OS block {os_name:?}.")),
    };
    let arm = archives.get(arm_target);
    let intel = archives.get(intel_target);
    if arm.is_none() && intel.is_none() {
        return Ok(None);
    }
    let mut text = format!("  on_{os_name} do\n");
    text.push_str("    if Hardware::CPU.arm?\n");
    if let Some((filename, digest)) = arm {
        text.push_str(&format!(
            "      url {}\n      sha256 {}\n",
            json_quoted(&format!("{asset_base}/{filename}")),
            json_quoted(digest)
        ));
    } else {
        text.push_str("      odie \"ait-native does not publish this ARM target\"\n");
    }
    text.push_str("    elsif Hardware::CPU.intel?\n");
    if let Some((filename, digest)) = intel {
        text.push_str(&format!(
            "      url {}\n      sha256 {}\n",
            json_quoted(&format!("{asset_base}/{filename}")),
            json_quoted(digest)
        ));
    } else {
        text.push_str("      odie \"ait-native does not publish this Intel target\"\n");
    }
    text.push_str("    else\n      odie \"unsupported CPU architecture\"\n    end\n  end\n");
    Ok(Some(text))
}

fn assemble_homebrew(
    repo: &RepoRuntime,
    input: &FamilyPackageInput,
) -> Result<Vec<GeneratedArtifact>, String> {
    let distributions = input
        .distributions
        .iter()
        .filter(|distribution| distribution.channel == "homebrew")
        .collect::<Vec<_>>();
    if distributions.len() != 1 {
        return Err(format!(
            "Homebrew assembly requires exactly one declared distribution; found {}.",
            distributions.len()
        ));
    }
    let distribution = distributions[0];
    if distribution.role != "product" {
        return Err("Homebrew ait-native distribution must have product role.".to_string());
    }
    let includes_runner = require_native_product_components(input, distribution)?;
    let asset_base = github_asset_base(input)?;
    let mut generated = Vec::new();
    let mut archive_rows = BTreeMap::new();
    let mut formula_inputs = Vec::new();
    for target in &distribution.targets {
        if target.ends_with("windows-msvc") {
            return Err(format!(
                "Homebrew distribution cannot select Windows target {target:?}."
            ));
        }
        let (entries, content, materials) = native_distribution_entries(
            repo,
            input,
            distribution,
            target,
            "bin",
            "share/licenses",
            "share/ait-native/ait-family-provenance.json",
        )?;
        let bytes = tar_gz_bytes(&entries, input.epoch)?;
        let filename = format!(
            "{}-{}-{target}.tar.gz",
            distribution.identity, input.version
        );
        safe_relative_path(&filename, "Homebrew archive filename")?;
        let digest = sha256_hex(&bytes);
        archive_rows.insert(target.clone(), (filename.clone(), digest.clone()));
        formula_inputs.push(json!({
            "target": target,
            "filename": filename,
            "sha256": digest,
            "size_bytes": bytes.len(),
        }));
        let archive_metadata = if includes_runner {
            json!({
                "asset_url": format!("{asset_base}/{filename}"),
                "server_activation": "inactive",
                "runner_activation": "inactive",
            })
        } else {
            json!({
                "asset_url": format!("{asset_base}/{filename}"),
                "server_activation": "inactive",
            })
        };
        generated.push(GeneratedArtifact {
            relative_path: format!("archives/{filename}"),
            bytes,
            evidence: artifact_evidence(
                "homebrew-archive",
                distribution,
                Some(target),
                &content,
                &materials,
                archive_metadata,
                input,
            )?,
        });
    }
    let route_name = if input.release_channel == "rc" {
        format!("{}-rc", distribution.identity)
    } else {
        distribution.identity.clone()
    };
    let class_name = homebrew_formula_class(&route_name);
    let mut platform_blocks = String::new();
    if let Some(block) = homebrew_arch_block("macos", &archive_rows, &asset_base)? {
        platform_blocks.push_str(&block);
        platform_blocks.push('\n');
    }
    if let Some(block) = homebrew_arch_block("linux", &archive_rows, &asset_base)? {
        platform_blocks.push_str(&block);
        platform_blocks.push('\n');
    }
    let homepage = format!("https://github.com/{}", github_source_identity(input)?);
    let description = if includes_runner {
        "Language-neutral native AIT CLI and runner with an inactive self-hosted server"
    } else {
        "Language-neutral native AIT CLI and inactive self-hosted server"
    };
    let runner_install = if includes_runner {
        "    bin.install \"bin/ait-runner\"\n"
    } else {
        ""
    };
    let runner_caveat = if includes_runner {
        "\n      ait-runner is installed but no runner daemon is configured or started.\n      Inspect the released runner interface with: #{bin}/ait-runner serve --help"
    } else {
        ""
    };
    let ait_version_expr = homebrew_version_match_expr(input, "ait")?;
    let server_version_expr = homebrew_version_match_expr(input, "ait-server")?;
    let runner_test = if includes_runner {
        let runner_version_expr = homebrew_version_match_expr(input, "ait-runner")?;
        format!("\n    assert_match {runner_version_expr}, shell_output(\"#{{bin}}/ait-runner --version\")")
    } else {
        String::new()
    };
    let formula = format!(
        "class {class_name} < Formula\n  desc \"{description}\"\n  homepage \"{homepage}\"\n  license {}\n\n{}  def install\n    bin.install \"bin/ait\"\n    bin.install \"bin/ait-server\"\n{runner_install}    pkgshare.install \"share/licenses\"\n    pkgshare.install \"share/ait-native/ait-family-provenance.json\"\n  end\n\n  service do\n    run [\n      opt_bin/\"ait-server\",\n      \"--data\",\n      var/\"ait-native/server-data\",\n      \"--init-if-missing\",\n      \"--defer-ci-admission\",\n    ]\n    keep_alive true\n    log_path var/\"log/ait-server.log\"\n    error_log_path var/\"log/ait-server.error.log\"\n  end\n\n  def caveats\n    <<~EOS\n      ait-server is installed but remains inactive until explicitly started.{runner_caveat}\n      Foreground: #{{bin}}/ait-server\n      Managed user service: brew services start {route_name}\n      Service data: #{{var}}/ait-native/server-data\n      Managed CI still requires an admitted memory-backed runtime root.\n    EOS\n  end\n\n  test do\n    assert_match {ait_version_expr}, shell_output(\"#{{bin}}/ait --version\")\n    assert_match {server_version_expr}, shell_output(\"#{{bin}}/ait-server --version\"){runner_test}\n  end\nend\n",
        homebrew_license_expression(input, distribution)?,
        platform_blocks,
    );
    let formula_filename = format!("{route_name}.rb");
    let formula_metadata = if includes_runner {
        json!({
            "class_name": class_name,
            "route": if input.release_channel == "rc" { "rc-tap" } else { "stable" },
            "stable_formula_mutation": input.release_channel == "stable",
            "archives": formula_inputs,
            "server_service_stanza": true,
            "server_activation": "explicit_brew_services_start",
            "server_data_root": "#{var}/ait-native/server-data",
            "runner_included": true,
            "runner_activation": "inactive",
            "runner_service_stanza": false,
        })
    } else {
        json!({
            "class_name": class_name,
            "route": if input.release_channel == "rc" { "rc-tap" } else { "stable" },
            "stable_formula_mutation": input.release_channel == "stable",
            "archives": formula_inputs,
            "server_service_stanza": true,
            "server_activation": "explicit_brew_services_start",
            "server_data_root": "#{var}/ait-native/server-data",
        })
    };
    generated.push(GeneratedArtifact {
        relative_path: format!("Formula/{formula_filename}"),
        bytes: formula.into_bytes(),
        evidence: artifact_evidence(
            "homebrew-formula",
            distribution,
            None,
            &[],
            &[],
            formula_metadata,
            input,
        )?,
    });
    Ok(generated)
}

fn homebrew_version_match_expr(
    input: &FamilyPackageInput,
    component_id: &str,
) -> Result<String, String> {
    let component = required_component(input, component_id, "native")?;
    if component.version == input.version {
        Ok("version.to_s".to_string())
    } else {
        Ok(json_quoted(&component.version))
    }
}

fn debian_version(version: &str) -> Result<String, String> {
    if let Some((base, ordinal)) = version.rsplit_once("-rc.") {
        if base.is_empty()
            || ordinal.is_empty()
            || !ordinal.bytes().all(|byte| byte.is_ascii_digit())
        {
            return Err(format!(
                "Cannot map family version {version:?} to Debian syntax."
            ));
        }
        Ok(format!("{base}~rc.{ordinal}"))
    } else if version
        .bytes()
        .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'+' | b'~'))
    {
        Ok(version.to_string())
    } else {
        Err(format!(
            "Cannot map family version {version:?} to Debian syntax."
        ))
    }
}

fn debian_architecture(target: &str) -> Result<&'static str, String> {
    match target {
        "aarch64-unknown-linux-gnu" => Ok("arm64"),
        "x86_64-unknown-linux-gnu" => Ok("amd64"),
        _ => Err(format!("apt does not support family target {target:?}.")),
    }
}

fn debian_package_name(identity: &str) -> Result<&str, String> {
    if identity.is_empty()
        || !identity.bytes().all(|byte| {
            byte.is_ascii_lowercase() || byte.is_ascii_digit() || matches!(byte, b'+' | b'-' | b'.')
        })
    {
        return Err(format!("Invalid Debian package identity {identity:?}."));
    }
    Ok(identity)
}

fn ar_member(bytes: &mut Vec<u8>, name: &str, data: &[u8], epoch: u64) -> Result<(), String> {
    let member_name = format!("{name}/");
    if member_name.len() > 16 {
        return Err(format!("Debian ar member name {name:?} exceeds 16 bytes."));
    }
    let header = format!(
        "{member_name:<16}{epoch:<12}{uid:<6}{gid:<6}{mode:<8}{size:<10}`\n",
        uid = 0,
        gid = 0,
        mode = "100644",
        size = data.len(),
    );
    if header.len() != 60 {
        return Err("Failed to construct a fixed-width Debian ar header.".to_string());
    }
    bytes.extend_from_slice(header.as_bytes());
    bytes.extend_from_slice(data);
    if !data.len().is_multiple_of(2) {
        bytes.push(b'\n');
    }
    Ok(())
}

fn debian_archive_bytes(
    control_tar: &[u8],
    data_tar: &[u8],
    epoch: u64,
) -> Result<Vec<u8>, String> {
    let mut bytes = b"!<arch>\n".to_vec();
    ar_member(&mut bytes, "debian-binary", b"2.0\n", epoch)?;
    ar_member(&mut bytes, "control.tar.gz", control_tar, epoch)?;
    ar_member(&mut bytes, "data.tar.gz", data_tar, epoch)?;
    Ok(bytes)
}

fn debian_copyright(
    input: &FamilyPackageInput,
    distribution: &DistributionDefinition,
    package_name: &str,
    owns_component_commands: bool,
) -> Result<Vec<u8>, String> {
    let mut repositories = BTreeMap::<String, (String, String)>::new();
    let source_root = public_source_root(input)?;
    let mut text = format!(
        "Format: https://www.debian.org/doc/packaging-manuals/copyright-format/1.0/\nUpstream-Name: {}\nSource: {source_root}\nComment: This binary aggregate preserves each installed component's own license.\n\n",
        distribution.identity
    );
    for component_id in &distribution.components {
        let component = input
            .components
            .get(component_id)
            .ok_or_else(|| format!("Unknown apt component {component_id:?}."))?;
        match repositories.get(&component.source_repository) {
            Some((snapshot, license))
                if snapshot != &component.source_snapshot || license != &component.license =>
            {
                return Err(format!(
                    "apt source repository {:?} has conflicting Snapshot or license authority.",
                    component.source_repository
                ));
            }
            Some(_) => {}
            None => {
                repositories.insert(
                    component.source_repository.clone(),
                    (component.source_snapshot.clone(), component.license.clone()),
                );
            }
        }
        if owns_component_commands {
            let command = component_command(component_id, "x86_64-unknown-linux-gnu")?;
            let component_source_url =
                public_source_subtree_url(input, &component.source_repository)?;
            text.push_str(&format!(
                "Files: usr/bin/{command}\nCopyright: 2026 Weita and contributors\nLicense: {}\nComment: Source: {component_source_url} ; AIT Snapshot: {}\n\n",
                component.license,
                component.source_snapshot
            ));
        }
    }
    for (repository, (snapshot, license)) in &repositories {
        let repository_source_url = public_source_subtree_url(input, repository)?;
        text.push_str(&format!(
            "Files: usr/share/doc/{package_name}/licenses/{repository}/*\nCopyright: 2026 Weita and contributors\nLicense: {license}\nComment: Exact upstream legal material from {repository_source_url} ; AIT Snapshot: {snapshot}\n\n"
        ));
    }
    let mut package_owned_files = vec![
        format!("usr/share/doc/{package_name}/ait-family-provenance.json"),
        format!("usr/share/doc/{package_name}/copyright"),
    ];
    if distribution.role == "product"
        && distribution
            .components
            .iter()
            .any(|component| component == "ait-server")
    {
        package_owned_files.push(AIT_SERVER_SYSTEMD_UNIT_PATH.to_string());
    }
    text.push_str(&format!(
        "Files: {}\nCopyright: 2026 Weita and contributors\nLicense: Apache-2.0\n\n",
        package_owned_files.join("\n ")
    ));
    let licenses = repositories
        .values()
        .map(|(_, license)| license.clone())
        .chain(std::iter::once("Apache-2.0".to_string()))
        .collect::<BTreeSet<_>>();
    for license in licenses {
        let common_path = match license.as_str() {
            "Apache-2.0" => "/usr/share/common-licenses/Apache-2.0",
            "AGPL-3.0-only" => "/usr/share/common-licenses/AGPL-3",
            _ => {
                return Err(format!(
                    "apt copyright has no admitted full-text mapping for license {license:?}."
                ))
            }
        };
        let exact_paths = repositories
            .iter()
            .filter(|(_, (_, repository_license))| repository_license == &license)
            .map(|(repository, _)| {
                format!("/usr/share/doc/{package_name}/licenses/{repository}/LICENSE")
            })
            .collect::<Vec<_>>();
        text.push_str(&format!(
            "License: {license}\n On Debian systems, the complete license text is available at\n {common_path}.\n"
        ));
        if !exact_paths.is_empty() {
            text.push_str(&format!(
                " .\n The exact upstream text{} installed at {}.\n",
                if exact_paths.len() == 1 {
                    " is"
                } else {
                    "s are"
                },
                exact_paths.join(", ")
            ));
        }
        text.push('\n');
    }
    Ok(text.into_bytes())
}

fn assemble_apt(
    repo: &RepoRuntime,
    input: &FamilyPackageInput,
) -> Result<Vec<GeneratedArtifact>, String> {
    let distributions = input
        .distributions
        .iter()
        .filter(|distribution| distribution.channel == "apt")
        .collect::<Vec<_>>();
    let product_distributions = distributions
        .iter()
        .copied()
        .filter(|distribution| distribution.role == "product")
        .collect::<Vec<_>>();
    if product_distributions.len() != 1 {
        return Err(format!(
            "apt assembly requires exactly one product distribution; found {}.",
            product_distributions.len()
        ));
    }
    let product_includes_runner =
        require_native_product_components(input, product_distributions[0])?;
    if product_includes_runner && distributions.len() > 2 {
        return Err(
            "apt runner bundle permits only its product package and optional dependency-only ait-runner transition alias."
                .to_string(),
        );
    }
    let version = debian_version(&input.version)?;
    // The 1.2 package contract uses the qualified glibc 2.35 bootstrap baseline.
    let libc_dependency = if super::family_release::language_cli_bindings_required(&input.version)?
    {
        "libc6 (>= 2.35)"
    } else {
        "libc6 (>= 2.28)"
    };
    let suite = if input.release_channel == "rc" {
        "testing"
    } else {
        "stable"
    };
    let mut generated = Vec::new();
    for distribution in distributions {
        let package_name = debian_package_name(&distribution.identity)?;
        if !matches!(distribution.role.as_str(), "product" | "standalone") {
            return Err(format!(
                "apt distribution {package_name:?} must have product or standalone role."
            ));
        }
        if distribution.role == "standalone" {
            require_distribution_components(distribution, &["ait-runner"])?;
            if product_includes_runner && package_name != "ait-runner" {
                return Err(format!(
                    "apt runner transition package must retain identity `ait-runner`, found {package_name:?}."
                ));
            }
        }
        let transitional_runner_alias = product_includes_runner
            && distribution.role == "standalone"
            && package_name == "ait-runner";
        for target in &distribution.targets {
            let architecture = debian_architecture(target)?;
            let documentation_root = format!("usr/share/doc/{package_name}");
            let installs_server_unit = distribution.role == "product"
                && distribution
                    .components
                    .iter()
                    .any(|component| component == "ait-server");
            let (mut data_entries, content, materials) = if transitional_runner_alias {
                documentation_only_distribution_entries(
                    repo,
                    input,
                    distribution,
                    target,
                    &format!("{documentation_root}/licenses"),
                    &format!("{documentation_root}/ait-family-provenance.json"),
                )?
            } else {
                native_distribution_entries(
                    repo,
                    input,
                    distribution,
                    target,
                    "usr/bin",
                    &format!("{documentation_root}/licenses"),
                    &format!("{documentation_root}/ait-family-provenance.json"),
                )?
            };
            data_entries.insert(
                format!("{documentation_root}/copyright"),
                (
                    debian_copyright(
                        input,
                        distribution,
                        package_name,
                        !transitional_runner_alias,
                    )?,
                    0o644,
                ),
            );
            if installs_server_unit
                && data_entries
                    .insert(
                        AIT_SERVER_SYSTEMD_UNIT_PATH.to_string(),
                        (AIT_SERVER_SYSTEMD_UNIT.as_bytes().to_vec(), 0o644),
                    )
                    .is_some()
            {
                return Err(format!(
                    "apt systemd unit destination collides at {AIT_SERVER_SYSTEMD_UNIT_PATH:?}."
                ));
            }
            let installed_bytes = data_entries
                .values()
                .map(|(bytes, _)| bytes.len() as u64)
                .sum::<u64>();
            let installed_size = installed_bytes.div_ceil(1024).max(1);
            let description = if transitional_runner_alias {
                "Transition alias for the AIT runner bundled by ait-native"
            } else if product_includes_runner && distribution.role == "product" {
                "Language-neutral native AIT CLI and runner with an inactive self-hosted server"
            } else if distribution.role == "product" {
                "Language-neutral native AIT CLI and inactive self-hosted server"
            } else {
                "Native AIT execution runner"
            };
            let homepage = format!("https://github.com/{}", github_source_identity(input)?);
            let dependencies = if transitional_runner_alias {
                format!("ait-native (= {version}), {libc_dependency}")
            } else {
                libc_dependency.to_string()
            };
            let runner_ownership_transition =
                product_includes_runner && distribution.role == "product";
            let ownership_relationships = if runner_ownership_transition {
                format!("Breaks: ait-runner (<< {version})\nReplaces: ait-runner (<< {version})\n")
            } else {
                String::new()
            };
            let control = format!(
                "Package: {package_name}\nVersion: {version}\nSection: devel\nPriority: optional\nArchitecture: {architecture}\nMaintainer: AIT maintainers <weita2026@users.noreply.github.com>\nInstalled-Size: {installed_size}\nDepends: {dependencies}\n{ownership_relationships}Homepage: {homepage}\nDescription: {description}\n Built from an immutable AIT family dossier without starting services.\n"
            );
            let control_entries =
                BTreeMap::from([("control".to_string(), (control.into_bytes(), 0o644))]);
            let control_tar = tar_gz_bytes(&control_entries, input.epoch)?;
            let data_tar = tar_gz_bytes_with_parent_directories(&data_entries, input.epoch)?;
            let bytes = debian_archive_bytes(&control_tar, &data_tar, input.epoch)?;
            let filename = format!("{package_name}_{version}_{architecture}.deb");
            let package_metadata = if transitional_runner_alias {
                json!({
                    "package": package_name,
                    "debian_version": version,
                    "architecture": architecture,
                    "suite": suite,
                    "server_activation": "inactive",
                    "maintainer_script_count": 0,
                    "systemd_unit": false,
                    "transitional_dependency_alias": true,
                    "runner_payload_owner": "ait-native",
                    "depends": format!("ait-native (= {version})"),
                })
            } else if product_includes_runner && distribution.role == "product" {
                json!({
                    "package": package_name,
                    "debian_version": version,
                    "architecture": architecture,
                    "suite": suite,
                    "server_activation": "inactive",
                    "maintainer_script_count": 0,
                    "systemd_unit": installs_server_unit,
                    "systemd_unit_path": installs_server_unit.then_some(AIT_SERVER_SYSTEMD_UNIT_PATH),
                    "systemd_unit_sha256": installs_server_unit.then(|| sha256_hex(AIT_SERVER_SYSTEMD_UNIT.as_bytes())),
                    "runner_included": true,
                    "runner_activation": "inactive",
                    "runner_systemd_unit": false,
                    "breaks": format!("ait-runner (<< {version})"),
                    "replaces": format!("ait-runner (<< {version})"),
                })
            } else {
                json!({
                    "package": package_name,
                    "debian_version": version,
                    "architecture": architecture,
                    "suite": suite,
                    "server_activation": "inactive",
                    "maintainer_script_count": 0,
                    "systemd_unit": installs_server_unit,
                    "systemd_unit_path": installs_server_unit.then_some(AIT_SERVER_SYSTEMD_UNIT_PATH),
                    "systemd_unit_sha256": installs_server_unit.then(|| sha256_hex(AIT_SERVER_SYSTEMD_UNIT.as_bytes())),
                })
            };
            generated.push(GeneratedArtifact {
                relative_path: format!("packages/{filename}"),
                bytes,
                evidence: artifact_evidence(
                    "debian-package",
                    distribution,
                    Some(target),
                    &content,
                    &materials,
                    package_metadata,
                    input,
                )?,
            });
        }
    }
    Ok(generated)
}

fn winget_architecture(target: &str) -> Result<&'static str, String> {
    match target {
        "aarch64-pc-windows-msvc" => Ok("arm64"),
        "x86_64-pc-windows-msvc" => Ok("x64"),
        _ => Err(format!("WinGet does not support family target {target:?}.")),
    }
}

fn winget_license_expression(
    input: &FamilyPackageInput,
    distribution: &DistributionDefinition,
) -> Result<String, String> {
    distribution
        .components
        .iter()
        .map(|component| {
            input
                .components
                .get(component)
                .map(|definition| definition.license.clone())
                .ok_or_else(|| format!("Unknown WinGet component {component:?}."))
        })
        .collect::<Result<BTreeSet<_>, String>>()
        .map(|licenses| licenses.into_iter().collect::<Vec<_>>().join(" AND "))
}

fn assemble_winget(
    repo: &RepoRuntime,
    input: &FamilyPackageInput,
) -> Result<Vec<GeneratedArtifact>, String> {
    let distributions = input
        .distributions
        .iter()
        .filter(|distribution| distribution.channel == "winget")
        .collect::<Vec<_>>();
    if distributions.len() != 1 {
        return Err(format!(
            "WinGet assembly requires exactly one declared distribution; found {}.",
            distributions.len()
        ));
    }
    let distribution = distributions[0];
    if distribution.role != "product" {
        return Err("WinGet ait-native distribution must have product role.".to_string());
    }
    let includes_runner = require_native_product_components(input, distribution)?;
    let portable_commands = if includes_runner {
        vec!["ait", "ait-server", "ait-runner"]
    } else {
        vec!["ait", "ait-server"]
    };
    let asset_base = github_asset_base(input)?;
    let route = if input.release_channel == "rc" {
        "validation"
    } else {
        "community"
    };
    let mut generated = Vec::new();
    let mut installer_rows = Vec::new();
    let mut installer_yaml = String::new();
    installer_yaml.push_str(&format!(
        "# yaml-language-server: $schema=https://aka.ms/winget-manifest.installer.{WINGET_MANIFEST_VERSION}.schema.json\nPackageIdentifier: {}\nPackageVersion: {}\nInstallerType: zip\nInstallers:\n",
        json_quoted(&distribution.identity),
        json_quoted(&input.version),
    ));
    for target in &distribution.targets {
        let architecture = winget_architecture(target)?;
        let (mut entries, mut content, materials) = native_distribution_entries(
            repo,
            input,
            distribution,
            target,
            "bin",
            "licenses",
            "ait-family-provenance.json",
        )?;
        for projection in &mut content {
            projection.destination = projection
                .destination
                .strip_prefix("bin/")
                .ok_or_else(|| {
                    format!(
                        "WinGet executable destination {:?} is not rooted under bin/.",
                        projection.destination
                    )
                })?
                .to_string();
        }
        entries.insert(
            "ait-family-provenance.json".to_string(),
            (
                package_provenance(input, distribution, Some(target), &content, &materials)?,
                0o644,
            ),
        );
        if entries
            .insert(
                WINGET_SERVER_CONTROLLER_PATH.to_string(),
                (WINGET_SERVER_CONTROLLER.as_bytes().to_vec(), 0o644),
            )
            .is_some()
        {
            return Err(format!(
                "WinGet server-controller destination collides at {WINGET_SERVER_CONTROLLER_PATH:?}."
            ));
        }
        let mut zip_entries = BTreeMap::new();
        for (path, value) in entries {
            let destination = path
                .strip_prefix("bin/")
                .map(ToString::to_string)
                .unwrap_or(path);
            if zip_entries.insert(destination.clone(), value).is_some() {
                return Err(format!(
                    "WinGet ZIP destination collides at {destination:?}."
                ));
            }
        }
        let bytes = zip_bytes(&zip_entries)?;
        let filename = format!("ait-native-{}-{target}.zip", input.version);
        let digest = sha256_hex(&bytes);
        let url = format!("{asset_base}/{filename}");
        installer_yaml.push_str(&format!(
            "  - Architecture: {architecture}\n    InstallerUrl: {}\n    InstallerSha256: {}\n    NestedInstallerType: portable\n    NestedInstallerFiles:\n",
            json_quoted(&url),
            digest.to_ascii_uppercase(),
        ));
        for command in &portable_commands {
            installer_yaml.push_str(&format!(
                "    - RelativeFilePath: {command}.exe\n      PortableCommandAlias: {command}\n"
            ));
        }
        installer_yaml.push_str("    InstallationMetadata:\n      Files:\n");
        for command in &portable_commands {
            installer_yaml.push_str(&format!(
                "      - RelativeFilePath: {command}.exe\n        FileType: launch\n        InvocationParameter: --help\n"
            ));
        }
        installer_yaml.push_str("    ArchiveBinariesDependOnPath: false\n");
        installer_rows.push(json!({
            "target": target,
            "architecture": architecture,
            "filename": filename,
            "url": url,
            "sha256": digest,
            "size_bytes": bytes.len(),
        }));
        let package_metadata = if includes_runner {
            json!({
                "architecture": architecture,
                "installer_type": "zip",
                "nested_installer_type": "portable",
                "portable_commands": portable_commands.clone(),
                "portable_invocation_parameters": {
                    "ait": "--help",
                    "ait-server": "--help",
                    "ait-runner": "--help",
                },
                "asset_url": url,
                "server_activation": "inactive",
                "server_controller": "user_session_powershell",
                "server_controller_path": WINGET_SERVER_CONTROLLER_PATH,
                "server_controller_sha256": sha256_hex(WINGET_SERVER_CONTROLLER.as_bytes()),
                "runner_included": true,
                "runner_activation": "inactive",
                "runner_controller": false,
                "windows_service_registration": false,
            })
        } else {
            json!({
                "architecture": architecture,
                "installer_type": "zip",
                "nested_installer_type": "portable",
                "portable_commands": portable_commands.clone(),
                "portable_invocation_parameters": {
                    "ait": "--help",
                    "ait-server": "--help",
                },
                "asset_url": url,
                "server_activation": "inactive",
                "server_controller": "user_session_powershell",
                "server_controller_path": WINGET_SERVER_CONTROLLER_PATH,
                "server_controller_sha256": sha256_hex(WINGET_SERVER_CONTROLLER.as_bytes()),
                "windows_service_registration": false,
            })
        };
        generated.push(GeneratedArtifact {
            relative_path: format!("installers/{filename}"),
            bytes,
            evidence: artifact_evidence(
                "winget-portable-zip",
                distribution,
                Some(target),
                &content,
                &materials,
                package_metadata,
                input,
            )?,
        });
    }
    installer_yaml.push_str(&format!(
        "ManifestType: installer\nManifestVersion: {WINGET_MANIFEST_VERSION}\n"
    ));
    let version_yaml = format!(
        "# yaml-language-server: $schema=https://aka.ms/winget-manifest.version.{WINGET_MANIFEST_VERSION}.schema.json\nPackageIdentifier: {}\nPackageVersion: {}\nDefaultLocale: en-US\nManifestType: version\nManifestVersion: {WINGET_MANIFEST_VERSION}\n",
        json_quoted(&distribution.identity),
        json_quoted(&input.version),
    );
    let public_repository_url = format!("https://github.com/{}", github_source_identity(input)?);
    let public_license_url = format!(
        "{public_repository_url}/blob/{}/docs/distribution.md#license-and-source-publication-gate",
        input.tag
    );
    let short_description = if includes_runner {
        "Language-neutral native AIT CLI and runner with an inactive self-hosted server"
    } else {
        "Language-neutral native AIT CLI and inactive self-hosted server"
    };
    let locale_yaml = format!(
        "# yaml-language-server: $schema=https://aka.ms/winget-manifest.defaultLocale.{WINGET_MANIFEST_VERSION}.schema.json\nPackageIdentifier: {}\nPackageVersion: {}\nPackageLocale: en-US\nPublisher: Weita\nPublisherUrl: https://github.com/weita2026\nPackageName: ait-native\nPackageUrl: {}\nLicense: {}\nLicenseUrl: {}\nShortDescription: {short_description}\nTags:\n  - ai\n  - cli\n  - developer-tools\nManifestType: defaultLocale\nManifestVersion: {WINGET_MANIFEST_VERSION}\n",
        json_quoted(&distribution.identity),
        json_quoted(&input.version),
        json_quoted(&public_repository_url),
        json_quoted(&winget_license_expression(input, distribution)?),
        json_quoted(&public_license_url),
    );
    let manifest_files = [
        (
            format!("{}.yaml", distribution.identity),
            "winget-version-manifest",
            version_yaml.into_bytes(),
        ),
        (
            format!("{}.locale.en-US.yaml", distribution.identity),
            "winget-default-locale-manifest",
            locale_yaml.into_bytes(),
        ),
        (
            format!("{}.installer.yaml", distribution.identity),
            "winget-installer-manifest",
            installer_yaml.into_bytes(),
        ),
    ];
    for (filename, kind, bytes) in manifest_files {
        generated.push(GeneratedArtifact {
            relative_path: format!("manifests/{filename}"),
            bytes,
            evidence: artifact_evidence(
                kind,
                distribution,
                None,
                &[],
                &[],
                json!({
                    "manifest_version": WINGET_MANIFEST_VERSION,
                    "route": route,
                    "community_manifest_submission": input.release_channel == "stable",
                    "installers": installer_rows,
                }),
                input,
            )?,
        });
    }
    Ok(generated)
}

fn single_channel_distribution<'a>(
    input: &'a FamilyPackageInput,
    channel: &str,
) -> Result<&'a DistributionDefinition, String> {
    let distributions = input
        .distributions
        .iter()
        .filter(|distribution| distribution.channel == channel)
        .collect::<Vec<_>>();
    if distributions.len() != 1 {
        return Err(format!(
            "{channel} assembly requires exactly one declared distribution; found {}.",
            distributions.len()
        ));
    }
    Ok(distributions[0])
}

fn required_component<'a>(
    input: &'a FamilyPackageInput,
    component: &str,
    ecosystem: &str,
) -> Result<&'a ComponentDefinition, String> {
    let definition = input
        .components
        .get(component)
        .ok_or_else(|| format!("Frozen family is missing component {component:?}."))?;
    if definition.ecosystem != ecosystem {
        return Err(format!(
            "Frozen family component {component:?} must use ecosystem {ecosystem:?}."
        ));
    }
    Ok(definition)
}

fn metadata_header_blocks(header: &str) -> Result<Vec<(String, String)>, String> {
    let mut blocks = Vec::<(String, String)>::new();
    for line in header.lines() {
        if line.ends_with('\r') {
            return Err("Frozen Python wheel METADATA must use LF line endings.".to_string());
        }
        if line.starts_with(' ') || line.starts_with('\t') {
            let (_, block) = blocks.last_mut().ok_or_else(|| {
                "Frozen Python wheel METADATA begins with a continuation line.".to_string()
            })?;
            block.push('\n');
            block.push_str(line);
            continue;
        }
        let (name, _) = line.split_once(':').ok_or_else(|| {
            format!("Frozen Python wheel METADATA has malformed header line {line:?}.")
        })?;
        if name.is_empty()
            || !name
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
        {
            return Err(format!(
                "Frozen Python wheel METADATA has invalid field name {name:?}."
            ));
        }
        blocks.push((name.to_string(), line.to_string()));
    }
    Ok(blocks)
}

fn single_line_metadata_value<'a>(block: &'a str, field: &str) -> Result<&'a str, String> {
    if block.contains('\n') {
        return Err(format!(
            "Frozen Python wheel METADATA field {field} may not be folded."
        ));
    }
    block
        .split_once(':')
        .map(|(_, value)| value.trim())
        .ok_or_else(|| format!("Frozen Python wheel METADATA field {field} is malformed."))
}

fn validate_storefront_readme(
    readme: &str,
    exact_install: &str,
    surface: &str,
) -> Result<(), String> {
    for required in [
        "AIT turns an ordinary coding request into an isolated, sprint-bound repository",
        "individual developers and maintainers",
        exact_install,
        "ait init",
        "## What initialization provides",
        OFFICIAL_WEBSITE,
        "ait workflow ready <task-id> --apply",
        "ait workflow finish <task-id> --apply",
    ] {
        if !readme.contains(required) {
            return Err(format!(
                "{surface} storefront copy is missing {required:?}."
            ));
        }
    }
    if readme.contains("@AIT_") {
        return Err(format!(
            "{surface} storefront copy contains an unresolved release token."
        ));
    }
    for legacy_claim in ["Jira-like", "parallel AI execution", "90 seconds"] {
        if readme.contains(legacy_claim) {
            return Err(format!(
                "{surface} storefront copy preserves legacy claim {legacy_claim:?}."
            ));
        }
    }
    Ok(())
}

/// Selects the package description for `version`. Published families through
/// 1.2.1 keep the `legacy` text they recorded, so readback and repeat assembly
/// still accept them.
fn package_description(version: &str, legacy: &'static str) -> Result<&'static str, String> {
    Ok(
        if super::family_release::current_package_description_required(version)? {
            PRODUCT_DESCRIPTION
        } else {
            legacy
        },
    )
}

#[allow(clippy::too_many_arguments)]
fn rewrite_python_metadata(
    source: &[u8],
    python_version: &str,
    summary: &str,
    license_expression: &str,
    license_files: &[String],
    source_url: &str,
    documentation_url: &str,
    language_cli: bool,
) -> Result<Vec<u8>, String> {
    let text = std::str::from_utf8(source)
        .map_err(|_| "Frozen Python wheel METADATA must be UTF-8.".to_string())?;
    let (header, _) = text
        .split_once("\n\n")
        .ok_or_else(|| "Frozen Python wheel METADATA lacks its header boundary.".to_string())?;
    let blocks = metadata_header_blocks(header)?;
    let mut output = Vec::new();
    let mut metadata_version_count = 0;
    let mut name_count = 0;
    let mut version_count = 0;
    let mut summary_count = 0;
    let mut license_expression_count = 0;
    for (name, block) in blocks {
        if name.eq_ignore_ascii_case("Metadata-Version") {
            metadata_version_count += 1;
            if single_line_metadata_value(&block, "Metadata-Version")? != "2.4" {
                return Err("Frozen Python wheel must use Metadata-Version 2.4.".to_string());
            }
            output.push(block);
        } else if name.eq_ignore_ascii_case("Name") {
            name_count += 1;
            if single_line_metadata_value(&block, "Name")? != "ait-python" {
                return Err("Frozen Python wheel METADATA Name must be ait-python.".to_string());
            }
            output.push("Name: ait-native".to_string());
        } else if name.eq_ignore_ascii_case("Version") {
            version_count += 1;
            if single_line_metadata_value(&block, "Version")? != python_version {
                return Err(
                    "Frozen Python wheel METADATA Version differs from the family.".to_string(),
                );
            }
            output.push(block);
        } else if name.eq_ignore_ascii_case("Summary") {
            summary_count += 1;
            output.push(format!("Summary: {summary}"));
        } else if name.eq_ignore_ascii_case("License-Expression") {
            license_expression_count += 1;
            output.push(format!("License-Expression: {license_expression}"));
            output.extend(
                license_files
                    .iter()
                    .map(|path| format!("License-File: {path}")),
            );
        } else if !name.eq_ignore_ascii_case("License-File")
            && !name.eq_ignore_ascii_case("Project-URL")
            && !name.eq_ignore_ascii_case("Description-Content-Type")
            && !name.eq_ignore_ascii_case("Home-page")
        {
            output.push(block);
        }
    }
    if metadata_version_count != 1
        || name_count != 1
        || version_count != 1
        || summary_count != 1
        || license_expression_count != 1
    {
        return Err(
            "Frozen Python wheel METADATA must contain one metadata version, name, version, summary, and license expression."
                .to_string(),
        );
    }
    if license_files.is_empty() {
        return Err("Repacked Python wheel requires license files.".to_string());
    }
    if !source_url.starts_with("https://github.com/weita2026/ait-native/tree/")
        || !documentation_url.starts_with("https://github.com/weita2026/ait-native/blob/")
    {
        return Err("Repacked Python wheel requires exact tagged monorepo URLs.".to_string());
    }
    output.push("Description-Content-Type: text/markdown".to_string());
    output.push(format!("Project-URL: Homepage, {OFFICIAL_WEBSITE}"));
    output.push(format!("Project-URL: Quickstart, {OFFICIAL_QUICKSTART}"));
    output.push(format!("Project-URL: Source, {source_url}"));
    output.push(format!("Project-URL: Documentation, {documentation_url}"));
    output.push(format!(
        "Project-URL: Migration, {documentation_url}#public-0x-to-10-transition"
    ));
    let package_boundary = if language_cli {
        "This wheel installs the Python `ait` CLI and the admitted PyO3 binding.\nThe Python entrypoint calls named Rust domain APIs through the extension.\nStandalone native CLI, Server and Runner executables are separate products."
    } else {
        "This wheel installs the language-neutral `ait` CLI, the inactive-by-default\n`ait-server` command, and the admitted `ait-python` binding. The server starts\nonly when explicitly requested."
    };
    let closeout_path = if language_cli { "finish" } else { "land" };
    let description = format!(
        r#"# ait-native

AIT turns an ordinary coding request into an isolated, sprint-bound repository
change with validation evidence and a recoverable {closeout_path} path. It is for
individual developers and maintainers who use coding agents and want the work
to remain reviewable without inventing a workflow for every repository.

AIT is repository-language-neutral. It does not identify or change behavior
for Python, Node.js, Rust, Java, or any other project type.

Official website: <{OFFICIAL_WEBSITE}>

## Install and initialize

```sh
python -m pip install ait-native=={python_version}
ait init
```

Run `ait init` once inside the repository your coding agent will change. For
other verified installation routes, use the [official quickstart]({OFFICIAL_QUICKSTART}).

## What initialization provides

`ait init` creates repository-local authority, defaults to local operation with
sprint mode on, creates the sprint directory, and writes the effective workflow
router to `AGENTS.md`. Local work uses bound Task worktrees, Snapshots, and
atomic Task finish. The server remains off.

## Package boundary

{package_boundary}

## Local and reviewed closeout

The default local flow finishes dirty work with `ait task finish
<task-id> --message "<message>"`; clean work omits `--message`. For a reviewed
remote flow, the author prepares the selected Patchset and CI evidence with
`ait workflow ready <task-id> --apply`; a reviewer then runs
`ait workflow finish <task-id> --apply` for Review, Policy, and atomic closeout.
"#
    );
    validate_storefront_readme(
        &description,
        &format!("python -m pip install ait-native=={python_version}"),
        "PyPI",
    )?;
    Ok(format!("{}\n\n{description}", output.join("\n")).into_bytes())
}

fn rewrite_wheel_metadata(source: &[u8], tags: &str) -> Result<Vec<u8>, String> {
    let text = std::str::from_utf8(source)
        .map_err(|_| "Frozen Python wheel WHEEL metadata must be UTF-8.".to_string())?;
    let mut rows = Vec::new();
    let mut wheel_version_count = 0;
    let mut root_count = 0;
    let mut tag_count = 0;
    let mut generator_count = 0;
    for raw_line in text.lines() {
        let line = raw_line.strip_suffix('\r').unwrap_or(raw_line);
        if let Some(value) = line.strip_prefix("Wheel-Version: ") {
            wheel_version_count += 1;
            if value != "1.0" {
                return Err("Frozen Python wheel uses an unsupported Wheel-Version.".to_string());
            }
            rows.push(line.to_string());
        } else if let Some(value) = line.strip_prefix("Root-Is-Purelib: ") {
            root_count += 1;
            if value != "false" {
                return Err("Frozen Python wheel must be platform-specific.".to_string());
            }
            rows.push(line.to_string());
        } else if let Some(value) = line.strip_prefix("Tag: ") {
            tag_count += 1;
            if value != tags {
                return Err("Frozen Python wheel tag differs from its filename.".to_string());
            }
            rows.push(line.to_string());
        } else if line.starts_with("Generator: ") {
            generator_count += 1;
            rows.push("Generator: ait release package (family/v1)".to_string());
        } else if !line.is_empty() {
            rows.push(line.to_string());
        }
    }
    if wheel_version_count != 1 || root_count != 1 || tag_count != 1 || generator_count != 1 {
        return Err(
            "Frozen Python wheel WHEEL metadata must contain one version, generator, root, and tag row."
                .to_string(),
        );
    }
    Ok((rows.join("\n") + "\n").into_bytes())
}

fn pypi_wheel_identity(
    artifact: &FrozenComponentArtifact,
    python_version: &str,
    target: &str,
) -> Result<(String, String, String, String), String> {
    let source_filename = Path::new(&artifact.path)
        .file_name()
        .and_then(OsStr::to_str)
        .ok_or_else(|| "Frozen Python wheel has no portable filename.".to_string())?;
    let prefix = format!("ait_python-{python_version}-");
    let tags = source_filename
        .strip_prefix(&prefix)
        .and_then(|suffix| suffix.strip_suffix(".whl"))
        .ok_or_else(|| {
            format!(
                "Frozen Python wheel filename {source_filename:?} does not match ait-python {python_version}."
            )
        })?;
    if tags.split('-').count() != 3
        || !tags
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'))
    {
        return Err(format!("Frozen Python wheel tags {tags:?} are invalid."));
    }
    let mut tag_parts = tags.split('-');
    let python_tag = tag_parts.next().unwrap_or_default();
    let abi_tag = tag_parts.next().unwrap_or_default();
    let platform_tag = tag_parts.next().unwrap_or_default();
    if python_tag != "cp311" || abi_tag != "abi3" {
        return Err(format!(
            "Frozen Python wheel {source_filename:?} must use the product cp311-abi3 contract."
        ));
    }
    let every_platform_tag = |prefix: &str, suffix: &str| {
        platform_tag
            .split('.')
            .all(|tag| tag.starts_with(prefix) && tag.ends_with(suffix))
    };
    let platform_matches = match target {
        "aarch64-apple-darwin" => every_platform_tag("macosx_", "_arm64"),
        "x86_64-apple-darwin" => every_platform_tag("macosx_", "_x86_64"),
        "aarch64-unknown-linux-gnu" => every_platform_tag("manylinux", "_aarch64"),
        "x86_64-unknown-linux-gnu" => every_platform_tag("manylinux", "_x86_64"),
        "aarch64-pc-windows-msvc" => platform_tag == "win_arm64",
        "x86_64-pc-windows-msvc" => platform_tag == "win_amd64",
        _ => false,
    };
    if !platform_matches {
        return Err(format!(
            "Frozen Python wheel platform tag {platform_tag:?} does not match family target {target:?}."
        ));
    }
    Ok((
        source_filename.to_string(),
        format!("ait_native-{python_version}-{tags}.whl"),
        format!("ait_python-{python_version}.dist-info"),
        format!("ait_native-{python_version}.dist-info"),
    ))
}

fn validate_python_language_cli(entries: &PackageEntries, dist_info: &str) -> Result<(), String> {
    let entry_points = entries
        .get(&format!("{dist_info}/entry_points.txt"))
        .ok_or("Python language wheel requires console-script metadata.")?;
    let text = std::str::from_utf8(&entry_points.0)
        .map_err(|_| "Python console-script metadata must be UTF-8.")?;
    let mut console_scripts = false;
    let mut ait_entries = Vec::new();
    for line in text.lines().map(str::trim) {
        if line.starts_with('[') {
            console_scripts = line == "[console_scripts]";
        } else if console_scripts {
            if let Some((name, target)) = line.split_once('=') {
                if name.trim() == "ait" {
                    ait_entries.push(target.trim());
                }
            }
        }
    }
    if ait_entries != ["ait_python.cli:main"] || !entries.contains_key("ait_python/cli.py") {
        return Err(
            "Python language wheel requires the ait_python.cli:main console entry and frontend."
                .into(),
        );
    }
    let mut found_extension = false;
    for (path, (bytes, _)) in entries {
        let extension = path.strip_prefix("ait_py/ait_py.").is_some_and(|suffix| {
            !suffix.contains('/') && (path.ends_with(".so") || path.ends_with(".pyd"))
        });
        if extension {
            let format = validate_python_extension_image(bytes).map_err(|error| {
                format!("Python language wheel has an invalid extension at {path:?}: {error}")
            })?;
            if (format == object::BinaryFormat::Pe) != path.ends_with(".pyd") {
                return Err(format!(
                    "Python extension format does not match its suffix at {path:?}."
                ));
            }
            found_extension = true;
        }
        let native_image = bytes.starts_with(b"\x7fELF")
            || bytes.starts_with(b"MZ")
            || [
                [0xfe, 0xed, 0xfa, 0xce],
                [0xce, 0xfa, 0xed, 0xfe],
                [0xfe, 0xed, 0xfa, 0xcf],
                [0xcf, 0xfa, 0xed, 0xfe],
                [0xca, 0xfe, 0xba, 0xbe],
                [0xbe, 0xba, 0xfe, 0xca],
                [0xca, 0xfe, 0xba, 0xbf],
                [0xbf, 0xba, 0xfe, 0xca],
            ]
            .iter()
            .any(|magic| bytes.starts_with(magic));
        // Installers generate platform launchers from the console metadata.
        // A Python companion does not establish the identity of an executable.
        if native_image && !extension {
            return Err(format!(
                "Python language wheel contains a standalone native executable at {path:?}."
            ));
        }
        let filename = path.rsplit('/').next().unwrap_or(path);
        if matches!(
            filename,
            "ait-server" | "ait-server.exe" | "ait-runner" | "ait-runner.exe"
        ) {
            return Err(format!(
                "Python language wheel contains a standalone native command at {path:?}."
            ));
        }
    }
    if !found_extension {
        return Err("Python language wheel requires a loadable ait_py extension.".into());
    }
    Ok(())
}

fn validate_python_extension_image(bytes: &[u8]) -> Result<object::BinaryFormat, String> {
    let image = object::File::parse(bytes)
        .map_err(|error| format!("invalid native shared image: {error}"))?;
    let mach_o_bundle = match &image {
        object::File::MachO32(file) => {
            file.macho_header().filetype.get(file.endian()) == object::macho::MH_BUNDLE
        }
        object::File::MachO64(file) => {
            file.macho_header().filetype.get(file.endian()) == object::macho::MH_BUNDLE
        }
        _ => false,
    };
    if !matches!(
        image.format(),
        object::BinaryFormat::Elf | object::BinaryFormat::MachO | object::BinaryFormat::Pe
    ) || (image.kind() != object::ObjectKind::Dynamic && !mach_o_bundle)
        // ELF PIE executables share ET_DYN with libraries, but have a process entrypoint.
        || (image.format() == object::BinaryFormat::Elf && image.entry() != 0)
    {
        return Err("expected a native shared extension, not an executable.".into());
    }
    let exports = image
        .exports()
        .map_err(|error| format!("invalid native extension exports: {error}"))?;
    let initializer = if image.format() == object::BinaryFormat::MachO {
        b"_PyInit_ait_py".as_slice()
    } else {
        b"PyInit_ait_py".as_slice()
    };
    if !exports.iter().any(|export| export.name() == initializer) {
        return Err("native shared extension does not export PyInit_ait_py.".into());
    }
    Ok(image.format())
}

fn assemble_pypi(
    repo: &RepoRuntime,
    input: &FamilyPackageInput,
) -> Result<Vec<GeneratedArtifact>, String> {
    let distribution = single_channel_distribution(input, "pypi")?;
    if distribution.role != "product" || distribution.identity != "ait-native" {
        return Err("PyPI distribution must be the ait-native product.".to_string());
    }
    let language_cli = super::family_release::language_cli_bindings_required(&input.version)?;
    if language_cli {
        require_distribution_components(distribution, &["ait-python"])?;
    } else {
        require_distribution_components(distribution, &["ait", "ait-server", "ait-python"])?;
        required_component(input, "ait-server", "native")?;
    }
    require_registry_targets(distribution)?;
    let python_component = required_component(input, "ait-python", "python")?;
    required_component(input, "ait", "native")?;
    let license_expression = winget_license_expression(input, distribution)?;
    let mut generated = Vec::new();
    for target in &distribution.targets {
        let source_wheel = component_artifact(input, "ait-python", target, "python-wheel")?;
        let source_bytes = read_frozen_bytes(
            repo,
            &source_wheel.path,
            source_wheel.size_bytes,
            &source_wheel.sha256,
            "Frozen ait-python wheel",
        )?;
        let (source_filename, output_filename, source_dist_info, output_dist_info) =
            pypi_wheel_identity(&source_wheel, &python_component.version, target)?;
        let source_record = format!("{source_dist_info}/RECORD");
        let output_record = format!("{output_dist_info}/RECORD");
        let mut source_entries = read_wheel_entries(&source_bytes)?;
        validate_wheel_record(&source_entries, &source_record)?;
        if !source_entries.contains_key(&format!("{source_dist_info}/METADATA"))
            || !source_entries.contains_key(&format!("{source_dist_info}/WHEEL"))
            || !source_entries.keys().any(|path| {
                path.starts_with("ait_py/ait_py")
                    && path.ends_with(if target.ends_with("windows-msvc") {
                        ".pyd"
                    } else {
                        ".so"
                    })
            })
        {
            return Err(format!(
                "Frozen ait-python wheel {source_filename:?} lacks required binding metadata or extension."
            ));
        }
        let foreign_dist_info = source_entries.keys().any(|path| {
            path.split_once('/')
                .map(|(root, _)| root.ends_with(".dist-info") && root != source_dist_info)
                .unwrap_or(false)
        });
        if foreign_dist_info {
            return Err(
                "Frozen ait-python wheel contains more than one dist-info root.".to_string(),
            );
        }
        if language_cli {
            validate_python_language_cli(&source_entries, &source_dist_info)?;
        }
        let source_metadata = source_entries
            .get(&format!("{source_dist_info}/METADATA"))
            .map(|entry| entry.0.clone())
            .ok_or_else(|| "Frozen ait-python wheel is missing METADATA.".to_string())?;
        let source_wheel_metadata = source_entries
            .get(&format!("{source_dist_info}/WHEEL"))
            .map(|entry| entry.0.clone())
            .ok_or_else(|| "Frozen ait-python wheel is missing WHEEL metadata.".to_string())?;
        let tags = output_filename
            .strip_prefix(&format!("ait_native-{}-", python_component.version))
            .and_then(|suffix| suffix.strip_suffix(".whl"))
            .ok_or_else(|| "Generated Python wheel filename is malformed.".to_string())?;

        source_entries.remove(&source_record);
        let mut output_entries = PackageEntries::new();
        for (path, value) in source_entries {
            let output_path =
                if let Some(relative) = path.strip_prefix(&format!("{source_dist_info}/")) {
                    if relative == "METADATA" {
                        continue;
                    }
                    if relative == "WHEEL" {
                        continue;
                    }
                    if relative.starts_with("licenses/") {
                        continue;
                    }
                    format!("{output_dist_info}/{relative}")
                } else if language_cli {
                    path.strip_prefix(&format!("ait_python-{}.data/", python_component.version))
                        .map(|relative| {
                            format!("ait_native-{}.data/{relative}", python_component.version)
                        })
                        .unwrap_or(path)
                } else {
                    path
                };
            if output_entries.insert(output_path.clone(), value).is_some() {
                return Err(format!(
                    "Repacked Python wheel destination collides at {output_path:?}."
                ));
            }
        }

        // The extension contains Core code even when the native CLI component is
        // excluded from this channel's payload selectors.
        let material_components = if language_cli {
            vec!["ait".to_string(), "ait-python".to_string()]
        } else {
            distribution.components.clone()
        };
        let materials = material_for_components(input, &material_components)?;
        let mut material_projections = Vec::new();
        let mut license_files = Vec::new();
        for material in materials {
            let license_relative =
                format!("{}/{}", material.source_repository, material.declared_path);
            let destination = format!("{output_dist_info}/licenses/{license_relative}");
            let bytes = read_frozen_bytes(
                repo,
                &material.path,
                material.size_bytes,
                &material.sha256,
                "Frozen PyPI license material",
            )?;
            if output_entries
                .insert(destination.clone(), (bytes, 0o644))
                .is_some()
            {
                return Err(format!(
                    "Repacked Python wheel legal destination collides at {destination:?}."
                ));
            }
            license_files.push(license_relative);
            material_projections.push(MaterialProjection {
                source: material,
                destination,
            });
        }
        output_entries.insert(
            format!("{output_dist_info}/METADATA"),
            (
                rewrite_python_metadata(
                    &source_metadata,
                    &python_component.version,
                    package_description(&input.version, LEGACY_PRODUCT_DESCRIPTION)?,
                    &license_expression,
                    &license_files,
                    &public_source_root(input)?,
                    &format!(
                        "https://github.com/{}/blob/{}/docs/distribution.md",
                        github_source_identity(input)?,
                        input.tag
                    ),
                    language_cli,
                )?,
                0o644,
            ),
        );
        output_entries.insert(
            format!("{output_dist_info}/WHEEL"),
            (rewrite_wheel_metadata(&source_wheel_metadata, tags)?, 0o644),
        );

        let mut content = vec![ContentProjection {
            source: source_wheel.clone(),
            destination: output_filename.clone(),
        }];
        let native_commands: &[&str] = if language_cli {
            &[]
        } else {
            &["ait", "ait-server"]
        };
        for &component in native_commands {
            let source = component_artifact(input, component, target, "native-executable")?;
            let command = component_command(component, target)?;
            let destination = format!(
                "ait_native-{}.data/scripts/{command}",
                python_component.version
            );
            let bytes = read_frozen_bytes(
                repo,
                &source.path,
                source.size_bytes,
                &source.sha256,
                "Frozen PyPI native command",
            )?;
            if output_entries
                .insert(destination.clone(), (bytes, 0o755))
                .is_some()
            {
                return Err(format!(
                    "Repacked Python wheel command destination collides at {destination:?}."
                ));
            }
            content.push(ContentProjection {
                source,
                destination,
            });
        }
        let provenance_path = format!("{output_dist_info}/ait-family-provenance.json");
        output_entries.insert(
            provenance_path,
            (
                package_provenance(
                    input,
                    distribution,
                    Some(target),
                    &content,
                    &material_projections,
                )?,
                0o644,
            ),
        );
        let record_bytes = generated_wheel_record(&output_entries, &output_record)?;
        output_entries.insert(output_record.clone(), (record_bytes, 0o644));
        validate_wheel_record(&output_entries, &output_record)?;
        let binding_member_count = output_entries
            .keys()
            .filter(|path| path.starts_with("ait_py/") || path.starts_with("ait_python/"))
            .count();
        let bytes = wheel_zip_bytes(&output_entries, &output_record)?;
        generated.push(GeneratedArtifact {
            relative_path: format!("wheels/{output_filename}"),
            bytes,
            evidence: artifact_evidence(
                "python-wheel",
                distribution,
                Some(target),
                &content,
                &material_projections,
                json!({
                    "distribution": "ait-native",
                    "python_version": python_component.version,
                    "source_binding_distribution": "ait-python",
                    "source_wheel_filename": source_filename,
                    "source_wheel_sha256": source_wheel.sha256,
                    "source_wheel_size_bytes": source_wheel.size_bytes,
                    "binding_member_count": binding_member_count,
                    "wheel_record_regenerated": true,
                    "native_script_count": native_commands.len(),
                    "server_activation": "inactive",
                }),
                input,
            )?,
        });
    }
    Ok(generated)
}

#[derive(Clone, Debug)]
struct NpmAddonDefinition {
    target: String,
    os: String,
    cpu: String,
    libc: Option<String>,
    component: String,
    package: String,
    binding_repository: String,
    binding_snapshot: String,
    license: String,
    addon: String,
}

fn npm_platform(
    target: &str,
) -> Result<(&'static str, &'static str, Option<&'static str>), String> {
    match target {
        "aarch64-apple-darwin" => Ok(("darwin", "arm64", None)),
        "x86_64-apple-darwin" => Ok(("darwin", "x64", None)),
        "aarch64-unknown-linux-gnu" => Ok(("linux", "arm64", Some("glibc"))),
        "x86_64-unknown-linux-gnu" => Ok(("linux", "x64", Some("glibc"))),
        "aarch64-pc-windows-msvc" => Ok(("win32", "arm64", None)),
        "x86_64-pc-windows-msvc" => Ok(("win32", "x64", None)),
        _ => Err(format!("npm does not support family target {target:?}.")),
    }
}

fn npm_libc_matches(value: Option<&JsonValue>, expected: Option<&str>) -> bool {
    match (value, expected) {
        (Some(JsonValue::Null), None) => true,
        (Some(JsonValue::String(actual)), Some(expected)) => actual == expected,
        _ => false,
    }
}

fn exact_json_fields(value: &JsonValue, expected: &[&str], context: &str) -> Result<(), String> {
    let object = value
        .as_object()
        .ok_or_else(|| format!("{context} must be an object."))?;
    let actual = object.keys().map(String::as_str).collect::<BTreeSet<_>>();
    let expected = expected.iter().copied().collect::<BTreeSet<_>>();
    if actual != expected {
        return Err(format!(
            "{context} fields do not match the frozen npm contract."
        ));
    }
    Ok(())
}

fn validate_npm_repository(
    input: &FamilyPackageInput,
    package_json: &JsonValue,
    context: &str,
) -> Result<(), String> {
    let repository = package_json
        .get("repository")
        .ok_or_else(|| format!("{context} lacks repository metadata."))?;
    exact_json_fields(
        repository,
        &["type", "url", "directory"],
        &format!("{context} repository"),
    )?;
    let expected_url = format!(
        "git+https://github.com/{}.git",
        github_source_identity(input)?
    );
    if string_field(repository, "type").as_deref() != Some("git")
        || string_field(repository, "url").as_deref() != Some(expected_url.as_str())
        || string_field(repository, "directory").as_deref() != Some("ait-node")
    {
        return Err(format!(
            "{context} repository metadata differs from the frozen public ait-node source."
        ));
    }
    Ok(())
}

fn exact_npm_binding_fields(
    value: &JsonValue,
    fields: &[&str],
    context: &str,
) -> Result<(), String> {
    let fields = fields
        .iter()
        .copied()
        .filter(|field| {
            !matches!(*field, "binding_commit" | "binding_snapshot") || value.get(*field).is_some()
        })
        .collect::<Vec<_>>();
    exact_json_fields(value, &fields, context)
}

fn parse_npm_addon_contract(
    input: &FamilyPackageInput,
    value: &JsonValue,
) -> Result<Vec<NpmAddonDefinition>, String> {
    exact_json_fields(
        value,
        &["schema", "family_version", "top_level_package", "payloads"],
        "Frozen npm addon contract",
    )?;
    if string_field(value, "schema").as_deref() != Some("ait.node.napi-platform-packages/v2")
        || string_field(value, "family_version").as_deref() != Some(input.version.as_str())
        || string_field(value, "top_level_package").as_deref() != Some(NPM_TOP_LEVEL_PACKAGE)
    {
        return Err("Frozen npm addon contract identity or version drifted.".to_string());
    }
    let rows = value
        .get("payloads")
        .and_then(JsonValue::as_array)
        .ok_or_else(|| "Frozen npm addon contract lacks payloads.".to_string())?;
    if rows.len() != REGISTRY_TARGETS.len() {
        return Err("Frozen npm addon contract must declare exactly six addons.".to_string());
    }
    let node_component = required_component(input, "ait-node", "node")?;
    let core_component = required_component(input, "ait", "native")?;
    if node_component.source_repository != "ait-node"
        || core_component.source_repository != "ait-core"
    {
        return Err("Frozen npm addon contract requires the ait-node package and ait-core binding authorities.".to_string());
    }
    let mut definitions = Vec::new();
    let mut packages = BTreeSet::new();
    let mut targets = BTreeSet::new();
    for (index, row) in rows.iter().enumerate() {
        exact_npm_binding_fields(
            row,
            &[
                "target",
                "os",
                "cpu",
                "libc",
                "component",
                "package",
                "version",
                "binding_repository",
                "binding_commit",
                "binding_snapshot",
                "license",
                "addon",
            ],
            &format!("Frozen npm addon row {index}"),
        )?;
        if super::family_release::current_package_description_required(&input.version)?
            && row.get("binding_commit").is_none()
        {
            return Err("Current npm binding metadata requires binding_commit.".to_string());
        }
        let target = required_string_field(row, "target")?;
        let (os, cpu, libc) = npm_platform(&target)?;
        let component = "ait-node".to_string();
        let package = format!("{NPM_ADDON_PACKAGE_PREFIX}{os}-{cpu}");
        let addon = "native/ait_napi.node".to_string();
        if required_string_field(row, "os")? != os
            || required_string_field(row, "cpu")? != cpu
            || !npm_libc_matches(row.get("libc"), libc)
            || required_string_field(row, "component")? != component
            || required_string_field(row, "package")? != package
            || required_string_field(row, "version")? != input.version
            || required_string_field(row, "binding_repository")? != core_component.source_repository
            || super::family_release::family_commit_field(
                row.as_object()
                    .ok_or("npm binding metadata must be an object")?,
                "Frozen npm binding",
                "binding_commit",
                "binding_snapshot",
            )? != core_component.source_snapshot
            || required_string_field(row, "license")? != node_component.license
            || required_string_field(row, "addon")? != addon
        {
            return Err(format!(
                "Frozen npm addon row {index} differs from its family binding/target mapping."
            ));
        }
        if !packages.insert(package.clone()) || !targets.insert(target.clone()) {
            return Err("Frozen npm addon contract contains a duplicate selection.".to_string());
        }
        definitions.push(NpmAddonDefinition {
            target,
            os: os.to_string(),
            cpu: cpu.to_string(),
            libc: libc.map(str::to_string),
            component,
            package,
            binding_repository: core_component.source_repository.clone(),
            binding_snapshot: core_component.source_snapshot.clone(),
            license: node_component.license.clone(),
            addon,
        });
    }
    let expected = REGISTRY_TARGETS
        .iter()
        .map(|target| (*target).to_string())
        .collect::<BTreeSet<_>>();
    if targets != expected {
        return Err("Frozen npm addon contract does not cover the exact six targets.".to_string());
    }
    Ok(definitions)
}

fn npm_cli_control_paths(version: &str) -> Result<&'static [&'static str], String> {
    // The published 1.2.0 envelope has fourteen members. Its language CLI
    // predates the capture reader and Core-generated control metadata.
    if super::family_release::language_cli_bindings_required(version)?
        && version.split("-rc.").next() != Some("1.2.0")
    {
        Ok(&[
            "package/src/cli-capture.js",
            "package/src/cli-metadata.js",
            "package/lib/cli-control-metadata.json",
        ])
    } else {
        Ok(&[])
    }
}

fn validate_npm_envelope(
    input: &FamilyPackageInput,
    entries: &PackageEntries,
    node_materials: &[(FrozenLicenseMaterial, Vec<u8>)],
) -> Result<Vec<NpmAddonDefinition>, String> {
    let language_cli = super::family_release::language_cli_bindings_required(&input.version)?;
    let cli_control_paths = npm_cli_control_paths(&input.version)?;
    let mut runtime_paths = vec![
        "package/bin/ait.mjs",
        "package/src/contract.js",
        "package/src/errors.js",
        "package/src/index.d.ts",
        "package/src/index.js",
        "package/src/runtime.js",
    ];
    // Envelopes with Core-generated CLI controls retire the standalone SDK.
    // Historical envelopes still require and scan its runtime member.
    if cli_control_paths.is_empty() {
        runtime_paths.push("package/src/agent.js");
    }
    if language_cli {
        runtime_paths.extend(["package/src/terminal.js", "package/src/terminal-help.js"]);
    }
    runtime_paths.extend(
        cli_control_paths
            .iter()
            .copied()
            .filter(|path| path.ends_with(".js")),
    );
    let mut expected_paths = BTreeSet::from([
        "package/LICENSE".to_string(),
        "package/NOTICE".to_string(),
        "package/README.md".to_string(),
        "package/lib/npm-payload-contract.json".to_string(),
        "package/package.json".to_string(),
    ]);
    expected_paths.extend(runtime_paths.iter().map(|path| (*path).to_string()));
    expected_paths.extend(cli_control_paths.iter().map(|path| (*path).to_string()));
    if entries.keys().cloned().collect::<BTreeSet<_>>() != expected_paths {
        return Err(
            "Frozen npm envelope inventory differs from the direct Node-API contract.".to_string(),
        );
    }
    for (material, bytes) in node_materials {
        let path = format!("package/{}", material.declared_path);
        if entries.get(&path).map(|entry| entry.0.as_slice()) != Some(bytes.as_slice()) {
            return Err(format!(
                "Frozen npm envelope does not embed exact ait-node {} bytes.",
                material.material_role
            ));
        }
    }
    let package_json = parse_slice_value(
        &entries["package/package.json"].0,
        "Frozen npm envelope package.json must contain valid JSON",
    )?;
    exact_json_fields(
        &package_json,
        &[
            "name",
            "version",
            "description",
            "homepage",
            "license",
            "repository",
            "type",
            "engines",
            "bin",
            "exports",
            "types",
            "files",
            "optionalDependencies",
            "scripts",
        ],
        "Frozen npm envelope package.json",
    )?;
    let node_component = required_component(input, "ait-node", "node")?;
    let npm_description = package_description(
        &input.version,
        if cli_control_paths.is_empty() {
            LEGACY_PRODUCT_DESCRIPTION
        } else {
            LEGACY_NPM_PRODUCT_DESCRIPTION
        },
    )?;
    if string_field(&package_json, "name").as_deref() != Some(NPM_TOP_LEVEL_PACKAGE)
        || string_field(&package_json, "version").as_deref() != Some(input.version.as_str())
        || string_field(&package_json, "description").as_deref() != Some(npm_description)
        || string_field(&package_json, "homepage").as_deref() != Some(OFFICIAL_WEBSITE)
        || string_field(&package_json, "license").as_deref()
            != Some(node_component.license.as_str())
        || string_field(&package_json, "type").as_deref() != Some("module")
        || string_field(&package_json, "types").as_deref() != Some("./src/index.d.ts")
    {
        return Err(
            "Frozen npm envelope package.json is not one portable direct Node-API product."
                .to_string(),
        );
    }
    let npm_readme = std::str::from_utf8(&entries["package/README.md"].0)
        .map_err(|_| "Frozen npm envelope README must be UTF-8.".to_string())?;
    validate_storefront_readme(
        npm_readme,
        &format!(
            "npm install --global {NPM_TOP_LEVEL_PACKAGE}@{}",
            input.version
        ),
        "npm",
    )?;
    validate_npm_repository(input, &package_json, "Frozen npm envelope package.json")?;
    let engines = package_json
        .get("engines")
        .and_then(JsonValue::as_object)
        .ok_or_else(|| "Frozen npm envelope package.json lacks engines.".to_string())?;
    if engines.len() != 1 || engines.get("node").and_then(JsonValue::as_str) != Some(">=20") {
        return Err("Frozen npm envelope must require the exact Node.js >=20 runtime.".to_string());
    }
    let files = json_array_strings(package_json.get("files"), "npm package.json.files")?;
    if files.len() != 5
        || files.into_iter().collect::<BTreeSet<_>>()
            != BTreeSet::from([
                "LICENSE".to_string(),
                "NOTICE".to_string(),
                "bin/ait.mjs".to_string(),
                "lib".to_string(),
                "src".to_string(),
            ])
    {
        return Err(
            "Frozen npm envelope files differ from its direct Node-API inventory.".to_string(),
        );
    }
    let bin = package_json
        .get("bin")
        .and_then(JsonValue::as_object)
        .ok_or_else(|| "Frozen npm envelope package.json lacks command bins.".to_string())?;
    if bin.len() != 1 || bin.get("ait").and_then(JsonValue::as_str) != Some("bin/ait.mjs") {
        return Err("Frozen npm envelope must expose only the in-process ait command.".to_string());
    }
    let exports = package_json
        .get("exports")
        .and_then(JsonValue::as_object)
        .ok_or_else(|| "Frozen npm envelope package.json lacks its API export.".to_string())?;
    let root_export = exports
        .get(".")
        .ok_or_else(|| "Frozen npm envelope package.json lacks its root API export.".to_string())?;
    if exports.len() != 1 {
        return Err("Frozen npm envelope may expose only its root JS/TS API.".to_string());
    }
    exact_json_fields(
        root_export,
        &["types", "import", "default"],
        "Frozen npm root export",
    )?;
    if string_field(root_export, "types").as_deref() != Some("./src/index.d.ts")
        || string_field(root_export, "import").as_deref() != Some("./src/index.js")
        || string_field(root_export, "default").as_deref() != Some("./src/index.js")
    {
        return Err("Frozen npm envelope root API export drifted.".to_string());
    }
    let scripts = package_json
        .get("scripts")
        .and_then(JsonValue::as_object)
        .ok_or_else(|| "Frozen npm envelope package.json lacks validation scripts.".to_string())?;
    if scripts.keys().map(String::as_str).collect::<BTreeSet<_>>()
        != BTreeSet::from(["check", "native:build", "test"])
        || scripts
            .values()
            .any(|value| value.as_str().is_none_or(str::is_empty))
    {
        return Err(
            "Frozen npm envelope may contain only non-empty check and test scripts.".to_string(),
        );
    }
    for hook in ["preinstall", "install", "postinstall", "prepack"] {
        if scripts.contains_key(hook) {
            return Err(format!(
                "Frozen npm envelope contains forbidden lifecycle hook {hook:?}."
            ));
        }
    }
    let contract = parse_slice_value(
        &entries["package/lib/npm-payload-contract.json"].0,
        "Frozen npm addon contract must contain valid JSON",
    )?;
    let addons = parse_npm_addon_contract(input, &contract)?;
    let optional_dependencies = package_json
        .get("optionalDependencies")
        .and_then(JsonValue::as_object)
        .ok_or_else(|| "Frozen npm envelope lacks optional addon dependencies.".to_string())?;
    if optional_dependencies.len() != addons.len()
        || addons.iter().any(|addon| {
            optional_dependencies
                .get(&addon.package)
                .and_then(JsonValue::as_str)
                != Some(input.version.as_str())
        })
    {
        return Err(
            "Frozen npm envelope optionalDependencies differ from its addon contract.".to_string(),
        );
    }

    let mut runtime_text = String::new();
    let mut runtime_members = BTreeMap::new();
    for path in runtime_paths {
        let text = std::str::from_utf8(&entries[path].0)
            .map_err(|_| format!("Frozen npm runtime member {path:?} must be UTF-8."))?;
        runtime_text.push_str(text);
        runtime_text.push('\n');
        runtime_members.insert(
            path,
            text.split_whitespace()
                .collect::<String>()
                .to_ascii_lowercase(),
        );
    }
    let runtime = runtime_text.to_ascii_lowercase();
    for forbidden in [
        "http://",
        "https://",
        "fetch(",
        "node:http",
        "node:https",
        "node:child_process",
        "child_process",
        "spawnsync(",
        "spawn(",
        "execsync(",
        "execfile(",
        "fork(",
        "curl ",
        "wget ",
        "node-gyp",
        "node-pre-gyp",
        "node-addon-api",
        "process.dlopen",
        "pyproject.toml",
        "composer.json",
        "pom.xml",
        "cmakelists.txt",
        ".csproj",
    ] {
        if runtime.contains(forbidden) {
            return Err(format!(
                "Frozen npm runtime contains forbidden subprocess, download, build, or project-detection marker {forbidden:?}."
            ));
        }
    }
    let compact_runtime = runtime.split_whitespace().collect::<String>();
    for required in [
        "native/ait_napi.node",
        "require(addonpath)",
        "interfacenativeaddon",
    ]
    .into_iter()
    .chain(cli_control_paths.is_empty().then_some("agentclient"))
    {
        if !compact_runtime.contains(required) {
            return Err(format!(
                "Frozen npm runtime lacks required direct Node-API marker {required:?}."
            ));
        }
    }
    let exports_runtime = runtime_members["package/src/index.js"]
        .split("export{")
        .skip(1)
        .filter_map(|export| export.split_once("}from"))
        .any(|(names, module)| {
            names.split(',').any(|name| name == "nativeruntime")
                && ["'./runtime.js'", "\"./runtime.js\""]
                    .iter()
                    .any(|expected| module.starts_with(expected))
        });
    if !exports_runtime {
        return Err(
            "Frozen npm root API must re-export NativeRuntime from runtime.js.".to_string(),
        );
    }
    if language_cli {
        let required_members: &[(&str, &[&str])] = &[
            (
                "package/bin/ait.mjs",
                &["newnativeruntime()", "runterminal(process.argv.slice(2),"],
            ),
            ("package/src/runtime.js", &["exportclassnativeruntime"]),
            ("package/src/index.d.ts", &["exportclassnativeruntime"]),
            ("package/src/terminal.js", &["exportfunctionrunterminal("]),
        ];
        for &(path, markers) in required_members {
            for &marker in markers {
                if !runtime_members[path].contains(marker) {
                    return Err(format!("Frozen npm language frontend {path:?} lacks required direct Node-API marker {marker:?}."));
                }
            }
        }
    } else {
        for required in ["newnativeruntime().runcli", "runcli(args:string[]):number"] {
            if !compact_runtime.contains(required) {
                return Err(format!(
                    "Frozen npm runtime lacks required direct Node-API marker {required:?}."
                ));
            }
        }
    }
    Ok(addons)
}

fn validate_npm_addon_package(
    input: &FamilyPackageInput,
    entries: &PackageEntries,
    addon: &NpmAddonDefinition,
    node_materials: &[(FrozenLicenseMaterial, Vec<u8>)],
) -> Result<(), String> {
    let expected_paths = BTreeSet::from([
        "package/LICENSE".to_string(),
        "package/NOTICE".to_string(),
        format!("package/{}", addon.addon),
        "package/package.json".to_string(),
        "package/provenance.json".to_string(),
    ]);
    if entries.keys().cloned().collect::<BTreeSet<_>>() != expected_paths {
        return Err(format!(
            "Frozen npm addon package {} has an invalid inventory.",
            addon.package
        ));
    }
    for (material, bytes) in node_materials {
        let path = format!("package/{}", material.declared_path);
        if entries.get(&path).map(|entry| entry.0.as_slice()) != Some(bytes.as_slice()) {
            return Err(format!(
                "Frozen npm addon package {} does not embed exact ait-node {} bytes.",
                addon.package, material.material_role
            ));
        }
    }
    let addon_path = format!("package/{}", addon.addon);
    let addon_bytes = &entries[&addon_path].0;
    if addon_bytes.is_empty() {
        return Err(format!(
            "Frozen npm addon package {} contains an empty Node-API addon.",
            addon.package
        ));
    }

    let package_json = parse_slice_value(
        &entries["package/package.json"].0,
        "Frozen npm addon package.json must contain valid JSON",
    )?;
    let mut package_fields = vec![
        "name",
        "version",
        "description",
        "license",
        "repository",
        "os",
        "cpu",
        "main",
        "files",
        "aitNativeAddon",
    ];
    if addon.libc.is_some() {
        package_fields.push("libc");
    }
    exact_json_fields(
        &package_json,
        &package_fields,
        "Frozen npm addon package.json",
    )?;
    let package_libc_matches = match addon.libc.as_deref() {
        Some(libc) => {
            json_array_strings(package_json.get("libc"), "npm addon package.json.libc")?
                == vec![libc.to_string()]
        }
        None => package_json.get("libc").is_none(),
    };
    if string_field(&package_json, "name").as_deref() != Some(addon.package.as_str())
        || string_field(&package_json, "version").as_deref() != Some(input.version.as_str())
        || string_field(&package_json, "description").is_none_or(|value| value.is_empty())
        || string_field(&package_json, "license").as_deref() != Some(addon.license.as_str())
        || string_field(&package_json, "main").as_deref() != Some(addon.addon.as_str())
        || json_array_strings(package_json.get("os"), "npm addon package.json.os")?
            != vec![addon.os.clone()]
        || json_array_strings(package_json.get("cpu"), "npm addon package.json.cpu")?
            != vec![addon.cpu.clone()]
        || !package_libc_matches
    {
        return Err(format!(
            "Frozen npm addon package {} identity or platform drifted.",
            addon.package
        ));
    }
    validate_npm_repository(
        input,
        &package_json,
        &format!("Frozen npm addon package {}", addon.package),
    )?;
    let files = json_array_strings(package_json.get("files"), "npm addon package.json.files")?;
    if files.len() != 4
        || files.into_iter().collect::<BTreeSet<_>>()
            != BTreeSet::from([
                "native".to_string(),
                "provenance.json".to_string(),
                "LICENSE".to_string(),
                "NOTICE".to_string(),
            ])
    {
        return Err(format!(
            "Frozen npm addon package {} files drifted.",
            addon.package
        ));
    }
    let metadata = package_json
        .get("aitNativeAddon")
        .ok_or_else(|| "Frozen npm addon package lacks binding metadata.".to_string())?;
    exact_npm_binding_fields(
        metadata,
        &[
            "schema",
            "component",
            "target",
            "libc",
            "addon",
            "binding_repository",
            "binding_commit",
            "binding_snapshot",
        ],
        "Frozen npm addon binding metadata",
    )?;
    if super::family_release::current_package_description_required(&input.version)?
        && metadata.get("binding_commit").is_none()
    {
        return Err("Current npm binding metadata requires binding_commit.".to_string());
    }
    if string_field(metadata, "schema").as_deref() != Some("ait.node.napi-platform-addon/v2")
        || string_field(metadata, "component").as_deref() != Some(addon.component.as_str())
        || string_field(metadata, "target").as_deref() != Some(addon.target.as_str())
        || !npm_libc_matches(metadata.get("libc"), addon.libc.as_deref())
        || string_field(metadata, "addon").as_deref() != Some(addon.addon.as_str())
        || string_field(metadata, "binding_repository").as_deref()
            != Some(addon.binding_repository.as_str())
        || super::family_release::family_commit_field(
            metadata
                .as_object()
                .ok_or("npm binding metadata must be an object")?,
            "Frozen npm binding",
            "binding_commit",
            "binding_snapshot",
        )? != addon.binding_snapshot
    {
        return Err(format!(
            "Frozen npm addon package {} binding metadata drifted.",
            addon.package
        ));
    }

    let provenance = parse_slice_value(
        &entries["package/provenance.json"].0,
        "Frozen npm addon provenance must contain valid JSON",
    )?;
    exact_npm_binding_fields(
        &provenance,
        &[
            "schema",
            "family_version",
            "package",
            "target",
            "os",
            "cpu",
            "libc",
            "component",
            "package_source_repository",
            "binding_repository",
            "binding_commit",
            "binding_snapshot",
            "license",
            "license_file",
            "notice_file",
            "source_artifact",
            "installed_path",
        ],
        "Frozen npm addon provenance",
    )?;
    if super::family_release::current_package_description_required(&input.version)?
        && provenance.get("binding_commit").is_none()
    {
        return Err("Current npm binding metadata requires binding_commit.".to_string());
    }
    if string_field(&provenance, "schema").as_deref()
        != Some("ait.node.napi-platform-addon-provenance/v2")
        || string_field(&provenance, "family_version").as_deref() != Some(input.version.as_str())
        || string_field(&provenance, "package").as_deref() != Some(addon.package.as_str())
        || string_field(&provenance, "target").as_deref() != Some(addon.target.as_str())
        || string_field(&provenance, "os").as_deref() != Some(addon.os.as_str())
        || string_field(&provenance, "cpu").as_deref() != Some(addon.cpu.as_str())
        || !npm_libc_matches(provenance.get("libc"), addon.libc.as_deref())
        || string_field(&provenance, "component").as_deref() != Some(addon.component.as_str())
        || string_field(&provenance, "package_source_repository").as_deref() != Some("ait-node")
        || string_field(&provenance, "binding_repository").as_deref()
            != Some(addon.binding_repository.as_str())
        || super::family_release::family_commit_field(
            provenance
                .as_object()
                .ok_or("npm binding metadata must be an object")?,
            "Frozen npm binding",
            "binding_commit",
            "binding_snapshot",
        )? != addon.binding_snapshot
        || string_field(&provenance, "license").as_deref() != Some(addon.license.as_str())
        || string_field(&provenance, "installed_path").as_deref() != Some(addon.addon.as_str())
    {
        return Err(format!(
            "Frozen npm addon package {} provenance identity drifted.",
            addon.package
        ));
    }
    let material_by_role = node_materials
        .iter()
        .map(|(material, bytes)| (material.material_role.as_str(), (material, bytes)))
        .collect::<BTreeMap<_, _>>();
    for (field, role) in [("license_file", "license"), ("notice_file", "notice")] {
        let (material, bytes) = material_by_role
            .get(role)
            .ok_or_else(|| format!("Frozen npm addon package lacks {role} material."))?;
        let evidence = provenance
            .get(field)
            .ok_or_else(|| format!("Frozen npm addon provenance lacks {field}."))?;
        exact_json_fields(
            evidence,
            &["path", "sha256", "size_bytes"],
            &format!("Frozen npm addon provenance {field}"),
        )?;
        if string_field(evidence, "path").as_deref() != Some(material.declared_path.as_str())
            || string_field(evidence, "sha256").as_deref() != Some(sha256_hex(bytes).as_str())
            || required_u64(evidence, "size_bytes", "Frozen npm addon legal evidence")?
                != bytes.len() as u64
        {
            return Err(format!(
                "Frozen npm addon package {} {role} provenance drifted.",
                addon.package
            ));
        }
    }
    let source = provenance
        .get("source_artifact")
        .ok_or_else(|| "Frozen npm addon provenance lacks source_artifact.".to_string())?;
    exact_json_fields(
        source,
        &["sha256", "size_bytes"],
        "Frozen npm addon source artifact",
    )?;
    if string_field(source, "sha256").as_deref() != Some(sha256_hex(addon_bytes).as_str())
        || required_u64(source, "size_bytes", "Frozen npm addon source artifact")?
            != addon_bytes.len() as u64
    {
        return Err(format!(
            "Frozen npm addon package {} source digest drifted.",
            addon.package
        ));
    }
    Ok(())
}

fn assemble_npm(
    repo: &RepoRuntime,
    input: &FamilyPackageInput,
) -> Result<Vec<GeneratedArtifact>, String> {
    let distribution = single_channel_distribution(input, "npm")?;
    if distribution.role != "product" || distribution.identity != NPM_TOP_LEVEL_PACKAGE {
        return Err(format!(
            "npm distribution must be the {NPM_TOP_LEVEL_PACKAGE} product."
        ));
    }
    require_distribution_components(distribution, &["ait-node"])?;
    require_registry_targets(distribution)?;
    required_component(input, "ait", "native")?;
    let node_component = required_component(input, "ait-node", "node")?;
    if node_component.version != input.version {
        return Err("ait-node version must equal the family version.".to_string());
    }

    let envelope = portable_component_artifact(input, "ait-node", "npm-napi-envelope")?;
    let envelope_bytes = read_frozen_bytes(
        repo,
        &envelope.path,
        envelope.size_bytes,
        &envelope.sha256,
        "Frozen ait-node npm envelope",
    )?;
    let envelope_filename = Path::new(&envelope.path)
        .file_name()
        .and_then(OsStr::to_str)
        .ok_or_else(|| "Frozen npm envelope has no portable filename.".to_string())?;
    if envelope_filename != format!("{NPM_ARCHIVE_PREFIX}-{}.tgz", input.version) {
        return Err("Frozen npm envelope filename differs from the family version.".to_string());
    }
    let node_material_sources = material_for_components(input, &["ait-node".to_string()])?;
    let mut node_materials = Vec::new();
    let mut envelope_material_projections = Vec::new();
    for material in node_material_sources {
        let bytes = read_frozen_bytes(
            repo,
            &material.path,
            material.size_bytes,
            &material.sha256,
            "Frozen ait-node npm legal material",
        )?;
        envelope_material_projections.push(MaterialProjection {
            destination: format!("package/{}", material.declared_path),
            source: material.clone(),
        });
        node_materials.push((material, bytes));
    }
    let envelope_entries = read_npm_envelope_entries(&envelope_bytes)?;
    let addons = validate_npm_envelope(input, &envelope_entries, &node_materials)?;
    let envelope_content = vec![ContentProjection {
        source: envelope.clone(),
        destination: envelope_filename.to_string(),
    }];
    let mut generated = vec![GeneratedArtifact {
        relative_path: format!("packages/{envelope_filename}"),
        bytes: envelope_bytes,
        evidence: artifact_evidence(
            "npm-napi-envelope",
            distribution,
            None,
            &envelope_content,
            &envelope_material_projections,
            json!({
                "package": NPM_TOP_LEVEL_PACKAGE,
                "version": input.version,
                "preserved_frozen_bytes": true,
                "runtime_transport": "direct-napi",
                "commands": ["ait"],
                "addon_count": 6,
                "api_surface": true,
                "native_addon": true,
                "subprocess_transport": false,
                "install_hook": false,
                "runtime_download": false,
            }),
            input,
        )?,
    }];

    for addon in addons {
        let source = component_artifact(input, "ait-node", &addon.target, "npm-napi-addon")?;
        let source_bytes = read_frozen_bytes(
            repo,
            &source.path,
            source.size_bytes,
            &source.sha256,
            "Frozen npm Node-API addon package",
        )?;
        let filename = Path::new(&source.path)
            .file_name()
            .and_then(OsStr::to_str)
            .ok_or_else(|| "Frozen npm addon package has no filename.".to_string())?;
        let package_suffix = addon
            .package
            .strip_prefix(NPM_ADDON_PACKAGE_PREFIX)
            .ok_or_else(|| {
                "Frozen npm addon package is outside the supported scope.".to_string()
            })?;
        let expected_filename = format!(
            "{NPM_ARCHIVE_PREFIX}-{package_suffix}-{}.tgz",
            input.version
        );
        if filename != expected_filename {
            return Err(format!(
                "Frozen npm addon filename for {} differs from the family version.",
                addon.target
            ));
        }
        let addon_entries = read_npm_envelope_entries(&source_bytes)?;
        validate_npm_addon_package(input, &addon_entries, &addon, &node_materials)?;
        let content = vec![ContentProjection {
            source: source.clone(),
            destination: filename.to_string(),
        }];
        let material_projections = node_materials
            .iter()
            .map(|(material, _)| MaterialProjection {
                source: material.clone(),
                destination: format!("package/{}", material.declared_path),
            })
            .collect::<Vec<_>>();
        generated.push(GeneratedArtifact {
            relative_path: format!("packages/{filename}"),
            bytes: source_bytes,
            evidence: artifact_evidence(
                "npm-napi-addon",
                distribution,
                Some(&addon.target),
                &content,
                &material_projections,
                json!({
                    "package": addon.package,
                    "version": input.version,
                    "os": addon.os,
                    "cpu": addon.cpu,
                    "libc": addon.libc,
                    "implementation_only": true,
                    "public_command": false,
                    "runtime_transport": "direct-napi",
                    "binding_repository": addon.binding_repository,
                    "binding_commit": crate::commit_identity::public_commit_id(&addon.binding_snapshot).as_ref(),
                    "installed_addon": addon.addon,
                    "api_surface": true,
                    "native_addon": true,
                    "subprocess_transport": false,
                    "preserved_frozen_bytes": true,
                    "install_hook": false,
                    "runtime_download": false,
                }),
                input,
            )?,
        });
    }
    if generated.len() != 7 {
        return Err("npm assembly must produce one envelope and six addon tarballs.".to_string());
    }
    Ok(generated)
}

fn distribution_json(distribution: &DistributionDefinition) -> JsonValue {
    json!({
        "channel": distribution.channel,
        "role": distribution.role,
        "identity": distribution.identity,
        "components": distribution.components,
        "targets": distribution.targets,
    })
}

fn channel_route(input: &FamilyPackageInput, channel: &str) -> JsonValue {
    match channel {
        "homebrew" => json!({
            "channel": if input.release_channel == "rc" { "rc" } else { "stable" },
            "stable_formula_mutation": input.release_channel == "stable",
        }),
        "apt" => json!({
            "suite": if input.release_channel == "rc" { "testing" } else { "stable" },
        }),
        "winget" => json!({
            "route": if input.release_channel == "rc" { "validation" } else { "community" },
            "community_manifest_submission": input.release_channel == "stable",
        }),
        "pypi" => json!({
            "repository": "pypi",
            "prerelease": input.release_channel == "rc",
        }),
        "npm" => json!({
            "dist_tag": if input.release_channel == "rc" { "rc" } else { "latest" },
        }),
        _ => json!({}),
    }
}

fn package_root_relative(release_id: &str, channel: &str) -> String {
    format!("dist/{release_id}/packages/{channel}")
}

fn exact_output_files(root: &Path) -> Result<BTreeSet<String>, String> {
    let root_metadata = fs::symlink_metadata(root).map_err(io_error)?;
    if root_metadata.file_type().is_symlink() || !root_metadata.is_dir() {
        return Err("Family channel package root must be a real directory.".to_string());
    }
    let mut files = BTreeSet::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(directory) = stack.pop() {
        for entry in fs::read_dir(&directory).map_err(io_error)? {
            let entry = entry.map_err(io_error)?;
            let path = entry.path();
            let metadata = fs::symlink_metadata(&path).map_err(io_error)?;
            if metadata.file_type().is_symlink() {
                return Err(format!(
                    "Family channel package output contains a symbolic link: {}.",
                    path.display()
                ));
            }
            if metadata.is_dir() {
                stack.push(path);
            } else if metadata.is_file() {
                let relative = path
                    .strip_prefix(root)
                    .map_err(|error| error.to_string())?
                    .to_string_lossy()
                    .replace('\\', "/");
                safe_relative_path(&relative, "Family channel output path")?;
                files.insert(relative);
            } else {
                return Err(format!(
                    "Family channel package output contains an unsupported filesystem entry: {}.",
                    path.display()
                ));
            }
        }
    }
    Ok(files)
}

fn validate_output_bytes(root: &Path, expected: &BTreeMap<String, Vec<u8>>) -> Result<(), String> {
    let actual_files = exact_output_files(root)?;
    let expected_files = expected.keys().cloned().collect::<BTreeSet<_>>();
    if actual_files != expected_files {
        return Err(format!(
            "Existing family channel package inventory differs (missing: {:?}; extra: {:?}).",
            expected_files.difference(&actual_files).collect::<Vec<_>>(),
            actual_files.difference(&expected_files).collect::<Vec<_>>()
        ));
    }
    for (relative, expected_bytes) in expected {
        let path = root.join(safe_relative_path(relative, "Expected output path")?);
        let metadata = fs::symlink_metadata(&path).map_err(io_error)?;
        if metadata.file_type().is_symlink() || !metadata.is_file() {
            return Err(format!(
                "Family channel output {relative:?} is not a regular file."
            ));
        }
        let actual = fs::read(&path).map_err(io_error)?;
        if actual != *expected_bytes {
            return Err(format!(
                "Existing family channel output {relative:?} differs from deterministic assembly."
            ));
        }
    }
    Ok(())
}

fn write_family_package_output(
    repo: &RepoRuntime,
    input: &FamilyPackageInput,
    channel: &str,
    mut generated: Vec<GeneratedArtifact>,
) -> Result<JsonValue, String> {
    if generated.is_empty() {
        return Err(format!("{channel} assembly produced no package artifacts."));
    }
    generated.sort_by(|left, right| left.relative_path.cmp(&right.relative_path));
    let mut seen_paths = BTreeSet::new();
    let final_prefix = package_root_relative(&input.release_id, channel);
    let mut artifact_rows = Vec::new();
    let mut package_files = BTreeMap::new();
    for artifact in generated {
        safe_relative_path(&artifact.relative_path, "Generated package path")?;
        if !seen_paths.insert(artifact.relative_path.clone()) {
            return Err(format!(
                "Channel assembly produced duplicate output path {:?}.",
                artifact.relative_path
            ));
        }
        let mut evidence = artifact.evidence;
        let object = evidence
            .as_object_mut()
            .ok_or_else(|| "Generated artifact evidence must be an object.".to_string())?;
        object.insert(
            "path".to_string(),
            json!(format!("{final_prefix}/{}", artifact.relative_path)),
        );
        object.insert("sha256".to_string(), json!(sha256_hex(&artifact.bytes)));
        object.insert("size_bytes".to_string(), json!(artifact.bytes.len()));
        artifact_rows.push(evidence);
        package_files.insert(artifact.relative_path, artifact.bytes);
    }
    let selected_distributions = input
        .distributions
        .iter()
        .filter(|distribution| distribution.channel == channel)
        .map(distribution_json)
        .collect::<Vec<_>>();
    let created_at = input.epoch.to_string();
    let receipt = json!({
        "contract": FAMILY_PACKAGE_CONTRACT,
        "command": "release package",
        "release_id": input.release_id,
        "version": input.version,
        "release_channel": input.release_channel,
        "channel": channel,
        "tag": input.tag,
        "commit_id": crate::commit_identity::public_commit_id(&input.snapshot_id).as_ref(),
        "status": "assembled",
        "source_date_epoch": input.epoch,
        "family_manifest_sha256": input.family_manifest_sha256,
        "frozen_manifest_sha256": input.frozen_manifest_sha256,
        "frozen_checksum_sha256": input.frozen_checksum_sha256,
        "distributions": selected_distributions,
        "route": channel_route(input, channel),
        "artifacts": artifact_rows,
        "artifact_count": package_files.len(),
        "checksum_path": format!("{final_prefix}/{PACKAGE_CHECKSUM_FILENAME}"),
        "checks": [
            {"check_id": "frozen_family", "status": "pass", "blocking": false},
            {"check_id": "component_digest_preservation", "status": "pass", "blocking": false},
            {"check_id": "license_material", "status": "pass", "blocking": false},
            {"check_id": "package_inventory", "status": "pass", "blocking": false},
            {"check_id": "deterministic_assembly", "status": "pass", "blocking": false},
            {"check_id": "public_mutation", "status": "pass", "blocking": false},
        ],
        "check_summary": {
            "total": 6,
            "passed": 6,
            "failed": 0,
            "blocking": 0,
            "decision": "pass",
        },
        "mutation": {
            "component_rebuild": false,
            "credentials_loaded": false,
            "signing": false,
            "tag_write": false,
            "registry_write": false,
            "public_publish": false,
            "service_start": false,
            "service_enable": false,
            "service_registration": false,
            "server_authority_initialization": false,
        },
        "created_at": created_at,
        "updated_at": created_at,
        "next_action": {
            "code": "protected_channel_validation",
            "detail": "Validate and sign these exact bytes in protected CI, then publish without rebuilding only after explicit endpoint approval.",
        },
    });
    let receipt_bytes = encode_value_pretty_with_newline_error_string(&receipt)?.into_bytes();
    package_files.insert(PACKAGE_RECEIPT_FILENAME.to_string(), receipt_bytes);
    let checksum_text = package_files
        .iter()
        .map(|(path, bytes)| format!("{}  {path}", sha256_hex(bytes)))
        .collect::<Vec<_>>()
        .join("\n")
        + "\n";
    package_files.insert(
        PACKAGE_CHECKSUM_FILENAME.to_string(),
        checksum_text.into_bytes(),
    );

    let final_root = repo
        .workspace_root()
        .join("dist")
        .join(&input.release_id)
        .join("packages")
        .join(channel);
    if fs::symlink_metadata(&final_root).is_ok() {
        validate_output_bytes(&final_root, &package_files)?;
        return Ok(receipt);
    }
    let parent = final_root
        .parent()
        .ok_or_else(|| "Family package output has no parent directory.".to_string())?;
    fs::create_dir_all(parent).map_err(io_error)?;
    let staging = TempDirBuilder::new()
        .prefix(".ait-family-package-")
        .tempdir_in(parent)
        .map_err(io_error)?;
    for (relative, bytes) in &package_files {
        let path = staging
            .path()
            .join(safe_relative_path(relative, "Package staging path")?);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(io_error)?;
        }
        fs::write(&path, bytes).map_err(io_error)?;
    }
    fs::rename(staging.path(), &final_root).map_err(|error| {
        format!("Failed to atomically activate {channel} family package output: {error}")
    })?;
    drop(staging);
    validate_output_bytes(&final_root, &package_files)?;
    Ok(receipt)
}

pub fn family_release_package(
    repo: &RepoRuntime,
    release_id: &str,
    channel: &str,
    public_source_root: Option<&Path>,
) -> Result<JsonValue, String> {
    let input = parse_family_package_input(repo, release_id, channel, public_source_root)?;
    let generated = match channel {
        "homebrew" => assemble_homebrew(repo, &input)?,
        "apt" => assemble_apt(repo, &input)?,
        "winget" => assemble_winget(repo, &input)?,
        "pypi" => assemble_pypi(repo, &input)?,
        "npm" => assemble_npm(repo, &input)?,
        _ => return Err(format!("Unsupported family package channel {channel:?}.")),
    };
    write_family_package_output(repo, &input, channel, generated)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_product_component_contract_is_versioned_and_fingerprints_the_exception() {
        let distribution = |components: &[&str]| DistributionDefinition {
            channel: "homebrew".to_string(),
            role: "product".to_string(),
            identity: "ait-native".to_string(),
            components: components
                .iter()
                .map(|value| (*value).to_string())
                .collect(),
            targets: Vec::new(),
        };

        let mut input = npm_validation_input();
        input.version = "1.0.1".to_string();
        input.release_channel = "stable".to_string();
        input.tag = "v1.0.1".to_string();
        assert!(
            !require_native_product_components(&input, &distribution(&["ait", "ait-server"]),)
                .unwrap()
        );

        input.version = "1.1.1".to_string();
        input.tag = "v1.1.1".to_string();
        assert!(
            require_native_product_components(&input, &distribution(&["ait", "ait-server"]),)
                .unwrap_err()
                .contains("must bundle ait, ait-server, and ait-runner")
        );
        assert!(require_native_product_components(
            &input,
            &distribution(&["ait", "ait-server", "ait-runner"]),
        )
        .unwrap());

        input.release_id = PUBLISHED_LEGACY_NATIVE_BUNDLE_RELEASE_ID.to_string();
        input.version = "1.1.0".to_string();
        input.tag = "v1.1.0".to_string();
        input.snapshot_id = "SNP-1D024C5B512C".to_string();
        input.family_manifest_sha256 =
            "e85722913ed6724eb8f9cbb56fc2fd4a84ebcaad9fa84acb2e2971b2cc6c87fd".to_string();
        input.frozen_manifest_sha256 =
            PUBLISHED_LEGACY_NATIVE_BUNDLE_FROZEN_MANIFEST_SHA256.to_string();
        assert!(
            !require_native_product_components(&input, &distribution(&["ait", "ait-server"]),)
                .unwrap()
        );
        input.snapshot_id = "SNP-FFFFFFFFFFFF".to_string();
        assert!(
            require_native_product_components(&input, &distribution(&["ait", "ait-server"]),)
                .is_err()
        );
        assert!(
            require_native_product_components(&input, &distribution(&["ait", "ait-runner"]))
                .unwrap_err()
                .contains("invalid product component set")
        );
    }

    fn npm_validation_input() -> FamilyPackageInput {
        let components = BTreeMap::from([
            (
                "ait".to_string(),
                ComponentDefinition {
                    id: "ait".to_string(),
                    source_repository: "ait-core".to_string(),
                    source_snapshot: "SNP-111111111111".to_string(),
                    ecosystem: "native".to_string(),
                    license: "Apache-2.0".to_string(),
                    version: "1.0.0-rc.2".to_string(),
                },
            ),
            (
                "ait-node".to_string(),
                ComponentDefinition {
                    id: "ait-node".to_string(),
                    source_repository: "ait-node".to_string(),
                    source_snapshot: "SNP-222222222222".to_string(),
                    ecosystem: "node".to_string(),
                    license: "Apache-2.0".to_string(),
                    version: "1.0.0-rc.2".to_string(),
                },
            ),
        ]);
        FamilyPackageInput {
            release_id: "REL-FAM-TEST".to_string(),
            version: "1.0.0-rc.2".to_string(),
            release_channel: "rc".to_string(),
            tag: "v1.0.0-rc.2".to_string(),
            snapshot_id: "SNP-333333333333".to_string(),
            epoch: 1,
            family_manifest_sha256: "a".repeat(64),
            frozen_manifest_sha256: "b".repeat(64),
            frozen_checksum_sha256: "c".repeat(64),
            components,
            distributions: vec![DistributionDefinition {
                channel: "github".to_string(),
                role: "product".to_string(),
                identity: "weita2026/ait-native".to_string(),
                components: vec!["ait".to_string(), "ait-node".to_string()],
                targets: Vec::new(),
            }],
            artifacts: Vec::new(),
            license_material: Vec::new(),
        }
    }

    fn npm_validation_materials() -> Vec<(FrozenLicenseMaterial, Vec<u8>)> {
        [("license", "LICENSE"), ("notice", "NOTICE")]
            .into_iter()
            .map(|(role, path)| {
                let bytes = format!("ait-node:{role}\n").into_bytes();
                (
                    FrozenLicenseMaterial {
                        source_repository: "ait-node".to_string(),
                        source_snapshot: "SNP-222222222222".to_string(),
                        material_role: role.to_string(),
                        declared_path: path.to_string(),
                        path: format!("frozen/{path}"),
                        sha256: sha256_hex(&bytes),
                        size_bytes: bytes.len() as u64,
                    },
                    bytes,
                )
            })
            .collect()
    }

    fn npm_validation_entries() -> PackageEntries {
        let mut optional_dependencies = serde_json::Map::new();
        let mut payloads = Vec::new();
        for target in REGISTRY_TARGETS {
            let (os, cpu, libc) = npm_platform(target).unwrap();
            let package = format!("{NPM_ADDON_PACKAGE_PREFIX}{os}-{cpu}");
            optional_dependencies.insert(package.clone(), json!("1.0.0-rc.2"));
            payloads.push(json!({
                "target": target,
                "os": os,
                "cpu": cpu,
                "libc": libc,
                "component": "ait-node",
                "package": package,
                "version": "1.0.0-rc.2",
                "binding_repository": "ait-core",
                "binding_snapshot": "SNP-111111111111",
                "license": "Apache-2.0",
                "addon": "native/ait_napi.node",
            }));
        }
        let package = json!({
            "name": NPM_TOP_LEVEL_PACKAGE,
            "version": "1.0.0-rc.2",
            "description": LEGACY_PRODUCT_DESCRIPTION,
            "homepage": OFFICIAL_WEBSITE,
            "license": "Apache-2.0",
            "repository": {
                "type": "git",
                "url": "git+https://github.com/weita2026/ait-native.git",
                "directory": "ait-node"
            },
            "type": "module",
            "engines": {"node": ">=20"},
            "bin": {"ait": "bin/ait.mjs"},
            "exports": {
                ".": {
                    "types": "./src/index.d.ts",
                    "import": "./src/index.js",
                    "default": "./src/index.js"
                }
            },
            "types": "./src/index.d.ts",
            "files": ["bin/ait.mjs", "lib", "src", "LICENSE", "NOTICE"],
            "optionalDependencies": optional_dependencies,
            "scripts": {
                "native:build": "node scripts/native-build.mjs build",
                "test": "node --test",
                "check": "node --check src/runtime.js"
            }
        });
        let contract = json!({
            "schema": "ait.node.napi-platform-packages/v2",
            "family_version": "1.0.0-rc.2",
            "top_level_package": NPM_TOP_LEVEL_PACKAGE,
            "payloads": payloads,
        });
        PackageEntries::from([
            (
                "package/LICENSE".to_string(),
                (b"ait-node:license\n".to_vec(), 0o644),
            ),
            (
                "package/NOTICE".to_string(),
                (b"ait-node:notice\n".to_vec(), 0o644),
            ),
            (
                "package/README.md".to_string(),
                (
                    b"# ait-native\n\nAIT turns an ordinary coding request into an isolated, sprint-bound repository change with validation evidence. It is for individual developers and maintainers who use coding agents.\n\nOfficial website: <https://ait-native.dev/>\n\n## Install and initialize\n\n```sh\nnpm install --global @wa120/ait-native@1.0.0-rc.2\nait init\n```\n\n## What initialization provides\n\nRepository-local authority, a generated AGENTS.md workflow, and an inactive server boundary.\n\n## Local and reviewed closeout\n\nAuthors run `ait workflow ready <task-id> --apply`; reviewers run `ait workflow finish <task-id> --apply`.\n\n## Upgrading from 0.x\n\nThere is no `ait install` command in 1.0. Install or upgrade `ait-native` through your selected package manager, then run `ait init` only for a new 1.0 repository authority.\n"
                        .to_vec(),
                    0o644,
                ),
            ),
            (
                "package/bin/ait.mjs".to_string(),
                (
                    b"new NativeRuntime().runCli(process.argv.slice(2));\n".to_vec(),
                    0o755,
                ),
            ),
            (
                "package/lib/npm-payload-contract.json".to_string(),
                (serde_json::to_vec(&contract).unwrap(), 0o644),
            ),
            (
                "package/package.json".to_string(),
                (serde_json::to_vec(&package).unwrap(), 0o644),
            ),
            (
                "package/src/agent.js".to_string(),
                (b"export class AgentClient {}\n".to_vec(), 0o644),
            ),
            (
                "package/src/contract.js".to_string(),
                (b"export const contract = 'v1';\n".to_vec(), 0o644),
            ),
            (
                "package/src/errors.js".to_string(),
                (b"export class NativeError extends Error {}\n".to_vec(), 0o644),
            ),
            (
                "package/src/index.d.ts".to_string(),
                (
                    b"export interface NativeAddon { runCli(args: string[]): number; }\n"
                        .to_vec(),
                    0o644,
                ),
            ),
            (
                "package/src/index.js".to_string(),
                (b"export { NativeRuntime } from './runtime.js';\n".to_vec(), 0o644),
            ),
            (
                "package/src/runtime.js".to_string(),
                (
                    b"const addonPath = 'native/ait_napi.node';\nconst addon = require(addonPath);\nexport class NativeRuntime { runCli(args) { return addon.runCli(args); } }\n"
                        .to_vec(),
                    0o644,
                ),
            ),
        ])
    }

    fn npm_language_validation_fixture() -> (FamilyPackageInput, PackageEntries) {
        let mut input = npm_validation_input();
        input.version = "1.2.0".to_string();
        input.release_channel = "stable".to_string();
        input.tag = "v1.2.0".to_string();
        for component in input.components.values_mut() {
            component.version.clone_from(&input.version);
        }
        let mut entries = npm_validation_entries();
        for path in [
            "package/package.json",
            "package/lib/npm-payload-contract.json",
            "package/README.md",
        ] {
            let bytes = &mut entries.get_mut(path).unwrap().0;
            *bytes = String::from_utf8(bytes.clone())
                .unwrap()
                .replace("1.0.0-rc.2", "1.2.0")
                .into_bytes();
        }
        for (path, text) in [
            ("package/bin/ait.mjs", "import { NativeRuntime } from '../src/index.js';\nimport { runTerminal } from '../src/terminal.js';\nconst runtime = new NativeRuntime();\nprocess.exitCode = runTerminal(process.argv.slice(2), { runtime });\n"),
            ("package/src/index.js", "export {\n  requiredAddonExports,\n  NativeRuntime,\n} from \"./runtime.js\";\n"),
            ("package/src/runtime.js", "const addonPath = 'native/ait_napi.node';\nconst addon = require(addonPath);\nexport class NativeRuntime {\n  resolveCallable(name) { return addon[name]; }\n  version() { return this.resolveCallable('version')(); }\n}\n"),
            ("package/src/index.d.ts", "export interface NativeAddon { version(): string; }\nexport class NativeRuntime {\n  version(): string;\n  resolveCallable(name: keyof NativeAddon | string): (...args: unknown[]) => unknown;\n}\n"),
            ("package/src/terminal.js", "export function runTerminal(args, { runtime }) {\n  if (args[0] === '--version') process.stdout.write(runtime.version());\n  return 0;\n}\n"),
            ("package/src/terminal-help.js", "export function terminalHelp() { return 'Usage: ait'; }\n"),
        ] {
            let mode = if path == "package/bin/ait.mjs" { 0o755 } else { 0o644 };
            entries.insert(path.to_string(), (text.as_bytes().to_vec(), mode));
        }
        (input, entries)
    }

    fn npm_current_storefront_fixture() -> (FamilyPackageInput, PackageEntries) {
        let (mut input, mut entries) = npm_language_validation_fixture();
        entries.remove("package/src/agent.js");
        input.version = "1.2.1".to_string();
        input.tag = "v1.2.1".to_string();
        for component in input.components.values_mut() {
            component.version.clone_from(&input.version);
        }
        for path in [
            "package/package.json",
            "package/lib/npm-payload-contract.json",
            "package/README.md",
        ] {
            let bytes = &mut entries.get_mut(path).unwrap().0;
            *bytes = String::from_utf8(bytes.clone())
                .unwrap()
                .replace("1.2.0", "1.2.1")
                .into_bytes();
        }
        for (path, text) in [
            ("package/src/cli-capture.js", "export function readCliCapture(capture) { return capture; }\n"),
            ("package/src/cli-metadata.js", "export function loadCliMetadata() { return {}; }\n"),
            ("package/lib/cli-control-metadata.json", "{\"schema\":\"ait.language-cli-inventory/v1\",\"result_contract\":\"ait-cli-result/v2\"}\n"),
        ] {
            entries.insert(path.to_string(), (text.as_bytes().to_vec(), 0o644));
        }
        let mut package: JsonValue =
            serde_json::from_slice(&entries["package/package.json"].0).unwrap();
        // Published 1.2.1 envelopes recorded the legacy one-liner.
        package["description"] = json!(LEGACY_NPM_PRODUCT_DESCRIPTION);
        entries.get_mut("package/package.json").unwrap().0 = serde_json::to_vec(&package).unwrap();
        // Current copy from the original 1.2.1 portable Node component envelope.
        entries.get_mut("package/README.md").unwrap().0 = r#"# ait-native

AIT turns an ordinary coding request into an isolated, sprint-bound repository
change with validation evidence and a recoverable closeout path. It is for
individual developers and maintainers who use coding agents and want the work
to remain reviewable without inventing a workflow for every repository.

AIT is repository-language-neutral. It does not detect or change behavior for
Python, Node.js, Rust, Java, or any other project type.

Official website: <https://ait-native.dev/>

## Install and initialize

```sh
npm install --global @wa120/ait-native@1.2.1
ait init
```

Run `ait init` once inside the repository your coding agent will change. Then
ask for the outcome normally; for example, “Update the login flow, preserve
public behavior, and add the relevant tests.”

## What initialization provides

- Repository-local AIT authority and a generated `AGENTS.md` workflow router.
- Sprint-backed Task creation and a dedicated worktree for each code change.
- Snapshots, validation evidence, regression attribution through `ait blame`,
  and recoverable Task finish closeout.
- An inactive server boundary: local work does not require a running
  `ait-server`.

The generated `AGENTS.md` block is authoritative for the repository. Describe
the result to your coding agent normally; it reads that contract and follows
the configured local or reviewed closeout path.

For a reviewed remote flow, the author prepares the exact Patchset with
`ait workflow ready <task-id> --apply`; the reviewer records the decision
and finishes it with `ait workflow finish <task-id> --apply`.

## Node.js API

`@wa120/ait-native` also provides the direct in-process Node-API binding for
the Rust-owned AIT runtime. JavaScript and TypeScript load the package-owned
`native/ait_napi.node`; the package does not launch an `ait` executable.

```js
import { NativeRuntime } from "@wa120/ait-native";

const ait = new NativeRuntime();
console.log(ait.bindingInfo());
console.log(ait.taskWorkflowConfigShow("/path/to/repository"));
```

Chat integrations are retired in AIT 1.2.0. The old `AgentClient`,
`AgentCapabilities`, runtime methods and native symbols remain available for
compatibility. Chat calls throw an error containing
`Chat integrations are retired in AIT 1.2.0` through the existing native error
channel. Binding metadata advertises only `ait-core`; loading it does not probe
chat capabilities. Core CLI and Agent Teams remain available in process.

## Package boundary

The package installs one `ait` JavaScript CLI backed by the same addon.
JavaScript parses terminal arguments and calls named N-API functions. It does
not forward arguments to Rust CLI parsing or dispatch. `ait-server`
is distributed separately and is not part of npm. Runtime code does not use
install hooks, downloads, project-language detection, or `child_process`
transport.

The source authority for the language CLI boundary is
`ait-core/docs/product.md#language-cli-binding-contract`. Existing command
syntax, text/JSON output, errors and exit codes remain part of that contract.

The complete product, platform, source, and licensing contract is published
at <https://github.com/weita2026/ait-native/blob/main/docs/distribution.md>.
"#
        .as_bytes()
        .to_vec();
        (input, entries)
    }

    #[test]
    fn npm_current_storefront_admits_copy_without_retired_upgrade_section() {
        let (input, entries) = npm_current_storefront_fixture();
        let materials = npm_validation_materials();
        assert_eq!(entries.len(), 16);
        assert_npm_language_inventory_controls(&input, &entries, &materials);
        assert_npm_language_frontend_controls(&input, &entries, &materials);
        let readme = std::str::from_utf8(&entries["package/README.md"].0).unwrap();
        assert!(!readme.contains("## Upgrading from 0.x"));
        assert!(!readme.contains("`ait install`"));
        assert_eq!(
            validate_npm_envelope(&input, &entries, &materials)
                .unwrap()
                .len(),
            REGISTRY_TARGETS.len()
        );
    }

    #[test]
    fn npm_current_envelope_rejects_retired_agent_payload() {
        let (input, mut entries) = npm_current_storefront_fixture();
        let materials = npm_validation_materials();
        assert_eq!(entries.len(), 16);
        assert!(!entries.contains_key("package/src/agent.js"));
        entries.insert(
            "package/src/agent.js".to_string(),
            (b"export class AgentClient {}\n".to_vec(), 0o644),
        );
        assert!(validate_npm_envelope(&input, &entries, &materials)
            .unwrap_err()
            .contains("inventory differs"));
    }

    fn with_npm_description(entries: &PackageEntries, description: &str) -> PackageEntries {
        let mut entries = entries.clone();
        let mut package: JsonValue =
            serde_json::from_slice(&entries["package/package.json"].0).unwrap();
        package["description"] = json!(description);
        entries.get_mut("package/package.json").unwrap().0 = serde_json::to_vec(&package).unwrap();
        entries
    }

    /// The first family after the published 1.2.1 boundary.
    fn npm_next_family_fixture() -> (FamilyPackageInput, PackageEntries) {
        let (mut input, mut entries) = npm_current_storefront_fixture();
        // Exercise the canonical contract boundary even in a historical-version build.
        input.version = "1.2.2".to_string();
        input.tag = format!("v{}", input.version);
        for component in input.components.values_mut() {
            component.version.clone_from(&input.version);
        }
        for path in [
            "package/package.json",
            "package/lib/npm-payload-contract.json",
            "package/README.md",
        ] {
            let bytes = &mut entries.get_mut(path).unwrap().0;
            *bytes = String::from_utf8(bytes.clone())
                .unwrap()
                .replace("1.2.1", &input.version)
                .into_bytes();
        }
        let contract_bytes = &mut entries
            .get_mut("package/lib/npm-payload-contract.json")
            .unwrap()
            .0;
        let mut contract: JsonValue = serde_json::from_slice(contract_bytes).unwrap();
        for row in contract["payloads"].as_array_mut().unwrap() {
            let object = row.as_object_mut().unwrap();
            let legacy = object.remove("binding_snapshot").unwrap();
            object.insert(
                "binding_commit".to_string(),
                json!(crate::commit_identity::public_commit_id(legacy.as_str().unwrap()).as_ref()),
            );
        }
        *contract_bytes = serde_json::to_vec(&contract).unwrap();
        (input, with_npm_description(&entries, PRODUCT_DESCRIPTION))
    }

    #[test]
    fn package_description_boundary_freezes_published_families_through_1_2_1() {
        let cases: JsonValue = serde_json::from_str(include_str!(
            "../../../../testdata/package_description_versions.json"
        ))
        .unwrap();
        let valid: Vec<(String, bool)> = serde_json::from_value(cases["valid"].clone()).unwrap();
        for (version, current) in valid {
            let expected = if current {
                PRODUCT_DESCRIPTION
            } else {
                LEGACY_PRODUCT_DESCRIPTION
            };
            assert_eq!(
                package_description(&version, LEGACY_PRODUCT_DESCRIPTION),
                Ok(expected),
                "{version}"
            );
        }
        for invalid in cases["invalid"].as_array().unwrap() {
            assert!(
                package_description(invalid.as_str().unwrap(), LEGACY_PRODUCT_DESCRIPTION).is_err()
            );
        }
        // Package summaries must show the whole sentence.
        assert!(PRODUCT_DESCRIPTION.is_ascii() && PRODUCT_DESCRIPTION.len() <= 120);
    }

    #[test]
    fn published_npm_envelopes_keep_their_recorded_description() {
        let materials = npm_validation_materials();
        for ((input, entries), recorded) in [
            (
                (npm_validation_input(), npm_validation_entries()),
                LEGACY_PRODUCT_DESCRIPTION,
            ),
            (
                npm_language_validation_fixture(),
                LEGACY_PRODUCT_DESCRIPTION,
            ),
            (
                npm_current_storefront_fixture(),
                LEGACY_NPM_PRODUCT_DESCRIPTION,
            ),
            (npm_next_family_fixture(), PRODUCT_DESCRIPTION),
        ] {
            let version = &input.version;
            validate_npm_envelope(&input, &entries, &materials)
                .unwrap_or_else(|error| panic!("{version}: {error}"));
            for other in [
                PRODUCT_DESCRIPTION,
                LEGACY_NPM_PRODUCT_DESCRIPTION,
                LEGACY_PRODUCT_DESCRIPTION,
            ] {
                if other == recorded {
                    continue;
                }
                let error = validate_npm_envelope(
                    &input,
                    &with_npm_description(&entries, other),
                    &materials,
                )
                .unwrap_err();
                assert!(
                    error.contains("one portable direct Node-API product"),
                    "{version}: {error}"
                );
            }
        }
    }

    #[derive(Debug, PartialEq)]
    enum DescriptionDrift {
        Matched,
        /// No `docs/` at all: remote Snapshot materialization and the exported
        /// public tree carry no Plan-backed Markdown.
        NotRun(String),
    }

    fn package_description_drift(docs: &Path) -> Result<DescriptionDrift, String> {
        let path = docs.join("product.md");
        if !docs.is_dir() {
            return Ok(DescriptionDrift::NotRun(format!(
                "package description drift check NOT RUN: {} is absent because this tree has no docs/. Run it in the canonical repository or a Task worktree.",
                path.display()
            )));
        }
        let text = fs::read_to_string(&path).map_err(|error| {
            format!(
                "docs/ exists but {} cannot be read ({error}); the package description drift check cannot run.",
                path.display()
            )
        })?;
        let (_, section) = text
            .split_once("<a id=\"package-description\"></a>")
            .ok_or_else(|| format!("{} lacks the package-description anchor.", path.display()))?;
        let sentence = section
            .lines()
            .map(str::trim)
            .take_while(|line| !line.starts_with("<a id=") && !line.starts_with('#'))
            .find_map(|line| {
                line.strip_prefix('`')?
                    .strip_suffix('`')
                    .filter(|inner| !inner.contains('`'))
            })
            .ok_or_else(|| {
                format!(
                    "{} has no backticked sentence under #package-description.",
                    path.display()
                )
            })?;
        if sentence != PRODUCT_DESCRIPTION {
            return Err(format!(
                "PRODUCT_DESCRIPTION differs from {}#package-description.\n  constant: {PRODUCT_DESCRIPTION:?}\n  docs:     {sentence:?}",
                path.display()
            ));
        }
        Ok(DescriptionDrift::Matched)
    }

    /// libtest captures `eprintln!` and `io::stderr()` in passing tests. A
    /// duplicate of the process stderr is not captured, so the notice stays
    /// visible in plain `cargo test` output and CI logs.
    fn uncaptured_notice(notice: &str) {
        #[cfg(unix)]
        let duplicate = std::os::fd::AsFd::as_fd(&std::io::stderr()).try_clone_to_owned();
        #[cfg(windows)]
        let duplicate =
            std::os::windows::io::AsHandle::as_handle(&std::io::stderr()).try_clone_to_owned();
        let written = duplicate.map(fs::File::from).and_then(|mut stderr| {
            std::io::Write::write_all(&mut stderr, format!("{notice}\n").as_bytes())
        });
        if let Err(error) = written {
            panic!("{notice} The notice could not be written: {error}");
        }
    }

    #[test]
    fn package_description_matches_docs_product_md() {
        let docs = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../docs");
        match package_description_drift(&docs) {
            Ok(DescriptionDrift::Matched) => {}
            Ok(DescriptionDrift::NotRun(notice)) => uncaptured_notice(&notice),
            Err(error) => panic!("{error}"),
        }
    }

    #[test]
    fn package_description_drift_check_fails_on_mismatch_and_reports_absence() {
        let temp = TempDir::new().unwrap();
        let docs = temp.path().join("docs");
        match package_description_drift(&docs) {
            Ok(DescriptionDrift::NotRun(notice)) => {
                assert!(notice.contains("NOT RUN") && notice.contains("product.md is absent"));
            }
            other => panic!("absent docs/ must report NOT RUN, got {other:?}"),
        }
        fs::create_dir_all(&docs).unwrap();
        assert!(package_description_drift(&docs)
            .unwrap_err()
            .contains("cannot be read"));
        let product = docs.join("product.md");
        let section = |sentence: &str| {
            format!(
                "# Product\n\n<a id=\"package-description\"></a>\n\n**Package description**: `description` and `Summary` use:\n\n`{sentence}`\n\n<a id=\"next\"></a>\n\n`Later sentence.`\n"
            )
        };
        fs::write(&product, section(PRODUCT_DESCRIPTION)).unwrap();
        assert_eq!(
            package_description_drift(&docs),
            Ok(DescriptionDrift::Matched)
        );
        fs::write(&product, section(LEGACY_NPM_PRODUCT_DESCRIPTION)).unwrap();
        let error = package_description_drift(&docs).unwrap_err();
        assert!(error.contains("differs") && error.contains(LEGACY_NPM_PRODUCT_DESCRIPTION));
        fs::write(
            &product,
            section(PRODUCT_DESCRIPTION).replace("package-description", "x"),
        )
        .unwrap();
        assert!(package_description_drift(&docs)
            .unwrap_err()
            .contains("anchor"));
        fs::write(
            &product,
            "<a id=\"package-description\"></a>\n\nNo sentence.\n\n<a id=\"next\"></a>\n\n`Later sentence.`\n",
        )
        .unwrap();
        assert!(package_description_drift(&docs)
            .unwrap_err()
            .contains("no backticked sentence"));
    }

    #[test]
    fn npm_current_storefront_retains_copy_identity_and_metadata_guards() {
        let (input, entries) = npm_current_storefront_fixture();
        let materials = npm_validation_materials();
        validate_npm_envelope(&input, &entries, &materials).unwrap();
        let readme = std::str::from_utf8(&entries["package/README.md"].0).unwrap();
        for required in [
            "AIT turns an ordinary coding request into an isolated, sprint-bound repository",
            "individual developers and maintainers",
            "ait init",
            "## What initialization provides",
            OFFICIAL_WEBSITE,
            "ait workflow ready <task-id> --apply",
            "ait workflow finish <task-id> --apply",
        ] {
            let mut invalid = entries.clone();
            invalid.get_mut("package/README.md").unwrap().0 =
                readme.replace(required, "").into_bytes();
            let error = validate_npm_envelope(&input, &invalid, &materials).unwrap_err();
            assert!(error.contains("npm storefront copy is missing"), "{error}");
            assert!(error.contains(&format!("{required:?}")), "{error}");
        }
        for wrong_install in [
            "npm install --global ait-native@1.2.1",
            "npm install --global @wa120/ait-native@1.2.0",
        ] {
            let mut invalid = entries.clone();
            invalid.get_mut("package/README.md").unwrap().0 = readme
                .replace(
                    "npm install --global @wa120/ait-native@1.2.1",
                    wrong_install,
                )
                .into_bytes();
            assert!(validate_npm_envelope(&input, &invalid, &materials)
                .unwrap_err()
                .contains("npm install --global @wa120/ait-native@1.2.1"));
        }
        for (forbidden, expected_error) in [
            ("@AIT_NPM_VERSION@", "unresolved release token"),
            ("Jira-like", "legacy claim"),
            ("parallel AI execution", "legacy claim"),
            ("90 seconds", "legacy claim"),
        ] {
            let mut invalid = entries.clone();
            invalid
                .get_mut("package/README.md")
                .unwrap()
                .0
                .extend_from_slice(format!("\n{forbidden}\n").as_bytes());
            assert!(validate_npm_envelope(&input, &invalid, &materials)
                .unwrap_err()
                .contains(expected_error));
        }
        for (field, value) in [
            ("name", "ait-native"),
            ("version", "1.2.0"),
            ("description", "fixture"),
            ("homepage", "https://example.invalid/"),
            ("license", "MIT"),
        ] {
            let mut invalid = entries.clone();
            let mut package: JsonValue =
                serde_json::from_slice(&invalid["package/package.json"].0).unwrap();
            package[field] = json!(value);
            invalid.get_mut("package/package.json").unwrap().0 =
                serde_json::to_vec(&package).unwrap();
            assert!(validate_npm_envelope(&input, &invalid, &materials)
                .unwrap_err()
                .contains("portable direct Node-API product"));
        }
    }

    #[test]
    fn python_storefront_generation_uses_current_copy_and_preserves_metadata() {
        let source = concat!(
            "Metadata-Version: 2.4\n",
            "Name: ait-python\n",
            "Version: 1.2.1\n",
            "Summary: fixture\n",
            "License-Expression: Apache-2.0\n",
            "Requires-Python: >=3.11\n",
            "Classifier: Programming Language :: Python :: 3\n",
            "\nstale source description\n",
        );
        let license_files = vec!["licenses/ait-core/LICENSE".to_string()];
        let source_url = "https://github.com/weita2026/ait-native/tree/v1.2.1";
        let documentation_url = "https://github.com/weita2026/ait-native/blob/v1.2.1/README.md";
        // Published 1.2.1 keeps the Summary its wheels recorded.
        let summary = package_description("1.2.1", LEGACY_PRODUCT_DESCRIPTION).unwrap();
        for language_cli in [true, false] {
            let generated = rewrite_python_metadata(
                source.as_bytes(),
                "1.2.1",
                summary,
                "Apache-2.0",
                &license_files,
                source_url,
                documentation_url,
                language_cli,
            )
            .unwrap();
            let metadata = std::str::from_utf8(&generated).unwrap();
            let (header, description) = metadata.split_once("\n\n").unwrap();
            assert!(header
                .lines()
                .any(|line| line == format!("Summary: {LEGACY_PRODUCT_DESCRIPTION}")));
            validate_storefront_readme(
                description,
                "python -m pip install ait-native==1.2.1",
                "PyPI",
            )
            .unwrap();
            for retired in [
                "## Upgrading from 0.x",
                "`ait install`",
                "new 1.0 repository authority",
                "public transition contract",
                "stale source description",
            ] {
                assert!(!description.contains(retired), "retained {retired}");
            }
            for field in [
                "Metadata-Version: 2.4",
                "Name: ait-native",
                "Version: 1.2.1",
                "License-Expression: Apache-2.0",
                "License-File: licenses/ait-core/LICENSE",
                "Requires-Python: >=3.11",
                "Classifier: Programming Language :: Python :: 3",
                "Description-Content-Type: text/markdown",
            ] {
                assert!(header.lines().any(|line| line == field), "missing {field}");
            }
            for (name, url) in [
                ("Homepage", OFFICIAL_WEBSITE.to_string()),
                ("Quickstart", OFFICIAL_QUICKSTART.to_string()),
                ("Source", source_url.to_string()),
                ("Documentation", documentation_url.to_string()),
                (
                    "Migration",
                    format!("{documentation_url}#public-0x-to-10-transition"),
                ),
            ] {
                assert!(header
                    .lines()
                    .any(|line| line == format!("Project-URL: {name}, {url}")));
            }
            if language_cli {
                assert!(description.contains("Python `ait` CLI"));
                assert!(description.contains("named Rust domain APIs through the extension"));
                assert!(description.contains("recoverable finish path"));
                assert!(!description.contains("inactive-by-default"));
            } else {
                assert!(description.contains("language-neutral `ait` CLI"));
                assert!(description.contains("inactive-by-default"));
                assert!(description.contains("recoverable land path"));
            }
        }
        for invalid in [
            source.replace("Metadata-Version: 2.4", "Metadata-Version: 2.3"),
            source.replace("Name: ait-python", "Name: other-package"),
            source.replace("Version: 1.2.1", "Version: 1.2.0"),
            source.replace("Summary: fixture\n", ""),
            source.replace("License-Expression: Apache-2.0\n", ""),
        ] {
            assert!(rewrite_python_metadata(
                invalid.as_bytes(),
                "1.2.1",
                summary,
                "Apache-2.0",
                &license_files,
                source_url,
                documentation_url,
                true,
            )
            .is_err());
        }
    }

    #[test]
    fn npm_language_envelope_requires_exact_inventory_and_scans_terminal_members() {
        let (input, entries) = npm_language_validation_fixture();
        let materials = npm_validation_materials();
        assert_eq!(entries.len(), 14);
        assert_npm_language_inventory_controls(&input, &entries, &materials);
    }

    #[test]
    fn npm_historical_envelopes_require_agent_client_runtime() {
        let materials = npm_validation_materials();
        for (input, mut entries) in [
            (npm_validation_input(), npm_validation_entries()),
            npm_language_validation_fixture(),
        ] {
            entries.get_mut("package/src/agent.js").unwrap().0 = b"export {};\n".to_vec();
            let error = validate_npm_envelope(&input, &entries, &materials).unwrap_err();
            assert!(error.contains("required direct Node-API marker \"agentclient\""));
        }
    }

    fn assert_npm_language_inventory_controls(
        input: &FamilyPackageInput,
        entries: &PackageEntries,
        materials: &[(FrozenLicenseMaterial, Vec<u8>)],
    ) {
        assert_eq!(
            validate_npm_envelope(input, entries, materials)
                .unwrap()
                .len(),
            6
        );
        for path in entries.keys() {
            let mut missing = entries.clone();
            missing.remove(path);
            assert!(validate_npm_envelope(input, &missing, materials)
                .unwrap_err()
                .contains("inventory differs"));
        }
        for path in entries.keys().filter(|path| {
            path.ends_with(".js") || path.ends_with(".mjs") || path.ends_with(".d.ts")
        }) {
            for marker in ["node:child_process", "https://example.invalid/addon"] {
                let mut forbidden = entries.clone();
                forbidden
                    .get_mut(path)
                    .unwrap()
                    .0
                    .extend_from_slice(format!("\n// {marker}\n").as_bytes());
                assert!(validate_npm_envelope(input, &forbidden, materials)
                    .unwrap_err()
                    .contains("forbidden subprocess, download, build, or project-detection"));
            }
            let mut invalid_utf8 = entries.clone();
            invalid_utf8.get_mut(path).unwrap().0.push(0xff);
            assert!(validate_npm_envelope(input, &invalid_utf8, materials)
                .unwrap_err()
                .contains("must be UTF-8"));
        }
        for path in [
            "package/src/unknown.js",
            "package/bin/ait",
            "package/bin/ait.exe",
        ] {
            let mut surplus = entries.clone();
            surplus.insert(path.to_string(), (b"unexpected".to_vec(), 0o755));
            assert!(validate_npm_envelope(input, &surplus, materials)
                .unwrap_err()
                .contains("inventory differs"));
        }
        let mut wrong_license = entries.clone();
        wrong_license
            .get_mut("package/LICENSE")
            .unwrap()
            .0
            .push(b'!');
        assert!(validate_npm_envelope(input, &wrong_license, materials)
            .unwrap_err()
            .contains("exact ait-node license bytes"));
    }

    #[test]
    fn npm_language_envelope_requires_named_runtime_and_direct_frontend_shape() {
        let (input, entries) = npm_language_validation_fixture();
        let materials = npm_validation_materials();
        assert_npm_language_frontend_controls(&input, &entries, &materials);
    }

    fn assert_npm_language_frontend_controls(
        input: &FamilyPackageInput,
        entries: &PackageEntries,
        materials: &[(FrozenLicenseMaterial, Vec<u8>)],
    ) {
        for (path, original, replacement, expected) in [
            (
                "package/src/index.js",
                "NativeRuntime,",
                "OtherRuntime,",
                "root API must re-export",
            ),
            (
                "package/src/index.js",
                "./runtime.js",
                "./errors.js",
                "root API must re-export",
            ),
            (
                "package/bin/ait.mjs",
                "runTerminal(process.argv",
                "runCli(process.argv",
                "language frontend",
            ),
            (
                "package/src/runtime.js",
                "class NativeRuntime",
                "class OtherRuntime",
                "language frontend",
            ),
            (
                "package/src/index.d.ts",
                "class NativeRuntime",
                "class OtherRuntime",
                "language frontend",
            ),
            (
                "package/src/terminal.js",
                "function runTerminal",
                "function runCli",
                "language frontend",
            ),
        ] {
            let mut invalid = entries.clone();
            let bytes = &mut invalid.get_mut(path).unwrap().0;
            let text = String::from_utf8(bytes.clone()).unwrap();
            assert!(text.contains(original));
            *bytes = text.replace(original, replacement).into_bytes();
            assert!(validate_npm_envelope(input, &invalid, materials)
                .unwrap_err()
                .contains(expected));
        }
        let original_package: JsonValue =
            serde_json::from_slice(&entries["package/package.json"].0).unwrap();
        for (field, value) in [
            ("version", "0.0.0"),
            ("description", PRODUCT_DESCRIPTION),
            ("description", LEGACY_NPM_PRODUCT_DESCRIPTION),
            ("description", LEGACY_PRODUCT_DESCRIPTION),
            ("description", "fixture"),
        ] {
            if original_package[field].as_str() == Some(value) {
                continue;
            }
            let mut invalid = entries.clone();
            let mut package = original_package.clone();
            package[field] = json!(value);
            invalid.get_mut("package/package.json").unwrap().0 =
                serde_json::to_vec(&package).unwrap();
            assert!(validate_npm_envelope(input, &invalid, materials)
                .unwrap_err()
                .contains("one portable direct Node-API product"));
        }
        let mut wrong_authority = entries.clone();
        let mut contract: JsonValue =
            serde_json::from_slice(&wrong_authority["package/lib/npm-payload-contract.json"].0)
                .unwrap();
        contract["payloads"][0]["binding_snapshot"] = json!("SNP-FFFFFFFFFFFF");
        wrong_authority
            .get_mut("package/lib/npm-payload-contract.json")
            .unwrap()
            .0 = serde_json::to_vec(&contract).unwrap();
        assert!(validate_npm_envelope(input, &wrong_authority, materials)
            .unwrap_err()
            .contains("family binding/target mapping"));
    }

    #[test]
    #[ignore = "requires AIT_FAMILY_TEST_ROOT, AIT_FAMILY_TEST_RELEASE_ID and AIT_FAMILY_TEST_PUBLIC_SOURCE from the selected artifact freeze"]
    fn npm_language_envelope_validates_selected_artifact_and_controls() {
        let root = PathBuf::from(
            std::env::var_os("AIT_FAMILY_TEST_ROOT").expect("selected frozen family workspace"),
        );
        let repo = RepoRuntime::discover_from_path(&root).unwrap();
        let release_id =
            std::env::var("AIT_FAMILY_TEST_RELEASE_ID").expect("selected frozen family release");
        let public_source = PathBuf::from(
            std::env::var_os("AIT_FAMILY_TEST_PUBLIC_SOURCE")
                .expect("selected public source authority"),
        );
        let input =
            parse_family_package_input(&repo, &release_id, "npm", Some(&public_source)).unwrap();
        let envelope =
            portable_component_artifact(&input, "ait-node", "npm-napi-envelope").unwrap();
        let bytes = read_frozen_bytes(
            &repo,
            &envelope.path,
            envelope.size_bytes,
            &envelope.sha256,
            "Selected frozen npm envelope",
        )
        .unwrap();
        let entries = read_npm_envelope_entries(&bytes).unwrap();
        let materials = material_for_components(&input, &["ait-node".to_string()])
            .unwrap()
            .into_iter()
            .map(|material| {
                let bytes = read_frozen_bytes(
                    &repo,
                    &material.path,
                    material.size_bytes,
                    &material.sha256,
                    "Selected frozen npm legal material",
                )
                .unwrap();
                (material, bytes)
            })
            .collect::<Vec<_>>();
        assert_npm_language_inventory_controls(&input, &entries, &materials);
        assert_npm_language_frontend_controls(&input, &entries, &materials);
    }

    #[test]
    fn npm_envelope_rejects_subprocess_hooks_and_downloads() {
        let input = npm_validation_input();
        let materials = npm_validation_materials();
        let entries = npm_validation_entries();
        assert_eq!(
            validate_npm_envelope(&input, &entries, &materials)
                .unwrap()
                .len(),
            6
        );

        for marker in ["node:child_process", "https://example.invalid/addon"] {
            let mut invalid = entries.clone();
            invalid
                .get_mut("package/src/runtime.js")
                .unwrap()
                .0
                .extend_from_slice(format!("\n// {marker}\n").as_bytes());
            assert!(validate_npm_envelope(&input, &invalid, &materials)
                .unwrap_err()
                .contains("forbidden subprocess, download, build, or project-detection"));
        }

        let mut invalid = entries.clone();
        let mut package: JsonValue =
            serde_json::from_slice(&invalid["package/package.json"].0).unwrap();
        package["scripts"]["postinstall"] = json!("node scripts/install.mjs");
        invalid.get_mut("package/package.json").unwrap().0 = serde_json::to_vec(&package).unwrap();
        assert!(validate_npm_envelope(&input, &invalid, &materials).is_err());

        let mut invalid = entries.clone();
        let mut package: JsonValue =
            serde_json::from_slice(&invalid["package/package.json"].0).unwrap();
        package["repository"]["directory"] = json!("packages/ait-node");
        invalid.get_mut("package/package.json").unwrap().0 = serde_json::to_vec(&package).unwrap();
        assert!(validate_npm_envelope(&input, &invalid, &materials)
            .unwrap_err()
            .contains("differs from the frozen public ait-node source"));

        let mut invalid = entries.clone();
        invalid.get_mut("package/README.md").unwrap().0 = b"# ait-native\n".to_vec();
        assert!(validate_npm_envelope(&input, &invalid, &materials)
            .unwrap_err()
            .contains("npm storefront copy is missing"));

        for (forbidden, expected_error) in [
            ("@AIT_NPM_VERSION@", "contains an unresolved release token"),
            ("Jira-like", "preserves legacy claim"),
        ] {
            let mut invalid = entries.clone();
            invalid
                .get_mut("package/README.md")
                .unwrap()
                .0
                .extend_from_slice(format!("\n{forbidden}\n").as_bytes());
            assert!(validate_npm_envelope(&input, &invalid, &materials)
                .unwrap_err()
                .contains(expected_error));
        }
    }

    #[test]
    fn npm_current_contract_requires_exact_canonical_core_binding() {
        let (input, entries) = npm_next_family_fixture();
        let contract: JsonValue =
            serde_json::from_slice(&entries["package/lib/npm-payload-contract.json"].0).unwrap();
        assert_eq!(
            parse_npm_addon_contract(&input, &contract).unwrap().len(),
            6
        );
        for (canonical, legacy) in [
            (Some("CMT-FFFFFFFFFFFF"), None),
            (Some("CMT-111111111111"), Some("SNP-FFFFFFFFFFFF")),
            (Some("SNP-111111111111"), None),
            (None, Some("SNP-111111111111")),
        ] {
            let mut invalid = contract.clone();
            let row = invalid["payloads"][0].as_object_mut().unwrap();
            row.remove("binding_commit");
            if let Some(value) = canonical {
                row.insert("binding_commit".to_string(), json!(value));
            }
            if let Some(value) = legacy {
                row.insert("binding_snapshot".to_string(), json!(value));
            }
            assert!(parse_npm_addon_contract(&input, &invalid).is_err());
        }
    }

    #[test]
    fn npm_addon_contract_rejects_target_metadata_and_snapshot_drift() {
        let input = npm_validation_input();
        let materials = npm_validation_materials();
        let entries = npm_validation_entries();
        for (field, value) in [("os", "win32"), ("binding_snapshot", "SNP-FFFFFFFFFFFF")] {
            let mut invalid = entries.clone();
            let mut contract: JsonValue =
                serde_json::from_slice(&invalid["package/lib/npm-payload-contract.json"].0)
                    .unwrap();
            contract["payloads"][0][field] = json!(value);
            invalid
                .get_mut("package/lib/npm-payload-contract.json")
                .unwrap()
                .0 = serde_json::to_vec(&contract).unwrap();
            assert!(validate_npm_envelope(&input, &invalid, &materials)
                .unwrap_err()
                .contains("family binding/target mapping"));
        }

        for (index, value) in [
            (0, json!("glibc")),
            (2, JsonValue::Null),
            (2, json!("musl")),
        ] {
            let mut invalid = entries.clone();
            let mut contract: JsonValue =
                serde_json::from_slice(&invalid["package/lib/npm-payload-contract.json"].0)
                    .unwrap();
            contract["payloads"][index]["libc"] = value;
            invalid
                .get_mut("package/lib/npm-payload-contract.json")
                .unwrap()
                .0 = serde_json::to_vec(&contract).unwrap();
            assert!(validate_npm_envelope(&input, &invalid, &materials)
                .unwrap_err()
                .contains("family binding/target mapping"));
        }

        let mut invalid = entries.clone();
        let mut contract: JsonValue =
            serde_json::from_slice(&invalid["package/lib/npm-payload-contract.json"].0).unwrap();
        contract["payloads"][2]
            .as_object_mut()
            .unwrap()
            .remove("libc");
        invalid
            .get_mut("package/lib/npm-payload-contract.json")
            .unwrap()
            .0 = serde_json::to_vec(&contract).unwrap();
        assert!(validate_npm_envelope(&input, &invalid, &materials)
            .unwrap_err()
            .contains("fields do not match"));
    }

    #[test]
    fn npm_platform_maps_the_exact_node_addon_dimensions() {
        assert_eq!(
            npm_platform("aarch64-apple-darwin").unwrap(),
            ("darwin", "arm64", None)
        );
        assert_eq!(
            npm_platform("x86_64-apple-darwin").unwrap(),
            ("darwin", "x64", None)
        );
        assert_eq!(
            npm_platform("aarch64-unknown-linux-gnu").unwrap(),
            ("linux", "arm64", Some("glibc"))
        );
        assert_eq!(
            npm_platform("x86_64-pc-windows-msvc").unwrap(),
            ("win32", "x64", None)
        );
        assert!(npm_platform("wasm32-unknown-unknown").is_err());
    }

    #[test]
    fn registry_archive_readers_reject_unsafe_members() {
        let cursor = Cursor::new(Vec::new());
        let mut wheel = ZipWriter::new(cursor);
        wheel
            .start_file(
                "../escape",
                FileOptions::default().compression_method(CompressionMethod::Deflated),
            )
            .unwrap();
        wheel.write_all(b"escape").unwrap();
        let wheel = wheel.finish().unwrap().into_inner();
        assert!(read_wheel_entries(&wheel)
            .unwrap_err()
            .contains("unsafe path"));

        let encoder = GzBuilder::new().write(Vec::new(), Compression::default());
        let mut npm = TarBuilder::new(encoder);
        let mut header = tar::Header::new_gnu();
        header.set_entry_type(tar::EntryType::Directory);
        header.set_size(0);
        header.set_mode(0o755);
        header.set_cksum();
        npm.append_data(&mut header, "package", Cursor::new([]))
            .unwrap();
        let npm = npm.into_inner().unwrap().finish().unwrap();
        assert!(read_npm_envelope_entries(&npm)
            .unwrap_err()
            .contains("regular files only"));
    }

    #[test]
    fn registry_archive_reader_rejects_mismatched_local_header_name() {
        let entries = BTreeMap::from([("module.py".to_string(), (b"pass\n".to_vec(), 0o644))]);
        let mut wheel = zip_bytes(&entries).unwrap();
        assert_eq!(&wheel[..4], b"PK\x03\x04");
        assert_eq!(&wheel[30..39], b"module.py");
        wheel[30] = b'n';
        assert!(read_wheel_entries(&wheel).is_err());
    }

    #[test]
    fn debian_data_archive_rejects_unsafe_paths_and_file_directory_collisions() {
        let unsafe_entries = BTreeMap::from([("../escape".to_string(), (Vec::new(), 0o644))]);
        assert!(tar_gz_bytes_with_parent_directories(&unsafe_entries, 1)
            .unwrap_err()
            .contains("unsafe path"));

        let colliding_entries = BTreeMap::from([
            ("usr".to_string(), (Vec::new(), 0o644)),
            ("usr/bin/ait".to_string(), (Vec::new(), 0o755)),
        ]);
        assert!(tar_gz_bytes_with_parent_directories(&colliding_entries, 1)
            .unwrap_err()
            .contains("both a regular file and a parent directory"));
    }

    #[test]
    fn pypi_wheel_identity_requires_exact_abi_and_target_platform() {
        let artifact = FrozenComponentArtifact {
            component: "ait-python".to_string(),
            kind: "python-wheel".to_string(),
            target: Some("aarch64-apple-darwin".to_string()),
            path: "ait_python-1.0.0rc1-cp311-abi3-macosx_11_0_arm64.whl".to_string(),
            sha256: "a".repeat(64),
            size_bytes: 1,
        };
        assert!(pypi_wheel_identity(&artifact, "1.0.0rc1", "aarch64-apple-darwin").is_ok());
        assert!(
            pypi_wheel_identity(&artifact, "1.0.0rc1", "x86_64-apple-darwin")
                .unwrap_err()
                .contains("does not match family target")
        );

        let wrong_abi = FrozenComponentArtifact {
            path: "ait_python-1.0.0rc1-cp311-cp311-macosx_11_0_arm64.whl".to_string(),
            ..artifact
        };
        assert!(
            pypi_wheel_identity(&wrong_abi, "1.0.0rc1", "aarch64-apple-darwin")
                .unwrap_err()
                .contains("cp311-abi3")
        );
    }

    fn language_wheel_validation_entries(extension: Vec<u8>, windows: bool) -> PackageEntries {
        PackageEntries::from([
            (
                "ait_python/cli.py".into(),
                (b"def main(): pass\n".to_vec(), 0o644),
            ),
            (
                "ait_native-1.2.0rc1.dist-info/entry_points.txt".into(),
                (
                    b"[console_scripts]\nait = ait_python.cli:main\n".to_vec(),
                    0o644,
                ),
            ),
            (
                if windows {
                    "ait_py/ait_py.pyd"
                } else {
                    "ait_py/ait_py.abi3.so"
                }
                .into(),
                (extension, 0o755),
            ),
        ])
    }

    #[test]
    fn python_language_wheel_requires_shared_image_types_and_initializer_exports() {
        for target in REGISTRY_TARGETS {
            let image = python_wheel_fixture::extension_image(target);
            validate_python_extension_image(&image).unwrap();
            let entries =
                language_wheel_validation_entries(image.clone(), target.ends_with("windows-msvc"));
            validate_python_language_cli(&entries, "ait_native-1.2.0rc1.dist-info").unwrap();
            let mut no_initializer = image.clone();
            let offset = no_initializer
                .windows(b"PyInit_ait_py".len())
                .position(|bytes| bytes == b"PyInit_ait_py")
                .unwrap();
            no_initializer[offset] = b'X';
            assert!(validate_python_extension_image(&no_initializer)
                .unwrap_err()
                .contains("does not export PyInit_ait_py"));
            if target.ends_with("linux-gnu") {
                let mut pie = image;
                pie[24..32].copy_from_slice(&0x1000_u64.to_le_bytes());
                assert!(validate_python_extension_image(&pie)
                    .unwrap_err()
                    .contains("not an executable"));
            } else if target.ends_with("apple-darwin") {
                let mut bundle = image;
                bundle[12..16].copy_from_slice(&object::macho::MH_BUNDLE.to_le_bytes());
                validate_python_extension_image(&bundle).unwrap();
            }
        }
        for bytes in [b"fixture extension bytes".as_slice(), b"\x7fELF", b"MZ"] {
            assert!(validate_python_extension_image(bytes).is_err());
        }
    }

    fn assert_language_wheel_rejects_native_disguises(entries: &PackageEntries, executable: &[u8]) {
        for path in [
            "renamed-payload",
            "ait_py/ait_py_extra.so",
            "ait_py/ait_py.abi3.so",
            "ait_py/ait_py.pyd",
            "ait_native-1.2.0rc1.data/scripts/ait.exe",
        ] {
            let mut invalid = entries.clone();
            invalid.insert(path.into(), (executable.to_vec(), 0o755));
            invalid.insert(
                "ait_native-1.2.0rc1.data/scripts/ait-script.py".into(),
                (b"from ait_python.cli import main\nmain()\n".to_vec(), 0o755),
            );
            assert!(
                validate_python_language_cli(&invalid, "ait_native-1.2.0rc1.dist-info").is_err(),
                "accepted a native executable at {path}"
            );
        }
    }

    #[test]
    fn python_language_wheel_rejects_actual_executable_disguises() {
        let executable = fs::read(std::env::current_exe().unwrap()).unwrap();
        let entries = language_wheel_validation_entries(
            python_wheel_fixture::extension_image("x86_64-pc-windows-msvc"),
            true,
        );
        validate_python_language_cli(&entries, "ait_native-1.2.0rc1.dist-info").unwrap();
        assert_language_wheel_rejects_native_disguises(&entries, &executable);
    }

    #[test]
    #[ignore = "requires AIT_PY_TEST_EXTENSION and AIT_CLI_TEST_BINARY from the selected producer build"]
    fn python_language_wheel_validates_selected_artifacts() {
        let extension =
            fs::read(std::env::var_os("AIT_PY_TEST_EXTENSION").expect("selected PyO3 artifact"))
                .unwrap();
        let format = validate_python_extension_image(&extension).unwrap();
        let entries =
            language_wheel_validation_entries(extension, format == object::BinaryFormat::Pe);
        validate_python_language_cli(&entries, "ait_native-1.2.0rc1.dist-info").unwrap();
        let executable = fs::read(
            std::env::var_os("AIT_CLI_TEST_BINARY").expect("selected native CLI artifact"),
        )
        .unwrap();
        assert_language_wheel_rejects_native_disguises(&entries, &executable);
    }

    #[test]
    fn pypi_language_wheel_preserves_entrypoint_binding_and_core_legal_material() {
        let temp = TempDir::new().unwrap();
        let root = temp.path().canonicalize().unwrap();
        crate::init_surface::init_repo(&crate::init_surface::InitRequest {
            root: root.clone(),
            name: None,
            default_line: "main".into(),
            policy_profile: "prototype".into(),
            default_author_mode: "ai_only_experimental".into(),
            default_model: None,
            repair_existing: false,
        })
        .unwrap();
        let repo = RepoRuntime::discover_from_path(&root).unwrap();
        let mut input = npm_validation_input();
        input.version = "1.2.0-rc.1".into();
        input.tag = "v1.2.0-rc.1".into();
        input.components.remove("ait-node");
        input.components.insert(
            "ait-python".into(),
            ComponentDefinition {
                id: "ait-python".into(),
                source_repository: "ait-python".into(),
                source_snapshot: "SNP-333333333333".into(),
                ecosystem: "python".into(),
                license: "Apache-2.0".into(),
                version: "1.2.0rc1".into(),
            },
        );
        let targets = REGISTRY_TARGETS
            .iter()
            .map(|target| (*target).to_string())
            .collect::<Vec<_>>();
        input.distributions.push(DistributionDefinition {
            channel: "pypi".into(),
            role: "product".into(),
            identity: "ait-native".into(),
            components: vec!["ait-python".into()],
            targets: targets.clone(),
        });
        for repository in ["ait-core", "ait-python"] {
            for (role, declared_path) in [("license", "LICENSE"), ("notice", "NOTICE")] {
                let bytes = format!("{repository}:{role}\n").into_bytes();
                let path = format!("{repository}-{declared_path}");
                fs::write(root.join(&path), &bytes).unwrap();
                input.license_material.push(FrozenLicenseMaterial {
                    source_repository: repository.into(),
                    source_snapshot: "SNP-111111111111".into(),
                    material_role: role.into(),
                    declared_path: declared_path.into(),
                    path,
                    sha256: sha256_hex(&bytes),
                    size_bytes: bytes.len() as u64,
                });
            }
        }
        let dist_info = "ait_python-1.2.0rc1.dist-info";
        let record = format!("{dist_info}/RECORD");
        for target in &targets {
            let platform = match target.as_str() {
                "aarch64-apple-darwin" => "macosx_11_0_arm64",
                "x86_64-apple-darwin" => "macosx_10_12_x86_64",
                "aarch64-unknown-linux-gnu" => "manylinux_2_28_aarch64",
                "x86_64-unknown-linux-gnu" => "manylinux_2_28_x86_64",
                "aarch64-pc-windows-msvc" => "win_arm64",
                "x86_64-pc-windows-msvc" => "win_amd64",
                _ => panic!("unknown fixture target"),
            };
            let tags = format!("cp311-abi3-{platform}");
            let mut entries = PackageEntries::from([
                ("ait_python/cli.py".into(), (b"def main(): pass\n".to_vec(), 0o644)),
                (format!("{dist_info}/entry_points.txt"), (b"[console_scripts]\nait = ait_python.cli:main\n".to_vec(), 0o644)),
                (format!("{dist_info}/METADATA"), (b"Metadata-Version: 2.4\nName: ait-python\nVersion: 1.2.0rc1\nSummary: fixture\nLicense-Expression: Apache-2.0\n\nfixture\n".to_vec(), 0o644)),
                (format!("{dist_info}/WHEEL"), (format!("Wheel-Version: 1.0\nGenerator: fixture\nRoot-Is-Purelib: false\nTag: {tags}\n").into_bytes(), 0o644)),
            ]);
            let extension = if target.ends_with("windows-msvc") {
                "ait_py/ait_py.pyd"
            } else {
                "ait_py/ait_py.abi3.so"
            };
            entries.insert(
                extension.into(),
                (python_wheel_fixture::extension_image(target), 0o755),
            );
            let script =
                b"#!/usr/bin/env python\nfrom ait_python.cli import main\nmain()\n".to_vec();
            let script_root = "ait_python-1.2.0rc1.data/scripts";
            if target.ends_with("windows-msvc") {
                entries.insert(format!("{script_root}/ait-script.py"), (script, 0o755));
            } else {
                entries.insert(format!("{script_root}/ait"), (script, 0o755));
            }
            let record_bytes = generated_wheel_record(&entries, &record).unwrap();
            entries.insert(record.clone(), (record_bytes, 0o644));
            let bytes = wheel_zip_bytes(&entries, &record).unwrap();
            let path = format!("ait_python-1.2.0rc1-{tags}.whl");
            fs::write(root.join(&path), &bytes).unwrap();
            input.artifacts.push(FrozenComponentArtifact {
                component: "ait-python".into(),
                kind: "python-wheel".into(),
                target: Some(target.clone()),
                path,
                sha256: sha256_hex(&bytes),
                size_bytes: bytes.len() as u64,
            });
        }
        let generated = assemble_pypi(&repo, &input).unwrap();
        assert_eq!(generated.len(), targets.len());
        for artifact in generated {
            let entries = read_wheel_entries(&artifact.bytes).unwrap();
            let output_info = "ait_native-1.2.0rc1.dist-info";
            validate_wheel_record(&entries, &format!("{output_info}/RECORD")).unwrap();
            validate_python_language_cli(&entries, output_info).unwrap();
            assert!(entries
                .keys()
                .any(|path| path.starts_with("ait_native-1.2.0rc1.data/scripts/")));
            assert!(!entries
                .keys()
                .any(|path| path.starts_with("ait_python-1.2.0rc1.data/")));
            assert!(entries.keys().any(|path| path.starts_with("ait_py/ait_py")));
            for repository in ["ait-core", "ait-python"] {
                assert!(
                    entries.contains_key(&format!("{output_info}/licenses/{repository}/LICENSE"))
                );
                assert!(
                    entries.contains_key(&format!("{output_info}/licenses/{repository}/NOTICE"))
                );
            }
            let metadata =
                String::from_utf8(entries[&format!("{output_info}/METADATA")].0.clone()).unwrap();
            let (_, description) = metadata.split_once("\n\n").unwrap();
            assert!(!description.contains("## Upgrading from 0.x"));
            assert!(!description.contains("`ait install`"));
            assert!(!description.contains("new 1.0 repository authority"));
            validate_storefront_readme(
                description,
                "python -m pip install ait-native==1.2.0rc1",
                "PyPI",
            )
            .unwrap();
            assert!(metadata.contains("Python `ait` CLI"));
            assert!(!metadata.contains("inactive-by-default"));
            assert_eq!(artifact.evidence["metadata"]["native_script_count"], 0);
            let mut invalid = entries.clone();
            invalid.insert(
                "renamed-payload".into(),
                (b"\x7fELFnative executable".to_vec(), 0o755),
            );
            assert!(validate_python_language_cli(&invalid, output_info)
                .unwrap_err()
                .contains("standalone native executable"));
            let mut invalid = entries.clone();
            invalid.remove("ait_python/cli.py");
            assert!(validate_python_language_cli(&invalid, output_info).is_err());
            let mut invalid = entries.clone();
            invalid.insert(
                format!("{output_info}/entry_points.txt"),
                (
                    b"[console_scripts]\nait = old_native_relay:main\n".to_vec(),
                    0o644,
                ),
            );
            assert!(validate_python_language_cli(&invalid, output_info).is_err());
            assert!(!entries.contains_key("ait_native-1.2.0rc1.data/scripts/ait.exe"));
            assert_eq!(
                entries[&format!("{output_info}/entry_points.txt")].0,
                b"[console_scripts]\nait = ait_python.cli:main\n"
            );
        }
    }
}
