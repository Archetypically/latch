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
    [string] $Out = 'smoke',
    # How many times the dummy game starts and exits.
    [int] $Rounds = 10,
    # The slowest an event may take, in ms: polling's fastest interval. At
    # this point events would be no better than polling.
    [int] $LimitMs = 1000
)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
Add-Type -AssemblyName System.Drawing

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

    /// A top-level window of `pid`, by class or by being visible with a title.
    public static IntPtr Find(int pid, string windowClass) {
        var found = IntPtr.Zero;
        EnumWindows((hwnd, _) => {
            uint owner;
            GetWindowThreadProcessId(hwnd, out owner);
            if (owner != pid) return true;
            bool match = windowClass != null
                ? Text(hwnd, GetClassName) == windowClass
                : IsWindowVisible(hwnd) && Text(hwnd, GetClassName) != "Latch.Tray" && Frame(hwnd).Right > Frame(hwnd).Left;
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

    public static Rect Frame(IntPtr hwnd) {
        Rect rect;
        DwmGetWindowAttribute(hwnd, 9, out rect, Marshal.SizeOf(typeof(Rect))); // extended frame bounds
        return rect;
    }

    /// Keep a window above the runner's own, so a screen copy shows it.
    public static void Raise(IntPtr hwnd) { SetWindowPos(hwnd, (IntPtr)(-1), 0, 0, 0, 0, 0x13); }
    public static void Close(IntPtr hwnd) { PostMessage(hwnd, 0x10, IntPtr.Zero, IntPtr.Zero); }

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
    public double Launched, Started = -1, Engaged = -1, Ended = -1, Released = -1;

    static double Since(long from, long seen) { return seen == 0 ? -1 : Math.Round((seen - from) / 10000.0, 1); }

    public static Round Run(string game, string log, int timeoutMs) {
        var round = new Round();
        var tail = new LogTail(log);
        var info = new ProcessStartInfo(game) { UseShellExecute = false, RedirectStandardInput = true, CreateNoWindow = true };
        using (var process = Process.Start(info)) {
            round.Pid = process.Id;
            round.Launched = Since(process.StartTime.ToFileTimeUtc(), Desk.Now());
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
    Start-Sleep -Seconds 2 # let the opening animation end
    $frame = [Desk]::Frame($Window)
    $size = "$($frame.Right - $frame.Left) x $($frame.Bottom - $frame.Top)"
    $colors = Save-Screen $Name $frame.Left $frame.Top ($frame.Right - $frame.Left) ($frame.Bottom - $frame.Top)
    Check "$Name window draws" ($colors -gt 20) "`"$([Desk]::Title($Window))`", $size, $colors colors"
}

function Save-Desktop([string] $Name) {
    $screen = Get-CimInstance Win32_VideoController | Where-Object CurrentHorizontalResolution | Select-Object -First 1
    [void] (Save-Screen $Name 0 0 $screen.CurrentHorizontalResolution $screen.CurrentVerticalResolution)
}

if (Get-Process latch -ErrorAction SilentlyContinue) { throw 'Latch is already running. Quit it first.' }

New-Item -ItemType Directory -Force -Path $Out | Out-Null
$Out = (Resolve-Path -LiteralPath $Out).Path
$stage = Join-Path ([IO.Path]::GetTempPath()) "latch-smoke-$PID"
$app = New-Item -ItemType Directory -Force -Path (Join-Path $stage 'app')
$latchExe = Join-Path $app 'latch.exe'
Copy-Item -LiteralPath $Exe -Destination $latchExe

# A stand-in for the game in Latch's default config: it waits, then exits.
$game = Join-Path $stage 'Overwatch.exe'
$source = Join-Path $stage 'dummy.cs'
Set-Content -LiteralPath $source 'class Dummy { static void Main() { System.Console.In.ReadLine(); } }'
& "$env:WINDIR\Microsoft.NET\Framework64\v4.0.30319\csc.exe" /nologo "/out:$game" $source
if ($LASTEXITCODE -ne 0) { throw 'could not build the dummy game' }

# Latch keeps two things outside its folders, in HKCU\Software\Latch and the
# Run key. Saying it has run before keeps it from adding itself to startup.
$latchKey = 'HKCU:\Software\Latch'
$firstRun = (Get-Item $latchKey -ErrorAction SilentlyContinue)?.GetValue('FirstRunDone')
if (-not $firstRun) {
    if (-not (Test-Path $latchKey)) { New-Item $latchKey | Out-Null }
    Set-ItemProperty $latchKey FirstRunDone 1 -Type DWord
}

$realAppData, $realLocal = $env:APPDATA, $env:LOCALAPPDATA
$env:APPDATA = (New-Item -ItemType Directory -Force -Path (Join-Path $stage 'roaming')).FullName
$env:LOCALAPPDATA = (New-Item -ItemType Directory -Force -Path (Join-Path $stage 'local')).FullName
$log = Join-Path $env:LOCALAPPDATA 'Latch\latch.log'
$config = Join-Path $env:APPDATA 'Latch\config.toml'
$results = @()
$latch = $null
try {
    # --- Setup -------------------------------------------------------------
    $latch = Start-Process $latchExe -PassThru
    [void] $latch.Handle # keeps the exit code readable
    $window = Wait-For { $h = [Desk]::Find($latch.Id, $null); if ($h -ne [IntPtr]::Zero) { $h } }
    Check 'first start opens setup' ($null -ne $window)
    if ($window) {
        Save-Window 'setup' $window
        [Desk]::Close($window)
    } else {
        [Desk]::List($latch.Id) | ForEach-Object { Write-Host "  window: $_" }
        Save-Desktop 'setup-missing'
    }
    Check 'closing setup ends Latch' ($latch.WaitForExit(10000)) "exit code $($latch.HasExited ? $latch.ExitCode : 'none')"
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
            Write-Host "round ${i}: launch returned $($round.Launched) ms, start seen $($round.Started) ms, engaged $($round.Engaged) ms; exit seen $($round.Ended) ms, released $($round.Released) ms"
            # Vary the phase against ETW's flush timer.
            Start-Sleep -Milliseconds (600 + (Get-Random -Maximum 300))
        }
        foreach ($kind in @(@('start', 'Started'), @('exit', 'Ended'))) {
            $times = @($results.($kind[1]) | Sort-Object)
            $seen = @($times | Where-Object { $_ -ge 0 })
            $detail = if ($seen) { "$($seen.Count) of $Rounds seen, median $($seen[[int][Math]::Floor($seen.Count / 2)]) ms, slowest $($seen[-1]) ms" } else { "0 of $Rounds seen" }
            Check "every game $($kind[0]) is seen by event within $LimitMs ms" ($seen.Count -eq $Rounds -and $seen[-1] -le $LimitMs) $detail
        }
    }

    # --- Screenshots -------------------------------------------------------
    # Windows puts a new icon behind the arrow; show it on the taskbar.
    $entry = Get-ChildItem 'HKCU:\Control Panel\NotifyIconSettings' -ErrorAction SilentlyContinue |
        Where-Object { $_.GetValue('ExecutablePath') -eq $latchExe }
    foreach ($key in $entry) { Set-ItemProperty -LiteralPath $key.PSPath -Name IsPromoted -Value 1 -Type DWord }
    Start-Sleep -Seconds 2
    Save-Desktop 'tray-idle'

    # Starting Latch again asks the running one for its settings window.
    $second = Start-Process $latchExe -PassThru
    [void] $second.Handle
    $window = Wait-For { $h = [Desk]::Find($latch.Id, $null); if ($h -ne [IntPtr]::Zero) { $h } }
    Check 'a second start opens settings in the first' ($null -ne $window -and $second.WaitForExit(5000))
    if ($window) { Save-Window 'settings' $window }
    else { [Desk]::List($latch.Id) | ForEach-Object { Write-Host "  window: $_" } }
    Save-Desktop 'desktop-settings'
    if ($window) { [Desk]::Close($window); Start-Sleep -Seconds 1 }

    $icon = [Desk]::Icon($tray, 1)
    if ($icon) {
        [Desk]::Click([int](($icon.Left + $icon.Right) / 2), [int](($icon.Top + $icon.Bottom) / 2))
        Start-Sleep -Seconds 2
        Save-Desktop 'tray-clicked'
    }

    # --- Staying up, and quitting ------------------------------------------
    $latch.Refresh()
    Check 'Latch stays up' (-not $latch.HasExited) "$([int]([DateTime]::UtcNow - $began).TotalSeconds) seconds"
    if (-not $latch.HasExited) {
        [Threading.EventWaitHandle]::OpenExisting('Local\Latch.Quit').Set() | Out-Null
        Check 'Latch quits when asked' ($latch.WaitForExit(10000)) "exit code $($latch.HasExited ? $latch.ExitCode : 'none')"
        logman query Latch-Process-Events -ets | Out-Null
        Check 'quitting stops the ETW session' ($LASTEXITCODE -ne 0)
    }
} catch {
    Check 'the smoke run finishes' $false "$_ $($_.ScriptStackTrace)"
    Save-Desktop 'error'
} finally {
    if ($latch -and -not $latch.HasExited) { $latch.Kill(); $latch.WaitForExit() }
    $env:APPDATA, $env:LOCALAPPDATA = $realAppData, $realLocal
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
$report | Set-Content -LiteralPath (Join-Path $Out 'report.md')
if ($env:GITHUB_STEP_SUMMARY) { $report | Add-Content -LiteralPath $env:GITHUB_STEP_SUMMARY }
$failed = @($checks | Where-Object { -not $_.Ok })
if ($failed) { Write-Host "$($failed.Count) of $($checks.Count) checks failed."; exit 1 }
Write-Host "All $($checks.Count) checks passed."
