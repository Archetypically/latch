# Package latch-portable.zip: latch.exe beside latch.portable, the marker
# that keeps a copy portable (src/core/setup.rs, PORTABLE_MARKER). CI and the
# release workflow both run this, so the zip is the same in both.
param(
    [Parameter(Mandatory)] [string] $Exe,
    [Parameter(Mandatory)] [string] $Out
)
$ErrorActionPreference = 'Stop'
$stage = Join-Path ([IO.Path]::GetTempPath()) "latch-portable-$PID"
New-Item -ItemType Directory -Force -Path $stage | Out-Null
try {
    Copy-Item -LiteralPath $Exe -Destination (Join-Path $stage 'latch.exe')
    $note = "This file keeps Latch portable. Latch runs from this folder and never offers to install.`r`n"
    [IO.File]::WriteAllText((Join-Path $stage 'latch.portable'), $note)
    if (Test-Path -LiteralPath $Out) { Remove-Item -LiteralPath $Out }
    Compress-Archive -Path (Join-Path $stage '*') -DestinationPath $Out
    Write-Host "Packaged $Out"
} finally {
    Remove-Item -LiteralPath $stage -Recurse -Force
}
