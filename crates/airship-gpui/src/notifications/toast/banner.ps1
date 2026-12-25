# For the tests that show a real notification: finds the banner that holds $Needle, prints what
# is in it, and presses one of its elements if asked to. With $Colors it also prints how many
# pixels of the banner have each of them, which tells whether a picture was drawn.
#
# It uses UI Automation, so the pointer and the keyboard are left alone. Of the screen it reads
# the rectangle of the banner, counts, and keeps nothing.
#
# Exit code: 0 found (and pressed), 1 no banner in time, 2 nothing with that name to press.
# Without a banner the last line says whether Windows shows banners at all at this moment.
param([string]$Needle, [string]$Press = '', [int]$Seconds = 8, [string]$Colors = '')
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes
Add-Type -ReferencedAssemblies System.Drawing -TypeDefinition @'
using System;
using System.Drawing;
using System.Drawing.Imaging;
using System.Runtime.InteropServices;

namespace AirshipTest {
    public static class Native {
        [DllImport("user32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
        public static extern IntPtr FindWindowEx(IntPtr parent, IntPtr after, string className, string title);

        [DllImport("user32.dll")]
        public static extern bool SetProcessDPIAware();

        [DllImport("user32.dll")]
        public static extern bool IsWindowVisible(IntPtr window);

        [DllImport("dwmapi.dll")]
        public static extern int DwmGetWindowAttribute(IntPtr window, int attribute, out int value, int size);

        [DllImport("shell32.dll")]
        public static extern int SHQueryUserNotificationState(out int state);

        // 14 asks whether the window is cloaked, which is how the shell hides its windows.
        public static bool IsOnScreen(IntPtr window) {
            int cloaked;
            return IsWindowVisible(window)
                && DwmGetWindowAttribute(window, 14, out cloaked, sizeof(int)) == 0
                && cloaked == 0;
        }

        public static int[] Count(int x, int y, int width, int height, int[] colors, int tolerance) {
            var counts = new int[colors.Length];
            using (var bitmap = new Bitmap(width, height, PixelFormat.Format32bppArgb)) {
                using (var graphics = Graphics.FromImage(bitmap)) {
                    graphics.CopyFromScreen(x, y, 0, 0, new Size(width, height));
                }
                var area = new Rectangle(0, 0, width, height);
                var data = bitmap.LockBits(area, ImageLockMode.ReadOnly, PixelFormat.Format32bppArgb);
                var bytes = new byte[data.Stride * height];
                Marshal.Copy(data.Scan0, bytes, 0, bytes.Length);
                bitmap.UnlockBits(data);
                for (var row = 0; row < height; row++) {
                    for (var column = 0; column < width; column++) {
                        var at = row * data.Stride + column * 4;
                        for (var index = 0; index < colors.Length; index++) {
                            var color = colors[index];
                            if (Math.Abs(bytes[at + 2] - ((color >> 16) & 255)) <= tolerance
                                && Math.Abs(bytes[at + 1] - ((color >> 8) & 255)) <= tolerance
                                && Math.Abs(bytes[at] - (color & 255)) <= tolerance) {
                                counts[index]++;
                            }
                        }
                    }
                }
            }
            return counts;
        }
    }
}
'@
# So that the rectangle of the banner and the pixels of the screen are counted alike.
$null = [AirshipTest.Native]::SetProcessDPIAware()
$automation = [System.Windows.Automation.AutomationElement]
$everything = [System.Windows.Automation.Condition]::TrueCondition
$below = [System.Windows.Automation.TreeScope]::Descendants
$invoke = [System.Windows.Automation.InvokePattern]::Pattern
$deadline = (Get-Date).AddSeconds($Seconds)
while ((Get-Date) -lt $deadline) {
    $handle = [IntPtr]::Zero
    while ($true) {
        # A banner is a top-level window of the shell that is no child of the desktop's tree.
        $handle = [AirshipTest.Native]::FindWindowEx([IntPtr]::Zero, $handle, 'Windows.UI.Core.CoreWindow', [NullString]::Value)
        if ($handle -eq [IntPtr]::Zero) { break }
        # A window of the shell that is not on the screen can take a minute to answer.
        if (-not [AirshipTest.Native]::IsOnScreen($handle)) { continue }
        $window = try { $automation::FromHandle($handle) } catch { $null }
        if (-not $window) { continue }
        $elements = @($window.FindAll($below, $everything))
        $names = @($elements | ForEach-Object { $_.Current.Name })
        if (-not ($names -like "*$Needle*")) { continue }
        foreach ($element in $elements) {
            $it = $element.Current
            $pressable = $false
            try { $null = $element.GetCurrentPattern($invoke); $pressable = $true } catch { }
            "$($it.ControlType.ProgrammaticName)|$($it.AutomationId)|$($it.Name)|$pressable"
        }
        if ($Colors) {
            $view = @($elements | Where-Object { $_.Current.AutomationId -like '*ToastView' })[0]
            if (-not $view) { $view = $window }
            # The banner slides in, and its pictures come a moment after its words.
            $place = $view.Current.BoundingRectangle
            for ($try = 0; $try -lt 15; $try++) {
                Start-Sleep -Milliseconds 150
                $now = $view.Current.BoundingRectangle
                if ($now -eq $place -and -not $now.IsEmpty) { break }
                $place = $now
            }
            Start-Sleep -Milliseconds 400
            $wanted = @($Colors.Split(','))
            $numbers = [int[]]@($wanted | ForEach-Object { [Convert]::ToInt32($_, 16) })
            $counts = [AirshipTest.Native]::Count([int]$place.X, [int]$place.Y, [int]$place.Width, [int]$place.Height, $numbers, 8)
            "area|$([int]$place.Width)|$([int]$place.Height)"
            for ($index = 0; $index -lt $wanted.Count; $index++) {
                "pixels|$($wanted[$index])|$($counts[$index])"
            }
        }
        if (-not $Press) { exit 0 }
        foreach ($element in $elements) {
            $it = $element.Current
            if ($it.Name -eq $Press -or $it.AutomationId -eq $Press) {
                $element.GetCurrentPattern($invoke).Invoke()
                exit 0
            }
        }
        exit 2
    }
    Start-Sleep -Milliseconds 200
}
# 5 says that Windows shows banners now. Another number is why there was none: the user is busy,
# or an app fills the screen.
$state = 0
$null = [AirshipTest.Native]::SHQueryUserNotificationState([ref]$state)
"state|$state"
exit 1
