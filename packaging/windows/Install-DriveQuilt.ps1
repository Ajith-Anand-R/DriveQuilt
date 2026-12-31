<#
.SYNOPSIS
    Per-user DriveQuilt installer & uninstaller for Windows (zero external tools required).
.DESCRIPTION
    Installs DriveQuilt into %LOCALAPPDATA%\Programs\DriveQuilt without administrator rights,
    creates a Start Menu shortcut (and optional Desktop shortcut), copies all required license
    and third-party notice files, and registers an uninstall entry in HKCU.
#>
[CmdletBinding()]
param(
    [switch]$Uninstall,
    [switch]$DesktopShortcut,
    [string]$SourceDir = $PSScriptRoot,
    [string]$InstallDir = (Join-Path $env:LOCALAPPDATA "Programs\DriveQuilt")
)

$ErrorActionPreference = "Stop"
$AppName = "DriveQuilt"
$AppVersion = "0.1.0-alpha.5"
$UninstallKey = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\DriveQuilt"
$StartMenuShortcut = Join-Path ([Environment]::GetFolderPath("Programs")) "DriveQuilt.lnk"
$DesktopShortcutPath = Join-Path ([Environment]::GetFolderPath("Desktop")) "DriveQuilt.lnk"

if ($Uninstall) {
    if (Test-Path $StartMenuShortcut) { Remove-Item $StartMenuShortcut -Force }
    if (Test-Path $DesktopShortcutPath) { Remove-Item $DesktopShortcutPath -Force }
    if (Test-Path $UninstallKey) { Remove-Item $UninstallKey -Recurse -Force }
    if (Test-Path $InstallDir) { Remove-Item $InstallDir -Recurse -Force }
    Write-Host "DriveQuilt has been uninstalled from $InstallDir."
    return
}

$DesktopExe = Join-Path $SourceDir "drivequilt-desktop.exe"
if (-not (Test-Path $DesktopExe)) {
    throw "Cannot find drivequilt-desktop.exe in '$SourceDir'."
}

New-Item -ItemType Directory -Path $InstallDir -Force | Out-Null

$files = @(
    "drivequilt-desktop.exe",
    "drivequilt.exe",
    "LICENSE",
    "LICENSE-MIT",
    "LICENSE-APACHE",
    "THIRD_PARTY_NOTICES.md",
    "README.md",
    "INSTALL.md",
    "Install-DriveQuilt.ps1"
)
foreach ($f in $files) {
    $src = Join-Path $SourceDir $f
    if (Test-Path $src) {
        Copy-Item $src -Destination (Join-Path $InstallDir $f) -Force
    }
}

$InstalledExe = Join-Path $InstallDir "drivequilt-desktop.exe"
$ws = New-Object -ComObject WScript.Shell

$sm = $ws.CreateShortcut($StartMenuShortcut)
$sm.TargetPath = $InstalledExe
$sm.WorkingDirectory = $InstallDir
$sm.Description = "DriveQuilt — Universal File Explorer and Intelligent Storage Platform"
$sm.IconLocation = "$InstalledExe,0"
$sm.Save()

if ($DesktopShortcut) {
    $dk = $ws.CreateShortcut($DesktopShortcutPath)
    $dk.TargetPath = $InstalledExe
    $dk.WorkingDirectory = $InstallDir
    $dk.Description = "DriveQuilt — Universal File Explorer and Intelligent Storage Platform"
    $dk.IconLocation = "$InstalledExe,0"
    $dk.Save()
}

New-Item -Path $UninstallKey -Force | Out-Null
Set-ItemProperty -Path $UninstallKey -Name "DisplayName" -Value $AppName
Set-ItemProperty -Path $UninstallKey -Name "DisplayVersion" -Value $AppVersion
Set-ItemProperty -Path $UninstallKey -Name "Publisher" -Value "Alpha Innovations"
Set-ItemProperty -Path $UninstallKey -Name "InstallLocation" -Value $InstallDir
Set-ItemProperty -Path $UninstallKey -Name "DisplayIcon" -Value "$InstalledExe,0"
Set-ItemProperty -Path $UninstallKey -Name "NoModify" -Value 1 -Type DWord
Set-ItemProperty -Path $UninstallKey -Name "NoRepair" -Value 1 -Type DWord
Set-ItemProperty -Path $UninstallKey -Name "UninstallString" -Value "powershell.exe -NoProfile -ExecutionPolicy Bypass -File `"$InstallDir\Install-DriveQuilt.ps1`" -Uninstall -InstallDir `"$InstallDir`""

Write-Host "Installed $AppName $AppVersion to $InstallDir"
Write-Host "Start Menu shortcut created at $StartMenuShortcut"
if ($DesktopShortcut) {
    Write-Host "Desktop shortcut created at $DesktopShortcutPath"
}
