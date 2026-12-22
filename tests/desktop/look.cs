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
