// A small Windows helper that runs inside the same Wine folder as the original program, to
// drive it for comparisons without touching anything else on the desktop:
//   list                          top-level windows of this Wine session (title, class, size)
//   enter  <title part>           bring that window to the front and press Enter
//   keys   <title part> <keys>    bring it to the front and type keys (SendKeys syntax, e.g. {F5})
//   shot   <title part> <out.png> save a picture of that window only
//   wait   <title part> <seconds> wait until such a window exists
// Built with the C# compiler of .NET Framework 4.8 in that Wine folder (tools/run-original.sh).
using System;
using System.Collections.Generic;
using System.Drawing;
using System.Drawing.Imaging;
using System.Runtime.InteropServices;
using System.Text;
using System.Threading;
using System.Windows.Forms;

static class Driver
{
    delegate bool EnumProc(IntPtr h, IntPtr l);
    [DllImport("user32.dll")] static extern bool EnumWindows(EnumProc f, IntPtr l);
    [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr h);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetWindowText(IntPtr h, StringBuilder s, int n);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetClassName(IntPtr h, StringBuilder s, int n);
    [DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr h, out RECT r);
    [DllImport("user32.dll")] static extern bool SetForegroundWindow(IntPtr h);
    [DllImport("user32.dll")] static extern bool PrintWindow(IntPtr h, IntPtr hdc, uint flags);
    [DllImport("user32.dll")] static extern bool EnumChildWindows(IntPtr p, EnumProc f, IntPtr l);
    [DllImport("user32.dll")] static extern IntPtr PostMessage(IntPtr h, uint m, IntPtr w, IntPtr l);
    [StructLayout(LayoutKind.Sequential)] struct RECT { public int L, T, R, B; }
    [StructLayout(LayoutKind.Sequential)] struct POINT { public int X, Y; }
    [DllImport("user32.dll")] static extern bool ScreenToClient(IntPtr h, ref POINT p);

    /// Clicks the child control whose text is `text` with mouse messages (no focus needed).
    static bool Click(IntPtr top, string text)
    {
        IntPtr hit = IntPtr.Zero;
        EnumChildWindows(top, (h, l) =>
        {
            if (Title(h).Replace("&", "").Equals(text, StringComparison.OrdinalIgnoreCase)) { hit = h; return false; }
            return true;
        }, IntPtr.Zero);
        if (hit == IntPtr.Zero) return false;
        RECT r; GetWindowRect(hit, out r);
        IntPtr pos = (IntPtr)((((r.B - r.T) / 2) << 16) | ((r.R - r.L) / 2));
        PostMessage(hit, 0x0201, (IntPtr)1, pos); // WM_LBUTTONDOWN
        Thread.Sleep(80);
        PostMessage(hit, 0x0202, IntPtr.Zero, pos); // WM_LBUTTONUP
        return true;
    }

    static List<IntPtr> Windows(string part)
    {
        var found = new List<IntPtr>();
        EnumWindows((h, l) =>
        {
            if (!IsWindowVisible(h)) return true;
            var s = new StringBuilder(512);
            GetWindowText(h, s, 512);
            if (part == null || s.ToString().IndexOf(part, StringComparison.OrdinalIgnoreCase) >= 0) found.Add(h);
            return true;
        }, IntPtr.Zero);
        return found;
    }

    static string Title(IntPtr h) { var s = new StringBuilder(512); GetWindowText(h, s, 512); return s.ToString(); }

    [DllImport("oleacc.dll")] static extern int AccessibleObjectFromWindow(IntPtr h, uint id, ref Guid iid, [MarshalAs(UnmanagedType.IUnknown)] out object o);
    [DllImport("oleacc.dll")] static extern int AccessibleChildren(Accessibility.IAccessible a, int start, int count, [Out] object[] kids, out int got);
    const int COLLAPSED = 0x400, INVISIBLE = 0x8000;

    /// The smallest visible child window of `top` holding the point (x, y) of `top`.
    static IntPtr ChildAt(IntPtr top, int x, int y)
    {
        RECT t; GetWindowRect(top, out t);
        int sx = t.L + x, sy = t.T + y;
        IntPtr best = top; long area = long.MaxValue;
        EnumChildWindows(top, (h, l) =>
        {
            RECT r; GetWindowRect(h, out r);
            if (IsWindowVisible(h) && sx >= r.L && sx < r.R && sy >= r.T && sy < r.B)
            {
                long ar = (long)(r.R - r.L) * (r.B - r.T);
                if (ar < area) { area = ar; best = h; }
            }
            return true;
        }, IntPtr.Zero);
        return best;
    }

    static object[] Kids(Accessibility.IAccessible a)
    {
        int n = 0;
        try { n = a.accChildCount; } catch { }
        if (n <= 0) return new object[0];
        var kids = new object[n];
        int got;
        if (AccessibleChildren(a, 0, n, kids, out got) != 0) return new object[0];
        Array.Resize(ref kids, got);
        return kids;
    }

    static string Prop(Func<string> f) { try { return f() ?? ""; } catch { return ""; } }

    static void Dump(Accessibility.IAccessible a, int depth)
    {
        if (depth > 30) return;
        foreach (var k in Kids(a))
        {
            var ka = k as Accessibility.IAccessible;
            object self = ka != null ? (object)0 : k;
            var owner = ka ?? a;
            string name = Prop(() => owner.get_accName(self));
            string value = Prop(() => owner.get_accValue(self));
            string role = Prop(() => Convert.ToString(owner.get_accRole(self)));
            int state = 0;
            try { state = Convert.ToInt32(owner.get_accState(self)); } catch { }
            if ((state & INVISIBLE) == 0 || ka != null)
                Console.WriteLine(new string(' ', depth * 2) + name + (value != "" ? " | " + value : "") + "  [role " + role + ((state & COLLAPSED) != 0 ? ", collapsed" : "") + "]");
            if (ka != null) Dump(ka, depth + 1);
        }
    }

    static void ExpandAll(Accessibility.IAccessible a, int depth, ref int opened)
    {
        if (depth > 30) return;
        foreach (var k in Kids(a))
        {
            var ka = k as Accessibility.IAccessible;
            object self = ka != null ? (object)0 : k;
            var owner = ka ?? a;
            int state = 0;
            try { state = Convert.ToInt32(owner.get_accState(self)); } catch { }
            if ((state & COLLAPSED) != 0)
            {
                try { owner.accDoDefaultAction(self); opened++; } catch { }
            }
            if (ka != null) ExpandAll(ka, depth + 1, ref opened);
        }
    }

    /// "*" means the largest visible window (the main window, whatever its title).
    static List<IntPtr> Find(string part)
    {
        if (part != "*") return Windows(part);
        IntPtr best = IntPtr.Zero; long area = 0;
        foreach (var h in Windows(null))
        {
            RECT r; GetWindowRect(h, out r);
            long a = (long)(r.R - r.L) * (r.B - r.T);
            if (a > area) { area = a; best = h; }
        }
        var l = new List<IntPtr>();
        if (best != IntPtr.Zero) l.Add(best);
        return l;
    }

    static int Main(string[] a)
    {
        if (a.Length == 0) { Console.Error.WriteLine("list | enter <title> | keys <title> <keys> | shot <title> <out.png> | wait <title> <seconds>"); return 2; }
        switch (a[0])
        {
            case "list":
                foreach (var h in Windows(null))
                {
                    RECT r; GetWindowRect(h, out r);
                    var c = new StringBuilder(256); GetClassName(h, c, 256);
                    Console.WriteLine("{0}\t{1}\t{2}x{3}\t{4}", h, c, r.R - r.L, r.B - r.T, Title(h));
                }
                return 0;
            case "wait":
            {
                var until = DateTime.Now.AddSeconds(double.Parse(a[2]));
                while (DateTime.Now < until)
                {
                    if (Windows(a[1]).Count > 0) { Console.WriteLine("found"); return 0; }
                    Thread.Sleep(500);
                }
                Console.WriteLine("not found"); return 1;
            }
            case "click":
            {
                foreach (var h in Windows(a[1]))
                    if (Click(h, a[2])) { Console.WriteLine("clicked " + a[2] + " in " + Title(h)); return 0; }
                Console.WriteLine("no button " + a[2] + " in " + a[1]);
                return 1;
            }
            case "clickat":
            {
                // clickat <title> <x> <y>: click the control under that point of the window
                var w = Find(a[1]);
                if (w.Count == 0) { Console.WriteLine("no window: " + a[1]); return 1; }
                RECT top; GetWindowRect(w[0], out top);
                int sx = top.L + int.Parse(a[2]), sy = top.T + int.Parse(a[3]);
                IntPtr best = w[0]; long area = long.MaxValue;
                EnumChildWindows(w[0], (h, l) =>
                {
                    RECT r; GetWindowRect(h, out r);
                    if (IsWindowVisible(h) && sx >= r.L && sx < r.R && sy >= r.T && sy < r.B)
                    {
                        long ar = (long)(r.R - r.L) * (r.B - r.T);
                        if (ar < area) { area = ar; best = h; }
                    }
                    return true;
                }, IntPtr.Zero);
                var p = new POINT { X = sx, Y = sy };
                ScreenToClient(best, ref p);
                IntPtr pos = (IntPtr)((p.Y << 16) | (p.X & 0xffff));
                PostMessage(best, 0x0200, IntPtr.Zero, pos); // WM_MOUSEMOVE
                PostMessage(best, 0x0201, (IntPtr)1, pos);
                Thread.Sleep(80);
                PostMessage(best, 0x0202, IntPtr.Zero, pos);
                if (a.Length > 4 && a[4] == "double")
                {
                    PostMessage(best, 0x0203, (IntPtr)1, pos); // WM_LBUTTONDBLCLK
                    PostMessage(best, 0x0202, IntPtr.Zero, pos);
                }
                Console.WriteLine("clicked at " + a[2] + "," + a[3]);
                return 0;
            }
            case "accat":
            {
                // accat <title> <x> <y> [expand]: print the accessibility tree of the control
                // under that point of the window (row names and values); with "expand", open
                // every collapsed row first, so the whole tree is printed
                var w = Find(a[1]);
                if (w.Count == 0) { Console.WriteLine("no window: " + a[1]); return 1; }
                IntPtr ctl = ChildAt(w[0], int.Parse(a[2]), int.Parse(a[3]));
                var iid = new Guid("618736E0-3C3D-11CF-810C-00AA00389B71");
                object o;
                int hr = AccessibleObjectFromWindow(ctl, 0xFFFFFFFC, ref iid, out o);
                if (hr != 0 || o == null) hr = AccessibleObjectFromWindow(ctl, 0, ref iid, out o);
                var cls = new StringBuilder(256); GetClassName(ctl, cls, 256);
                if (hr != 0 || o == null) { Console.WriteLine("no accessible object for " + ctl + " " + cls + " hr=0x" + hr.ToString("X")); return 1; }
                Console.WriteLine("control " + ctl + " " + cls + " '" + Title(ctl) + "'");
                var acc = (Accessibility.IAccessible)o;
                if (a.Length > 4 && a[4] == "expand")
                    for (int round = 0; round < 40; round++)
                    {
                        int opened = 0;
                        ExpandAll(acc, 0, ref opened);
                        if (opened == 0) break;
                        Thread.Sleep(400);
                    }
                Dump(acc, 0);
                return 0;
            }
            case "children":
            {
                foreach (var top in Windows(a[1]))
                    EnumChildWindows(top, (h, l) =>
                    {
                        RECT r; GetWindowRect(h, out r);
                        var c = new StringBuilder(256); GetClassName(h, c, 256);
                        Console.WriteLine("{0}\t{1}\t{2},{3} {4}x{5}\t{6}", h, c, r.L, r.T, r.R - r.L, r.B - r.T, Title(h));
                        return true;
                    }, IntPtr.Zero);
                return 0;
            }
            case "enter":
            case "keys":
            {
                var w = Find(a[1]);
                if (w.Count == 0) { Console.WriteLine("no window: " + a[1]); return 1; }
                SetForegroundWindow(w[0]);
                Thread.Sleep(400);
                SendKeys.SendWait(a[0] == "enter" ? "{ENTER}" : a[2]);
                Console.WriteLine("sent to " + Title(w[0]));
                return 0;
            }
            case "shot":
            {
                var w = Find(a[1]);
                if (w.Count == 0) { Console.WriteLine("no window: " + a[1]); return 1; }
                RECT r; GetWindowRect(w[0], out r);
                int wd = r.R - r.L, ht = r.B - r.T;
                using (var bmp = new Bitmap(wd, ht))
                {
                    using (var g = Graphics.FromImage(bmp))
                    {
                        IntPtr hdc = g.GetHdc();
                        bool ok = PrintWindow(w[0], hdc, 2);
                        g.ReleaseHdc(hdc);
                        if (!ok) g.CopyFromScreen(r.L, r.T, 0, 0, new Size(wd, ht));
                    }
                    bmp.Save(a[2], ImageFormat.Png);
                }
                Console.WriteLine("saved " + Title(w[0]) + " " + wd + "x" + ht);
                return 0;
            }
        }
        return 2;
    }
}
