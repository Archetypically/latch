# TEMPORARY (wip/prerelease-* only): install an earlier Latch, then open the
# new exe over it, as a double-click does.
# -Updated: the old build first updates itself to the public release.
# -Moved: the old build sits in a custom folder with a desktop shortcut and no
# Start menu one, and does not run when the new file opens.
param([Parameter(Mandatory)] [string] $Old, [Parameter(Mandatory)] [string] $New, [Parameter(Mandatory)] [string] $Public, [switch] $Moved, [switch] $Updated)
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

# Open the new file as a double-click does, where it should not offer anything.
function Quiet([string] $Name, [string] $Exe) {
    $before = Hash $installed
    $p = Start-Process $Exe -PassThru; $null = $p.Handle
    $h = Window $p.Id 4
    $left = $p.WaitForExit(6000)
    Check $Name ($null -eq $h -and $left -and (Hash $installed) -eq $before -and -not $running.HasExited) "window $($null -ne $h), exits $left"
    if (-not $left) { $p.Kill(); $p.WaitForExit() }
}
function Quit-Latch([Diagnostics.Process] $P) {
    [Threading.EventWaitHandle]::OpenExisting('Local\Latch.Quit').Set() | Out-Null
    if (-not $P.WaitForExit(10000)) { throw 'Latch did not quit' }
}
function Running { Wait-For { Get-Process latch -ErrorAction SilentlyContinue | Where-Object Path -eq $installed } }
function Link([string] $Path) { if (Test-Path $Path) { (New-Object -ComObject WScript.Shell).CreateShortcut($Path).TargetPath } }

$oldHash, $newHash = (Hash $Old), (Hash $New)
Write-Host "old $oldHash"; Write-Host "new $newHash"
$oldVersion = ((& $Old --version | Out-String).Trim() -split ' ')[1]
$newVersion = ((& $New --version | Out-String).Trim() -split ' ')[1]
Write-Host "=== $oldVersion to $newVersion$($Moved ? ', custom folder, not running' : ', running')"
$one = "$env:RUNNER_TEMP\dl1"; $two = "$env:RUNNER_TEMP\dl2"; $three = "$env:RUNNER_TEMP\dl3"
New-Item -ItemType Directory -Force $one, $two, $three | Out-Null
$oldExe = "$one\latch.exe"; $newExe = "$two\latch-$newVersion.exe"
Copy-Item $Old $oldExe; Copy-Item $New $newExe
Copy-Item $New "$three\latch.exe"; 'x' | Set-Content "$three\latch.portable"
$installed = "$env:LOCALAPPDATA\Programs\Latch\latch.exe"
$config = "$env:APPDATA\Latch\config.toml"
$uninstall = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\Latch'
$runKey = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run'
$menu = "$env:APPDATA\Microsoft\Windows\Start Menu\Programs\Latch.lnk"
$desktop = Join-Path ([Environment]::GetFolderPath('Desktop')) 'Latch.lnk'

Install $oldExe @() 'old'
$running = Running; $null = $running.Handle
Check 'the old build runs from its install folder' ((Hash $installed) -eq $oldHash)
$null = Wait-For { Test-Path $config }
if ($Updated) {
    # Its own check runs a minute after it starts. A refused GitHub call
    # waits a day, so start it again.
    $publicHash = Hash $Public
    foreach ($try in 1..4) {
        $done = Wait-For { (Hash $installed) -eq $publicHash } 100
        if ($done) { break }
        Get-Content "$env:LOCALAPPDATA\Latch\latch.log" | Where-Object { $_ -match 'update' } | Select-Object -Last 3 | Write-Host
        Quit-Latch $running; $running = Start-Process $installed -PassThru; $null = $running.Handle
    }
    Check 'the old build updated itself to the public release' ([bool] $done)
    Start-Sleep 8
    $running = Running; $null = $running.Handle
    $oldHash = $publicHash; $oldVersion = ((& $installed --version | Out-String).Trim() -split ' ')[1]
    Write-Host "now $oldVersion; Installed apps says $((Get-ItemProperty $uninstall).DisplayVersion)"
}
$oldEntry = (Get-ItemProperty $uninstall).DisplayVersion
# The old build must not update itself in the middle of the checks.
$text = (Get-Content -Raw $config) -replace 'toasts = true ', 'toasts = false' -replace 'check_updates = true ', 'check_updates = false'
$text += "`n[[game]]`nexe = `"MyGame.exe`"`nname = `"My game`"`nhdr = true`nsonar_preset = `"My preset`"`n"
[IO.File]::WriteAllText($config, $text)
Start-Sleep 3

if ($Moved) {
    Quit-Latch $running
    $default = Split-Path $installed
    New-Item -ItemType Directory -Force 'C:\My apps' | Out-Null
    Move-Item $default 'C:\My apps\Latch'
    $installed = 'C:\My apps\Latch\latch.exe'
    Set-ItemProperty $uninstall InstallLocation (Split-Path $installed)
    Set-ItemProperty $uninstall UninstallString "`"$installed`" --uninstall"
    Remove-ItemProperty $runKey Latch
    Remove-Item $menu
    $link = (New-Object -ComObject WScript.Shell).CreateShortcut($desktop); $link.TargetPath = $installed; $link.Save()
} else {
    Quiet 'a newer copy marked portable offers nothing' "$three\latch.exe"
    Set-ItemProperty $uninstall DisplayVersion '0.1.2'
    Quiet 'a beta over an installed 0.1.2 offers nothing' $newExe
    Set-ItemProperty $uninstall DisplayVersion $newVersion
    Quiet 'the same version offers nothing' $newExe
    Set-ItemProperty $uninstall DisplayVersion $oldEntry
    $p = Start-Process $newExe -PassThru; $null = $p.Handle
    $h = Window $p.Id; Key $h '{ESC}'
    Check 'Cancel changes nothing' ($p.WaitForExit(5000) -and -not $running.HasExited -and (Hash $installed) -eq $oldHash)
}

Write-Host '=== the double-click'
$p = Start-Process $newExe -PassThru; $null = $p.Handle
$h = Window $p.Id
Check 'a double-click offers the upgrade' ($null -ne $h)
if (-not $h) { throw 'no upgrade window' }
Shot 'upgrade' $h
Key $h '{ENTER}'; Start-Sleep 6
Shot 'upgrade-done' $h
Key $h '{ENTER}'
Check 'the new file closes' ($p.WaitForExit(10000))
if (-not $Moved) { Check 'the old build quits by itself' ($running.WaitForExit(5000) -and $running.ExitCode -eq 0) }
$old = $running.Id
$running = Running; $null = $running.Handle
Check 'the new build runs from the same folder' ($running.Id -ne $old -and (Hash $installed) -eq $newHash) $installed
Check 'one Latch runs' (@(Get-Process | Where-Object Name -like 'latch*').Count -eq 1)
Check 'one copy exists' (((Get-ChildItem (Split-Path $installed) -Name) -join ', ') -eq 'latch.exe' -and (-not $Moved -or -not (Test-Path $default)))
$entry = Get-ItemProperty $uninstall
Check 'Installed apps shows the new version and the same folder' ($entry.DisplayVersion -eq $newVersion -and $entry.InstallLocation -eq (Split-Path $installed)) $entry.DisplayVersion
$starts = (Get-ItemProperty $runKey).PSObject.Properties['Latch']
if ($Moved) {
    Check 'Start with Windows stays off' ($null -eq $starts)
    Check 'the shortcuts stay as they were' (-not (Test-Path $menu) -and (Link $desktop) -eq $installed)
} else {
    Check 'Start with Windows stays on' ($starts.Value -like "*$installed*")
    Check 'the shortcuts stay as they were' ((Link $menu) -eq $installed -and -not (Test-Path $desktop))
}
$h = Window $running.Id
Check 'settings opens after the upgrade' ($null -ne $h)
if ($h) { Shot 'settings-after-upgrade' $h }
Check 'the config stays as it was, byte for byte' ([IO.File]::ReadAllText($config) -ceq $text)
$log = Get-Content -Raw "$env:LOCALAPPDATA\Latch\latch.log"
Check 'the new version starts with that config' ($log -match "(?s)latch $([regex]::Escape($newVersion)) starting(?!.*latch \S+ starting).*watching for 2 games")

Write-Host '=== the next sign-in'
Quit-Latch $running
$running = Start-Process $installed -PassThru; $null = $running.Handle
$h = Window $running.Id 5
Check 'the installed copy starts in the tray, with no window' ($null -eq $h -and -not $running.HasExited -and [Desk]::Find($running.Id, 'Latch.Tray') -ne [IntPtr]::Zero)
$p = Start-Process $newExe -PassThru; $null = $p.Handle
$quietly = $p.WaitForExit(8000)
Check 'opening the same file again only opens settings' ($quietly -and $null -ne (Window $running.Id 8))

Write-Host '=== the updater'
[IO.File]::WriteAllText($config, ($text -replace 'check_updates = false', 'check_updates = true'))
$latchLog = "$env:LOCALAPPDATA\Latch\latch.log"
$same = $null
foreach ($try in 1..4) {
    Quit-Latch $running
    $running = Start-Process $installed -PassThru; $null = $running.Handle
    $seen = @(Select-String -Path $latchLog -Pattern 'update: ').Count
    $same = Wait-For { @(Select-String -Path $latchLog -Pattern 'update: ' | Select-Object -Skip $seen | Where-Object Line -NotMatch 'checking').Line } 90
    Write-Host "    $($same -join ' | ')"
    if ($same -match 'matches the newest release') { break }
}
Start-Sleep 5
Check 'its own update check leaves the beta in place' ($same -match 'matches the newest release' -and -not $running.HasExited -and (Hash $installed) -eq $newHash) ((& $installed --version | Out-String).Trim())

Write-Host '=== uninstall, keeping settings'
$u = Start-Process $installed -ArgumentList '--uninstall' -PassThru; $null = $u.Handle
$h = Window $u.Id
Key $h '{ENTER}'; Start-Sleep 5; Key $h '{ESC}'
$null = $u.WaitForExit(10000)
$gone = Wait-For { -not (Test-Path (Split-Path $installed)) } 30
Check 'uninstall removes the program and its folder' ([bool] $gone)
Check 'uninstall removes the entries' (-not (Test-Path $uninstall) -and -not (Test-Path $menu) -and -not (Test-Path $desktop) -and -not (Get-ItemProperty $runKey).PSObject.Properties['Latch'])
Check 'uninstall keeps the config by default' (Test-Path $config)
if ($script:failed) { throw "$($script:failed) upgrade check(s) failed" }
Write-Host 'All upgrade checks passed.'
