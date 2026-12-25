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
foreach ($s in 'orb', 'gem', 'tile', 'black', 'white', 'navy') { Game $s $s }
python "$PSScriptRoot/fake_stores.py" $start
$theme = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize'
New-Item -ItemType Directory -Force "$env:APPDATA\Latch" | Out-Null
if (-not (Test-Path 'HKCU:\Software\Latch')) { New-Item 'HKCU:\Software\Latch' | Out-Null }
Set-ItemProperty 'HKCU:\Software\Latch' FirstRunDone 1 -Type DWord
Set-Content "$start/latch.portable" 'tour'; Copy-Item $Exe "$start/latch.exe" -Force
Add-Type 'using System; using System.Runtime.InteropServices; public static class Sz { [DllImport("user32.dll")] static extern bool SetWindowPos(IntPtr h, IntPtr a, int x, int y, int w, int hh, uint f); public static void To(IntPtr h, int w, int hh) { SetWindowPos(h, IntPtr.Zero, 60, 60, w, hh, 0x14); } }'
$cfg = "$env:APPDATA\Latch\config.toml"
$one = "[general]`ntoasts = false`ncheck_updates = false`n`n[[game]]`nexe = `"Overwatch.exe`"`nhdr = true`n"
foreach ($a in $sheetExes) { try { Start-Process $a -WindowStyle Minimized } catch { "$_" } }
Start-Sleep 12
function Exes { ((Get-Content $cfg) -match '^(exe|name)') -join ' | ' }
foreach ($mode in 'light', 'dark') {
  try {
    $light = [int]($mode -eq 'light')
    Set-ItemProperty $theme AppsUseLightTheme $light -Type DWord; Set-ItemProperty $theme SystemUsesLightTheme $light -Type DWord
    Set-Content $cfg $one; Remove-Item "$env:LOCALAPPDATA\Latch\game-paths.toml" -ErrorAction SilentlyContinue
    $p = Start-Process "$start/latch.exe" -PassThru; Start-Sleep 2
    Start-Process "$start/latch.exe"; $h = Win; WinShot "$mode-00-game" $h
    ClickIn $h 400 14; ClickIn $h 90 171; Start-Sleep 1; WinShot "$mode-01-open" $h
    ClickIn $h 90 171; Start-Sleep 1; WinShot "$mode-01b-reclicked" $h; Keys 'el'; WinShot "$mode-01c-reclicked-typed" $h; Keys '^a{BACKSPACE}'
    Keys '{DOWN}{DOWN}{DOWN}{DOWN}{DOWN}{DOWN}{DOWN}{DOWN}'; WinShot "$mode-02-keys-down-8" $h
    Keys '{UP}{UP}'; WinShot "$mode-03-keys-up-2" $h
    Keys 'hades'; WinShot "$mode-04-typing" $h
    Keys '^a'; Keys 'over'; WinShot "$mode-05-listed" $h
    Keys '^a'; Keys 'zelda'; WinShot "$mode-06-no-match" $h
    Keys '^a'; Keys 'C:\fake\Library\steamapps\common\Hades II\Ship\Other.exe'; WinShot "$mode-07-path" $h
    Keys '^a'; Keys 'bg3'; WinShot "$mode-08-unsure" $h
    Keys '{ENTER}'; WinShot "$mode-09-choose" $h
    Keys '{ESC}'; WinShot "$mode-10-choose-escaped" $h
    Keys '{ENTER}'; Start-Sleep 1; Keys '{DOWN}'; WinShot "$mode-11-choose-second" $h
    Keys '{ENTER}'; Start-Sleep 1; WinShot "$mode-12-added-unsure" $h; Write-Host "after unsure: $(Exes)"
    ClickIn $h 90 174; Start-Sleep 1; Keys 'elden{ENTER}'; Start-Sleep 1; WinShot "$mode-13-added-sure" $h; Write-Host "after sure: $(Exes)"
    # By pointer: hover, click a row; escape twice; a click reopens.
    $y = 122 + 52 + 52; ClickIn $h 90 $y; Start-Sleep 1; $f = [Desk]::Frame($h)
    [Mouse]::Move($f.Left + 400, $f.Top + 230); Start-Sleep -Milliseconds 400; WinShot "$mode-14-hover" $h -Stay
    [Mouse]::Wheel($f.Left + 400, $f.Top + 230, -40); WinShot "$mode-15-wheel" $h -Stay
    Keys '{ESC}'; WinShot "$mode-16-closed" $h
    Keys 'witcher'; ClickIn $h 420 172; Start-Sleep 1; WinShot "$mode-17-clicked-row" $h; Write-Host "after click: $(Exes)"
    $y += 52; ClickIn $h 90 $y; Start-Sleep 1; Keys 'fortnite'; Keys '{TAB}'; WinShot "$mode-18-tabbed-away" $h
    [Sz]::To($h, 640, 440); Start-Sleep 1; ClickIn $h 90 $y; ClickIn $h 420 124; WinShot "$mode-19-smallest" $h
    [Sz]::To($h, 762, 561); Start-Sleep 1
    [Desk]::Close($h); Start-Sleep 1
    Set-Content $cfg $one; Start-Sleep 2; Start-Process "$start/latch.exe"; $h = Win
    ClickIn $h 90 (122 + 36 + 17 + 38); Start-Sleep 1; WinShot "$mode-20-general" $h
    ClickIn $h 90 (122 + 36 + 17 + 38 + 38); Start-Sleep 1; WinShot "$mode-21-about" $h
    ClickIn $h 90 122; Start-Sleep 1; Keys 'baldur{ENTER}'; Start-Sleep 1; Keys '{UP}{DOWN}{DOWN}{DOWN}{ENTER}'; Start-Sleep 2; $sc = [Windows.Forms.Screen]::PrimaryScreen.Bounds; Shot "$mode-22-browse-folder" 0 0 $sc.Width $sc.Height; Keys '{ESC}'; Start-Sleep 1; WinShot "$mode-23-browse-cancelled" $h
    Set-Content $cfg "[general]`ntoasts = maybe"; Start-Sleep 2; ClickIn $h 420 300; Start-Sleep 1; WinShot "$mode-24-broken-config" $h
    Set-Content $cfg "[general]`ncheck_updates = false`n"; Start-Sleep 2; [Desk]::Close($h); Start-Sleep 1; Start-Process "$start/latch.exe"; $h = Win; Start-Sleep 1; WinShot "$mode-25-no-games" $h
    $p.Refresh(); $c = $p.TotalProcessorTime.TotalMilliseconds; Start-Sleep 5; $p.Refresh(); Write-Host "$mode list open, idle: $($p.TotalProcessorTime.TotalMilliseconds - $c) ms CPU in 5 s"
    $n = Start-Process notepad -PassThru; Start-Sleep 3
    ClickIn $h 90 122; Start-Sleep 1; WinShot "$mode-26-from-inactive" $h; Keys 'el'; WinShot "$mode-27-from-inactive-typed" $h
    Get-Process notepad -ErrorAction SilentlyContinue | Stop-Process -Force
    [Desk]::Close($h)
  } catch { Write-Host "$mode failed: $_ $($_.ScriptStackTrace)"; $sc = [Windows.Forms.Screen]::PrimaryScreen.Bounds; Shot "$mode-error" 0 0 $sc.Width $sc.Height }
  Get-Process latch -ErrorAction SilentlyContinue | Stop-Process -Force; Start-Sleep 1
}
Get-Content "$env:LOCALAPPDATA\Latch\game-paths.toml" -ErrorAction SilentlyContinue
Select-String -Path "$env:LOCALAPPDATA\Latch\latch.log" -Pattern 'found installed|steam:|epic:| (ERROR|WARN) ' | ForEach-Object Line
exit 0
