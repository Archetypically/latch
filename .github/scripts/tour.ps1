# TEMPORARY (wip branch only): screenshots of every page, light and dark.
param([string] $Exe, [string] $Out)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing, System.Windows.Forms
$source = Get-Content -Raw "$PSScriptRoot/smoke.ps1"
$code = [regex]::Match($source, "(?s)Add-Type -TypeDefinition @'\r?\n(.*?)\r?\n'@").Groups[1].Value
Add-Type -TypeDefinition ($code + @'

public static class Icons {
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern uint PrivateExtractIcons(string file, int index, int cx, int cy, IntPtr[] icons, IntPtr ids, uint n, uint flags);
    public static IntPtr Get(string file, int size) { var h = new IntPtr[1]; return PrivateExtractIcons(file, 0, size, size, h, IntPtr.Zero, 1, 0) == 1 ? h[0] : IntPtr.Zero; }
}
public static class Dpi {
    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)] struct Mode {
        [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 32)] public string Device; public ushort Spec, Driver, Size, Extra; public uint Fields;
        public int X, Y; public uint Orientation, Fixed; public short Color, Duplex, YRes, TT, Collate;
        [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 32)] public string Form; public ushort LogPixels; public uint Bits, Width, Height, Flags, Freq, a, b, c, d, e, f, g, h; }
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern bool EnumDisplaySettings(string dev, int n, ref Mode m);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int ChangeDisplaySettings(ref Mode m, uint flags);
    [DllImport("user32.dll")] static extern int GetDisplayConfigBufferSizes(uint flags, out uint paths, out uint modes);
    [DllImport("user32.dll")] static extern int QueryDisplayConfig(uint flags, ref uint np, byte[] paths, ref uint nm, byte[] modes, IntPtr topo);
    [DllImport("user32.dll")] static extern int DisplayConfigSetDeviceInfo(byte[] packet);
    [DllImport("user32.dll")] static extern int DisplayConfigGetDeviceInfo(byte[] packet);
    public static string Resolution(uint w, uint h) {
        var m = new Mode(); m.Size = (ushort)Marshal.SizeOf(typeof(Mode)); EnumDisplaySettings(null, -1, ref m);
        string was = m.Width + "x" + m.Height; m.Width = w; m.Height = h; m.Fields = 0x180000; return was + " -> " + ChangeDisplaySettings(ref m, 0); }
    public static string Scale(int rel) {
        uint np, nm; GetDisplayConfigBufferSizes(2, out np, out nm); var p = new byte[72 * np]; var mo = new byte[64 * nm];
        int q = QueryDisplayConfig(2, ref np, p, ref nm, mo, IntPtr.Zero);
        var get = new byte[32]; BitConverter.GetBytes(-3).CopyTo(get, 0); BitConverter.GetBytes(32).CopyTo(get, 4); Array.Copy(p, 0, get, 8, 12);
        int g = DisplayConfigGetDeviceInfo(get);
        var set = new byte[24]; BitConverter.GetBytes(-4).CopyTo(set, 0); BitConverter.GetBytes(24).CopyTo(set, 4); Array.Copy(p, 0, set, 8, 12); BitConverter.GetBytes(rel).CopyTo(set, 20);
        return "query " + q + " get " + g + " min " + BitConverter.ToInt32(get, 20) + " cur " + BitConverter.ToInt32(get, 24) + " max " + BitConverter.ToInt32(get, 28) + " set " + DisplayConfigSetDeviceInfo(set); }
}
public static class Mouse {
    [DllImport("user32.dll")] static extern bool SetCursorPos(int x, int y);
    [DllImport("user32.dll")] static extern void mouse_event(uint flags, uint x, uint y, int data, IntPtr extra);
    public static void Right(int x, int y) { SetCursorPos(x, y); Thread.Sleep(150); mouse_event(8, 0, 0, 0, IntPtr.Zero); Thread.Sleep(50); mouse_event(16, 0, 0, 0, IntPtr.Zero); }
    public static void Move(int x, int y) { SetCursorPos(x, y); }
    public static void Drag(int x, int y, int tx, int ty, bool up) { SetCursorPos(x, y); Thread.Sleep(200); mouse_event(2, 0, 0, 0, IntPtr.Zero); Thread.Sleep(300); for (int i = 1; i <= 20; i++) { SetCursorPos(x + (tx - x) * i / 20, y + (ty - y) * i / 20); mouse_event(1, 0, 0, 0, IntPtr.Zero); Thread.Sleep(40); } if (up) Up(); }
    public static void Up() { mouse_event(4, 0, 0, 0, IntPtr.Zero); }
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

$csc = "$env:WINDIR\Microsoft.NET\Framework64\v4.0.30319\csc.exe"
$start = Join-Path ([IO.Path]::GetTempPath()) 'tour'; New-Item -ItemType Directory -Force $start | Out-Null
Set-Content "$start/dummy.cs" 'class Dummy { static void Main() { System.Threading.Thread.Sleep(600000); } }'

# How Windows scales an icon, beside a smooth reduction of the 256 px one.
$sheetExes = @(
  "C:\Program Files\Google\Chrome\Application\chrome.exe", "C:\Program Files\Mozilla Firefox\firefox.exe",
  "C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe", "C:\Program Files\Git\git-bash.exe",
  "C:\Program Files\7-Zip\7zFM.exe", "C:\Program Files\PowerShell\7\pwsh.exe", "$env:WINDIR\explorer.exe", "$env:WINDIR\System32\mmc.exe", $Exe) | Where-Object { Test-Path $_ }
$sizes = 16, 20, 24, 28, 32, 40
$b = [Drawing.Bitmap]::new(420, 48 * $sheetExes.Count); $g = [Drawing.Graphics]::FromImage($b); $g.Clear([Drawing.Color]::FromArgb(31,31,30))
$y = 4
foreach ($e in $sheetExes) {
  $x = 4
  foreach ($way in 'windows', 'smooth') { foreach ($s in $sizes) {
    $h = [Icons]::Get($e, $(if ($way -eq 'windows') { $s } else { 256 }))
    if ($h -ne [IntPtr]::Zero) {
      $bmp = [Drawing.Icon]::FromHandle($h).ToBitmap()
      if ($way -eq 'smooth') { $g.InterpolationMode = 'HighQualityBicubic'; $g.PixelOffsetMode = 'HighQuality' }
      $g.DrawImage($bmp, [Drawing.Rectangle]::new($x, $y, $s, $s)); $bmp.Dispose()
    }
    $x += $s + 6
  } $x += 8 }
  $y += 48
}
$g.Dispose(); $b.Save((Join-Path $Out 'icon-sheet.png'), [Drawing.Imaging.ImageFormat]::Png)
Write-Host "sheet: $($sheetExes -join '; ')"

# Two dummy games with real apps' icons, and one with none.
function Game([string] $Name, [string] $From) {
  $args = @('/nologo', "/out:$start\$Name.exe")
  if ($From) {
    $ms = [IO.MemoryStream]::new(); $entries = @()
    foreach ($s in 16, 24, 32, 48) {
      $bm = [Drawing.Bitmap]::new($s, $s); $gr = [Drawing.Graphics]::FromImage($bm); $gr.SmoothingMode = 'AntiAlias'; $gr.ScaleTransform($s / 48, $s / 48)
      switch ($From) {
        'orb' { $gr.FillEllipse([Drawing.SolidBrush]::new([Drawing.Color]::FromArgb(240, 120, 40)), 1, 1, 46, 46); $gr.FillEllipse([Drawing.Brushes]::White, 12, 12, 24, 24); $gr.FillEllipse([Drawing.SolidBrush]::new([Drawing.Color]::FromArgb(60, 70, 90)), 18, 18, 12, 12) }
        'gem' { $gr.FillPolygon([Drawing.SolidBrush]::new([Drawing.Color]::FromArgb(40, 160, 110)), [Drawing.PointF[]]@([Drawing.PointF]::new(24, 1), [Drawing.PointF]::new(47, 24), [Drawing.PointF]::new(24, 47), [Drawing.PointF]::new(1, 24))); $gr.FillPolygon([Drawing.SolidBrush]::new([Drawing.Color]::FromArgb(150, 230, 180)), [Drawing.PointF[]]@([Drawing.PointF]::new(24, 1), [Drawing.PointF]::new(24, 47), [Drawing.PointF]::new(1, 24))) }
        'tile' { $gr.FillRectangle([Drawing.SolidBrush]::new([Drawing.Color]::FromArgb(110, 80, 200)), 2, 2, 44, 44); $gr.FillRectangle([Drawing.SolidBrush]::new([Drawing.Color]::FromArgb(250, 210, 90)), 14, 14, 20, 20) }
      }
      $gr.Dispose(); $m = [IO.MemoryStream]::new(); $bm.Save($m, [Drawing.Imaging.ImageFormat]::Png); $entries += ,@($s, $m.ToArray())
    }
    $w = [IO.BinaryWriter]::new([IO.File]::Create("$start\$Name.ico")); $w.Write([byte[]](0,0,1,0,$entries.Count,0)); $off = 6 + 16 * $entries.Count
    foreach ($en in $entries) { $w.Write([byte[]]($en[0], $en[0], 0, 0, 1, 0, 32, 0)); $w.Write([uint32]$en[1].Length); $w.Write([uint32]$off); $off += $en[1].Length }
    foreach ($en in $entries) { $w.Write([byte[]]$en[1]) }; $w.Dispose()
    $args += "/win32icon:$start\$Name.ico"
  }
  & $csc @args "$start\dummy.cs" | Out-Host
}
Game 'Overwatch' 'orb'
Game 'Hades2' 'gem'
Game 'Dropped' 'tile'
Game 'Typed' 'gem'
Game 'NoIconGame' ''
$theme = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize'
Set-ItemProperty 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Policies\Explorer' NoDriveTypeAutoRun 255 -ErrorAction SilentlyContinue
New-Item -ItemType Directory -Force "$env:APPDATA\Latch" | Out-Null
if (-not (Test-Path 'HKCU:\Software\Latch')) { New-Item 'HKCU:\Software\Latch' | Out-Null }
Set-ItemProperty 'HKCU:\Software\Latch' FirstRunDone 1 -Type DWord
$configText = @"
[general]
toasts = false
check_updates = false
[[game]]
exe = "Overwatch.exe"
hdr = true
[[game]]
exe = "Hades2.exe"
name = "Hades II"
[[game]]
exe = "NoIconGame.exe"
name = "Game with no icon"
[[game]]
exe = "NeverRun.exe"
name = "Game not seen yet"
"@
Set-Content "$start/latch.portable" 'tour'; Copy-Item $Exe "$start/latch.exe" -Force
foreach ($a in 'notepad', 'mmc', "$env:WINDIR\regedit.exe") { try { Start-Process $a -WindowStyle Minimized } catch { "$_" } }
foreach ($a in @($sheetExes)[0..2]) { try { Start-Process $a -WindowStyle Minimized } catch { "$_" } }
Start-Sleep 4
foreach ($mode in 'light', 'dark', 'dark150') {
  try {
    $light = [int]($mode -eq 'light')
    Set-ItemProperty $theme AppsUseLightTheme $light -Type DWord; Set-ItemProperty $theme SystemUsesLightTheme $light -Type DWord
    if ($mode -eq 'dark150') { Write-Host "resolution $([Dpi]::Resolution(1920, 1080))"; Start-Sleep 2; Write-Host "scale $([Dpi]::Scale(2))"; Start-Sleep 3 }
    $k = 1; if ($mode -eq 'dark150') { $k = 1.5 }
    $text = $configText; if ($mode -eq 'dark150') { $text = $text.Replace('exe = "Overwatch.exe"', "exe = `"Overwatch.exe`"`nname = `"A game with a very long name: the special edition`"") }
    Set-Content "$env:APPDATA\Latch\config.toml" $text
    Remove-Item "$env:LOCALAPPDATA\Latch\game-paths.toml" -ErrorAction SilentlyContinue
    $p = Start-Process "$start/latch.exe" -PassThru; Start-Sleep 3
    Get-ChildItem 'HKCU:\Control Panel\NotifyIconSettings' -ErrorAction SilentlyContinue | ForEach-Object { Set-ItemProperty -LiteralPath $_.PSPath -Name IsPromoted -Value 1 -Type DWord }
    # Before any game has run: today's config after an update.
    Start-Process "$start/latch.exe"; $h = Win; Write-Host "$mode window scale $([Desk]::Scale($h))"
    WinShot "$mode-1-before-first-run" $h; [Desk]::Close($h); Start-Sleep 1
    foreach ($n in 'NoIconGame', 'Hades2', 'Overwatch') { Start-Process "$start\$n.exe" -WindowStyle Hidden; Start-Sleep 2 }
    Start-Process "$start/latch.exe"; $h = Win; WinShot "$mode-2-settings-engaged" $h
    ClickIn $h (60 * $k) ((137 + 3 * 50) * $k); Start-Sleep 1; WinShot "$mode-3-add" $h
    for ($i = 0; $i -lt 3; $i++) {
      if ([Desk]::Frame($h).Right -eq 0) { break }
      $f = [Desk]::Frame($h); [Mouse]::Wheel([int]($f.Left + 500 * $k), [int]($f.Top + 300 * $k), -60); WinShot "$mode-4-add-scroll$i" $h
    }
    $f = [Desk]::Frame($h); [Mouse]::Move([int]($f.Left + 450 * $k), [int]($f.Top + 300 * $k)); WinShot "$mode-5-add-hover" $h -Stay
    [Desk]::Close($h); Start-Sleep 1
    $tray = [Desk]::Find($p.Id, 'Latch.Tray'); $icon = [Desk]::Icon($tray, 1)
    [Desk]::Click([int](($icon.Left + $icon.Right) / 2), [int](($icon.Top + $icon.Bottom) / 2)); $h = Win; WinShot "$mode-6-flyout-engaged" $h; Keys '{ESC}'
    Stop-Process -Name Overwatch, Hades2 -Force; Start-Sleep 2
    [Desk]::Click([int](($icon.Left + $icon.Right) / 2), [int](($icon.Top + $icon.Bottom) / 2)); $h = Win; WinShot "$mode-7-flyout-no-icon-game" $h; Keys '{ESC}'
    Stop-Process -Name NoIconGame -Force; Start-Sleep 1
    # Idle cost with everything closed.
    $p.Refresh(); $c = $p.TotalProcessorTime.TotalMilliseconds; Start-Sleep 10; $p.Refresh(); Write-Host "$mode idle: $($p.TotalProcessorTime.TotalMilliseconds - $c) ms CPU in 10 s, $([int]($p.WorkingSet64/1MB)) MB"
    Get-Content "$env:LOCALAPPDATA\Latch\game-paths.toml"
  } catch { Write-Host "$mode failed: $_ $($_.ScriptStackTrace)"; $sc = [Windows.Forms.Screen]::PrimaryScreen.Bounds; Shot "$mode-error" 0 0 $sc.Width $sc.Height }
  Get-Process latch, Overwatch, Hades2, NoIconGame -ErrorAction SilentlyContinue | Stop-Process -Force; Start-Sleep 1
}
try {
  # Learning by path typed, picked and dropped; then a game that is gone.
  Set-Content "$env:APPDATA\Latch\config.toml" $configText
  $p = Start-Process "$start/latch.exe" -PassThru; Start-Sleep 3; Start-Process "$start/latch.exe"; $h = Win; $k = [Desk]::Scale($h)
  [Desk]::Raise($h); ClickIn $h (60 * $k) (287 * $k); ClickIn $h (400 * $k) (124 * $k)
  Keys "$start\Typed.exe{ENTER}"; Start-Sleep 1; WinShot 'learn-1-typed' $h
  ClickIn $h (60 * $k) (337 * $k); ClickIn $h (400 * $k) (124 * $k); Keys 'notepad'; ClickIn $h (400 * $k) (209 * $k); Start-Sleep 1; WinShot 'learn-2-picked' $h
  Set-Content "$start/drag.ps1" @"
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
`$f = New-Object Windows.Forms.Form; `$f.TopMost = `$true; `$f.FormBorderStyle = 'None'; `$f.StartPosition = 'Manual'; `$f.Location = '0,0'; `$f.Size = '80,80'; `$f.BackColor = 'Red'
`$f.Add_MouseDown({ `$d = New-Object Windows.Forms.DataObject; `$d.SetData([Windows.Forms.DataFormats]::FileDrop, [string[]]@('$start\Dropped.exe')); [void]`$f.DoDragDrop(`$d, 'Copy') })
[Windows.Forms.Application]::Run(`$f)
"@
  $drag = Start-Process powershell -ArgumentList '-STA', '-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', "$start/drag.ps1" -PassThru -WindowStyle Hidden; Start-Sleep 4
  $f = [Desk]::Frame($h); [Mouse]::Drag(40, 40, [int]($f.Left + 500 * $k), [int]($f.Top + 300 * $k), $false); Start-Sleep 1
  Shot 'learn-3-drop-over' $f.Left $f.Top ($f.Right - $f.Left) ($f.Bottom - $f.Top)
  [Mouse]::Up(); Start-Sleep 1; Stop-Process $drag -Force; WinShot 'learn-4-dropped' $h
  Write-Host 'PATHS after learning'; Get-Content "$env:LOCALAPPDATA\Latch\game-paths.toml"
  [Desk]::Close($h); Stop-Process $p -Force; Start-Sleep 1; Remove-Item "$start\Typed.exe"
  $p = Start-Process "$start/latch.exe" -PassThru; Start-Sleep 3; Start-Process "$start/latch.exe"; $h = Win; WinShot 'learn-5-typed-exe-deleted' $h
  Stop-Process $p -Force
} catch { Write-Host "learn failed: $_ $($_.ScriptStackTrace)"; $sc = [Windows.Forms.Screen]::PrimaryScreen.Bounds; Shot 'learn-error' 0 0 $sc.Width $sc.Height }
Select-String -Path "$env:LOCALAPPDATA\Latch\latch.log" -Pattern ' (ERROR|WARN) ' | Select-Object -Last 20 | ForEach-Object Line
exit 0
