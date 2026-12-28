# TEMPORARY (wip/prerelease-* only): install the last test build, then
# install the new one over it, the way Evan does on his PC. Part 1 uses the
# runner's own account; part 2 uses an administrator without elevation who
# already sits in Performance Log Users, his state in beta.1.
param([Parameter(Mandatory)] [string] $Old, [Parameter(Mandatory)] [string] $New)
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

$oldHash, $newHash = (Hash $Old), (Hash $New)
Write-Host "old $oldHash"; Write-Host "new $newHash"
$newVersion = ((& $New --version | Out-String).Trim() -split ' ')[1]
$one = "$env:RUNNER_TEMP\dl1"; $two = "$env:RUNNER_TEMP\dl2"; New-Item -ItemType Directory -Force $one, $two | Out-Null
$oldExe = "$one\latch.exe"; $newExe = "$two\latch-new.exe"
Copy-Item $Old $oldExe; Copy-Item $New $newExe
$installed = "$env:LOCALAPPDATA\Programs\Latch\latch.exe"
$config = "$env:APPDATA\Latch\config.toml"
$uninstall = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\Latch'
$runKey = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run'
$menu = "$env:APPDATA\Microsoft\Windows\Start Menu\Programs\Latch.lnk"

Write-Host '=== the old build, installed and used'
Install $oldExe @() 'old'
$running = Wait-For { Get-Process latch -ErrorAction SilentlyContinue | Where-Object Path -eq $installed }
Check 'the old build runs from its install folder' ($null -ne $running)
Check 'the installed file matches the old build' ((Hash $installed) -eq $oldHash)
$null = $running.Handle
$null = Wait-For { Test-Path $config }
$text = (Get-Content -Raw $config) -replace 'toasts = true ', 'toasts = false'
$text += "`n[[game]]`nexe = `"MyGame.exe`"`nname = `"My game`"`nhdr = true`nsonar_preset = `"My preset`"`n"
[IO.File]::WriteAllText($config, $text)
Start-Sleep 3

Write-Host '=== the new file, opened with a plain double-click'
$plain = Start-Process $newExe -PassThru; $null = $plain.Handle
$left = $plain.WaitForExit(8000)
Write-Host "note  the plain start $($left ? 'exits' : 'stays open'); installed file unchanged: $((Hash $installed) -eq $oldHash); old build still runs: $(-not $running.HasExited)"
if (-not $left) { $plain.Kill(); $plain.WaitForExit() }

Write-Host '=== the new file, with --setup'
Install $newExe @('--setup') 'new'
Check 'the old build quits by itself' ($running.WaitForExit(5000) -and $running.ExitCode -eq 0) "exit code $($running.HasExited ? $running.ExitCode : 'none')"
$now = Wait-For { Get-Process latch -ErrorAction SilentlyContinue | Where-Object Path -eq $installed }
Check 'the new build runs from the same folder' ($null -ne $now -and $now.Id -ne $running.Id)
Check 'one Latch runs' (@(Get-Process | Where-Object Name -like 'latch*').Count -eq 1)
Check 'the installed file matches the new build' ((Hash $installed) -eq $newHash)
Check 'no old copy stays behind' ((@(Get-ChildItem (Split-Path $installed) -Name) -join ', ') -eq 'latch.exe')
Check 'Installed apps shows the new version' ((Get-ItemProperty $uninstall).DisplayVersion -eq $newVersion) (Get-ItemProperty $uninstall).DisplayVersion
Check 'Start with Windows opens the installed copy' ((Get-ItemProperty $runKey).Latch -like "*$installed*")
Check 'the Start menu shortcut stays' (Test-Path $menu)
$h = Window $now.Id
Check 'settings opens after the upgrade' ($null -ne $h)
if ($h) { Shot 'settings-after-upgrade' $h }
Check 'the config stays as it was, byte for byte' ([IO.File]::ReadAllText($config) -ceq $text)
$log = Get-Content -Raw "$env:LOCALAPPDATA\Latch\latch.log"
Check 'the new version starts with that config' ($log -match "latch $([regex]::Escape($newVersion)) starting" -and $log -notmatch 'config: ')

Write-Host '=== uninstall, keeping settings'
$null = $now.Handle
$u = Start-Process $installed -ArgumentList '--uninstall' -PassThru; $null = $u.Handle
$h = Window $u.Id
Shot 'uninstall' $h
Key $h '{ENTER}'; Start-Sleep 5; Key $h '{ESC}'
$null = $u.WaitForExit(10000)
$gone = Wait-For { -not (Test-Path (Split-Path $installed)) } 30
Check 'uninstall removes the program and its folder' ([bool] $gone)
Check 'uninstall stops Latch' ($now.WaitForExit(3000))
Check 'uninstall removes the entries' (-not (Test-Path $uninstall) -and -not (Test-Path $menu) -and -not (Get-ItemProperty $runKey).PSObject.Properties['Latch'])
Check 'uninstall keeps the config by default' (Test-Path $config)

Write-Host '=== event access, in his state'
$bytes = [byte[]]::new(18); [Security.Cryptography.RandomNumberGenerator]::Create().GetBytes($bytes)
$pw = ConvertTo-SecureString ('Aa1!' + [Convert]::ToBase64String($bytes)) -AsPlainText -Force
$null = New-LocalUser -Name latchadm -Password $pw
Add-LocalGroupMember -SID S-1-5-32-544 -Member latchadm
Add-LocalGroupMember -SID S-1-5-32-559 -Member latchadm
$cred = [pscredential]::new("$env:COMPUTERNAME\latchadm", $pw)
$d = 'C:\up'; New-Item -ItemType Directory -Force "$d\old", "$d\new" | Out-Null
icacls $d /grant '*S-1-1-0:(OI)(CI)F' | Out-Null
Copy-Item $Old "$d\old\latch.exe"; Copy-Item $New "$d\new\latch.exe"
'x' | Set-Content "$d\old\latch.portable"; 'x' | Set-Content "$d\new\latch.portable"
$theirs = 'C:\Users\latchadm\AppData\Local\Latch\latch.log'
foreach ($which in 'old', 'new') {
    $p = Start-Process "$d\$which\latch.exe" -Credential $cred -WorkingDirectory "$d\$which" -PassThru; $null = $p.Handle
    $h = Window $p.Id 12
    $lines = @(Get-Content $theirs | Select-String 'starting|event|detection|access' | ForEach-Object Line)
    Write-Host "--- $which"; $lines | Select-Object -Last 8 | ForEach-Object { Write-Host "    $_" }
    if ($h) { Shot "access-$which" $h }
    if ($which -eq 'new') {
        Check 'settings opens by itself with the ask' ($null -ne $h -and ($lines -match 'asking once, in settings'))
    } else { Write-Host "note  the old build opens settings by itself: $($null -ne $h)" }
    $p.Kill(); $p.WaitForExit(); Start-Sleep 2
}
if ($script:failed) { throw "$($script:failed) upgrade check(s) failed" }
Write-Host 'All upgrade checks passed.'
