<#
.SYNOPSIS
Builds Pineburst from source and installs the `pine` CLI on Windows.

.EXAMPLE
.\scripts\install.ps1
.\scripts\install.ps1 -Agent opencode -Mode full
#>
param(
  [string]$Prefix = "$env:USERPROFILE\.local\bin",
  [ValidateSet("auto", "all", "claude-code", "codex", "cursor", "opencode", "antigravity")]
  [string]$Agent = "auto",
  [ValidateSet("user", "project")]
  [string]$Scope = "user",
  [ValidateSet("skill-only", "full")]
  [string]$Mode = "skill-only",
  [switch]$NoHooks,
  [switch]$Debug,
  [switch]$SkipBuild,
  [switch]$SkipSetup,
  [switch]$DryRun
)

$ErrorActionPreference = "Stop"
$RepoRoot = Split-Path $PSScriptRoot -Parent
$ProfileName = if ($Debug) { "debug" } else { "release" }
$SourceExe = Join-Path $RepoRoot "src-tauri\target\$ProfileName\pine.exe"
$TargetExe = Join-Path $Prefix "pine.exe"

if (-not (Test-Path (Join-Path $RepoRoot "src-tauri\Cargo.toml"))) {
  throw "Pineburst repository not found at $RepoRoot"
}

$SetupArgs = @("setup", "--agent", $Agent, "--scope", $Scope, "--mode", $Mode)
if ($Scope -eq "project") {
  $SetupArgs += @("--project-dir", $RepoRoot)
}
if ($NoHooks) {
  $SetupArgs += "--no-hooks"
}

if ($DryRun) {
  Write-Host "[dry-run] Pineburst install plan:"
  Write-Host "  repo:      $RepoRoot"
  Write-Host "  profile:   $ProfileName"
  Write-Host "  binary:    $TargetExe"
  Write-Host "  agent:     $Agent"
  Write-Host "  scope:     $Scope"
  Write-Host "  mode:      $Mode"
  Write-Host "  setup:     $TargetExe $($SetupArgs -join ' ')"
  Write-Host "  doctor:    $TargetExe doctor --scope $Scope"
  return
}

if (-not $SkipBuild) {
  foreach ($tool in @("cargo", "rustc", "node", "pnpm")) {
    if (-not (Get-Command $tool -ErrorAction SilentlyContinue)) {
      throw "Required tool '$tool' was not found in PATH."
    }
  }

  Push-Location $RepoRoot
  try {
    Write-Host "==> Installing frontend dependencies..."
    pnpm install --frozen-lockfile
    if ($LASTEXITCODE -ne 0) {
      pnpm install
    }
    if ($LASTEXITCODE -ne 0) {
      throw "pnpm install failed."
    }

    Write-Host "==> Building frontend..."
    pnpm build
    if ($LASTEXITCODE -ne 0) {
      throw "pnpm build failed."
    }

    Write-Host "==> Building Pineburst ($ProfileName)..."
    if ($Debug) {
      cargo build --manifest-path src-tauri/Cargo.toml --features custom-protocol
    } else {
      cargo build --release --manifest-path src-tauri/Cargo.toml --features custom-protocol
    }
    if ($LASTEXITCODE -ne 0) {
      throw "cargo build failed."
    }
  } finally {
    Pop-Location
  }
}

if (-not (Test-Path $SourceExe)) {
  throw "Built binary not found at $SourceExe"
}

Write-Host "==> Installing pine to $TargetExe..."
New-Item -ItemType Directory -Force -Path $Prefix | Out-Null
Copy-Item $SourceExe $TargetExe -Force

$userPath = [Environment]::GetEnvironmentVariable("Path", "User")
$parts = @()
if ($userPath) {
  $parts = $userPath -split ";" | Where-Object { $_ -and $_.TrimEnd("\") -ne $Prefix.TrimEnd("\") }
}
[Environment]::SetEnvironmentVariable("Path", (@($Prefix) + $parts) -join ";", "User")
$env:Path = "$Prefix;$env:Path"

if (-not $SkipSetup) {
  Write-Host "==> Configuring AI coding agent clients..."
  & $TargetExe @SetupArgs
  if ($LASTEXITCODE -ne 0) {
    throw "pine setup failed."
  }
}

Write-Host "==> Running pine doctor..."
& $TargetExe doctor --scope $Scope
if ($LASTEXITCODE -ne 0) {
  throw "pine doctor failed."
}

Write-Host ""
Write-Host "Installed: $TargetExe"
Write-Host "Open a new terminal if 'pine' is not found in PATH yet."
