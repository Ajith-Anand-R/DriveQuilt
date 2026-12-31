# Builds pinned upstream rclone (v1.75.2) from source for DriveQuilt.
# Usage: pwsh -File scripts/build_rclone.ps1 [-OutDir dist\rclone]
param(
    [string]$OutDir = "dist\rclone",
    [string]$Tag = "v1.75.2",
    [string]$ExpectedCommit = "be8d6044eacb843b74d335db0c5fbe09222031fe"
)

$ErrorActionPreference = "Stop"

if (-not (Get-Command go -ErrorAction SilentlyContinue)) {
    throw "Go toolchain not found on PATH. Install Go 1.24+ to build rclone from source."
}

$workDir = Join-Path $env:TEMP ("drivequilt-rclone-build-" + [System.Guid]::NewGuid().ToString("N"))
New-Item -ItemType Directory -Force -Path $workDir | Out-Null
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null

try {
    $srcDir = Join-Path $workDir "rclone"
    Write-Host "Cloning rclone $Tag..."
    git clone --depth 1 --branch $Tag https://github.com/rclone/rclone.git $srcDir
    if ($LASTEXITCODE -ne 0) { throw "git clone failed" }

    Push-Location $srcDir
    $actualCommit = (git rev-parse HEAD).Trim()
    if ($ExpectedCommit -and $actualCommit -ne $ExpectedCommit) {
        throw "Commit mismatch for ${Tag}: expected $ExpectedCommit, got $actualCommit"
    }

    $outPath = (Resolve-Path $OutDir).Path
    $exePath = Join-Path $outPath "rclone.exe"
    Write-Host "Building rclone.exe ($actualCommit)..."
    go build -trimpath -ldflags="-s -w" -o $exePath .
    if ($LASTEXITCODE -ne 0) { throw "go build failed" }
    Pop-Location

    Write-Host "Built $exePath"
    & $exePath version
} finally {
    Remove-Item -Recurse -Force -ErrorAction SilentlyContinue $workDir
}
