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
$start = Join-Path ([IO.Path]::GetTempPath()) 'tour'; New-Item -ItemType Directory -Force $start, "$start/portable" | Out-Null
Copy-Item $Exe "$start/latch.exe" -Force; Copy-Item $Exe "$start/portable/latch.exe" -Force; Set-Content "$start/portable/latch.portable" 'tour'
$app = "$env:LOCALAPPDATA\Programs\Latch\latch.exe"
function Stop-All { Get-Process | Where-Object Name -like 'latch*' | Stop-Process -Force; Start-Sleep 1 }
Set-ItemProperty 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize' AppsUseLightTheme 0 -Type DWord
New-Item -ItemType Directory -Force "$env:APPDATA\Latch" | Out-Null
if (-not (Test-Path 'HKCU:\Software\Latch')) { New-Item 'HKCU:\Software\Latch' | Out-Null }
Set-ItemProperty 'HKCU:\Software\Latch' FirstRunDone 1 -Type DWord
$cfg = "$env:APPDATA\Latch\config.toml"
Set-Content $cfg "[general]`ntoasts = true`ncheck_updates = false`n[[game]]`nexe = `"Overwatch.exe`"`n[[game]]`nexe = `"Hades2.exe`"`nhdr = true`nsonar_preset = `"Hades`"`n"
Start-Process "$start/portable/latch.exe"; Start-Sleep 3
Start-Process "$start/portable/latch.exe"; $h = Win
$tray = $null; foreach ($p in Get-Process latch) { $t = [Desk]::Find($p.Id, 'Latch.Tray'); if ($t -ne [IntPtr]::Zero) { $tray = $t } }
$scr = [Windows.Forms.Screen]::PrimaryScreen.Bounds
foreach ($key in Get-ChildItem 'HKCU:\Control Panel\NotifyIconSettings' -ErrorAction SilentlyContinue) {
    if ((Get-ItemProperty -LiteralPath $key.PSPath).ExecutablePath -like '*latch*') { Set-ItemProperty -LiteralPath $key.PSPath -Name IsPromoted -Value 1 -Type DWord; "promoted" }
}
Start-Sleep 3
function TrayMenu([string] $Name) {
    $i = [Desk]::Icon($tray, 1); if (-not $i) { "no tray icon"; return }
    [Mouse]::Right([int](($i.Left + $i.Right) / 2), [int](($i.Top + $i.Bottom) / 2)); Start-Sleep 1
    Shot $Name ($scr.Right - 520) ($scr.Bottom - 420) 520 420
    Keys '{ESC}'; Keys '{ESC}'
}
Add-Type 'using System; using System.Runtime.InteropServices; public static class Sz { [DllImport("user32.dll")] static extern bool SetWindowPos(IntPtr h, IntPtr a, int x, int y, int w, int hh, uint f); public static void To(IntPtr h, int w, int hh) { SetWindowPos(h, IntPtr.Zero, 60, 60, w, hh, 0x14); } }'
ClickIn $h 60 91; WinShot 'b1-idle' $h
TrayMenu 'm1-menu-idle'
Copy-Item "$env:WINDIR\System32\ping.exe" "$start/Hades2.exe" -Force; Start-Process "$start/Hades2.exe" '-n 40 127.0.0.1' -WindowStyle Hidden; Start-Sleep 3; Shot 'm2-toast' ($scr.Right - 520) ($scr.Bottom - 420) 520 420; Start-Sleep 2; WinShot 'b2-engaged-sonar-error' $h
Start-Sleep 4; TrayMenu 'm3-menu-engaged'
Stop-All
Get-Content "$env:LOCALAPPDATA\Latch\latch.log" -ErrorAction SilentlyContinue | Select-Object -Last 40
