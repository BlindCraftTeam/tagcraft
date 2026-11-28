// Runs the ORIGINAL program (axesPDF.exe) inside this process, so its windows can be read and
// used directly: the checker's results as text, the tag tree, its ribbon commands by caption,
// and Save As. Used only to compare the original with TagCraft (tools/compare-original.sh).
// It sits next to axesPDF.exe (with a copy of axesPDF.exe.config as host.exe.config).
//
//   host.exe <out.txt> <file.pdf> <step> [<step> ...]
// steps:
//   check              press Refresh in the Checker, wait, write every row of the result tree
//   tree               write the Logical Structure Tree
//   items              write the caption of every ribbon command
//   tool:<caption>     run a ribbon command; message boxes it opens are written and closed
//   saveas:<path>      save the document under a new name (the original's Save As)
//   wait:<seconds>     wait
//   shot:<path.png>    save a picture of the main window
//   expand             open every branch of the Logical Structure Tree; expand:<n> the first n levels
// Build (in the Wine folder): csc /out:host2.exe /r:System.Drawing.dll /r:System.Windows.Forms.dll original-host.cs
using System;
using System.Collections;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Reflection;
using System.Runtime.InteropServices;
using System.Text;
using System.Threading;
using System.Windows.Forms;

static class Host
{
    static StreamWriter log;
    static Form main;

    [STAThread]
    static int Main(string[] args)
    {
        if (args.Length < 2) { Console.Error.WriteLine("host.exe <out.txt> <file.pdf> steps..."); return 2; }
        log = new StreamWriter(args[0], false, new UTF8Encoding(false)) { AutoFlush = true };
        var dir = Path.GetDirectoryName(Assembly.GetExecutingAssembly().Location);
        var asm = Assembly.LoadFrom(Path.Combine(dir, "axesPDF.exe"));
        var steps = args.Skip(2).ToArray();
        var driver = new Thread(() => Drive(steps)) { IsBackground = true };
        driver.Start();
        var ep = asm.EntryPoint;
        try
        {
            ep.Invoke(null, ep.GetParameters().Length == 0 ? null : new object[] { new[] { args[1] } });
        }
        catch (Exception e) { W("original stopped: " + e.GetBaseException().Message); }
        return 0;
    }

    static void W(string s) { lock (log) log.WriteLine(s); }

    static T UI<T>(Func<T> f)
    {
        var target = main ?? Application.OpenForms.Cast<Form>().FirstOrDefault();
        if (target == null) return f();
        return (T)target.Invoke(f);
    }
    static void UI(Action f) { UI<object>(() => { f(); return null; }); }

    static IEnumerable<Control> All(Control c)
    {
        foreach (Control k in c.Controls)
        {
            yield return k;
            foreach (var x in All(k)) yield return x;
        }
    }

    static object Get(object o, string prop) { var p = o.GetType().GetProperty(prop); return p == null ? null : p.GetValue(o, null); }
    static object Call(object o, string m, params object[] a)
    {
        var mi = o.GetType().GetMethods().FirstOrDefault(x => x.Name == m && x.GetParameters().Length == a.Length);
        return mi == null ? null : mi.Invoke(o, a);
    }

    /// Writes and closes any other window (message boxes, the trial notice): presses OK/Yes.
    static void Dismiss(string prefix)
    {
        for (int round = 0; round < 20; round++)
        {
            var others = UI(() => Application.OpenForms.Cast<Form>().Where(f => f != main && f.Visible).ToList());
            if (others.Count == 0) return;
            foreach (var f in others)
            {
                UI(() =>
                {
                    var texts = All(f).Where(c => !(c is TextBoxBase) && !string.IsNullOrWhiteSpace(c.Text)).Select(c => (string.IsNullOrEmpty(c.Name) ? "" : c.Name + "=") + c.Text.Trim()).Distinct();
                    W(prefix + "[" + f.Text + "] " + string.Join(" / ", texts));
                    var btn = All(f).FirstOrDefault(c => new[] { "OK", "&OK", "Yes", "&Yes", "Ja", "Close" }.Contains(c.Text) && c.GetType().GetMethod("PerformClick") != null);
                    if (btn != null) btn.GetType().GetMethod("PerformClick").Invoke(btn, null);
                    else f.Close();
                });
            }
            Thread.Sleep(700);
        }
    }

    static Control Checker() { return UI(() => All(main).FirstOrDefault(c => c.GetType().Name == "TreeList" && Columns(c).Contains("Issue"))); }
    static Control TagTree() { return UI(() => All(main).FirstOrDefault(c => c.GetType().Name == "TreeList" && !Columns(c).Contains("Issue"))); }

    static List<string> Columns(Control tl)
    {
        var cols = (IEnumerable)Get(tl, "Columns");
        var l = new List<string>();
        foreach (var c in cols) l.Add(Convert.ToString(Get(c, "Caption")));
        return l;
    }

    static void DumpTree(Control tl, string title)
    {
        UI(() =>
        {
            Call(tl, "ExpandAll");
            int ncol = ((ICollection)Get(tl, "Columns")).Count;
            W("== " + title);
            Walk(Get(tl, "Nodes"), 0, ncol);
        });
    }

    static void Walk(object nodes, int depth, int ncol)
    {
        foreach (var n in (IEnumerable)nodes)
        {
            var parts = new List<string>();
            for (int i = 0; i < ncol; i++)
            {
                string t = Convert.ToString(Call(n, "GetDisplayText", i));
                if (!string.IsNullOrEmpty(t)) parts.Add(t);
            }
            W(new string(' ', depth * 2) + string.Join(" | ", parts));
            var kids = Get(n, "Nodes");
            if (kids != null) Walk(kids, depth + 1, ncol);
        }
    }

    static IEnumerable<object> RibbonItems()
    {
        var ribbon = UI(() => All(main).FirstOrDefault(c => c.GetType().Name == "RibbonControl"));
        if (ribbon == null) return new object[0];
        return UI(() => ((IEnumerable)Get(ribbon, "Items")).Cast<object>().ToList());
    }

    static void Drive(string[] steps)
    {
        try
        {
            // the main window: its title ends in " - axesPDF" once the file is open
            for (int i = 0; i < 600 && main == null; i++)
            {
                Thread.Sleep(500);
                try
                {
                    var forms = Application.OpenForms.Cast<Form>().ToList();
                    if (i % 20 == 0) W("(waiting; windows: " + string.Join(", ", forms.Select(f => f.GetType().Name)) + ")");
                    foreach (var f in forms)
                    {
                        string t = (string)f.Invoke((Func<string>)(() => f.Text));
                        if (t.EndsWith("axesPDF") && t.Contains(" - ")) main = f;
                        else if (t == "Trial Version") f.Invoke((Action)(() => { var b = All(f).FirstOrDefault(c => c.Text == "OK"); if (b != null) b.GetType().GetMethod("PerformClick").Invoke(b, null); }));
                    }
                }
                catch (Exception e) { if (i % 20 == 0) W("(waiting: " + e.GetBaseException().Message + ")"); }
            }
            if (main == null) { W("the main window didn't open"); Environment.Exit(3); }
            WaitIdle();
            Dismiss("message ");
            foreach (var s in steps)
            {
                if (s == "check") RunCheck();
                else if (s == "tree") DumpTree(TagTree(), "Logical Structure Tree");
                // open every branch of the tag tree (for pictures of it)
                else if (s == "expand") { var t = TagTree(); UI(() => Call(t, "ExpandAll")); W("expanded"); }
                // open the first n levels of the tag tree
                else if (s.StartsWith("expand:")) { var t = TagTree(); int n = int.Parse(s.Substring(7)); UI(() => Call(t, "ExpandToLevel", n)); W("expanded to " + n); }
                else if (s == "items") foreach (var it in RibbonItems()) W("item: " + UI(() => Convert.ToString(Get(it, "Caption"))) + " (" + it.GetType().Name + ")");
                else if (s.StartsWith("tool:")) RunTool(s.Substring(5));
                else if (s.StartsWith("saveas:")) SaveAs(s.Substring(7));
                else if (s.StartsWith("wait:")) Thread.Sleep(int.Parse(s.Substring(5)) * 1000);
                else if (s.StartsWith("shot:")) Shot(s.Substring(5));
                Dismiss("message ");
            }
            W("done");
        }
        catch (Exception e) { W("error: " + e); }
        log.Flush();
        Environment.Exit(0);
    }

    static void WaitIdle()
    {
        // "Processing ..." windows come and go while the original works
        for (int i = 0; i < 600; i++)
        {
            Thread.Sleep(500);
            bool busy = UI(() => Application.OpenForms.Cast<Form>().Any(f => f.Visible && f.Text.StartsWith("Processing")));
            if (!busy && i > 3) return;
        }
    }

    static void RunCheck()
    {
        var refresh = UI(() => All(main).FirstOrDefault(c => c.Text == "Refresh" && c.GetType().GetMethod("PerformClick") != null));
        if (refresh == null) { W("no Refresh button"); return; }
        UI(() => refresh.GetType().GetMethod("PerformClick").Invoke(refresh, null));
        Thread.Sleep(3000);
        for (int i = 0; i < 900; i++)
        {
            if (UI(() => refresh.Enabled)) break;
            Thread.Sleep(500);
        }
        WaitIdle();
        Thread.Sleep(1000);
        DumpTree(Checker(), "Checker");
    }

    /// A ribbon caption without "&", "..." and case, so "Save as..." matches "save as".
    static string Norm(string c) { return (c ?? "").Replace("&", "").Replace("...", "").Replace("\u2026", "").Trim().ToLowerInvariant(); }

    static void RunTool(string caption)
    {
        var item = RibbonItems().FirstOrDefault(it => UI(() => Norm(Convert.ToString(Get(it, "Caption")))) == Norm(caption));
        if (item == null) { W("no ribbon command: " + caption); return; }
        W("== tool " + caption);
        // the command may open a modal dialog: click it from another thread
        var t = new Thread(() => { try { UI(() => Call(item, "PerformClick")); } catch (Exception e) { W("tool error: " + e.GetBaseException().Message); } });
        t.Start();
        Thread.Sleep(2500);
        Dismiss("tool message ");
        t.Join(60000);
        WaitIdle();
    }

    /// A picture of the main window, drawn by the window itself (nothing else on screen).
    static void Shot(string path)
    {
        UI(() =>
        {
            using (var bmp = new System.Drawing.Bitmap(main.Width, main.Height))
            {
                main.DrawToBitmap(bmp, new System.Drawing.Rectangle(0, 0, main.Width, main.Height));
                bmp.Save(path, System.Drawing.Imaging.ImageFormat.Png);
            }
        });
        W("picture " + path);
    }

    // ----- Save As through the system file dialog -----
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern IntPtr FindWindow(string cls, string title);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern bool SetDlgItemText(IntPtr h, int id, string s);
    [DllImport("user32.dll")] static extern IntPtr SendMessage(IntPtr h, uint m, IntPtr w, IntPtr l);
    [DllImport("user32.dll")] static extern IntPtr GetDlgItem(IntPtr h, int id);

    static void SaveAs(string path)
    {
        var item = RibbonItems().FirstOrDefault(it => UI(() => Norm(Convert.ToString(Get(it, "Caption")))) == "save as");
        if (item == null) { W("no Save As command"); return; }
        if (File.Exists(path)) File.Delete(path);
        var t = new Thread(() => { try { UI(() => Call(item, "PerformClick")); } catch (Exception e) { W("save error: " + e.GetBaseException().Message); } });
        t.Start();
        for (int i = 0; i < 40; i++)
        {
            Thread.Sleep(500);
            var dlg = FindWindow("#32770", null);
            if (dlg != IntPtr.Zero)
            {
                // file name box: combo 1148 (Explorer style) or edit 1152
                if (!SetDlgItemText(dlg, 1148, path)) SetDlgItemText(dlg, 1152, path);
                Thread.Sleep(300);
                SendMessage(GetDlgItem(dlg, 1), 0x00F5, IntPtr.Zero, IntPtr.Zero); // BM_CLICK on OK/Save
                break;
            }
        }
        t.Join(60000);
        Thread.Sleep(1500);
        Dismiss("save message ");
        W(File.Exists(path) ? "saved " + path : "not saved: " + path);
    }
}
