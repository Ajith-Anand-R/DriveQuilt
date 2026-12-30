param(
    [string]$Root = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path
)

$ErrorActionPreference = "Stop"

$mdFiles = Get-ChildItem -Path $Root -Filter "*.md" -Recurse | Where-Object {
    $_.FullName -notmatch "\\target\\" -and $_.FullName -notmatch "\\.git\\"
}

$linkPattern = '\[[^\]]+\]\(([^)#]+)(?:#[^)]*)?\)'
$broken = @()
$totalLinks = 0

foreach ($file in $mdFiles) {
    $content = Get-Content -Path $file.FullName -Raw
    if (-not $content) { continue }
    $matches = [regex]::Matches($content, $linkPattern)
    foreach ($m in $matches) {
        $target = $m.Groups[1].Value.Trim()
        if ($target -match '^(https?://|mailto:|file://|conversation://)') { continue }
        if ([string]::IsNullOrWhiteSpace($target)) { continue }
        $totalLinks++
        $resolved = Join-Path $file.DirectoryName $target
        if (-not (Test-Path $resolved)) {
            $relSource = $file.FullName.Substring($Root.Length).TrimStart('\', '/')
            $broken += [PSCustomObject]@{
                Source = $relSource
                Target = $target
            }
        }
    }
}

Write-Output "Scanned $($mdFiles.Count) markdown files and $totalLinks internal links."
if ($broken.Count -gt 0) {
    Write-Output "BROKEN LINKS ($($broken.Count)):"
    $broken | Format-Table -AutoSize
    exit 1
} else {
    Write-Output "All internal markdown links are valid."
    exit 0
}
