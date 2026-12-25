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

$screen = [Windows.Forms.Screen]::PrimaryScreen.Bounds
$sheetExes = @("C:\Program Files\Google\Chrome\Application\chrome.exe", "C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe", "C:\Program Files\Git\git-bash.exe") | Where-Object { Test-Path $_ }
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
        'black' { $gr.FillEllipse([Drawing.Brushes]::Black, 1, 1, 46, 46); $gr.CompositingMode = 'SourceCopy'; $gr.FillRectangle([Drawing.Brushes]::Transparent, 20, 8, 8, 32) }
        'white' { $gr.FillEllipse([Drawing.Brushes]::White, 1, 1, 46, 46); $gr.CompositingMode = 'SourceCopy'; $gr.FillRectangle([Drawing.Brushes]::Transparent, 20, 8, 8, 32) }
        'navy' { $gr.FillRectangle([Drawing.SolidBrush]::new([Drawing.Color]::FromArgb(20, 30, 60)), 1, 1, 46, 46); $gr.FillRectangle([Drawing.SolidBrush]::new([Drawing.Color]::FromArgb(40, 50, 90)), 12, 12, 24, 24) }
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
Game 'Black' 'black'
Game 'White' 'white'
Game 'Navy' 'navy'
Game 'NoIconGame' ''
$theme = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize'
Set-ItemProperty 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Policies\Explorer' NoDriveTypeAutoRun 255 -ErrorAction SilentlyContinue
New-Item -ItemType Directory -Force "$env:APPDATA\Latch" | Out-Null
if (-not (Test-Path 'HKCU:\Software\Latch')) { New-Item 'HKCU:\Software\Latch' | Out-Null }
Set-ItemProperty 'HKCU:\Software\Latch' FirstRunDone 1 -Type DWord

$head = "[general]`ntoasts = false`ncheck_updates = false`n"
function Entry($exe, $name) { "[[game]]`nexe = `"$exe.exe`"`nname = `"$name`"`n" }
$short = $head + (Entry 'Overwatch' 'Colorful') + (Entry 'Black' 'Solid black') + (Entry 'White' 'Solid white') + (Entry 'Navy' 'Dark blue') + (Entry 'NoIconGame' 'No icon')
$long = $head + (Entry 'Overwatch' 'Game 01') + (Entry 'Black' 'Game 02') + (Entry 'White' 'Game 03') + (Entry 'Hades2' 'Game 04')
5..14 | ForEach-Object { $long += Entry ("Long{0:00}" -f $_) ("Game {0:00}" -f $_) }
Set-Content "$start/latch.portable" 'tour'; Copy-Item $Exe "$start/latch.exe" -Force
foreach ($a in 'notepad', 'mmc', "$env:WINDIR\regedit.exe", "$env:WINDIR\explorer.exe") { try { Start-Process $a -WindowStyle Minimized } catch { "$_" } }
foreach ($a in $sheetExes) { try { Start-Process $a -WindowStyle Minimized } catch { "$_" } }
Add-Type 'using System; using System.Runtime.InteropServices; public static class Sz { [DllImport("user32.dll")] static extern bool SetWindowPos(IntPtr h, IntPtr a, int x, int y, int w, int hh, uint f); public static void To(IntPtr h, int w, int hh) { SetWindowPos(h, IntPtr.Zero, 60, 60, w, hh, 0x14); } }'
Start-Sleep 3
$cfg = "$env:APPDATA\Latch\config.toml"
function Order { ((Select-String -Path $cfg -Pattern 'name = "Game (\d+)"').Matches | ForEach-Object { $_.Groups[1].Value }) -join ' ' }
foreach ($mode in 'light', 'dark') {
  try {
    $light = [int]($mode -eq 'light')
    Set-ItemProperty $theme AppsUseLightTheme $light -Type DWord; Set-ItemProperty $theme SystemUsesLightTheme $light -Type DWord
    Set-Content $cfg $short; Remove-Item "$env:LOCALAPPDATA\Latch\game-paths.toml" -ErrorAction SilentlyContinue
    $p = Start-Process "$start/latch.exe" -PassThru; Start-Sleep 3
    Get-ChildItem 'HKCU:\Control Panel\NotifyIconSettings' -ErrorAction SilentlyContinue | ForEach-Object { Set-ItemProperty -LiteralPath $_.PSPath -Name IsPromoted -Value 1 -Type DWord }
    foreach ($n in 'Overwatch', 'Navy', 'NoIconGame', $(if ($light) { 'Black' } else { 'White' }), $(if ($light) { 'White' } else { 'Black' })) { Start-Process "$start\$n.exe" -WindowStyle Hidden; Start-Sleep 1.5 }
    Start-Process "$start/latch.exe"; $h = Win; WinShot "$mode-1-icons" $h
    ClickIn $h 60 (137 + 4 * 52); Start-Sleep 1; WinShot "$mode-2-add" $h
    foreach ($i in 1, 2, 3) { $f = [Desk]::Frame($h); [Mouse]::Wheel($f.Left + 500, $f.Top + 300, -40); WinShot "$mode-3-add-scroll$i" $h }
    [Desk]::Close($h); Start-Sleep 1
    $tray = [Desk]::Find($p.Id, 'Latch.Tray'); $icon = [Desk]::Icon($tray, 1)
    [Desk]::Click([int](($icon.Left + $icon.Right) / 2), [int](($icon.Top + $icon.Bottom) / 2)); $h = Win; WinShot "$mode-4-flyout" $h; Keys '{ESC}'
    Get-Process Overwatch, Black, White, Navy, NoIconGame -ErrorAction SilentlyContinue | Stop-Process -Force; Start-Sleep 1

    # Browse: the file window, a pick, a shortcut, one already listed, a file that is no exe, a cancel.
    Set-Content $cfg $short; Start-Sleep 2; Set-Content "$start\readme.txt" 'x'
    $ws = New-Object -ComObject WScript.Shell; $ln = $ws.CreateShortcut("$start\Link to Hades.lnk"); $ln.TargetPath = "$start\Hades2.exe"; $ln.Save()
    function Browse([string] $Shot, [string] $Text) {
      ClickIn $h ($script:bx) 124
      $d = [IntPtr]::Zero; for ($i = 0; $i -lt 60 -and $d -eq [IntPtr]::Zero; $i++) { Start-Sleep -Milliseconds 150; $d = [Desk]::Find($p.Id, '#32770') }
      Write-Host "file window for ${Shot}: $d"
      Start-Sleep 2; $sc = [Windows.Forms.Screen]::PrimaryScreen.Bounds
      if ($Text) { Keys $Text }
      if ($Shot) { Shot "$mode-$Shot" 0 0 $sc.Width $sc.Height }
      if ($Text) { Keys '{ENTER}' } else { Keys '{ESC}' }; Start-Sleep 2
      Write-Host "file window left: $([Desk]::Find($p.Id, '#32770'))"
    }
    Start-Process "$start/latch.exe"; $h = Win; ClickIn $h 60 (137 + 4 * 52); $script:bx = 560; WinShot "$mode-b1-add" $h
    [Sz]::To($h, 640, 440); Start-Sleep 1; WinShot "$mode-b2-add-smallest" $h; [Sz]::To($h, 762, 561); Start-Sleep 1
    Browse 'b3-window' ''; WinShot "$mode-b4-cancelled" $h
    Browse 'b5-folder' $start; $d = [Desk]::Find($p.Id, '#32770'); if ($d -ne [IntPtr]::Zero) { Shot "$mode-b6-folder-open" 0 0 $screen.Width $screen.Height; Keys "$start\Dropped.exe{ENTER}"; Start-Sleep 2 }
    WinShot "$mode-b7-picked" $h
    ClickIn $h 60 (137 + 5 * 52); Browse '' "$start\Link to Hades.lnk"; WinShot "$mode-b8-shortcut" $h
    ClickIn $h 60 (137 + 5 * 52); Browse '' "$start\Overwatch.exe"; WinShot "$mode-b9-listed" $h
    ClickIn $h 60 (137 + 5 * 52); Browse '' "$start\readme.txt"; WinShot "$mode-b10-not-an-exe" $h
    Get-Content "$env:LOCALAPPDATA\Latch\game-paths.toml"; (Select-String -Path $cfg -Pattern '^exe').Line
    if ([Desk]::Find($p.Id, '#32770') -ne [IntPtr]::Zero) { Keys '{ESC}' }
    [Desk]::Close($h); Start-Sleep 1

    # A long list, at the default size and at the smallest.
    Set-Content $cfg $long; Start-Sleep 3
    Start-Process "$start/latch.exe"; $h = Win; WinShot "$mode-5-long-default" $h
    [Sz]::To($h, 640, 440); Start-Sleep 1; WinShot "$mode-6-long-smallest" $h
    $f = [Desk]::Frame($h); [Mouse]::Wheel($f.Left + 100, $f.Top + 120, -120); WinShot "$mode-7-long-wheel-end" $h
    [Mouse]::Wheel($f.Left + 100, $f.Top + 120, 120); ClickIn $h 90 90
    Keys '{DOWN}{DOWN}{DOWN}{DOWN}{DOWN}{DOWN}{DOWN}'; WinShot "$mode-8-long-keys-7-down" $h
    Keys '{END}'; WinShot "$mode-9-long-end-key" $h
    Keys '{HOME}'; WinShot "$mode-10-long-home-key" $h
    Keys '%{DOWN}%{DOWN}%{DOWN}%{DOWN}%{DOWN}%{DOWN}'; WinShot "$mode-11-long-alt-down-6" $h; Write-Host "ORDER after alt+down x6 on 01: $(Order)"
    [Mouse]::Wheel($f.Left + 100, $f.Top + 120, 120); Start-Sleep 1
    [Mouse]::Drag($f.Left + 90, $f.Top + 90, $f.Left + 90, $f.Top + 228, $false); Start-Sleep 3
    Shot "$mode-12-long-drag-held" $f.Left $f.Top ($f.Right - $f.Left) ($f.Bottom - $f.Top)
    [Mouse]::Up(); Start-Sleep 1; WinShot "$mode-13-long-dropped" $h; Write-Host "ORDER after dragging the first to the bottom edge: $(Order)"
    [Mouse]::Drag($f.Left + 90, $f.Top + 200, $f.Left + 90, $f.Top + 74, $false); Start-Sleep 3; [Mouse]::Up(); Start-Sleep 1; WinShot "$mode-14-long-dragged-up" $h; Write-Host "ORDER after dragging one to the top edge: $(Order)"
    $p.Refresh(); $c = $p.TotalProcessorTime.TotalMilliseconds; Start-Sleep 5; $p.Refresh(); Write-Host "$mode settings open, idle: $($p.TotalProcessorTime.TotalMilliseconds - $c) ms CPU in 5 s"
    [Desk]::Close($h)
  } catch { Write-Host "$mode failed: $_ $($_.ScriptStackTrace)"; $sc = [Windows.Forms.Screen]::PrimaryScreen.Bounds; Shot "$mode-error" 0 0 $sc.Width $sc.Height }
  Get-Process latch, Overwatch, Black, White, Navy, NoIconGame -ErrorAction SilentlyContinue | Stop-Process -Force; Start-Sleep 1
}
Select-String -Path "$env:LOCALAPPDATA\Latch\latch.log" -Pattern 'SHARE| (ERROR|WARN) ' | ForEach-Object { $_.Line -replace '^.*SHARE', 'SHARE' } | Sort-Object -Unique
exit 0
