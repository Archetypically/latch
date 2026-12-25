# TEMPORARY (wip branch only): screenshots of every page, light and dark.
param([string] $Exe, [string] $Out)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing, System.Windows.Forms
$source = Get-Content -Raw "$PSScriptRoot/smoke.ps1"
$code = [regex]::Match($source, "(?s)Add-Type -TypeDefinition @'\r?\n(.*?)\r?\n'@").Groups[1].Value
Add-Type -TypeDefinition ($code + @'

public static class Mouse {
    [DllImport("user32.dll")] static extern bool SetCursorPos(int x, int y);
    [DllImport("user32.dll")] static extern void mouse_event(uint flags, uint x, uint y, int data, IntPtr extra);
    public static void Right(int x, int y) { SetCursorPos(x, y); Thread.Sleep(150); mouse_event(8, 0, 0, 0, IntPtr.Zero); Thread.Sleep(50); mouse_event(16, 0, 0, 0, IntPtr.Zero); }
    public static void Move(int x, int y) { SetCursorPos(x, y); }
    public static void Wheel(int x, int y, int by) { SetCursorPos(x, y); Thread.Sleep(100); for (int i = 0; i < 12; i++) { mouse_event(0x800, 0, 0, by, IntPtr.Zero); Thread.Sleep(20); } }
}
'@)
[Desk]::Init()
New-Item -ItemType Directory -Force $Out | Out-Null
$Out = (Resolve-Path $Out).Path
function Shot([string] $Name, [int] $X, [int] $Y, [int] $W, [int] $H) {
    $b = [Drawing.Bitmap]::new($W, $H); $g = [Drawing.Graphics]::FromImage($b)
    $g.CopyFromScreen($X, $Y, 0, 0, $b.Size); $g.Dispose()
    $b.Save((Join-Path $Out "$Name.png"), [Drawing.Imaging.ImageFormat]::Png); $b.Dispose()
}
function Win([string] $Exe) {
    for ($i = 0; $i -lt 80; $i++) {
        foreach ($p in Get-Process | Where-Object Name -like 'latch*') {
            $h = [Desk]::Find($p.Id, ''); if ($h -ne [IntPtr]::Zero) { Start-Sleep -Milliseconds 700; return $h }
        }
        Start-Sleep -Milliseconds 100
    }
    Write-Host 'no window'; return [IntPtr]::Zero
}
function WinShot([string] $Name, [IntPtr] $H, [switch] $Stay) {
    [Desk]::Raise($H); if (-not $Stay) { [Desk]::Park() }; Start-Sleep -Milliseconds 1200
    $f = [Desk]::Frame($H); Shot $Name $f.Left $f.Top ($f.Right - $f.Left) ($f.Bottom - $f.Top)
}
function ClickIn([IntPtr] $H, [int] $X, [int] $Y) { $f = [Desk]::Frame($H); [Desk]::Click($f.Left + $X, $f.Top + $Y); Start-Sleep -Milliseconds 300 }
function Keys([string] $K) { [Windows.Forms.SendKeys]::SendWait($K); Start-Sleep -Milliseconds 500 }
function Left([string] $When, [string] $Exe) {
    $run = (Get-Item 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run').GetValueNames() -like '*latch*'
    $apps = @(Get-ChildItem 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall' -ErrorAction SilentlyContinue | Where-Object PSChildName -like '*latch*')
    $start = @(Get-ChildItem "$env:APPDATA\Microsoft\Windows\Start Menu\Programs" -Recurse -Filter '*latch*.lnk')
    Write-Host "STATE $mode ${When}: exe $(Test-Path $Exe), folder $(Test-Path (Split-Path $Exe)), Start shortcut $($start.Count), Installed apps entry $($apps.Count), Run entry $(@($run).Count), latch processes $(@(Get-Process latch -ErrorAction SilentlyContinue).Count)"
}
$screen = [Windows.Forms.Screen]::PrimaryScreen.Bounds
$start = Join-Path ([IO.Path]::GetTempPath()) 'tour'; New-Item -ItemType Directory -Force $start | Out-Null
Copy-Item $Exe "$start/latch.exe"
$theme = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize'
foreach ($mode in 'light', 'dark') {
  try {
    $light = [int]($mode -eq 'light')
    Set-ItemProperty $theme AppsUseLightTheme $light -Type DWord
    Set-ItemProperty $theme SystemUsesLightTheme $light -Type DWord
    Copy-Item $Exe "$start/latch.exe" -Force
    Start-Process "$start/latch.exe" -ArgumentList '--setup'
    $h = Win; WinShot "$mode-setup-1" $h; ClickIn $h 200 16
    Keys '{ENTER}'; WinShot "$mode-setup-2-options" $h
    Keys '{ENTER}'; Start-Sleep 4; WinShot "$mode-setup-3-done" $h
    Keys '{ESC}'; Start-Sleep 3
    $p = Get-Process latch | Select-Object -First 1; $installed = $p.Path; Write-Host "installed: $installed"
    $tray = [Desk]::Find($p.Id, 'Latch.Tray')
    Get-ChildItem 'HKCU:\Control Panel\NotifyIconSettings' -ErrorAction SilentlyContinue | ForEach-Object { Set-ItemProperty -LiteralPath $_.PSPath -Name IsPromoted -Value 1 -Type DWord }
    Left 'after install' $installed
    Start-Sleep 1
    Start-Process $installed
    $h = Win; WinShot "$mode-settings-game" $h
    [Desk]::Raise($h); $f = [Desk]::Frame($h); [Mouse]::Wheel($f.Left + 500, $f.Top + 300, -240); WinShot "$mode-settings-game-end" $h
    ClickIn $h 320 484; WinShot "$mode-settings-remove-confirm" $h; Keys '{ESC}'
    ClickIn $h 60 137; Start-Sleep 1; WinShot "$mode-settings-add" $h
    [Mouse]::Move($f.Left + 450, $f.Top + 260); WinShot "$mode-settings-add-hover" $h -Stay
    [Desk]::Park(); Keys '{TAB}{TAB}{TAB}{TAB}'; WinShot "$mode-settings-add-focus" $h
    [Mouse]::Wheel($f.Left + 500, $f.Top + 300, -240)
    ClickIn $h 60 194; WinShot "$mode-settings-desktop" $h
    ClickIn $h 60 232; WinShot "$mode-settings-general" $h
    [Desk]::Click($f.Left + 680, $f.Top + 296); Start-Sleep -Milliseconds 120; Shot "$mode-settings-checking" $f.Left $f.Top ($f.Right - $f.Left) ($f.Bottom - $f.Top)
    [Mouse]::Wheel($f.Left + 500, $f.Top + 300, -240); WinShot "$mode-settings-general-end" $h
    [Desk]::Close($h); Start-Sleep 1
    $icon = [Desk]::Icon($tray, 1); $ix = [int](($icon.Left + $icon.Right) / 2); $iy = [int](($icon.Top + $icon.Bottom) / 2)
    [Mouse]::Right($ix, $iy); Start-Sleep 1
    [Mouse]::Move($ix - 60, $iy - 200); Start-Sleep -Milliseconds 500
    Shot "$mode-menu" ($screen.Right - 420) ($screen.Bottom - 460) 420 460
    Keys '{ESC}'; Start-Sleep 1
    [Desk]::Click($ix, $iy); $h = Win; WinShot "$mode-flyout" $h
    ClickIn $h 120 290; WinShot "$mode-flyout-paused" $h -Stay
    Keys '{ESC}'; Start-Sleep 1
    [Mouse]::Right($ix, $iy); Start-Sleep 1
    [Mouse]::Move(0, 0); Start-Sleep -Milliseconds 300
    Shot "$mode-menu-paused" ($screen.Right - 420) ($screen.Bottom - 460) 420 460
    Keys '{ESC}'; Start-Sleep 1
    Start-Process $installed -ArgumentList '--uninstall'
    $h = Win; WinShot "$mode-uninstall-1" $h; ClickIn $h 200 16
    Keys '{ENTER}'; Start-Sleep 4; WinShot "$mode-uninstall-2-done" $h; Keys '{ESC}'; Start-Sleep 5
    Left 'after uninstall' $installed
  } catch { Write-Host "$mode failed: $_ $($_.ScriptStackTrace)"; Shot "$mode-error" 0 0 $screen.Width $screen.Height }
  Get-Process latch -ErrorAction SilentlyContinue | Stop-Process -Force
  Start-Sleep 1
  try {
    # Without admin rights, to see the event access note.
    $plain = "$start/plain-$mode"; New-Item -ItemType Directory -Force $plain | Out-Null
    Copy-Item $Exe "$plain/latch.exe" -Force; Set-Content "$plain/latch.portable" 'tour'
    & icacls $start /grant '*S-1-5-32-545:(OI)(CI)F' /T | Out-Null
    runas /trustlevel:0x20000 "$plain\latch.exe"; Start-Sleep 4
    runas /trustlevel:0x20000 "$plain\latch.exe"
    $h = Win; $f = [Desk]::Frame($h); [Desk]::Raise($h)
    ClickIn $h 60 232; [Mouse]::Wheel($f.Left + 500, $f.Top + 300, 240); [Mouse]::Wheel($f.Left + 500, $f.Top + 300, -40)
    WinShot "$mode-access-note" $h
  } catch { Write-Host "$mode note failed: $_" }
  Get-Process latch -ErrorAction SilentlyContinue | Stop-Process -Force
  Start-Sleep 1
}
exit 0
