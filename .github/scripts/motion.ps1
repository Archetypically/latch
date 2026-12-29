# TEMPORARY (wip branch only): record Latch's motion, clip by clip. The slow
# build runs everything at a tenth of the speed, and so does this script; its
# clips are then played ten times faster, which gives frames a runner without
# a GPU could never draw in time.
param([string] $Exe, [int] $Slow = 1, [string] $Part, [string] $Out)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing, System.Windows.Forms
$source = Get-Content -Raw "$PSScriptRoot/smoke.ps1"
$code = [regex]::Match($source, "(?s)Add-Type -TypeDefinition @'\r?\n(.*?)\r?\n'@").Groups[1].Value
Add-Type -TypeDefinition ($code + @'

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
    [StructLayout(LayoutKind.Sequential)] struct P { public int X, Y; }
    [DllImport("user32.dll")] static extern bool GetCursorPos(out P p);
    [DllImport("user32.dll")] static extern bool SetCursorPos(int x, int y);
    [DllImport("user32.dll")] static extern void mouse_event(uint flags, uint x, uint y, int data, IntPtr extra);
    [DllImport("user32.dll")] static extern bool SetWindowPos(IntPtr h, IntPtr a, int x, int y, int w, int hh, uint f);
    [DllImport("user32.dll")] static extern bool SystemParametersInfo(uint action, uint n, IntPtr p, uint flags);
    public static void Place(IntPtr h, int x, int y, int w, int hh) { SetWindowPos(h, (IntPtr)(-1), x, y, w, hh, 0x10); }
    /// Glide there like a hand: fast in the middle, slow at the ends.
    public static void Glide(int x, int y, int ms) {
        P from; GetCursorPos(out from); var clock = Stopwatch.StartNew();
        while (true) {
            double t = Math.Min(1.0, clock.ElapsedMilliseconds / (double)Math.Max(1, ms)); double e = t * t * (3 - 2 * t);
            SetCursorPos((int)Math.Round(from.X + (x - from.X) * e), (int)Math.Round(from.Y + (y - from.Y) * e));
            mouse_event(1, 0, 0, 0, IntPtr.Zero);
            if (t >= 1) return; Thread.Sleep(8);
        }
    }
    public static void Down() { mouse_event(2, 0, 0, 0, IntPtr.Zero); }
    public static void Up() { mouse_event(4, 0, 0, 0, IntPtr.Zero); }
    public static void Wheel(int by) { mouse_event(0x800, 0, 0, by, IntPtr.Zero); }
    [DllImport("user32.dll", EntryPoint = "SystemParametersInfo")] static extern bool GetParameter(uint action, uint n, out int value, uint flags);
    public static bool Get() { int on; GetParameter(0x1042, 0, out on, 0); return on != 0; }
    public static bool Animations(bool on) { return SystemParametersInfo(0x1043, 0, (IntPtr)(on ? 1 : 0), 3); }
}
'@)
[Desk]::Init()
New-Item -ItemType Directory -Force $Out | Out-Null; $Out = (Resolve-Path $Out).Path
$start = Join-Path ([IO.Path]::GetTempPath()) 'motion'; New-Item -ItemType Directory -Force "$start/app" | Out-Null

# --- Helpers ---------------------------------------------------------------
function Rest([int] $Ms) { [Windows.Forms.Application]::DoEvents(); Start-Sleep -Milliseconds ($Ms * $Slow) }
function Win([int] $Seconds = 15) {
    $end = [DateTime]::UtcNow.AddSeconds($Seconds)
    do {
        foreach ($p in Get-Process | Where-Object Name -like 'latch*') { $h = [Desk]::Find($p.Id, ''); if ($h -ne [IntPtr]::Zero) { return $h } }
        Start-Sleep -Milliseconds 20
    } while ([DateTime]::UtcNow -lt $end)
    throw 'no window'
}
function To([int] $X, [int] $Y, [int] $Ms = 260) { $f = [Desk]::Frame($script:h); [Mouse]::Glide($f.Left + $X, $f.Top + $Y, $Ms * $Slow) }
function Press { [Mouse]::Down(); Rest 90; [Mouse]::Up() }
function Click([int] $X, [int] $Y, [int] $After = 550) { To $X $Y; Rest 60; Press; Rest $After }
function Keys([string] $K, [int] $After = 300) { [Windows.Forms.SendKeys]::SendWait($K); Rest $After }
$script:rec = $null
function Rec([string] $Name, [int] $X, [int] $Y, [int] $W, [int] $H) {
    $W -= $W % 2; $H -= $H % 2
    $i = [Diagnostics.ProcessStartInfo]::new('ffmpeg'); $i.UseShellExecute = $false; $i.RedirectStandardInput = $true
    $rate = $Slow -gt 1 ? 30 : 60
    $i.Arguments = "-y -loglevel error -f gdigrab -framerate $rate -draw_mouse 1 -offset_x $X -offset_y $Y -video_size ${W}x$H -i desktop -c:v libx264 -preset ultrafast -crf 12 `"$start\$Name.mkv`""
    $script:rec = @{ P = [Diagnostics.Process]::Start($i); Name = $Name }
    Start-Sleep -Milliseconds 1200
}
function RecWin([string] $Name, [int] $Margin = 0) { $f = [Desk]::Frame($script:h); Rec $Name ($f.Left - $Margin) ($f.Top - $Margin) ($f.Right - $f.Left + 2 * $Margin) ($f.Bottom - $f.Top + 2 * $Margin) }
function Cut {
    $r = $script:rec; if (-not $r) { return }; $script:rec = $null
    $r.P.StandardInput.Write('q'); $r.P.StandardInput.Flush(); if (-not $r.P.WaitForExit(8000)) { $r.P.Kill() }
    $n = "$($r.Name)$($Slow -gt 1 ? '' : '-live')"
    # Slow clips start after the recorder's own lead-in.
    $filter = $Slow -gt 1 ? "setpts=(PTS-STARTPTS)/$Slow,fps=60" : 'fps=60'
    & ffmpeg -y -loglevel error -i "$start\$($r.Name).mkv" -vf $filter -c:v libx264 -preset slow -crf 21 -pix_fmt yuv420p -movflags +faststart "$Out\$n.mp4"
    Print "$n.mp4"
}
function Print([string] $Name) {
    $s = [Convert]::ToBase64String([IO.File]::ReadAllBytes("$Out\$Name"))
    $l = [Text.StringBuilder]::new(); [void] $l.AppendLine("BEGIN $Name")
    for ($i = 0; $i -lt $s.Length; $i += 8000) { [void] $l.AppendLine($s.Substring($i, [Math]::Min(8000, $s.Length - $i))) }
    [void] $l.Append("END $Name"); Write-Host $l.ToString()
}
function Shot([string] $Name, [int] $X, [int] $Y, [int] $W, [int] $H) {
    $b = [Drawing.Bitmap]::new($W, $H); $g = [Drawing.Graphics]::FromImage($b); $g.CopyFromScreen($X, $Y, 0, 0, $b.Size); $g.Dispose()
    $b.Save("$Out\$Name.png", [Drawing.Imaging.ImageFormat]::Png); $b.Dispose(); Print "$Name.png"
}
function WinShot([string] $Name) { $f = [Desk]::Frame($script:h); Shot $Name $f.Left $f.Top ($f.Right - $f.Left) ($f.Bottom - $f.Top) }
# One clip; when it fails, picture the screen and go on.
function Scene([string] $Name, [scriptblock] $Do) {
    Write-Host "scene $Name"
    try { & $Do } catch { Write-Host "$Name failed: $_ $($_.ScriptStackTrace)"; $s = [Windows.Forms.Screen]::PrimaryScreen.Bounds; Shot "$Name-error" 0 0 $s.Width $s.Height }
    Cut
}
function Theme([int] $Light) { $k = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize'; Set-ItemProperty $k AppsUseLightTheme $Light -Type DWord; Set-ItemProperty $k SystemUsesLightTheme $Light -Type DWord }

# --- Stand-ins -------------------------------------------------------------
$csc = "$env:WINDIR\Microsoft.NET\Framework64\v4.0.30319\csc.exe"
Set-Content "$start/dummy.cs" 'class Dummy { static void Main() { System.Threading.Thread.Sleep(600000); } }'
function Game([string] $Name, [scriptblock] $Draw) {
    $b = [Drawing.Bitmap]::new(48, 48); $g = [Drawing.Graphics]::FromImage($b); $g.SmoothingMode = 'AntiAlias'; & $Draw $g; $g.Dispose()
    $m = [IO.MemoryStream]::new(); $b.Save($m, [Drawing.Imaging.ImageFormat]::Png); $png = $m.ToArray()
    $w = [IO.BinaryWriter]::new([IO.File]::Create("$start\$Name.ico")); $w.Write([byte[]](0, 0, 1, 0, 1, 0, 48, 48, 0, 0, 1, 0, 32, 0)); $w.Write([uint32]$png.Length); $w.Write([uint32]22); $w.Write($png); $w.Dispose()
    & $csc /nologo "/win32icon:$start\$Name.ico" "/out:$start\$Name.exe" "$start\dummy.cs" | Out-Host
}
function Ink([int] $R, [int] $G, [int] $B) { [Drawing.SolidBrush]::new([Drawing.Color]::FromArgb($R, $G, $B)) }
Game 'orb' { param($g) $g.FillEllipse((Ink 240 120 40), 1, 1, 46, 46); $g.FillEllipse([Drawing.Brushes]::White, 12, 12, 24, 24); $g.FillEllipse((Ink 60 70 90), 18, 18, 12, 12) }
Game 'gem' { param($g) $g.TranslateTransform(24, 24); $g.RotateTransform(45); $g.FillRectangle((Ink 40 160 110), -16, -16, 32, 32); $g.FillRectangle((Ink 150 230 180), -16, -16, 16, 32) }
Game 'tile' { param($g) $g.FillRectangle((Ink 110 80 200), 2, 2, 44, 44); $g.FillRectangle((Ink 250 210 90), 14, 14, 20, 20) }
Game 'navy' { param($g) $g.FillRectangle((Ink 50 90 170), 1, 1, 46, 46); $g.FillRectangle((Ink 160 200 250), 12, 12, 24, 24) }
foreach ($n in 'black', 'white') { Copy-Item "$start/navy.exe" "$start/$n.exe" }
python "$PSScriptRoot/fake_stores.py" $start
$gg = Start-Process python -ArgumentList "`"$PSScriptRoot/fake_gg.py`"" -PassThru -WindowStyle Hidden
for ($i = 0; $i -lt 50 -and -not (Test-Path 'C:\ProgramData\SteelSeries\GG\coreProps.json'); $i++) { Start-Sleep -Milliseconds 200 }
New-Item -ItemType Directory -Force "$env:APPDATA\Latch", "$env:LOCALAPPDATA\Latch", "$start/run" | Out-Null
if (-not (Test-Path 'HKCU:\Software\Latch')) { New-Item 'HKCU:\Software\Latch' | Out-Null }
Set-ItemProperty 'HKCU:\Software\Latch' FirstRunDone 1 -Type DWord
$cfg = "$env:APPDATA\Latch\config.toml"; $log = "$env:LOCALAPPDATA\Latch\latch.log"
$app = "$start\app\latch.exe"
$general = "[general]`ntoasts = false`ncheck_updates = false`n"
function Entry([string] $File, [string] $Name) { "`n[[game]]`nexe = `"$File`"`nname = `"$Name`"`nhdr = true`n" }
$four = $general + (Entry 'Overwatch.exe' 'Overwatch 2') + (Entry 'Hades2.exe' 'Hades II') + (Entry 'witcher3.exe' 'The Witcher 3') + (Entry 'ForzaHorizon5.exe' 'Forza Horizon 5')
$many = $four + (Entry 'portal2.exe' 'Portal 2') + (Entry 'GoWR.exe' 'God of War') + (Entry 'HouseFlipper2.exe' 'House Flipper 2') + (Entry 'hollow_knight.exe' 'Hollow Knight')
Set-Content "$env:LOCALAPPDATA\Latch\game-paths.toml" @"
"overwatch.exe" = 'C:\fake\bnet\Overwatch\_retail_\Overwatch.exe'
"hades2.exe" = 'C:\fake\Library\steamapps\common\Hades II\Ship\Hades2.exe'
"witcher3.exe" = 'C:\fake\gog\The Witcher 3\bin\x64\witcher3.exe'
"forzahorizon5.exe" = 'C:\fake\epic\Fortnite\FortniteGame\Binaries\Win64\FortniteLauncher.exe'
"portal2.exe" = 'C:\fake\Library\steamapps\common\Portal 2\portal2.exe'
"gowr.exe" = 'C:\fake\Library\steamapps\common\GoWR\GoWR.exe'
"houseflipper2.exe" = 'C:\fake\Library\steamapps\common\HF2\HouseFlipper2.exe'
"hollow_knight.exe" = 'C:\fake\Library\steamapps\common\Hollow Knight\hollow_knight.exe'
"@
Copy-Item $Exe $app -Force; Set-Content "$start/app/latch.portable" 'x'
function Start-Latch([string] $Config) {
    Set-Content $cfg $Config; Start-Process $app; Start-Sleep 3
    foreach ($k in Get-ChildItem 'HKCU:\Control Panel\NotifyIconSettings' -ErrorAction SilentlyContinue | Where-Object { $_.GetValue('ExecutablePath') -eq $app }) { Set-ItemProperty -LiteralPath $k.PSPath -Name IsPromoted -Value 1 -Type DWord }
    Start-Sleep 1
}
function Stop-Latch { Get-Process latch -ErrorAction SilentlyContinue | Stop-Process -Force; Start-Sleep 1 }
function Settings([int] $W = 762, [int] $T = 630) {
    Start-Process $app; $script:h = Win; [Mouse]::Place($script:h, 80, 60, $W, $T); $f = [Desk]::Frame($script:h); [Mouse]::Glide($f.Left + 480, $f.Top + 16, 1); Start-Sleep 2
}
function CloseWin { [Desk]::Close($script:h); Start-Sleep 1 }
function Tray { $p = Get-Process latch | Select-Object -First 1; $t = [Desk]::Find($p.Id, 'Latch.Tray'); [Desk]::Icon($t, 1) }
$screen = [Windows.Forms.Screen]::PrimaryScreen.Bounds
Theme 0
# A server has "Animation effects" off.
Write-Host "animations were on: $([Windows.Forms.SystemInformation]::IsMenuAnimationEnabled) client area: $([Mouse]::Get())"
[void] [Mouse]::Animations($true); Write-Host "client area now: $([Mouse]::Get())"
# Nothing but a plain desktop behind the windows.
$form = [Windows.Forms.Form]::new(); $form.FormBorderStyle = 'None'; $form.BackColor = [Drawing.Color]::FromArgb(58, 62, 72); $form.StartPosition = 'Manual'; $form.Bounds = [Windows.Forms.Screen]::PrimaryScreen.WorkingArea; $form.ShowInTaskbar = $false
(New-Object -ComObject Shell.Application).MinimizeAll(); Start-Sleep 1; $form.Show(); [Windows.Forms.Application]::DoEvents()

# The rail's rows, by how many games are above them.
function GameY([int] $N) { 91 + 52 * $N }
$add, $desktop, $generalY, $about = 298, 355, 393, 431   # four games
$add -= 1

try {
if ($Part -eq 'first') {
    Start-Latch $four
    Scene 'flyout' {
        $i = Tray; $x = [int](($i.Left + $i.Right) / 2); $y = [int](($i.Top + $i.Bottom) / 2)
        [Mouse]::Glide($x - 120, $y - 200, 1)
        Rec 'flyout' ($screen.Right - 420) ($screen.Bottom - 480) 420 480
        [Mouse]::Glide($x, $y, 300 * $Slow); Rest 100; Press
        $script:h = Win; Rest 700
        $f = [Desk]::Frame($h); $height = $f.Bottom - $f.Top; Write-Host "flyout $($f.Left),$($f.Top) to $($f.Right),$($f.Bottom)"
        # From the bottom: Quit, Settings, a line, Pause, Release all, Re-apply, HDR.
        To 120 ($height - 124); Rest 150; To 120 ($height - 196) 500; Rest 200
        Press; Rest 1700
        To 120 ($height - 124); Rest 100; Press; Rest 900; Press; Rest 900
        WinShot "flyout-end-$Slow"
        Keys '{ESC}' 300
    }
    Scene 'throw' {
        $i = Tray; $x = [int](($i.Left + $i.Right) / 2); $y = [int](($i.Top + $i.Bottom) / 2)
        [Mouse]::Glide($x, $y, 1); Press; $script:h = Win; Rest 500
        Rec 'throw' ($screen.Right - 420) ($screen.Bottom - 480) 420 480
        Rest 200; $script:g = Start-Process 'C:\fake\bnet\Overwatch\_retail_\Overwatch.exe' -WindowStyle Hidden -PassThru; Rest 1500
        $g | Stop-Process -Force; Rest 1200
        [Desk]::Close($h); Start-Sleep 1
    }
    Scene 'pages' {
        Settings; RecWin 'pages'; Rest 200
        Click 110 (GameY 1); Click 110 (GameY 3); Click 110 $desktop; Click 110 $generalY; Click 110 $about 700; Click 110 (GameY 0) 700
        To 110 (GameY 3) 500; To 110 $about 400; Rest 300
    }
    Scene 'engage' {
        RecWin 'engage'; Rest 200; $script:g = Start-Process 'C:\fake\bnet\Overwatch\_retail_\Overwatch.exe' -WindowStyle Hidden -PassThru; Rest 1500
        $g | Stop-Process -Force; Rest 1200
    }
    CloseWin; Stop-Latch
}
if ($Part -eq 'second') {
    Start-Latch $four; Settings
    Scene 'controls' {
        To 480 16; Start-Sleep 1; RecWin 'controls'; Rest 200
        Click 697 232; Click 570 232; Click 649 232 700
        Click 700 430; Click 700 430 700
        Click 598 359 700; To 560 420 300; To 560 470 300; Click 560 450 900
        Click 325 510 900; Keys '{ESC}' 500
    }
    Scene 'problem' {
        RecWin 'problem'; Rest 200
        Click 598 170 200; Keys '^a' 50; Keys 'Hades2.exe' 100; Keys '{ENTER}' 900
        Click 598 170 200; Keys '^a' 50; Keys 'Hades2.exe' 100; Keys '{ENTER}' 900
        WinShot "problem-$Slow"
    }
    CloseWin; Stop-Latch
}
if ($Part -eq 'third') {
    Start-Latch $four; Settings
    Scene 'reorder' {
        To 480 16; Start-Sleep 1; RecWin 'reorder'; Rest 200
        To 110 (GameY 0); Rest 100; [Mouse]::Down(); Rest 100; To 114 (GameY 1) 300; To 116 ((GameY 2) + 6) 400; Rest 350; [Mouse]::Up(); Rest 800
        To 110 (GameY 3); Rest 100; [Mouse]::Down(); Rest 100; To 118 ((GameY 1) - 8) 450; Rest 250; To 420 ((GameY 1) + 60) 350; Rest 400; To 150 ((GameY 1) - 8) 350; Rest 200; Keys '{ESC}' 400; [Mouse]::Up(); Rest 500
    }
    Scene 'add' {
        To 480 16; Start-Sleep 1; RecWin 'add'; Rest 200
        Click 110 $add 1200
        To 420 210 300; To 420 310 400; Rest 200
        Keys 'bald' 600; Click 420 170 900; Click 262 148 700; Click 420 170 900; Click 420 200 1200
        WinShot "add-$Slow"
    }
    Scene 'remove' {
        To 480 16; Start-Sleep 1; RecWin 'remove'; Rest 200
        Click 110 (GameY 1) 500; Click 325 510 600; Press; Rest 900
    }
    CloseWin; Stop-Latch
}
if ($Part -eq 'fourth') {
    Scene 'long-list' {
        Start-Latch $many; Settings 700 470; RecWin 'long-list'; Rest 200
        Click 110 (GameY 2) 500; Click 110 385 700; Click 110 (GameY 1) 700
        To 110 (GameY 2) 200; for ($n = 0; $n -lt 6; $n++) { [Mouse]::Wheel(-40); Rest 60 }; Rest 500
        Click 110 347 600; Click 110 180 700
        To 110 100; Rest 100; [Mouse]::Down(); Rest 100; To 114 190 300; To 116 222 200; Rest 1500; [Mouse]::Up(); Rest 900
        WinShot "long-list-$Slow"
    }
    Stop-Latch
}
function Area([int] $X, [int] $Y, [int] $W, [int] $H) {
    $f = [Desk]::Frame($h); $b = [Drawing.Bitmap]::new($W, $H); $g = [Drawing.Graphics]::FromImage($b)
    $g.CopyFromScreen($f.Left + $X, $f.Top + $Y, 0, 0, $b.Size); $g.Dispose(); return $b
}
function Changed($a, $b) { $n = 0; for ($i = 0; $i -lt $a.Width; $i++) { for ($j = 0; $j -lt $a.Height; $j++) { if ($a.GetPixel($i, $j) -ne $b.GetPixel($i, $j)) { $n++ } } }; return $n }
function Wheel([int] $By, [int] $Times = 1, [int] $Gap = 40) { for ($n = 0; $n -lt $Times; $n++) { [Mouse]::Wheel($By); Rest $Gap } }
if ($Part -eq 'scroll') {
    Start-Latch $four; Settings
    Scene 'wheel' {
        To 480 16; Start-Sleep 1; Click 598 359 600; To 560 460; Rest 200; $page = Area 240 50 110 340
        RecWin 'wheel'; Rest 300
        Wheel -120 1 700                 # one notch
        Wheel -120 4 50; Rest 700        # four quick ones
        Wheel -120 3 50; Wheel 120 1 700 # turning back halfway
        Wheel -20 8 30; Rest 500         # small steps
        Write-Host "PAGE after wheel: $(Changed $page (Area 240 50 110 340)) px"
        WinShot "wheel-mid-$Slow"
    }
    Scene 'ends' {
        RecWin 'ends'; Rest 300
        Wheel -120 30 30; Rest 700; WinShot "wheel-end-$Slow"; Wheel -120 3 60; Rest 400
        Wheel 120 30 30; Rest 700; WinShot "wheel-top-$Slow"; Wheel 120 3 60; Rest 400
        Write-Host "PAGE after ends: $(Changed $page (Area 240 50 110 340)) px"
        Wheel -120 4 40; Keys '{DOWN}' 500; WinShot "wheel-then-key-$Slow"
        Wheel -120 4 40; Keys 'o' 500; WinShot "wheel-then-typed-$Slow"
        Keys '^a{BACKSPACE}' 300; Wheel -120 2 40; Press; Rest 500; WinShot "wheel-then-click-$Slow"; Write-Host "picked: $((Get-Content $cfg) -match 'sonar_preset')"
    }
    Scene 'add-wheel' {
        Click 110 $add 1000; [Mouse]::Place($script:h, 80, 60, 700, 420); Rest 500; Click 420 170 600; To 420 270; $page = Area 240 50 110 100; RecWin 'add-wheel'; Rest 300
        Wheel -120 1 700; Wheel -120 4 50; Rest 700; Wheel 120 6 50; Rest 700
        Write-Host "PAGE after add: $(Changed $page (Area 240 50 110 100)) px"
    }
    if ($Slow -eq 1) {
        $p = Get-Process latch; Start-Sleep 3; $p.Refresh(); $c = $p.TotalProcessorTime.TotalMilliseconds; Start-Sleep 8; $p.Refresh(); Write-Host "IDLE after the wheel: $([int]($p.TotalProcessorTime.TotalMilliseconds - $c)) ms of CPU in 8 s"
        CloseWin; [void] [Mouse]::Animations($false); Settings
        Scene 'wheel-reduced' { To 480 16; Start-Sleep 1; Click 598 359 600; To 560 460; Rest 200; RecWin 'wheel-reduced'; Rest 300; Wheel -120 1 600; Wheel -120 3 50; Rest 600 }
    }
    CloseWin; Stop-Latch
}
if ($Part -eq 'setup') {
    Remove-ItemProperty 'HKCU:\Software\Latch' FirstRunDone -ErrorAction SilentlyContinue
    $dl = New-Item -ItemType Directory -Force "$start\dl"; Copy-Item $Exe "$dl\latch.exe"
    $installed = "$env:LOCALAPPDATA\Programs\Latch\latch.exe"
    Scene 'setup' {
        Rec 'setup' (($screen.Width - 640) / 2) (($screen.Height - 560) / 2) 640 560
        [Mouse]::Glide($screen.Width / 2, $screen.Height - 100, 1)
        Start-Process "$dl\latch.exe" -ArgumentList '--setup'; $script:h = Win; Rest 1200
        $f = [Desk]::Frame($h); $script:w, $script:t = ($f.Right - $f.Left), ($f.Bottom - $f.Top); Write-Host "setup $w x $t"
        [Desk]::Raise($h)
        To 200 200 300; Rest 200; To 200 256 200; Rest 200; To 200 200 200; Rest 150; Press; Rest 900
        WinShot "setup-options-$Slow"
        Click ($w - 50) 248 500; Keys '{ESC}' 100; Keys '{ESC}' 900
        Click 200 200 900; [Desk]::Click($f.Left + 200, $f.Top + 14); Keys '{ENTER}' 2600
        WinShot "setup-done-$Slow"; [Desk]::Close($h); Start-Sleep 2
    }
    Stop-Latch
    Scene 'upgrade' {
        Set-ItemProperty 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\Latch' DisplayVersion '0.0.9'
        Rec 'upgrade' (($screen.Width - 640) / 2) (($screen.Height - 560) / 2) 640 560
        Start-Process "$dl\latch.exe"; $script:h = Win; Rest 1200; [Desk]::Raise($h); WinShot "upgrade-$Slow"
        $f = [Desk]::Frame($h); [Desk]::Click($f.Left + 200, $f.Top + 14); Keys '{ENTER}' 2600; [Desk]::Close($h); Start-Sleep 2
    }
    Stop-Latch
    Scene 'uninstall' {
        Rec 'uninstall' (($screen.Width - 640) / 2) (($screen.Height - 560) / 2) 640 560
        Start-Process $installed -ArgumentList '--uninstall'; $script:h = Win; Rest 1200; [Desk]::Raise($h)
        $f = [Desk]::Frame($h); [Desk]::Click($f.Left + 200, $f.Top + 14); Keys '{ENTER}' 2600; WinShot "uninstall-$Slow"; [Desk]::Close($h); Start-Sleep 1
    }
}
if ($Part -eq 'still') {
    # Idle CPU, light theme, keys, and "Animation effects" off.
    Start-Latch $four; $p = Get-Process latch
    function Cpu([string] $What) { Start-Sleep 3; $p.Refresh(); $c = $p.TotalProcessorTime.TotalMilliseconds; Start-Sleep 8; $p.Refresh(); Write-Host "IDLE ${What}: $([int]($p.TotalProcessorTime.TotalMilliseconds - $c)) ms of CPU in 8 s" }
    Cpu 'tray only'
    Settings; Cpu 'settings open'
    To 110 (GameY 1); Cpu 'pointer over a rail row'
    Click 110 $add; Cpu 'search open'
    Click 110 $generalY; Click 110 $about; Cpu 'after two pages'; WinShot 'dark-about'
    Click 110 (GameY 0); [Mouse]::Glide(1, 1, 1); Start-Sleep 1; WinShot 'dark-game'
    Scene 'keys' {
        [Desk]::Click(([Desk]::Frame($h)).Left + 110, ([Desk]::Frame($h)).Top + (GameY 0)); Rest 500; RecWin 'keys'; Rest 300
        foreach ($n in 1..6) { Keys '{DOWN}' 250 }; foreach ($n in 1..6) { Keys '{UP}' 250 }
        Keys '%{DOWN}' 400; Keys '%{UP}' 400; Keys '{TAB}{TAB}{TAB}' 300; Keys '{TAB}' 300; Keys '{ENTER}' 400; Keys '{ESC}' 300
        WinShot 'keys-end'
    }
    CloseWin
    $i = Tray; $x = [int](($i.Left + $i.Right) / 2); $y = [int](($i.Top + $i.Bottom) / 2)
    [Desk]::Click($x, $y); $script:h = Win; Cpu 'flyout open'; WinShot 'dark-flyout'; [Desk]::Close($h); Start-Sleep 1
    Theme 1; Start-Sleep 4; $i = Tray; $x = [int](($i.Left + $i.Right) / 2); $y = [int](($i.Top + $i.Bottom) / 2)
    try { [Desk]::Click($x, $y); $script:h = Win 6 } catch { [Desk]::Click($x, $y); $script:h = Win }; Start-Sleep 1; [Mouse]::Glide(1, 1, 1); Start-Sleep 1; WinShot 'light-flyout'; [Desk]::Close($h); Start-Sleep 1
    Settings; Click 110 (GameY 1); To 110 (GameY 2); Start-Sleep 1; WinShot 'light-hover'; Click 110 $add; Start-Sleep 1; WinShot 'light-add'
    Theme 0; CloseWin; Write-Host "animations off: $([Mouse]::Animations($false))"
    Scene 'reduced' {
        Settings; RecWin 'reduced'; Rest 200
        Click 110 (GameY 1); Click 110 $desktop; Click 110 $about; Click 110 (GameY 0); Click 697 232; Click 649 232; Click 700 430; Click 598 359; Keys '{ESC}'
        To 110 (GameY 0); [Mouse]::Down(); Rest 100; To 114 ((GameY 2) + 6) 400; Rest 300; [Mouse]::Up(); Rest 700
    }
    CloseWin
    Scene 'odd' {
        [void] [Mouse]::Animations($true); Settings; RecWin 'odd'; Rest 200
        # Let go outside the window; the game lands where the rows show it.
        To 110 (GameY 0); [Mouse]::Down(); Rest 100; To 112 (GameY 1) 200; To -20 ((GameY 1) + 6) 200; Rest 300; [Mouse]::Up(); Rest 700
        To 110 (GameY 2); Rest 500; WinShot 'odd-dropped-outside'; To -60 200; Rest 600; WinShot 'odd-left-window'
        # Broken on disk, then mended.
        Set-Content $cfg "[general]`ntoasts = maybe"; Start-Sleep 2; Click 480 300; WinShot 'odd-broken'
        Set-Content $cfg $many; Start-Sleep 2; Click 480 300; [Mouse]::Place($h, 80, 60, 700, 470); Rest 700; Click 110 385; WinShot 'odd-many'
        CloseWin
    }
    Scene 'scaled' {
        Stop-Latch; Write-Host "scale: $([Dpi]::Resolution(1920, 1080)) $([Dpi]::Scale(1))"; Start-Sleep 3
        Start-Latch $many; Start-Process $app; $script:h = Win; [Mouse]::Place($h, 80, 40, 960, 960); Start-Sleep 2
        Write-Host "scale is $([Desk]::Scale($h))"; $s = [Desk]::Scale($h)
        foreach ($n in 0, 7) { Click ([int](110 * $s)) ([int]((GameY $n) * $s)) 800; [Mouse]::Glide(1, 1, 1); Rest 500; WinShot "scaled-game-$n" }
        Click ([int](110 * $s)) ([int](((GameY 8) + 1 + 57 + 76) * $s)) 800; [Mouse]::Glide(1, 1, 1); Rest 500; WinShot 'scaled-about'
        CloseWin; Stop-Latch; Write-Host "back: $([Dpi]::Scale(0))"; Start-Sleep 2; Start-Latch $four; [void] [Mouse]::Animations($false)
        $i = Tray; $script:x = [int](($i.Left + $i.Right) / 2); $script:y = [int](($i.Top + $i.Bottom) / 2)
    }
    Scene 'reduced-flyout' {
        $screen = [Windows.Forms.Screen]::PrimaryScreen.Bounds
        [Mouse]::Glide($x, $y, 1); Rec 'reduced-flyout' ($screen.Right - 420) ($screen.Bottom - 480) 420 480
        Press; $script:h = Win; Rest 900; Cpu 'flyout, animations off'
    }
}
} finally {
    Cut; Stop-Latch; Stop-Process $gg -Force -ErrorAction SilentlyContinue; [void] [Mouse]::Animations($true)
    Select-String -Path $log -Pattern ' (ERROR|WARN) ' -ErrorAction SilentlyContinue | ForEach-Object Line | ForEach-Object { $_.Substring(0, [Math]::Min(200, $_.Length)) } | Group-Object { $_.Substring([Math]::Min(21, $_.Length)) } | ForEach-Object { "$($_.Count) x $($_.Name)" }
}
exit 0
