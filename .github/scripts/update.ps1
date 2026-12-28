# TEMPORARY (wip/release-check-* only): start beta.3, let its own updater find
# the public release, and check what it leaves behind.
param([Parameter(Mandatory)] [string] $Old, [Parameter(Mandatory)] [string] $Expected, [Parameter(Mandatory)] [string] $Version, [switch] $Portable)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing, System.Windows.Forms
$source = Get-Content -Raw "$PSScriptRoot/smoke.ps1"
Add-Type -TypeDefinition ([regex]::Match($source, "(?s)Add-Type -TypeDefinition @'\r?\n(.*?)\r?\n'@").Groups[1].Value)
[Desk]::Init()
$script:failed = 0
function Check([string] $Name, [bool] $Ok, [string] $Detail = '') {
    if (-not $Ok) { $script:failed++ }
    Write-Host ("{0}  {1}{2}" -f ($Ok ? 'pass' : 'FAIL'), $Name, ($Detail ? ": $Detail" : ''))
}
function Wait-For([scriptblock] $Test, [int] $Seconds = 20) {
    $end = [DateTime]::UtcNow.AddSeconds($Seconds)
    do { $r = & $Test; if ($r) { return $r }; Start-Sleep -Milliseconds 100 } while ([DateTime]::UtcNow -lt $end)
}
function Window([int] $Id, [int] $Seconds = 20) { Wait-For { $h = [Desk]::Find($Id, ''); if ($h -ne [IntPtr]::Zero) { $h } } $Seconds }
function Hash([string] $Path) { (Get-FileHash -LiteralPath $Path -Algorithm SHA256).Hash.ToLower() }
function Shot([string] $Name, [IntPtr] $H) {
    [Desk]::Raise($H); [Desk]::Park(); Start-Sleep -Milliseconds 1500
    $f = [Desk]::Frame($H); $b = [Drawing.Bitmap]::new($f.Right - $f.Left, $f.Bottom - $f.Top)
    $g = [Drawing.Graphics]::FromImage($b); $g.CopyFromScreen($f.Left, $f.Top, 0, 0, $b.Size); $g.Dispose()
    $m = [IO.MemoryStream]::new(); $b.Save($m, [Drawing.Imaging.ImageFormat]::Png)
    Write-Host "SHOT $Name $([Convert]::ToBase64String($m.ToArray()))"
}
# Focus a window by its title bar, then press a key in it.
function Key([IntPtr] $H, [string] $K) {
    [Desk]::Raise($H); $f = [Desk]::Frame($H); [Desk]::Click($f.Left + 200, $f.Top + 16); Start-Sleep -Milliseconds 300
    [Windows.Forms.SendKeys]::SendWait($K); Start-Sleep -Milliseconds 700
}
# Install through the setup window: Install, the default options, Open Latch.
function Install([string] $Exe, [string[]] $Arguments, [string] $Shot) {
    $p = if ($Arguments) { Start-Process $Exe -ArgumentList $Arguments -PassThru } else { Start-Process $Exe -PassThru }
    $null = $p.Handle
    $h = Window $p.Id
    Check "$Shot opens setup" ($null -ne $h)
    if (-not $h) { throw 'no setup window' }
    Key $h '{ENTER}'; Key $h '{ENTER}'
    Start-Sleep 6
    Shot $Shot $h
    Key $h '{ENTER}'
    $null = $p.WaitForExit(10000)
}


$log = "$env:LOCALAPPDATA\Latch\latch.log"
$config = "$env:APPDATA\Latch\config.toml"
$uninstall = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\Latch'
$dl = "$env:RUNNER_TEMP\dl"; New-Item -ItemType Directory -Force $dl | Out-Null
Copy-Item $Old "$dl\latch.exe"
$oldVersion = ((& $Old --version | Out-String).Trim() -split ' ')[1]
if ($Portable) {
    'x' | Set-Content "$dl\latch.portable"
    $path = "$dl\latch.exe"
    Start-Process $path
} else {
    $path = "$env:LOCALAPPDATA\Programs\Latch\latch.exe"
    Install "$dl\latch.exe" @() 'beta.3-setup'
}
function Running { Get-Process latch* -ErrorAction SilentlyContinue | Where-Object Path -eq $path }
$first = Wait-For { Running }
$null = $first.Handle
Check "$oldVersion runs" ($null -ne $first -and (Hash $path) -eq (Hash $Old)) $path
$null = Wait-For { Test-Path $config }
$text = (Get-Content -Raw $config) + "`n[[game]]`nexe = `"MyGame.exe`"`nname = `"My game`"`nhdr = true`n"
[IO.File]::WriteAllText($config, $text)
Write-Host "=== waiting for the daily check, a minute after the start"
$seen = Wait-For { try { (Hash $path) -eq $Expected } catch { $false } } 150
if (-not $seen) { Get-Content $log | Select-String 'update:'; throw 'no update arrived' }
Check 'the old version quits' ($first.WaitForExit(30000))
$null = Wait-For { (Get-Content -Raw $log) -match "update: $([regex]::Escape($Version)) started; removing" } 40
$now = @(Running)
Check 'the new version runs alone' ($now.Count -eq 1 -and $now[0].Id -ne $first.Id)
Check 'the file reports the version' (((& $path --version | Out-String).Trim()) -eq "latch $Version")
Check 'the updated file matches the release' ((Hash $path) -eq $Expected) (Hash $path)
$null = Wait-For { -not (Test-Path "$(Split-Path $path)\latch.old.exe") } 35
Check 'no leftovers' (-not (Get-ChildItem (Split-Path $path) -Filter 'latch.*.exe') -and -not (Test-Path "$env:LOCALAPPDATA\Latch\update\pending.json")) ((Get-ChildItem (Split-Path $path) -Name) -join ', ')
Check 'the config stays, byte for byte' ([IO.File]::ReadAllText($config) -ceq $text)
if ($Portable) { Check 'nothing got installed' (-not (Test-Path $uninstall)) }
else { $v = (Get-ItemProperty $uninstall).DisplayVersion; Check 'Installed apps shows the new version' ($v -eq $Version) $v }
Write-Host '=== a restart on the new version'
[Threading.EventWaitHandle]::OpenExisting('Local\Latch.Quit').Set() | Out-Null
$null = $now[0].WaitForExit(10000)
$p = Start-Process $path -PassThru; $null = $p.Handle
Start-Sleep 5
Check 'it starts again' (-not $p.HasExited)
if (-not $Portable) {
    $null = Wait-For { (Get-Content -Raw $log) -match "update: $([regex]::Escape($Version)) matches the newest release" } 90
    Check 'its own check says up to date' ((Get-Content -Raw $log) -match "update: $([regex]::Escape($Version)) matches the newest release")
}
Get-Content $log | Select-String 'update:|starting|ERROR|WARN' | ForEach-Object { Write-Host $_.Line }
if ($script:failed) { throw "$($script:failed) check(s) failed" }
