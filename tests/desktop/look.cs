using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.IO;
using System.Runtime.InteropServices;
using System.Text;
using System.Threading;

[ComImport, Guid("DC1C5A9C-E88A-4dde-A5A1-60F82A20AEF7")]
class FileOpenDialog { }

[ComImport, Guid("43826d1e-e718-42ee-bc55-a1e261c37bfe"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
interface IShellItem
{
    void BindToHandler(IntPtr a, ref Guid b, ref Guid c, out IntPtr d);
    void GetParent(out IntPtr a);
    void GetDisplayName(uint kind, [MarshalAs(UnmanagedType.LPWStr)] out string name);
}

[ComImport, Guid("42f85136-db7e-439c-85f1-e4075d135fc8"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
interface IFileDialog
{
    [PreserveSig] int Show(IntPtr parent);
    void SetFileTypes(uint count, IntPtr types);
    void SetFileTypeIndex(uint index);
    void GetFileTypeIndex(out uint index);
    void Advise(IntPtr events, out uint cookie);
    void Unadvise(uint cookie);
    void SetOptions(uint options);
    void GetOptions(out uint options);
    void SetDefaultFolder(IntPtr item);
    void SetFolder(IntPtr item);
    void GetFolder(out IntPtr item);
    void GetCurrentSelection(out IntPtr item);
    void SetFileName([MarshalAs(UnmanagedType.LPWStr)] string name);
    void GetFileName([MarshalAs(UnmanagedType.LPWStr)] out string name);
    void SetTitle([MarshalAs(UnmanagedType.LPWStr)] string title);
    void SetOkButtonLabel([MarshalAs(UnmanagedType.LPWStr)] string label);
    void SetFileNameLabel([MarshalAs(UnmanagedType.LPWStr)] string label);
    void GetResult(out IShellItem item);
}

public static class Look
{
    delegate bool Each(IntPtr window, IntPtr data);

    [DllImport("user32.dll", CharSet = CharSet.Unicode)]
    static extern IntPtr FindWindowEx(IntPtr parent, IntPtr after, string type, string title);
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr window, out uint process);
    [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr window);
    [DllImport("user32.dll")] static extern bool IsWindowEnabled(IntPtr window);
    [DllImport("user32.dll")] static extern int GetDlgCtrlID(IntPtr window);
    [DllImport("user32.dll")] static extern bool EnumChildWindows(IntPtr parent, Each each, IntPtr data);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)]
    static extern int GetClassName(IntPtr window, StringBuilder text, int size);
    [DllImport("user32.dll", CharSet = CharSet.Unicode, EntryPoint = "SendMessageW")]
    static extern IntPtr GetText(IntPtr window, uint message, IntPtr size, StringBuilder text);
    [DllImport("user32.dll", CharSet = CharSet.Unicode, EntryPoint = "SendMessageW")]
    static extern IntPtr SetText(IntPtr window, uint message, IntPtr none, string text);
    [DllImport("user32.dll")] static extern bool PostMessage(IntPtr window, uint message, IntPtr w, IntPtr l);

    static string Text(IntPtr window)
    {
        var text = new StringBuilder(4096);
        GetText(window, 0x0D, (IntPtr)text.Capacity, text);
        return text.ToString();
    }

    static string Type(IntPtr window)
    {
        var text = new StringBuilder(256);
        GetClassName(window, text, text.Capacity);
        return text.ToString();
    }

    static List<IntPtr> Children(IntPtr window)
    {
        var found = new List<IntPtr>();
        EnumChildWindows(window, (child, data) => { found.Add(child); return true; }, IntPtr.Zero);
        return found;
    }

    /// The list of files in an Explorer window or a folder window.
    public static IntPtr View(IntPtr window)
    {
        foreach (var child in Children(window))
            if (Type(child) == "SHELLDLL_DefView") return child;
        return IntPtr.Zero;
    }

    // ---------------------------------------------------------------- integrity

    [DllImport("kernel32.dll")] static extern IntPtr OpenProcess(uint access, bool inherit, int process);
    [DllImport("advapi32.dll")] static extern bool OpenProcessToken(IntPtr process, uint access, out IntPtr token);
    [DllImport("advapi32.dll")]
    static extern bool GetTokenInformation(IntPtr token, int what, byte[] data, int size, out int needed);

    /// 0x2000 is medium, 0x3000 is high.
    public static string Integrity(int process)
    {
        IntPtr token;
        if (!OpenProcessToken(OpenProcess(0x1000, false, process), 8, out token)) return "unknown";
        int size;
        GetTokenInformation(token, 25, null, 0, out size);
        var data = new byte[size];
        if (!GetTokenInformation(token, 25, data, size, out size)) return "unknown";
        return "0x" + BitConverter.ToInt32(data, size - 4).ToString("x");
    }

    // ---------------------------------------------------------------- reveal

    [DllImport("shell32.dll", CharSet = CharSet.Unicode)] static extern IntPtr ILCreateFromPathW(string path);
    [DllImport("shell32.dll")] static extern void ILFree(IntPtr item);
    [DllImport("shell32.dll")]
    static extern int SHOpenFolderAndSelectItems(IntPtr folder, uint count, IntPtr[] items, uint flags);

    static readonly StringBuilder calls = new StringBuilder();
    static Stopwatch clock;

    public static long Now() { return clock.ElapsedMilliseconds; }
    public static string Calls() { lock (calls) return calls.ToString(); }

    /// Asks to select the file, and again when that call has returned and this much time has passed.
    public static Thread RevealTwice(string path, int delay)
    {
        calls.Clear();
        clock = Stopwatch.StartNew();
        var thread = new Thread(() =>
        {
            for (var i = 0; i < 2; i++)
            {
                var start = clock.ElapsedMilliseconds;
                var folder = ILCreateFromPathW(Path.GetDirectoryName(path));
                var item = ILCreateFromPathW(path);
                var code = SHOpenFolderAndSelectItems(folder, 1, new[] { item }, 0);
                ILFree(item);
                ILFree(folder);
                lock (calls)
                    calls.Append(" " + start + "-" + clock.ElapsedMilliseconds + (code == 0 ? "" : " 0x" + code.ToString("x")));
                if (i == 0) Thread.Sleep(delay);
            }
        });
        thread.SetApartmentState(ApartmentState.STA);
        thread.Start();
        return thread;
    }

    // ---------------------------------------------------------------- folder window

    const string Title = "Pick a folder";
    static string chosen;

    static Thread Pick()
    {
        chosen = "nothing";
        var thread = new Thread(() =>
        {
            var dialog = (IFileDialog)new FileOpenDialog();
            dialog.SetOptions(0x20);
            dialog.SetTitle(Title);
            if (dialog.Show(IntPtr.Zero) != 0) { chosen = "cancelled"; return; }
            IShellItem item;
            dialog.GetResult(out item);
            item.GetDisplayName(0x80058000, out chosen);
        });
        thread.IsBackground = true;
        thread.SetApartmentState(ApartmentState.STA);
        thread.Start();
        return thread;
    }

    static IntPtr Edit(IntPtr window)
    {
        foreach (var child in Children(window))
            if (GetDlgCtrlID(child) == 1152) return child;
        return IntPtr.Zero;
    }

    /// The same steps as in app.mjs. The next step follows after this pause.
    public static string TryFolder(string path, int pause)
    {
        var name = Path.GetFileName(path);
        var picker = Pick();
        var time = Stopwatch.StartNew();
        var report = pause + " ms:";
        var waits = 0;
        while (time.ElapsedMilliseconds < 20000 && picker.IsAlive)
        {
            var window = FindWindowEx(IntPtr.Zero, IntPtr.Zero, "#32770", Title);
            var edit = window == IntPtr.Zero ? IntPtr.Zero : Edit(window);
            if (edit == IntPtr.Zero || !IsWindowVisible(window)) { Thread.Sleep(1); continue; }
            var before = Text(edit);
            if (before == path) { waits++; Thread.Sleep(pause); continue; }
            if (before != name) SetText(edit, 0x0C, IntPtr.Zero, path);
            PostMessage(window, 0x111, (IntPtr)1, IntPtr.Zero);
            report += " " + time.ElapsedMilliseconds + " [" + before + "]";
            Thread.Sleep(pause);
        }
        picker.Join(1000);
        return report + " waited " + waits + ", " + (chosen == path ? "right" : "WRONG " + chosen + " instead of " + path);
    }
}
