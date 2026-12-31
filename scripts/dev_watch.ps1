# Live source-run development launcher for DriveQuilt Desktop (no installer / no .exe packaging needed).
# Uses `cargo-watch` when installed to automatically rebuild and restart whenever source files change.
# Usage: pwsh -File scripts/dev_watch.ps1 [-Release] [-Protection]
param(
    [switch]$Release,
    [switch]$Protection
)

$ErrorActionPreference = "Stop"

$modeArg = if ($Protection) { " -- --mode protection" } else { "" }
$relArg = if ($Release) { " --release" } else { "" }
$cmd = "run$relArg -p drivequilt_desktop$modeArg"

$hasWatch = $false
try {
    $null = cargo watch --version 2>&1
    if ($LASTEXITCODE -eq 0) { $hasWatch = $true }
} catch {
    $hasWatch = $false
}

if ($hasWatch) {
    Write-Host "Starting DriveQuilt live auto-rebuild dev watcher: cargo watch -x `"$cmd`""
    cargo watch -w crates -w apps -w vendor -x $cmd
} else {
    Write-Host "cargo-watch not installed; launching once via: cargo $cmd"
    Write-Host "Tip: install cargo-watch with: cargo install cargo-watch --locked"
    Invoke-Expression "cargo $cmd"
}
