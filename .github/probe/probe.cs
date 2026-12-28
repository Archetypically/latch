using System;
using System.Runtime.InteropServices;
using System.Security.AccessControl;
using System.Security.Principal;
using Microsoft.Win32;

static class Probe {
  [DllImport("advapi32.dll", CharSet=CharSet.Unicode)] static extern int StartTraceW(out ulong h, string name, IntPtr p);
  [DllImport("advapi32.dll", CharSet=CharSet.Unicode)] static extern int ControlTraceW(ulong h, string name, IntPtr p, uint code);
  [DllImport("advapi32.dll")] static extern int EnableTraceEx2(ulong h, ref Guid g, uint code, byte level, ulong any, ulong all, uint timeout, IntPtr par);
  [DllImport("advapi32.dll")] static extern int EventAccessQuery(ref Guid g, IntPtr sd, ref uint size);
  [DllImport("advapi32.dll")] static extern int EventAccessControl(ref Guid g, uint op, byte[] sid, uint rights, bool allow);
  [DllImport("advapi32.dll")] static extern int EventAccessRemove(ref Guid g);
  static readonly Guid Session = new Guid("6c1e7a52-3f0d-4b8e-9a61-5d2c8e4fb173");
  static IntPtr Props() {
    int size = 120 + 128; var p = Marshal.AllocHGlobal(size);
    for (int i = 0; i < size; i++) Marshal.WriteByte(p, i, 0);
    Marshal.WriteInt32(p, 0, size); Marshal.Copy(Session.ToByteArray(), 0, p + 24, 16);
    Marshal.WriteInt32(p, 40, 2); Marshal.WriteInt32(p, 44, 0x20000);
    Marshal.WriteInt32(p, 48, 16); Marshal.WriteInt32(p, 52, 4); Marshal.WriteInt32(p, 56, 32);
    Marshal.WriteInt32(p, 64, 0x100 | 0x10); Marshal.WriteInt32(p, 68, 100); Marshal.WriteInt32(p, 116, 120);
    return p;
  }
  static string Sddl(byte[] b) { return new RawSecurityDescriptor(b, 0).GetSddlForm(AccessControlSections.All); }
  static void Query(Guid g, string label) {
    uint size = 0; int s = EventAccessQuery(ref g, IntPtr.Zero, ref size);
    string text = "status " + s;
    if (size > 0) { var p = Marshal.AllocHGlobal((int)size); s = EventAccessQuery(ref g, p, ref size);
      if (s == 0) { var b = new byte[size]; Marshal.Copy(p, b, 0, (int)size); text = Sddl(b); } else text = "status " + s; }
    Console.WriteLine("  EventAccessQuery " + label + ": " + text);
    using (var k = Registry.LocalMachine.OpenSubKey(@"SYSTEM\CurrentControlSet\Control\WMI\Security")) {
      var v = k.GetValue(g.ToString()) as byte[];
      Console.WriteLine("  registry " + label + ": " + (v == null ? "no entry" : Sddl(v)));
    }
  }
  static void Main(string[] a) {
    if (a[0] == "whoami") {
      var id = WindowsIdentity.GetCurrent(); var pr = new WindowsPrincipal(id);
      Console.WriteLine("  user " + id.Name + ", admin " + pr.IsInRole(WindowsBuiltInRole.Administrator) + ", perf log users " + pr.IsInRole(new SecurityIdentifier("S-1-5-32-559")));
    } else if (a[0] == "trace") {
      for (int i = 1; i < a.Length; i++) {
        var g = new Guid(a[i]); ulong h; int s = StartTraceW(out h, "Latch-Process-Events", Props());
        Console.Write("  " + a[i] + ": StartTrace " + s);
        if (s == 0) { Console.Write(", EnableTraceEx2 " + EnableTraceEx2(h, ref g, 1, 4, g == new Guid("22fb2cd6-0e7b-422b-a0c7-2fad1fd0e716") ? 0x10UL : 0UL, 0, 0, IntPtr.Zero));
          Console.Write(", query " + ControlTraceW(h, null, Props(), 0)); Console.Write(", stop " + ControlTraceW(h, null, Props(), 1)); }
        Console.WriteLine();
      }
    } else if (a[0] == "query") Query(new Guid(a[1]), a[2]);
    else if (a[0] == "grant") { var g = new Guid(a[1]); var sid = new SecurityIdentifier(a[2]); var b = new byte[sid.BinaryLength]; sid.GetBinaryForm(b, 0);
      Console.WriteLine("  grant " + a[1] + " " + a[3] + ": " + EventAccessControl(ref g, 2, b, Convert.ToUInt32(a[3], 16), true)); }
    else if (a[0] == "deluser") { var g = new Guid(a[1]); using (var k = Registry.LocalMachine.OpenSubKey(@"SYSTEM\CurrentControlSet\Control\WMI\Security")) {
        var sd = new RawSecurityDescriptor((byte[])k.GetValue(g.ToString()), 0); var u = new SecurityIdentifier(a[2]); int st = -1;
        for (int i = 0; i < sd.DiscretionaryAcl.Count; i++) { var ace = (CommonAce)sd.DiscretionaryAcl[i]; var b = new byte[ace.SecurityIdentifier.BinaryLength]; ace.SecurityIdentifier.GetBinaryForm(b, 0);
          if (ace.SecurityIdentifier == u) continue; st = EventAccessControl(ref g, i == 0 ? 0u : 2u, b, (uint)ace.AccessMask, true); }
        Console.WriteLine("  deluser " + a[1] + ": " + st); } }
    else if (a[0] == "remove") { var g = new Guid(a[1]); Console.WriteLine("  remove " + a[1] + ": " + EventAccessRemove(ref g)); }
    else if (a[0] == "list") using (var k = Registry.LocalMachine.OpenSubKey(@"SYSTEM\CurrentControlSet\Control\WMI\Security")) {
      int n = 0, without = 0; foreach (var name in k.GetValueNames()) { var v = k.GetValue(name) as byte[]; if (v == null) continue; n++; try { if (!Sddl(v).Contains("LU")) without++; } catch {} }
      Console.WriteLine("  " + n + " explicit entries, " + without + " leave out Performance Log Users"); }
  }
}
