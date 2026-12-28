using System; using System.Collections.Generic; using System.Diagnostics; using System.IO; using System.Runtime.InteropServices; using System.Text; using System.Threading;
public static class D {
  [StructLayout(LayoutKind.Sequential)] public struct R { public int L, T, Rt, B; }
  delegate bool EP(IntPtr h, IntPtr p);
  [DllImport("user32.dll")] static extern bool EnumWindows(EP e, IntPtr p);
  [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
  [DllImport("user32.dll")] static extern bool SetWindowPos(IntPtr h, IntPtr a, int x, int y, int w, int he, uint f);
  [DllImport("user32.dll")] static extern bool SetCursorPos(int x, int y);
  [DllImport("user32.dll")] static extern void mouse_event(uint f, uint x, uint y, uint d, IntPtr e);
  [DllImport("user32.dll")] static extern bool SetProcessDpiAwarenessContext(IntPtr c);
  [DllImport("dwmapi.dll")] static extern int DwmGetWindowAttribute(IntPtr h, int a, out R v, int s);
  [DllImport("kernel32.dll")] static extern void GetSystemTimePreciseAsFileTime(out long t);
  [DllImport("winmm.dll")] static extern uint timeBeginPeriod(uint ms);
  public static void Init() { SetProcessDpiAwarenessContext((IntPtr)(-4)); timeBeginPeriod(1); }
  public static R Frame(IntPtr h) { R r; DwmGetWindowAttribute(h, 9, out r, 16); return r; }
  public static IntPtr Find(int pid) { var f = IntPtr.Zero; EnumWindows((h, _) => { uint o; GetWindowThreadProcessId(h, out o); if (o == pid && IsWindowVisible(h) && Frame(h).Rt - Frame(h).L > 200) { f = h; return false; } return true; }, IntPtr.Zero); return f; }
  public static void Raise(IntPtr h) { SetWindowPos(h, (IntPtr)(-1), 0, 0, 0, 0, 0x13); SetCursorPos(0, 0); }
  public static void Click(int x, int y) { SetCursorPos(x, y); Thread.Sleep(200); mouse_event(2, 0, 0, 0, IntPtr.Zero); Thread.Sleep(60); mouse_event(4, 0, 0, 0, IntPtr.Zero); }
  static string ReadAll(string p, long from) { if (!File.Exists(p)) return ""; using (var f = new FileStream(p, FileMode.Open, FileAccess.Read, FileShare.ReadWrite | FileShare.Delete)) { f.Seek(from, SeekOrigin.Begin); return new StreamReader(f, Encoding.UTF8).ReadToEnd(); } }
  public static long Size(string p) { return File.Exists(p) ? new FileInfo(p).Length : 0; }
  /// ms after `since` (a FILETIME) that the log first held `text`, or -1.
  public static double Wait(string log, long from, string text, long since, int timeout) {
    var c = Stopwatch.StartNew();
    while (c.ElapsedMilliseconds < timeout) { if (ReadAll(log, from).Contains(text)) { long n; GetSystemTimePreciseAsFileTime(out n); return Math.Round((n - since) / 10000.0, 1); } Thread.Sleep(1); }
    return -1;
  }
}
