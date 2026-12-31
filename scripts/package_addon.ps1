# Packages DriveQuilt as a RustyFiles community add-on ZIP matching official docs:
# https://github.com/gelenmedya/rustyfiles/blob/main/docs/addons.md
# https://github.com/gelenmedya/rustyfiles/blob/main/docs/addons/catalogue.md
#
# Usage: pwsh -File scripts/package_addon.ps1 [-Version 0.1.0] [-Arch x64] [-OutDir dist\addon] [-IncludeRclone]
param(
    [string]$Version = "0.1.0",
    [string]$Arch = "x64",
    [string]$OutDir = "dist\addon",
    [switch]$IncludeRclone
)

$ErrorActionPreference = "Stop"

$repoRoot = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path
$outPath = Join-Path $repoRoot $OutDir
New-Item -ItemType Directory -Force -Path $outPath | Out-Null

$stageDir = Join-Path $env:TEMP ("dq-addon-stage-" + [System.Guid]::NewGuid().ToString("N"))
New-Item -ItemType Directory -Force -Path $stageDir | Out-Null

try {
    Write-Host "Building drivequilt_desktop (release)..."
    cargo build --release -p drivequilt_desktop
    if ($LASTEXITCODE -ne 0) { throw "cargo build --release -p drivequilt_desktop failed" }

    $srcExe = Join-Path $repoRoot "target\release\drivequilt-desktop.exe"
    if (-not (Test-Path $srcExe)) { throw "Expected binary not found: $srcExe" }

    # Official RustyFiles rule: `<id>.exe` MUST sit at the TOP LEVEL of the ZIP!
    Copy-Item -LiteralPath $srcExe -Destination (Join-Path $stageDir "drivequilt.exe") -Force
    Copy-Item -LiteralPath (Join-Path $repoRoot "LICENSE") -Destination (Join-Path $stageDir "LICENSE") -Force
    Copy-Item -LiteralPath (Join-Path $repoRoot "THIRD_PARTY_NOTICES.md") -Destination (Join-Path $stageDir "THIRD_PARTY_NOTICES.md") -Force

    if ($IncludeRclone) {
        $rcloneExe = Join-Path $repoRoot "dist\rclone\rclone.exe"
        if (-not (Test-Path $rcloneExe)) {
            throw "IncludeRclone requested but $rcloneExe not found. Run scripts/build_rclone.ps1 first."
        }
        Copy-Item -LiteralPath $rcloneExe -Destination (Join-Path $stageDir "rclone.exe") -Force
    }

    $zipName = "drivequilt-$Version-$Arch.zip"
    $zipPath = Join-Path $outPath $zipName
    if (Test-Path $zipPath) { Remove-Item -LiteralPath $zipPath -Force }
    Compress-Archive -Path (Join-Path $stageDir "*") -DestinationPath $zipPath -Force

    $zipItem = Get-Item -LiteralPath $zipPath
    $sha256 = (Get-FileHash -LiteralPath $zipPath -Algorithm SHA256).Hash.ToLowerInvariant()

    # Emit verified local test manifest (usable via RUSTYFILES_ADDONS_MANIFEST)
    $entry = @{
        id           = "drivequilt"
        name         = "DriveQuilt"
        version      = $Version
        license      = "MIT OR Apache-2.0"
        source       = "https://github.com/Ajith-Anand-R/DriveQuilt"
        by           = "community"
        author       = "Alpha Innovations"
        experimental = $true
        uninstall    = "--uninstall"
        icon         = "https://raw.githubusercontent.com/Ajith-Anand-R/DriveQuilt/main/apps/desktop/assets/drivequilt-logo-dark.png"
        files        = @{
            $Arch = @{
                url    = "https://github.com/Ajith-Anand-R/DriveQuilt/releases/download/v$Version/$zipName"
                sha256 = $sha256
                size   = $zipItem.Length
            }
        }
        summary      = "Independent native Rust storage protection, versioned backups, and universal cloud explorer."
        description  = "Protects local folders with immutable BLAKE3-verified versioned backups, point-in-time recovery, and optional loopback rclone support for 70+ cloud providers. Zero plaintext token files on disk (OS keyring only). Network requests happen strictly to user-configured cloud providers. Settings and metadata remain in %APPDATA%\\drivequilt and %LOCALAPPDATA%\\DriveQuilt after removal; user backups and files are never deleted."
        usage        = "Open DriveQuilt directly or with --mode protection for the Protection dashboard. Settings live inside the app under Settings. Run with --uninstall to stop the running copy and remove any optional startup entry."
        screenshots  = @()
    }
    $localEntry = $entry.Clone()
    $localEntry.files = @{
        $Arch = @{
            url    = $zipItem.FullName
            sha256 = $sha256
            size   = $zipItem.Length
        }
    }

    $entryJson = $entry | ConvertTo-Json -Depth 8
    $localManifest = @{ addons = @($localEntry) } | ConvertTo-Json -Depth 8
    [IO.File]::WriteAllText((Join-Path $outPath "addons-entry.json"), $entryJson, [Text.UTF8Encoding]::new($false))
    [IO.File]::WriteAllText((Join-Path $outPath "local-addons.json"), $localManifest, [Text.UTF8Encoding]::new($false))

    Write-Host "Packaged: $zipPath"
    Write-Host "Size:     $($zipItem.Length) bytes"
    Write-Host "SHA-256:  $sha256"
    Write-Host "Manifest: $(Join-Path $outPath 'local-addons.json')"
} finally {
    Remove-Item -Recurse -Force -ErrorAction SilentlyContinue $stageDir
}
