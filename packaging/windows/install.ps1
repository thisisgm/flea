<#
.SYNOPSIS
    Install Flea for Windows (flea.exe + flea-gui.exe) into %LOCALAPPDATA%\Obuntu\bin (or custom -InstallDir)
    and optionally set it as the default directory handler in HKCU.
#>
[CmdletBinding()]
param(
    [string]$DistDir = (Join-Path (Split-Path -Parent (Split-Path -Parent $PSScriptRoot)) "dist\windows"),
    [string]$InstallDir = (Join-Path $env:LOCALAPPDATA "Obuntu\bin"),
    [switch]$SetDefaultFileManager
)
Set-StrictMode -Version Latest
$ErrorActionPreference = "Stop"

$fleaExe    = Join-Path $DistDir "flea.exe"
$fleaGuiExe = Join-Path $DistDir "flea-gui.exe"
if (-not (Test-Path $fleaExe) -or -not (Test-Path $fleaGuiExe)) {
    throw "Missing dist binaries in $DistDir. Run .\packaging\windows\build-windows.ps1 first."
}

New-Item -ItemType Directory -Force -Path $InstallDir | Out-Null
Copy-Item $fleaExe    (Join-Path $InstallDir "flea.exe") -Force
Copy-Item $fleaGuiExe (Join-Path $InstallDir "flea-gui.exe") -Force

# Add InstallDir to User PATH if absent
$userPath = [Environment]::GetEnvironmentVariable("Path", "User")
$parts = @()
if ($userPath) { $parts = $userPath -split ";" | Where-Object { $_ -ne "" } }
if (-not ($parts | Where-Object { $_.TrimEnd("\").Equals($InstallDir.TrimEnd("\"), [StringComparison]::OrdinalIgnoreCase) })) {
    $newPath = (($parts + $InstallDir) -join ";")
    [Environment]::SetEnvironmentVariable("Path", $newPath, "User")
}

# Ensure canonical ~/.config/flea directory exists
$fleaCfg = Join-Path $HOME ".config\flea"
New-Item -ItemType Directory -Force -Path $fleaCfg | Out-Null

if ($SetDefaultFileManager) {
    $cmdKey = "HKCU:\Software\Classes\Directory\shell\open\command"
    New-Item -Path $cmdKey -Force | Out-Null
    Set-ItemProperty -Path $cmdKey -Name "(Default)" -Value "`"$(Join-Path $InstallDir 'flea-gui.exe')`" `"%1`""
}

Write-Host "[flea-windows] Installed flea.exe + flea-gui.exe to $InstallDir"
