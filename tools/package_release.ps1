# Builds the Windows release zip for a GitHub Release:
#   target\dist\CMC-Private-Quant-Terminal-v<version>-windows-x64.zip
# containing the executable, LICENSE, THIRD_PARTY_LICENSES.txt, README.md and .env.example.
# Run from the repository root after `cargo build --release`.
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
Set-Location $root

$version = (Select-String -Path Cargo.toml -Pattern '^version = "(.+)"').Matches[0].Groups[1].Value
$exe = Join-Path $root 'target\release\cmc_private_quant_terminal.exe'
if (-not (Test-Path $exe)) { throw "missing $exe - run cargo build --release first" }

$name = "CMC-Private-Quant-Terminal-v$version-windows-x64"
$stage = Join-Path $root "target\dist\$name"
if (Test-Path $stage) { Remove-Item -Recurse -Force $stage }
New-Item -ItemType Directory -Force $stage | Out-Null

Copy-Item $exe (Join-Path $stage 'CMC Private Quant Terminal.exe')
foreach ($f in @('LICENSE', 'THIRD_PARTY_LICENSES.txt', 'README.md', '.env.example')) {
    Copy-Item (Join-Path $root $f) $stage
}

$zip = Join-Path $root "target\dist\$name.zip"
if (Test-Path $zip) { Remove-Item -Force $zip }
Compress-Archive -Path (Join-Path $stage '*') -DestinationPath $zip
$hash = (Get-FileHash $zip -Algorithm SHA256).Hash
"$zip"
"SHA256 $hash"
