# Run Latch on a real Windows desktop and check what it does there: setup
# opens on a first start, the tray icon appears and stays, a game starting
# and exiting is seen by event, the windows draw, and Quit cleans up.
#
# CI runs this as the `smoke` job; `task smoke` runs it on a PC. It needs a
# desktop session and, for event detection, an admin terminal. Latch runs from
# a temporary folder with its own config and log, so an existing Latch's
# settings are untouched. HDR and Sonar are expected to fail on a CI machine:
# they are not checked.
param(
    [Parameter(Mandatory)] [string] $Exe,
    # Where the screenshots, the log and report.md go.
    [string] $Out = 'target/smoke',
    # How many times the dummy game starts and exits.
    [int] $Rounds = 5,
    # The slowest a typical (median) start or exit may be seen, in ms. Well
    # above what a CI machine takes, and below what ETW's default one-second
    # flush or polling would give.
    [int] $LimitMs = 500
)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
Add-Type -AssemblyName System.Drawing, System.Windows.Forms

Add-Type -TypeDefinition @'
using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.IO;
using System.Runtime.InteropServices;
using System.Text;
using System.Threading;

public static class Desk {
    [StructLayout(LayoutKind.Sequential)]
    public struct Rect { public int Left, Top, Right, Bottom; }
    [StructLayout(LayoutKind.Sequential)]
    struct IconId { public uint Size; public IntPtr Hwnd; public uint Id; public Guid Guid; }
    delegate bool EnumProc(IntPtr hwnd, IntPtr param);

    [DllImport("user32.dll")] static extern bool EnumWindows(EnumProc proc, IntPtr param);
    [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr hwnd);
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr hwnd, out uint pid);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetWindowText(IntPtr hwnd, StringBuilder text, int max);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetClassName(IntPtr hwnd, StringBuilder text, int max);
    [DllImport("user32.dll")] static extern bool SetWindowPos(IntPtr hwnd, IntPtr after, int x, int y, int w, int h, uint flags);
    [DllImport("user32.dll")] static extern bool PostMessage(IntPtr hwnd, uint message, IntPtr w, IntPtr l);
    [DllImport("user32.dll")] static extern bool SetCursorPos(int x, int y);
    [DllImport("user32.dll")] static extern void mouse_event(uint flags, uint x, uint y, uint data, IntPtr extra);
    [DllImport("user32.dll")] static extern bool SetProcessDpiAwarenessContext(IntPtr context);
    [DllImport("user32.dll")] static extern uint GetDpiForWindow(IntPtr hwnd);
    [DllImport("user32.dll")] static extern bool GetClientRect(IntPtr hwnd, out Rect rect);
    [DllImport("shell32.dll", CharSet = CharSet.Unicode)] static extern uint ExtractIconEx(string file, int index, IntPtr[] large, IntPtr[] small, uint count);
    [DllImport("dwmapi.dll")] static extern int DwmGetWindowAttribute(IntPtr hwnd, int attribute, out Rect value, int size);
    [DllImport("shell32.dll")] static extern int Shell_NotifyIconGetRect(ref IconId id, out Rect rect);
    [DllImport("kernel32.dll")] static extern void GetSystemTimePreciseAsFileTime(out long time);
    [DllImport("winmm.dll")] static extern uint timeBeginPeriod(uint ms);

    public static void Init() {
        SetProcessDpiAwarenessContext((IntPtr)(-4)); // per monitor, v2
        timeBeginPeriod(1);
    }

    static string Text(IntPtr hwnd, Func<IntPtr, StringBuilder, int, int> read) {
        var text = new StringBuilder(256);
        read(hwnd, text, text.Capacity);
        return text.ToString();
    }

    /// A window of `pid` with this class, or its first visible window when
    /// the class is empty.
    public static IntPtr Find(int pid, string windowClass) {
        var found = IntPtr.Zero;
        EnumWindows((hwnd, _) => {
            uint owner;
            GetWindowThreadProcessId(hwnd, out owner);
            if (owner != pid) return true;
            bool match = !String.IsNullOrEmpty(windowClass)
                ? Text(hwnd, GetClassName) == windowClass
                : IsWindowVisible(hwnd) && Frame(hwnd).Right > Frame(hwnd).Left;
            if (match) found = hwnd;
            return !match;
        }, IntPtr.Zero);
        return found;
    }

    /// Every top-level window of `pid`, for the log when one is missing.
    public static string[] List(int pid) {
        var lines = new List<string>();
        EnumWindows((hwnd, _) => {
            uint owner;
            GetWindowThreadProcessId(hwnd, out owner);
            if (owner == pid) {
                var f = Frame(hwnd);
                lines.Add(Text(hwnd, GetClassName) + " \"" + Title(hwnd) + "\" " + (IsWindowVisible(hwnd) ? "visible" : "hidden")
                    + " " + f.Left + "," + f.Top + " to " + f.Right + "," + f.Bottom);
            }
            return true;
        }, IntPtr.Zero);
        return lines.ToArray();
    }

    public static string Title(IntPtr hwnd) { return Text(hwnd, GetWindowText); }

    /// The window's scale: 1 at 96 DPI.
    public static double Scale(IntPtr hwnd) { return GetDpiForWindow(hwnd) / 96.0; }

    /// The width of the window's client area, where gpui draws.
    public static int ClientWidth(IntPtr hwnd) { Rect rect; GetClientRect(hwnd, out rect); return rect.Right - rect.Left; }

    /// How many icons an exe or DLL carries.
    public static uint IconCount(string file) { return ExtractIconEx(file, -1, null, null, 0); }

    public static Rect Frame(IntPtr hwnd) {
        Rect rect;
        DwmGetWindowAttribute(hwnd, 9, out rect, Marshal.SizeOf(typeof(Rect))); // extended frame bounds
        return rect;
    }

    /// Keep a window above the runner's own, so a screen copy shows it.
    public static void Raise(IntPtr hwnd) { SetWindowPos(hwnd, (IntPtr)(-1), 0, 0, 0, 0, 0x13); }
    public static void Close(IntPtr hwnd) { PostMessage(hwnd, 0x10, IntPtr.Zero, IntPtr.Zero); }

    /// Move the pointer off the windows, so nothing draws as hovered.
    public static void Park() { SetCursorPos(0, 0); }

    public static void Click(int x, int y) {
        SetCursorPos(x, y);
        Thread.Sleep(150);
        mouse_event(2, 0, 0, 0, IntPtr.Zero);
        Thread.Sleep(50);
        mouse_event(4, 0, 0, 0, IntPtr.Zero);
    }

    /// Where the taskbar has icon `id` of window `hwnd`, or null when the
    /// taskbar has no such icon.
    public static Rect? Icon(IntPtr hwnd, uint id) {
        var query = new IconId { Hwnd = hwnd, Id = id };
        query.Size = (uint)Marshal.SizeOf(typeof(IconId));
        Rect rect;
        return Shell_NotifyIconGetRect(ref query, out rect) == 0 ? rect : (Rect?)null;
    }

    public static long Now() { long time; GetSystemTimePreciseAsFileTime(out time); return time; }
}

/// Follows latch.log and notes when each new line is first seen.
public class LogTail {
    readonly string path;
    long offset;
    string partial = "";
    public LogTail(string path) { this.path = path; if (File.Exists(path)) offset = new FileInfo(path).Length; }

    IEnumerable<string> Read() {
        if (!File.Exists(path)) yield break;
        string text;
        using (var file = new FileStream(path, FileMode.Open, FileAccess.Read, FileShare.ReadWrite | FileShare.Delete)) {
            file.Seek(offset, SeekOrigin.Begin);
            var bytes = new byte[65536];
            int read = file.Read(bytes, 0, bytes.Length);
            if (read == 0) yield break;
            offset += read;
            text = partial + Encoding.UTF8.GetString(bytes, 0, read);
        }
        int end = text.LastIndexOf('\n') + 1;
        partial = text.Substring(end);
        foreach (var line in text.Substring(0, end).Split(new[] { '\n' }, StringSplitOptions.RemoveEmptyEntries))
            yield return line;
    }

    /// For each of `wanted`, when a line containing it was first seen (a
    /// FILETIME), or 0 if that did not happen within `timeoutMs`.
    public long[] Wait(string[] wanted, int timeoutMs) {
        var seen = new long[wanted.Length];
        var clock = Stopwatch.StartNew();
        do {
            foreach (var line in Read()) {
                long now = Desk.Now();
                for (int i = 0; i < wanted.Length; i++)
                    if (seen[i] == 0 && line.Contains(wanted[i])) seen[i] = now;
            }
            if (Array.IndexOf(seen, 0L) < 0) break;
            Thread.Sleep(1);
        } while (clock.ElapsedMilliseconds < timeoutMs);
        return seen;
    }
}

/// One start and exit of the dummy game. Times are in ms after Windows
/// created or ended the process, or -1 if Latch did not log it.
public class Round {
    public int Pid;
    public double Started = -1, Engaged = -1, Ended = -1, Released = -1;

    static double Since(long from, long seen) { return seen == 0 ? -1 : Math.Round((seen - from) / 10000.0, 1); }

    public static Round Run(string game, string log, int timeoutMs) {
        var round = new Round();
        var tail = new LogTail(log);
        var info = new ProcessStartInfo(game) { UseShellExecute = false, RedirectStandardInput = true, CreateNoWindow = true };
        using (var process = Process.Start(info)) {
            round.Pid = process.Id;
            var seen = tail.Wait(new[] { "events: overwatch.exe started (pid " + process.Id + ")", "engage Overwatch (" }, timeoutMs);
            long created = process.StartTime.ToFileTimeUtc();
            round.Started = Since(created, seen[0]);
            round.Engaged = Since(created, seen[1]);
            Thread.Sleep(1500);
            process.StandardInput.Close(); // the dummy exits when its input ends
            seen = tail.Wait(new[] { "events: overwatch.exe ended (pid " + process.Id + ")", "release Overwatch" }, timeoutMs);
            process.WaitForExit();
            long exited = process.ExitTime.ToFileTimeUtc();
            round.Ended = Since(exited, seen[0]);
            round.Released = Since(exited, seen[1]);
        }
        return round;
    }
}
'@
[Desk]::Init()

$checks = [Collections.Generic.List[object]]::new()
function Check([string] $Name, [bool] $Ok, [string] $Detail = '') {
    $checks.Add([pscustomobject]@{ Name = $Name; Ok = $Ok; Detail = $Detail })
    Write-Host ("{0}  {1}{2}" -f ($Ok ? 'pass' : 'FAIL'), $Name, ($Detail ? ": $Detail" : ''))
}

function Wait-For([scriptblock] $Test, [int] $Seconds = 20) {
    $deadline = [DateTime]::UtcNow.AddSeconds($Seconds)
    do {
        $result = & $Test
        if ($result) { return $result }
        Start-Sleep -Milliseconds 100
    } while ([DateTime]::UtcNow -lt $deadline)
    return $null
}

# The dummy game's icon: one flat color nothing in Latch uses.
$IconColor = [Drawing.Color]::FromArgb(255, 0, 200, 255)

# How many pixels of a saved picture are the dummy game's icon.
function Measure-Icon([string] $Name) {
    $bitmap = [Drawing.Bitmap]::new((Join-Path $Out "$Name.png"))
    try {
        $count = 0
        for ($i = 0; $i -lt $bitmap.Width; $i++) {
            for ($j = 0; $j -lt $bitmap.Height; $j++) {
                if ($bitmap.GetPixel($i, $j).ToArgb() -eq $IconColor.ToArgb()) { $count++ }
            }
        }
        return $count
    } finally { $bitmap.Dispose() }
}

# Copy part of the screen to a PNG; returns how many colors it samples, since
# a window that never drew is one flat color.
function Save-Screen([string] $Name, [int] $X, [int] $Y, [int] $Width, [int] $Height) {
    $bitmap = [Drawing.Bitmap]::new($Width, $Height)
    try {
        $graphics = [Drawing.Graphics]::FromImage($bitmap)
        $graphics.CopyFromScreen($X, $Y, 0, 0, $bitmap.Size)
        $graphics.Dispose()
        $bitmap.Save((Join-Path $Out "$Name.png"), [Drawing.Imaging.ImageFormat]::Png)
        $colors = [Collections.Generic.HashSet[int]]::new()
        for ($i = 0; $i -lt $Width; $i += 3) {
            for ($j = 0; $j -lt $Height; $j += 3) { [void] $colors.Add($bitmap.GetPixel($i, $j).ToArgb()) }
        }
        return $colors.Count
    } finally { $bitmap.Dispose() }
}

function Save-Window([string] $Name, [IntPtr] $Window) {
    [Desk]::Raise($Window)
    [Desk]::Park()
    Start-Sleep -Seconds 2 # let the opening animation end
    $frame = [Desk]::Frame($Window)
    $size = "$($frame.Right - $frame.Left) x $($frame.Bottom - $frame.Top)"
    $colors = Save-Screen $Name $frame.Left $frame.Top ($frame.Right - $frame.Left) ($frame.Bottom - $frame.Top)
    Check "$Name window draws" ($colors -gt 20) "`"$([Desk]::Title($Window))`", $size, $colors colors"
}

function Save-Desktop([string] $Name) {
    $screen = [Windows.Forms.Screen]::PrimaryScreen.Bounds
    [void] (Save-Screen $Name $screen.Left $screen.Top $screen.Width $screen.Height)
}

# The notification area: the taskbar's right end.
function Save-Tray([string] $Name) {
    [Desk]::Park()
    $screen = [Windows.Forms.Screen]::PrimaryScreen
    $top = $screen.WorkingArea.Bottom
    [void] (Save-Screen $Name ($screen.Bounds.Right - 300) $top 300 ([Math]::Max(1, $screen.Bounds.Bottom - $top)))
}

# The whole taskbar, where a window's button shows the app's icon.
function Save-Taskbar([string] $Name) {
    [Desk]::Park()
    $screen = [Windows.Forms.Screen]::PrimaryScreen
    $top = $screen.WorkingArea.Bottom
    [void] (Save-Screen $Name $screen.Bounds.Left $top $screen.Bounds.Width ([Math]::Max(1, $screen.Bounds.Bottom - $top)))
}

# The first visible window of Latch; without one, note what is there.
function Wait-Window([string] $Name) {
    $found = Wait-For { $h = [Desk]::Find($latch.Id, ''); if ($h -ne [IntPtr]::Zero) { $h } }
    if (-not $found) {
        [Desk]::List($latch.Id) | ForEach-Object { Write-Host "  window: $_" }
        Save-Desktop "$Name-missing"
    }
    return $found
}

if (Get-Process latch -ErrorAction SilentlyContinue) { throw 'Latch already runs here. Quit it first.' }

New-Item -ItemType Directory -Force -Path $Out | Out-Null
$Out = (Resolve-Path -LiteralPath $Out).Path
$stage = Join-Path ([IO.Path]::GetTempPath()) "latch-smoke-$PID"
$app = New-Item -ItemType Directory -Force -Path (Join-Path $stage 'app')
$latchExe = Join-Path $app 'latch.exe'
Copy-Item -LiteralPath $Exe -Destination $latchExe
# Explorer and the taskbar show the exe's first icon; without one, Windows'
# generic one.
$icons = [Desk]::IconCount($latchExe)
Check 'latch.exe has an app icon' ($icons -gt 0) "$icons icon(s)"
if ($icons -gt 0) {
    $exeIcon = [Drawing.Icon]::ExtractAssociatedIcon($latchExe)
    $exeIcon.ToBitmap().Save((Join-Path $Out 'exe-icon.png'), [Drawing.Imaging.ImageFormat]::Png)
    $exeIcon.Dispose()
}

# A stand-in for the game in Latch's default config: it waits, then exits.
$game = Join-Path $stage 'Overwatch.exe'
$source = Join-Path $stage 'dummy.cs'
Set-Content -LiteralPath $source 'class Dummy { static void Main() { System.Console.In.ReadLine(); } }'
$gameIcon = Join-Path $stage 'dummy.ico'
$bitmap = [Drawing.Bitmap]::new(32, 32)
$graphics = [Drawing.Graphics]::FromImage($bitmap)
$graphics.Clear($IconColor)
$graphics.Dispose()
$png = [IO.MemoryStream]::new()
$bitmap.Save($png, [Drawing.Imaging.ImageFormat]::Png)
$bitmap.Dispose()
# An .ico with one 32 px PNG: a 6-byte header, one 16-byte entry, the picture.
$ico = [IO.BinaryWriter]::new([IO.File]::Create($gameIcon))
$ico.Write([byte[]](0, 0, 1, 0, 1, 0, 32, 32, 0, 0, 1, 0, 32, 0))
$ico.Write([uint32] $png.Length)
$ico.Write([uint32] 22)
$ico.Write($png.ToArray())
$ico.Dispose()
& "$env:WINDIR\Microsoft.NET\Framework64\v4.0.30319\csc.exe" /nologo "/win32icon:$gameIcon" "/out:$game" $source
if ($LASTEXITCODE -ne 0) { throw 'could not build the dummy game' }

# Latch keeps two things outside its folders, in HKCU\Software\Latch and the
# Run key. Saying it has run before keeps it from adding itself to startup.
$latchKey = 'HKCU:\Software\Latch'
$firstRun = (Get-Item $latchKey -ErrorAction SilentlyContinue)?.GetValue('FirstRunDone')
if (-not $firstRun) {
    if (-not (Test-Path $latchKey)) { New-Item $latchKey | Out-Null }
    Set-ItemProperty $latchKey FirstRunDone 1 -Type DWord
}

$realAppData, $realLocal, $realProgramData = $env:APPDATA, $env:LOCALAPPDATA, $env:ProgramData
$env:APPDATA = (New-Item -ItemType Directory -Force -Path (Join-Path $stage 'roaming')).FullName
$env:LOCALAPPDATA = (New-Item -ItemType Directory -Force -Path (Join-Path $stage 'local')).FullName
# One game installed through Epic, whose records live in ProgramData.
$env:ProgramData = (New-Item -ItemType Directory -Force -Path (Join-Path $stage 'programdata')).FullName
$installed = (New-Item -ItemType Directory -Force -Path (Join-Path $stage 'Smoke test game')).FullName
Copy-Item -LiteralPath $game -Destination (Join-Path $installed 'SmokeGame.exe')
$manifests = New-Item -ItemType Directory -Force -Path (Join-Path $env:ProgramData 'Epic\EpicGamesLauncher\Data\Manifests')
@{ DisplayName = 'Smoke test game'; InstallLocation = $installed; LaunchExecutable = 'SmokeGame.exe'; AppName = 'smoke'; AppCategories = @('games') } |
    ConvertTo-Json | Set-Content -LiteralPath (Join-Path $manifests 'smoke.item')
$log = Join-Path $env:LOCALAPPDATA 'Latch\latch.log'
$gamePaths = Join-Path $env:LOCALAPPDATA 'Latch\game-paths.toml'
$config = Join-Path $env:APPDATA 'Latch\config.toml'
$results = @()
$latch = $null
try {
    # --- Setup -------------------------------------------------------------
    [Desk]::Park()
    $latch = Start-Process $latchExe -PassThru
    [void] $latch.Handle # keeps the exit code readable
    $window = Wait-Window 'setup'
    Check 'the first start opens setup' ($null -ne $window)
    if ($window) {
        Save-Window 'setup' $window
        [Desk]::Close($window)
    }
    Check 'closing setup ends Latch' ($latch.WaitForExit(10000) -and $latch.ExitCode -eq 0) "exit code $($latch.HasExited ? $latch.ExitCode : 'none')"
    if (-not $latch.HasExited) { $latch.Kill(); $latch.WaitForExit() }

    # --- Tray --------------------------------------------------------------
    Set-Content -LiteralPath (Join-Path $app 'latch.portable') 'smoke test'
    $began = [DateTime]::UtcNow
    $latch = Start-Process $latchExe -PassThru
    [void] $latch.Handle
    $tray = Wait-For { $h = [Desk]::Find($latch.Id, 'Latch.Tray'); if ($h -ne [IntPtr]::Zero) { $h } }
    $icon = if ($tray) { Wait-For { [Desk]::Icon($tray, 1) } }
    Check 'the taskbar has the tray icon' ($null -ne $icon) ($icon ? "at $($icon.Left),$($icon.Top)" : '')
    if ($tray) {
        # The same question about an icon Latch never added must say no.
        Check 'the icon check can fail' ($null -eq [Desk]::Icon($tray, 99))
    }
    [void] (Wait-For { Test-Path $config })
    # Never let a new release replace the build under test.
    (Get-Content -Raw $config) -replace 'check_updates = true ', 'check_updates = false' | Set-Content -NoNewline $config

    # Windows puts a new icon behind the arrow; show it on the taskbar.
    $entry = Wait-For {
        Get-ChildItem 'HKCU:\Control Panel\NotifyIconSettings' -ErrorAction SilentlyContinue |
            Where-Object { $_.GetValue('ExecutablePath') -eq $latchExe }
    } 5
    foreach ($key in $entry) { Set-ItemProperty -LiteralPath $key.PSPath -Name IsPromoted -Value 1 -Type DWord }
    Start-Sleep -Seconds 2
    Save-Tray 'tray-idle'

    # --- Detection ---------------------------------------------------------
    $events = Wait-For { (Test-Path $log) -and (Select-String -Quiet -LiteralPath $log -SimpleMatch 'detection: event-driven') } 10
    Check 'event detection starts' ([bool] $events)
    logman query Latch-Process-Events -ets | Out-Null
    Check 'the ETW session exists' ($LASTEXITCODE -eq 0)
    Start-Sleep -Seconds 2
    if ($events) {
        for ($i = 1; $i -le $Rounds; $i++) {
            $round = [Round]::Run($game, $log, 10000)
            $results += $round
            Write-Host "round ${i}: start seen $($round.Started) ms, engaged $($round.Engaged) ms; exit seen $($round.Ended) ms, released $($round.Released) ms"
            # Vary the phase against ETW's flush timer.
            Start-Sleep -Milliseconds (600 + (Get-Random -Maximum 300))
        }
        foreach ($kind in @(@('start', 'Started'), @('exit', 'Ended'))) {
            $times = @($results.($kind[1]) | Sort-Object)
            $seen = @($times | Where-Object { $_ -ge 0 })
            $median = if ($seen) { $seen[[int][Math]::Floor($seen.Count / 2)] }
            $detail = "$($seen.Count) of $Rounds seen" + ($seen ? ", median $median ms, slowest $($seen[-1]) ms" : '')
            Check "Latch typically sees every game $($kind[0]) by event within $LimitMs ms" ($seen.Count -eq $Rounds -and $median -le $LimitMs) $detail
        }
    }

    $known = (Test-Path $gamePaths) ? (Get-Content -Raw $gamePaths).Trim() : ''
    Check "Latch remembers the game's folder" ($known -match 'overwatch\.exe' -and $known.Contains((Split-Path -Leaf $stage))) $known

    # --- Windows -----------------------------------------------------------
    # The tray after a game has come and gone.
    Save-Tray 'tray-after-game'
    # Without SteelSeries GG, Sonar can't be read; with no Sonar preset set,
    # that must not count as a failure (the tray would turn red).
    $sonar = @(if (Test-Path $log) { Select-String -LiteralPath $log -Pattern 'Sonar (engage|release|retry) failed' })
    Check 'a game with no Sonar preset records no Sonar failure' ($sonar.Count -eq 0) ($sonar ? $sonar[0].Line : '')

    # Starting Latch again asks the running one for its settings window.
    $second = Start-Process $latchExe -PassThru
    $window = Wait-Window 'settings'
    Check 'a second start opens settings in the first' ($null -ne $window -and $second.WaitForExit(5000))
    if ($window) {
        Save-Window 'settings' $window
        # The game ran above, so Latch knows its exe and shows its icon.
        $pixels = Measure-Icon 'settings'
        Check "the games list shows the game's own icon" ($pixels -ge 200) "$pixels of its pixels"
        Save-Taskbar 'taskbar-with-settings'

        # Add a game: from the rail's first row down to it, into the field,
        # and Enter on the one installed game that fits.
        $frame = [Desk]::Frame($window)
        $scale = [Desk]::Scale($window)
        [Desk]::Click($frame.Left + [int](100 * $scale), $frame.Top + [int](84 * $scale))
        Start-Sleep -Milliseconds 300
        [Windows.Forms.SendKeys]::SendWait('{DOWN}{TAB}smoke')
        $found = Wait-For { Select-String -LiteralPath $log -Pattern 'found installed games in .*' | Select-Object -First 1 } 10
        Check 'the search reads the stores' ($found -and $found.Line -match 'Epic 1\b') ($found ? $found.Matches[0].Value : '')
        Save-Window 'search' $window
        [Windows.Forms.SendKeys]::SendWait('{ENTER}')
        $added = Wait-For { (Get-Content -Raw $config) -match 'exe = "SmokeGame\.exe"\s+name = "Smoke test game"' } 5
        Check 'Enter adds the installed game with its exe and title' ([bool] $added)
        [Desk]::Close($window)
        [void] (Wait-For { [Desk]::Find($latch.Id, '') -eq [IntPtr]::Zero } 5)
    }

    $icon = if ($tray) { [Desk]::Icon($tray, 1) }
    if ($icon) {
        [Desk]::Click([int](($icon.Left + $icon.Right) / 2), [int](($icon.Top + $icon.Bottom) / 2))
        $window = Wait-Window 'flyout'
        Check 'clicking the tray icon opens the flyout' ($null -ne $window)
        if ($window) {
            Save-Window 'flyout' $window
            # The flyout lays out 320 px wide (FLYOUT_WIDTH); the client area,
            # where gpui draws, must hold all of it.
            $want = [int][Math]::Round(320 * [Desk]::Scale($window))
            $width = [Desk]::ClientWidth($window)
            Check 'the flyout window matches the width of its layout' ([Math]::Abs($width - $want) -le 1) "client $width px, layout $want px"
        }
    }

    # --- Staying up, and quitting ------------------------------------------
    $latch.Refresh()
    Check 'Latch stays up' (-not $latch.HasExited) "$([int]([DateTime]::UtcNow - $began).TotalSeconds) seconds"
    if (-not $latch.HasExited) {
        [Threading.EventWaitHandle]::OpenExisting('Local\Latch.Quit').Set() | Out-Null
        Check 'Latch quits when asked' ($latch.WaitForExit(10000) -and $latch.ExitCode -eq 0) "exit code $($latch.HasExited ? $latch.ExitCode : 'none')"
        logman query Latch-Process-Events -ets | Out-Null
        Check 'quitting stops the ETW session' ($LASTEXITCODE -ne 0)
    }
} catch {
    Check 'the smoke run finishes' $false "$_ $($_.ScriptStackTrace)"
    Save-Desktop 'error'
} finally {
    if ($latch -and -not $latch.HasExited) { $latch.Kill(); $latch.WaitForExit() }
    $env:APPDATA, $env:LOCALAPPDATA, $env:ProgramData = $realAppData, $realLocal, $realProgramData
    if (-not $firstRun) { Remove-ItemProperty $latchKey FirstRunDone }
    if (Test-Path $log) { Copy-Item -LiteralPath $log -Destination $Out }
    Remove-Item -LiteralPath $stage -Recurse -Force -ErrorAction SilentlyContinue
}

# --- Report ----------------------------------------------------------------
$report = @('### Latch smoke run', '', '| Check | Result | Detail |', '| --- | --- | --- |')
$report += $checks | ForEach-Object { "| $($_.Name) | $($_.Ok ? 'pass' : '**fail**') | $($_.Detail) |" }
if ($results) {
    $report += '', 'Time from Windows creating or ending the dummy game to Latch logging it, in ms:', '',
    '| Round | Start seen | Profile engaged | Exit seen | Profile released |', '| --- | --- | --- | --- | --- |'
    $n = 0
    $report += $results | ForEach-Object { $n++; "| $n | $($_.Started) | $($_.Engaged) | $($_.Ended) | $($_.Released) |" }
}
$logged = @(if (Test-Path "$Out/latch.log") { Select-String -LiteralPath "$Out/latch.log" -Pattern ' ERROR ' | ForEach-Object Line })
if ($logged) { $report += '', 'Errors in latch.log (reported, not checked):', '', '```'; $report += $logged; $report += '```' }
$report | Set-Content -LiteralPath (Join-Path $Out 'report.md')
if ($env:GITHUB_STEP_SUMMARY) { $report | Add-Content -LiteralPath $env:GITHUB_STEP_SUMMARY }
$failed = @($checks | Where-Object { -not $_.Ok })
if ($failed) { Write-Host "$($failed.Count) of $($checks.Count) checks failed."; exit 1 }
Write-Host "All $($checks.Count) checks passed."
exit 0 # not logman's exit code
