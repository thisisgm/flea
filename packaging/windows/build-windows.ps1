<#
.SYNOPSIS
    Build & package real GPU-accelerated Flea for Windows (flea.exe + real GPUI D3D11 flea-gui.exe + plugins).
#>
[CmdletBinding()]
param(
    [string]$OutDir = "dist\windows"
)
Set-StrictMode -Version Latest
$ErrorActionPreference = "Stop"

$RepoRoot  = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
$OutPath   = Join-Path $RepoRoot $OutDir
$TargetDir = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $RepoRoot "target" }

Push-Location $RepoRoot
try {
    cargo build --release -p flea -p flea-gui
} finally {
    Pop-Location
}

New-Item -ItemType Directory -Force -Path $OutPath | Out-Null
Copy-Item (Join-Path $TargetDir "release\flea.exe") $OutPath -Force
Copy-Item (Join-Path $TargetDir "release\flea-gui.exe") $OutPath -Force
Copy-Item (Join-Path $RepoRoot "crates\flea-gui\flea-gui.exe.manifest") (Join-Path $OutPath "flea-gui.exe.manifest") -Force
Copy-Item (Join-Path $RepoRoot "LICENSE") $OutPath -Force

$pluginsDst = Join-Path $OutPath "plugins"
if (Test-Path $pluginsDst) { Remove-Item -Recurse -Force $pluginsDst }
Copy-Item -Recurse -Force (Join-Path $RepoRoot "examples\plugins") $pluginsDst

Get-ChildItem (Join-Path $OutPath "*.exe") | ForEach-Object {
    $h = (Get-FileHash $_.FullName -Algorithm SHA256).Hash.ToLowerInvariant()
    "$h  $($_.Name)"
} | Set-Content (Join-Path $OutPath "SHA256SUMS") -Encoding ASCII

Get-ChildItem $OutPath | Format-Table Name, Length
