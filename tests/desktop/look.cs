using System;
using System.Diagnostics;
using System.Drawing;
using System.Drawing.Imaging;
using System.IO;
using System.Runtime.InteropServices;
using System.Text;
using System.Threading;
using System.Windows.Forms;

public static class Look
{
    [StructLayout(LayoutKind.Sequential)]
    public struct Rect { public int Left, Top, Right, Bottom; }
    delegate bool Each(IntPtr window, IntPtr data);

    [DllImport("user32.dll", CharSet = CharSet.Unicode)]
    static extern IntPtr FindWindowEx(IntPtr parent, IntPtr after, string type, string title);
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr window, out uint process);
    [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr window);
    [DllImport("user32.dll")] static extern bool IsWindowEnabled(IntPtr window);
    [DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr window, out Rect rect);
    [DllImport("user32.dll")] static extern IntPtr GetDlgItem(IntPtr dialog, int id);
    [DllImport("user32.dll")] static extern int GetDlgCtrlID(IntPtr window);
    [DllImport("user32.dll")] static extern bool EnumChildWindows(IntPtr parent, Each each, IntPtr data);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)]
    static extern int GetClassName(IntPtr window, StringBuilder text, int size);
    [DllImport("user32.dll", CharSet = CharSet.Unicode, EntryPoint = "SendMessageW")]
    static extern IntPtr GetText(IntPtr window, uint message, IntPtr size, StringBuilder text);
    [DllImport("user32.dll", CharSet = CharSet.Unicode, EntryPoint = "SendMessageW")]
    static extern IntPtr SetText(IntPtr window, uint message, IntPtr none, string text);
    [DllImport("user32.dll")] static extern bool PostMessage(IntPtr window, uint message, IntPtr w, IntPtr l);
    [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
    [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr window);

    public static string Text(IntPtr window)
    {
        var text = new StringBuilder(4096);
        GetText(window, 0x0D, (IntPtr)text.Capacity, text);
        return text.ToString();
    }

    public static string Type(IntPtr window)
    {
        var text = new StringBuilder(256);
        GetClassName(window, text, text.Capacity);
        return text.ToString();
    }

    /// pid 0 means any process, part "" means any title.
    public static IntPtr Find(int pid, string type, string part)
    {
        if (type == "") type = null;
        IntPtr window = IntPtr.Zero;
        while ((window = FindWindowEx(IntPtr.Zero, window, type, null)) != IntPtr.Zero)
        {
            uint owner;
            GetWindowThreadProcessId(window, out owner);
            if (pid != 0 && owner != pid) continue;
            if (IsWindowVisible(window) && Text(window).Contains(part)) return window;
        }
        return IntPtr.Zero;
    }

    public static void Tree(IntPtr window)
    {
        Console.WriteLine("[" + Type(window) + "] " + Text(window));
        EnumChildWindows(window, (child, data) =>
        {
            Console.WriteLine("  " + GetDlgCtrlID(child) + " [" + Type(child) + "] "
                + (IsWindowVisible(child) ? "" : "hidden ") + (IsWindowEnabled(child) ? "" : "disabled ")
                + Text(child).Replace("\r", "").Replace("\n", " / "));
            return true;
        }, IntPtr.Zero);
    }

    public static IntPtr Child(IntPtr window, int id)
    {
        IntPtr found = IntPtr.Zero;
        EnumChildWindows(window, (child, data) =>
        {
            if (GetDlgCtrlID(child) != id) return true;
            found = child;
            return false;
        }, IntPtr.Zero);
        return found;
    }

    public static bool Enabled(IntPtr dialog, int id) { return IsWindowEnabled(GetDlgItem(dialog, id)); }

    public static void Press(IntPtr dialog, int id)
    {
        PostMessage(dialog, 0x111, (IntPtr)id, GetDlgItem(dialog, id));
    }

    [DllImport("user32.dll")] static extern bool SetCursorPos(int x, int y);
    [DllImport("user32.dll")] static extern void mouse_event(uint what, int x, int y, uint data, IntPtr extra);

    /// A real click at a point of the screen.
    public static void Click(int x, int y, bool right)
    {
        SetCursorPos(x, y);
        Thread.Sleep(300);
        mouse_event(right ? 0x08u : 0x02u, 0, 0, 0, IntPtr.Zero);
        Thread.Sleep(50);
        mouse_event(right ? 0x10u : 0x04u, 0, 0, 0, IntPtr.Zero);
    }

    [DllImport("user32.dll")] static extern void keybd_event(byte key, byte scan, uint what, IntPtr extra);

    public static void Key(byte key)
    {
        keybd_event(key, 0, 0, IntPtr.Zero);
        Thread.Sleep(50);
        keybd_event(key, 0, 2, IntPtr.Zero);
        Thread.Sleep(300);
    }

    [DllImport("shell32.dll", CharSet = CharSet.Unicode)] static extern IntPtr ILCreateFromPathW(string path);
    [DllImport("shell32.dll")] static extern void ILFree(IntPtr item);
    [DllImport("shell32.dll")] static extern IntPtr ILFindLastID(IntPtr item);
    [DllImport("shell32.dll")]
    static extern int SHOpenFolderAndSelectItems(IntPtr folder, uint count, IntPtr[] items, uint flags);

    /// Reports the result and the duration of each call.
    public static string Reveal(string path, bool child, int times)
    {
        var report = "";
        var thread = new Thread(() =>
        {
            var folder = ILCreateFromPathW(Path.GetDirectoryName(path));
            var item = ILCreateFromPathW(path);
            for (var i = 0; i < times; i++)
            {
                var clock = Stopwatch.StartNew();
                var code = SHOpenFolderAndSelectItems(folder, 1, new[] { child ? ILFindLastID(item) : item }, 0);
                report += " 0x" + code.ToString("x") + " in " + clock.ElapsedMilliseconds + " ms";
            }
            ILFree(item);
            ILFree(folder);
        });
        thread.SetApartmentState(ApartmentState.STA);
        thread.Start();
        thread.Join();
        return report;
    }

    public static void Close(IntPtr window) { PostMessage(window, 0x10, IntPtr.Zero, IntPtr.Zero); }

    public static void Write(IntPtr window, string text) { SetText(window, 0x0C, IntPtr.Zero, text); }

    static Bitmap Grab(Rectangle area)
    {
        var image = new Bitmap(area.Width, area.Height);
        using (var canvas = Graphics.FromImage(image))
            canvas.CopyFromScreen(area.X, area.Y, 0, 0, area.Size);
        return image;
    }

    static Rectangle Area(IntPtr window)
    {
        Rect rect;
        GetWindowRect(window, out rect);
        return Rectangle.Intersect(
            Rectangle.FromLTRB(rect.Left, rect.Top, rect.Right, rect.Bottom), Screen.PrimaryScreen.Bounds);
    }

    public static void Save(IntPtr window, string path)
    {
        using (var image = Grab(Area(window))) image.Save(path, ImageFormat.Png);
    }

    public static void SaveScreen(string path)
    {
        using (var image = Grab(Screen.PrimaryScreen.Bounds)) image.Save(path, ImageFormat.Png);
    }

    [DllImport("user32.dll", EntryPoint = "SendMessageW")]
    static extern IntPtr SendMessage(IntPtr window, uint message, IntPtr w, IntPtr l);
    [DllImport("user32.dll", EntryPoint = "GetClassLongPtrW")]
    static extern IntPtr GetClassLongPtr(IntPtr window, int index);
    static readonly System.Collections.Generic.List<Icon> used = new System.Collections.Generic.List<Icon>();

    static string Size(IntPtr icon)
    {
        if (icon == IntPtr.Zero) return "none";
        var copy = Icon.FromHandle(icon);
        return copy.Width + "x" + copy.Height;
    }

    /// The icons that the window and its class offer.
    public static void Icons(IntPtr window)
    {
        Console.WriteLine("icons of [" + Type(window) + "] " + Text(window));
        for (var which = 0; which < 3; which++)
            Console.WriteLine("  WM_GETICON " + which + " " + Size(SendMessage(window, 0x7F, (IntPtr)which, IntPtr.Zero)));
        Console.WriteLine("  class " + Size(GetClassLongPtr(window, -14)) + ", small " + Size(GetClassLongPtr(window, -34)));
    }

    public static void SetIcon(IntPtr window, int which, string path, int size)
    {
        var icon = new Icon(path, size, size);
        used.Add(icon);
        SendMessage(window, 0x80, (IntPtr)which, icon.Handle);
    }

    public static void SaveArea(int x, int y, int width, int height, string path)
    {
        using (var image = Grab(new Rectangle(x, y, width, height))) image.Save(path, ImageFormat.Png);
    }

    /// Starts the program and reports every change of colour in its window.
    public static void Watch(string program, string prefix, int seconds)
    {
        var clock = Stopwatch.StartNew();
        var child = Process.Start(new ProcessStartInfo(program) { UseShellExecute = true });
        IntPtr window;
        while ((window = Find(child.Id, "", "DevDock")) == IntPtr.Zero && clock.ElapsedMilliseconds < 60000)
            Thread.Sleep(1);
        Console.WriteLine("window after " + clock.ElapsedMilliseconds + " ms, " + Area(window));
        string last = null;
        int saved = 0;
        while (clock.ElapsedMilliseconds < seconds * 1000)
        {
            long at = clock.ElapsedMilliseconds;
            using (var image = Grab(Area(window)))
            {
                var text = new StringBuilder();
                foreach (var y in new[] { 0.02, 0.2, 0.5, 0.8 })
                    foreach (var x in new[] { 0.1, 0.5, 0.9 })
                        text.Append(" " + image.GetPixel((int)(image.Width * x), (int)(image.Height * y))
                            .ToArgb().ToString("x8").Substring(2));
                if (text.ToString() != last)
                {
                    last = text.ToString();
                    Console.WriteLine(at.ToString("D5") + last);
                    if (saved++ < 8) image.Save(prefix + at.ToString("D5") + ".png", ImageFormat.Png);
                }
            }
            Thread.Sleep(5);
        }
        Console.WriteLine("pid " + child.Id);
    }
}
