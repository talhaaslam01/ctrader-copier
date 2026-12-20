# Packages the portable Windows build: target/release/copier-desktop.exe +
# README into dist-portable/cTrader-Copier-<version>-portable-windows-x64.zip
# with a SHA-256 checksum file. Run after `npx tauri build` (bundling is off).
param([Parameter(Mandatory = $true)][string]$Version)
$ErrorActionPreference = 'Stop'

$root = Split-Path -Parent $PSScriptRoot
$name = "cTrader-Copier-$Version-portable-windows-x64"
$out = Join-Path $root 'dist-portable'
$stage = Join-Path $out $name

if (Test-Path $out) { Remove-Item -Recurse -Force $out }
New-Item -ItemType Directory -Force -Path $stage | Out-Null
Copy-Item (Join-Path $root 'target/release/copier-desktop.exe') (Join-Path $stage 'cTrader Copier.exe')
Copy-Item (Join-Path $root 'packaging/windows/README.txt') (Join-Path $stage 'README.txt')

$zip = Join-Path $out "$name.zip"
Compress-Archive -Path (Join-Path $stage '*') -DestinationPath $zip
$hash = (Get-FileHash -Algorithm SHA256 $zip).Hash.ToLower()
Set-Content -Path "$zip.sha256" -Value "$hash  $name.zip" -Encoding ascii
Write-Output "Packaged $zip ($hash)"
