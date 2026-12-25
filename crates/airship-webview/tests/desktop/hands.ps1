# Presses and looks as a user would, in the window with the given title on the desktop of this process.
# Reads one command a line, "press <x> <y> <button> <times>", "move <x> <y>", "turn <x> <y> <message> <way> <times>" or "color <x> <y>" with pixels of the window's inside, and answers with one line.
param([string]$Title)
$ErrorActionPreference = 'Stop'
Add-Type -ReferencedAssemblies System.Drawing -TypeDefinition @'
using System;
using System.Drawing;
using System.Runtime.InteropServices;
using System.Threading;

public static class Hands {
    [StructLayout(LayoutKind.Sequential)] struct At { public int X, Y; }
    [StructLayout(LayoutKind.Sequential)] struct Area { public int Left, Top, Right, Bottom; }
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern IntPtr FindWindowW(string kind, string title);
    [DllImport("user32.dll")] static extern IntPtr ChildWindowFromPointEx(IntPtr window, At at, uint skip);
    [DllImport("user32.dll")] static extern bool ClientToScreen(IntPtr window, ref At at);
    [DllImport("user32.dll")] static extern bool ScreenToClient(IntPtr window, ref At at);
    [DllImport("user32.dll")] static extern bool GetClientRect(IntPtr window, out Area area);
    [DllImport("user32.dll")] static extern bool PrintWindow(IntPtr window, IntPtr on, uint how);
    [DllImport("user32.dll")] static extern bool PostMessageW(IntPtr window, uint message, IntPtr wide, IntPtr low);

    static IntPtr Window(string title) {
        IntPtr window = FindWindowW(null, title);
        if (window == IntPtr.Zero) throw new Exception("no window");
        return window;
    }

    // The window that lies there, which is where the mouse would send its messages.
    static IntPtr Under(string title, int x, int y, out At screen, out At own) {
        IntPtr under = Window(title);
        screen = new At { X = x, Y = y };
        ClientToScreen(under, ref screen);
        while (true) {
            own = screen;
            ScreenToClient(under, ref own);
            IntPtr child = ChildWindowFromPointEx(under, own, 1 | 2 | 4);
            if (child == IntPtr.Zero || child == under) return under;
            under = child;
        }
    }

    static IntPtr Pair(int low, int high) { return (IntPtr)((high << 16) | (low & 0xFFFF)); }

    // The buttons are left, right, middle, back and forward.
    public static void Press(string title, int x, int y, int button, int times) {
        uint down = new uint[] { 0x0201, 0x0204, 0x0207, 0x020B, 0x020B }[button];
        int held = new int[] { 0x01, 0x02, 0x10, 0x20, 0x40 }[button];
        int side = Math.Max(0, button - 2);
        for (int press = 0; press < times; press++) {
            At screen, own;
            IntPtr under = Under(title, x, y, out screen, out own);
            IntPtr place = Pair(own.X, own.Y);
            PostMessageW(under, 0x0200, IntPtr.Zero, place);
            PostMessageW(under, down, Pair(held, side), place);
            PostMessageW(under, 0x0200, (IntPtr)held, place);
            Thread.Sleep(20);
            PostMessageW(under, down + 1, Pair(0, side), place);
        }
    }

    public static void Move(string title, int x, int y) {
        At screen, own;
        IntPtr under = Under(title, x, y, out screen, out own);
        PostMessageW(under, 0x0200, IntPtr.Zero, Pair(own.X, own.Y));
    }

    // Turns a wheel by "way" as many times as asked, with the pace of a hand in a hurry.
    public static void Turn(string title, int x, int y, uint message, int way, int times) {
        for (int turn = 0; turn < times; turn++) {
            At screen, own;
            IntPtr under = Under(title, x, y, out screen, out own);
            PostMessageW(under, message, Pair(0, way), Pair(screen.X, screen.Y));
            Thread.Sleep(30);
        }
    }

    public static string Color(string title, int x, int y) {
        IntPtr window = Window(title);
        Area area;
        GetClientRect(window, out area);
        using (Bitmap picture = new Bitmap(area.Right, area.Bottom))
        using (Graphics on = Graphics.FromImage(picture)) {
            IntPtr into = on.GetHdc();
            bool printed = PrintWindow(window, into, 1 | 2);
            on.ReleaseHdc(into);
            if (!printed) throw new Exception("no picture");
            Color found = picture.GetPixel(x, y);
            return found.R + " " + found.G + " " + found.B;
        }
    }
}
'@
while ($null -ne ($line = [Console]::In.ReadLine())) {
    $verb, $x, $y, $rest = $line.Split(' ')
    try {
        if ($verb -eq 'press') { [Hands]::Press($Title, $x, $y, $rest[0], $rest[1]); $answer = 'done' }
        elseif ($verb -eq 'move') { [Hands]::Move($Title, $x, $y); $answer = 'done' }
        elseif ($verb -eq 'turn') { [Hands]::Turn($Title, $x, $y, $rest[0], $rest[1], $rest[2]); $answer = 'done' }
        else { $answer = [Hands]::Color($Title, $x, $y) }
    } catch { $answer = 'failed: ' + $_.Exception.GetBaseException().Message }
    [Console]::Out.WriteLine($answer)
}
