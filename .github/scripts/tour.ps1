# TEMPORARY (wip branch only): screenshots of every page, light and dark.
param([string] $Exe, [string] $Old, [string] $Out)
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
foreach ($s in 'orb', 'gem', 'tile', 'black', 'white', 'navy') { Game $s $s }
python "$PSScriptRoot/fake_stores.py" $start

python -m http.server --help > $null
$gg = Start-Process python -ArgumentList "`"$PSScriptRoot/fake_gg.py`"" -PassThru -WindowStyle Hidden
for ($i = 0; $i -lt 50 -and -not (Test-Path 'C:\ProgramData\SteelSeries\GG\coreProps.json'); $i++) { Start-Sleep -Milliseconds 200 }
$theme = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize'
New-Item -ItemType Directory -Force "$env:APPDATA\Latch" | Out-Null
if (-not (Test-Path 'HKCU:\Software\Latch')) { New-Item 'HKCU:\Software\Latch' | Out-Null }
Set-ItemProperty 'HKCU:\Software\Latch' FirstRunDone 1 -Type DWord
Add-Type 'using System; using System.Runtime.InteropServices; public static class Sz { [DllImport("user32.dll")] static extern bool SetWindowPos(IntPtr h, IntPtr a, int x, int y, int w, int hh, uint f); public static void To(IntPtr h, int w, int hh) { SetWindowPos(h, IntPtr.Zero, 60, 60, w, hh, 0x14); } }'
$cfg = "$env:APPDATA\Latch\config.toml"; $log = "$env:LOCALAPPDATA\Latch\latch.log"
$one = "[general]`ntoasts = false`ncheck_updates = false`n`n[[game]]`nexe = `"Overwatch.exe`"`nhdr = true`nsonar_preset = `"Loudness`"`n"
function Preset { ((Get-Content $cfg) -match '^(sonar_preset|exe|monitor)') -join ' | ' }
function Area([int] $X, [int] $Y, [int] $W, [int] $H) {
    $f = [Desk]::Frame($h); $b = [Drawing.Bitmap]::new($W, $H); $g = [Drawing.Graphics]::FromImage($b)
    $g.CopyFromScreen($f.Left + $X, $f.Top + $Y, 0, 0, $b.Size); $g.Dispose(); return $b
}
function Changed($a, $b) { $n = 0; for ($i = 0; $i -lt $a.Width; $i++) { for ($j = 0; $j -lt $a.Height; $j++) { if ($a.GetPixel($i, $j) -ne $b.GetPixel($i, $j)) { $n++ } } }; return $n }
# Wheel over the open list; count the pixels that changed on the page's labels, left of it, and in the list.
function WheelTest([string] $What, [int] $X, [int] $Y, [int] $By) {
    $f = [Desk]::Frame($h); [Mouse]::Move($f.Left + $X, $f.Top + $Y); Start-Sleep -Milliseconds 300
    $p0 = Area 240 50 110 340; $l0 = Area ($X - 60) ($Y - 30) 120 60
    [Mouse]::Wheel($f.Left + $X, $f.Top + $Y, $By); Start-Sleep -Milliseconds 500
    $p1 = Area 240 50 110 340; $l1 = Area ($X - 60) ($Y - 30) 120 60
    Write-Host "WHEEL $What by ${By}: page changed $(Changed $p0 $p1) px, list changed $(Changed $l0 $l1) px"
}
function Start-Latch([string] $From) {
    New-Item -ItemType Directory -Force "$start/app" | Out-Null; Copy-Item $From "$start/app/latch.exe" -Force; Set-Content "$start/app/latch.portable" 'tour'
    Set-Content $cfg $one; Start-Process "$start/app/latch.exe"; Start-Sleep 2; Start-Process "$start/app/latch.exe"; $script:h = Win; [Desk]::Raise($h)
}
function Stop-Latch { Get-Process latch -ErrorAction SilentlyContinue | Stop-Process -Force; Start-Sleep 1 }
function Borrowed { @(Select-String -Path $log -Pattern 'RefCell already borrowed' -ErrorAction SilentlyContinue).Count }
# About: open the config and the log, moving the pointer over the window meanwhile.
function OpenTest([string] $What) {
    [Sz]::To($h, 762, 561); Start-Sleep 1; ClickIn $h 90 260; Start-Sleep 1; WinShot "$What-about" $h
    $before = Borrowed; $f = [Desk]::Frame($h)
    foreach ($y in 238, 302, 424, 487) {
        [Desk]::Raise($h); [Desk]::Click($f.Left + 700, $f.Top + $y)
        for ($i = 0; $i -lt 60; $i++) { [Mouse]::Move($f.Left + 300 + $i * 3, $f.Top + 200 + $i); Start-Sleep -Milliseconds 25 }
    }
    $sc = [Windows.Forms.Screen]::PrimaryScreen.Bounds; Shot "$What-opened" 0 0 $sc.Width $sc.Height
    Write-Host "OPEN ${What}: $((Borrowed) - $before) RefCell errors; windows: $((Get-Process | Where-Object MainWindowTitle | ForEach-Object { "$($_.Name) '$($_.MainWindowTitle)'" }) -join ', ')"
    Get-Process msedge, chrome, notepad -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue
}
function Set-Light([int] $L) { Set-ItemProperty $theme AppsUseLightTheme $L -Type DWord; Set-ItemProperty $theme SystemUsesLightTheme $L -Type DWord }
try {
    Set-Light 0
    # The page sits at its end, so a wheel up over the list would move it.
    foreach ($build in 'OLD', 'NEW') {
        Start-Latch ($build -eq 'OLD' ? $Old : $Exe); [Sz]::To($h, 640, 440); Start-Sleep 1; [Desk]::Click(([Desk]::Frame($h)).Left + 90, ([Desk]::Frame($h)).Top + 100)
        $f = [Desk]::Frame($h); [Mouse]::Wheel($f.Left + 300, $f.Top + 200, -1200); Start-Sleep -Milliseconds 500
        ClickIn $h 490 196; Start-Sleep -Milliseconds 600; WinShot "$build-open" $h; $y = 290
        WheelTest "$build down" 490 $y -120; WinShot "$build-down" $h -Stay
        WheelTest "$build past the end" 490 $y -2400; WheelTest "$build at the end, down" 490 $y -120; WinShot "$build-end" $h -Stay
        WheelTest "$build past the top" 490 $y 2400; WheelTest "$build at the top, up" 490 $y 120; WinShot "$build-top" $h -Stay
        if ($build -eq 'NEW') { WheelTest 'NEW over the search field, up' 490 196 120; WheelTest 'NEW beside the list, up' 300 200 120; WinShot 'NEW-beside' $h -Stay }
        Keys '{ESC}'; if ($build -eq 'OLD') { OpenTest 'old'; Stop-Latch }
    }
    [Sz]::To($h, 762, 561); Start-Sleep 1; ClickIn $h 90 200; ClickIn $h 90 100; Start-Sleep 1; WinShot 'game' $h
    ClickIn $h 610 360; WinShot 'open' $h
    Keys 'ftstps'; WinShot 'fuzzy' $h
    Keys '^a'; Keys 'ovrewatch'; WinShot 'typo' $h
    Keys '^a'; Keys 'zzzq'; WinShot 'none' $h; Keys '{ENTER}'; WinShot 'none-enter' $h
    Keys '^a{BACKSPACE}'; Keys '{DOWN}{DOWN}{DOWN}{DOWN}{DOWN}{DOWN}{DOWN}{DOWN}{DOWN}{DOWN}'; WinShot 'keys-down' $h; Keys '{PGUP}'; WinShot 'keys-pgup' $h
    Keys '^a'; Keys 'warzne{ENTER}'; WinShot 'picked' $h; Write-Host "warzne picked: $(Preset)"
    Keys '{ENTER}'; WinShot 'reopened-enter' $h; Keys '{ESC}'; WinShot 'escaped' $h
    Keys ' '; WinShot 'reopened-space' $h; Keys '{TAB}'; WinShot 'tabbed' $h; Keys '+{TAB}'; WinShot 'shift-tabbed' $h
    Keys '{ENTER}'; Keys 'dont{ENTER}'; Write-Host "dont picked: $(Preset)"
    ClickIn $h 610 360; Keys 'fps'; ClickIn $h 610 310; Start-Sleep -Milliseconds 500; WinShot 'clicked-row' $h; Write-Host "row clicked: $(Preset)"
    ClickIn $h 610 360; ClickIn $h 300 520; WinShot 'clicked-away' $h
    ClickIn $h 610 298; WinShot 'monitor' $h; Keys 'hypr'; WinShot 'monitor-typed' $h; Keys '{ENTER}'; Write-Host "monitor picked: $(Preset)"
    ClickIn $h 90 184; Start-Sleep 1; ClickIn $h 610 180; WinShot 'desktop' $h; Keys 'bas hevy'; WinShot 'desktop-typed' $h; Keys '{TAB}'; WinShot 'desktop-tabbed' $h
    ClickIn $h 90 138; Start-Sleep 2; WinShot 'add' $h; [Sz]::To($h, 640, 440); Start-Sleep 1; WheelTest 'NEW add a game' 420 260 -120
    [Sz]::To($h, 762, 561); Keys 'hads'; WinShot 'add-fuzzy' $h; Keys '{ENTER}'; Write-Host "hads enter picked: $(Preset)"; Keys '{DOWN}'; WinShot 'add-fuzzy-down' $h; Keys '^a'; Keys 'stardw valy'; WinShot 'add-fuzzy-2' $h; Keys '^a'; Keys 'zelda'; WinShot 'add-none' $h; Keys '{ESC}{ESC}'
    OpenTest 'new'; Stop-Latch
    Set-Light 1; Start-Latch $Exe; ClickIn $h 610 360; Keys 'ftstps'; WinShot 'light-fuzzy' $h; Keys '^a{BACKSPACE}'; WinShot 'light-open' $h
} catch { Write-Host "failed: $_ $($_.ScriptStackTrace)"; $sc = [Windows.Forms.Screen]::PrimaryScreen.Bounds; Shot "error" 0 0 $sc.Width $sc.Height }
Stop-Latch; Stop-Process $gg -Force -ErrorAction SilentlyContinue
Select-String -Path $log -Pattern ' (ERROR|WARN) ' | ForEach-Object Line | ForEach-Object { $_.Substring(0, [Math]::Min(200, $_.Length)) } | Group-Object { $_.Substring(21) } | ForEach-Object { "$($_.Count) x $($_.Name)" }
exit 0
