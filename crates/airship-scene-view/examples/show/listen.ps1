# Tells what a screen reader is told by a window of this SDK, without one
# running: which elements are live regions, and which events Windows UI
# Automation raises while the steps run. It only reads. No step presses a
# button, because the Invoke pattern of UI Automation brings the window to the
# front and gives it the keyboard. The `show` example beside this file presses
# keys inside the app instead (`tab@7`).
#
#   pwsh -MTA listen.ps1 -Id <process id> -Steps "tree;sleep|8000;heard"
#
# Steps, separated by `;`:
#   tree              every element with its kind, name and live setting
#   live              only the live regions
#   front             whether the window has the keyboard
#   sleep|<ms>        waits
#   heard             the events since the last `heard`
#   shot|<file.png>   a picture of the window, also when it is covered
#
# Every step and every event comes with the seconds since the process started.
param([Parameter(Mandatory)][int]$Id, [string]$Steps = "tree", [int]$Patience = 20)

$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing
$references = @()
if ($PSVersionTable.PSEdition -eq 'Core') {
    $references = 'System.Collections', 'System.Collections.Concurrent', 'System.Runtime.InteropServices'
}
Add-Type -ReferencedAssemblies $references -TypeDefinition @'
using System;
using System.Collections.Concurrent;
using System.Collections.Generic;
using System.Globalization;
using System.Runtime.InteropServices;

public sealed class Listener : IEventHandler, IFocusHandler
{
    const int LiveRegionChanged = 20024, WindowOpened = 20016;
    const int LiveSetting = 30135;
    const int Descendants = 4, Subtree = 7;
    static readonly string[] Settings = { "", " live=Polite", " live=Assertive" };

    public readonly ConcurrentQueue<string> Heard = new ConcurrentQueue<string>();
    readonly IAutomation automation;
    readonly IElement window;
    readonly IntPtr handle;
    readonly DateTime started;
    readonly int process;

    public Listener(IntPtr handle, DateTime started)
    {
        this.handle = handle;
        this.started = started;
        automation = (IAutomation)Activator.CreateInstance(
            Type.GetTypeFromCLSID(new Guid("ff48dba4-60ef-4201-aa87-54103eef594e")));
        window = automation.ElementFromHandle(handle);
        process = window.CurrentProcessId();
        automation.AddAutomationEventHandler(LiveRegionChanged, window, Subtree, IntPtr.Zero, this);
        automation.AddAutomationEventHandler(WindowOpened, window, Subtree, IntPtr.Zero, this);
        automation.AddFocusChangedEventHandler(IntPtr.Zero, this);
    }

    public void HandleAutomationEvent(IElement sender, int happened)
    {
        var what = happened == LiveRegionChanged ? "live region changed: " : "window opened: ";
        Heard.Enqueue(Since() + ", " + what + Describe(sender));
    }

    // Focus is heard for the whole desktop. What other programs do is left out.
    public void HandleFocusChangedEvent(IElement sender)
    {
        try
        {
            if (sender.CurrentProcessId() == process) Heard.Enqueue(Since() + ", focus: " + Describe(sender));
        }
        catch (COMException) { }
    }

    public string Since()
    {
        return (DateTime.Now - started).TotalSeconds.ToString("0.0", CultureInfo.InvariantCulture) + " s";
    }

    static string Describe(IElement element)
    {
        try
        {
            var live = Convert.ToInt32(element.GetCurrentPropertyValue(LiveSetting));
            return element.CurrentLocalizedControlType() + " \"" + element.CurrentName() + "\"" + Settings[live];
        }
        catch (COMException)
        {
            return "an element that is gone";
        }
    }

    IEnumerable<IElement> Elements()
    {
        var found = window.FindAll(Descendants, automation.CreateTrueCondition());
        for (var index = 0; index < found.Length(); index++) yield return found.GetElement(index);
    }

    public List<string> Tree()
    {
        var lines = new List<string>();
        foreach (var element in Elements()) lines.Add(Describe(element));
        return lines;
    }

    public string Front()
    {
        var thread = new ThreadWindows { Size = Marshal.SizeOf(typeof(ThreadWindows)) };
        int owner;
        GetGUIThreadInfo(GetWindowThreadProcessId(handle, out owner), ref thread);
        return "in front of the others: " + (GetForegroundWindow() == handle)
            + ", active on its thread: " + (thread.Active == handle)
            + ", has the keyboard of its thread: " + (thread.Focus == handle);
    }

    public void Stop()
    {
        automation.RemoveAllEventHandlers();
    }

    [DllImport("user32.dll")]
    static extern IntPtr GetForegroundWindow();

    [DllImport("user32.dll")]
    static extern int GetWindowThreadProcessId(IntPtr window, out int process);

    [DllImport("user32.dll")]
    static extern bool GetGUIThreadInfo(int thread, ref ThreadWindows windows);

    // Flag 1 is the client area, flag 2 asks for what the compositor shows.
    [DllImport("user32.dll")]
    public static extern bool PrintWindow(IntPtr window, IntPtr context, uint flags);

    [DllImport("user32.dll")]
    public static extern bool GetClientRect(IntPtr window, out Edges area);

    [StructLayout(LayoutKind.Sequential)]
    public struct Edges { public int Left, Top, Right, Bottom; }

    [StructLayout(LayoutKind.Sequential)]
    struct ThreadWindows
    {
        public int Size, Flags;
        public IntPtr Active, Focus, Capture, MenuOwner, MoveSize, Caret;
        public Edges CaretArea;
    }
}

// The client of UI Automation that ships with Windows. The managed one cannot
// read the live setting. The methods stand in the order of the COM interfaces,
// and those that are not called only keep the place.
[ComImport, Guid("30cbe57d-d9d0-452a-ab13-7ac5ac4825ee"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
public interface IAutomation
{
    void CompareElements(); void CompareRuntimeIds(); void GetRootElement();
    IElement ElementFromHandle(IntPtr window);
    void ElementFromPoint(); void GetFocusedElement(); void GetRootElementBuildCache();
    void ElementFromHandleBuildCache(); void ElementFromPointBuildCache(); void GetFocusedElementBuildCache();
    void CreateTreeWalker(); void ControlViewWalker(); void ContentViewWalker(); void RawViewWalker();
    void RawViewCondition(); void ControlViewCondition(); void ContentViewCondition(); void CreateCacheRequest();
    [return: MarshalAs(UnmanagedType.IUnknown)] object CreateTrueCondition();
    void CreateFalseCondition(); void CreatePropertyCondition(); void CreatePropertyConditionEx();
    void CreateAndCondition(); void CreateAndConditionFromArray(); void CreateAndConditionFromNativeArray();
    void CreateOrCondition(); void CreateOrConditionFromArray(); void CreateOrConditionFromNativeArray();
    void CreateNotCondition();
    void AddAutomationEventHandler(int happened, IElement element, int scope, IntPtr cache, IEventHandler handler);
    void RemoveAutomationEventHandler(); void AddPropertyChangedEventHandlerNativeArray();
    void AddPropertyChangedEventHandler(); void RemovePropertyChangedEventHandler();
    void AddStructureChangedEventHandler(); void RemoveStructureChangedEventHandler();
    void AddFocusChangedEventHandler(IntPtr cache, IFocusHandler handler);
    void RemoveFocusChangedEventHandler();
    void RemoveAllEventHandlers();
}

[ComImport, Guid("d22108aa-8ac5-49a5-837b-37bbb3d7591e"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
public interface IElement
{
    void SetFocus(); void GetRuntimeId(); void FindFirst();
    IElements FindAll(int scope, [MarshalAs(UnmanagedType.IUnknown)] object condition);
    void FindFirstBuildCache(); void FindAllBuildCache(); void BuildUpdatedCache();
    [return: MarshalAs(UnmanagedType.Struct)] object GetCurrentPropertyValue(int property);
    void GetCurrentPropertyValueEx(); void GetCachedPropertyValue(); void GetCachedPropertyValueEx();
    void GetCurrentPatternAs(); void GetCachedPatternAs(); void GetCurrentPattern();
    void GetCachedPattern(); void GetCachedParent(); void GetCachedChildren();
    int CurrentProcessId();
    int CurrentControlType();
    [return: MarshalAs(UnmanagedType.BStr)] string CurrentLocalizedControlType();
    [return: MarshalAs(UnmanagedType.BStr)] string CurrentName();
}

[ComImport, Guid("14314595-b4bc-4055-95f2-58f2e42c9855"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
public interface IElements
{
    int Length();
    IElement GetElement(int index);
}

[ComImport, Guid("146c3c17-f12e-4e22-8c27-f894b9b79c69"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
public interface IEventHandler
{
    void HandleAutomationEvent(IElement sender, int happened);
}

[ComImport, Guid("c270f6b5-5c69-4290-9745-7a7f97169468"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
public interface IFocusHandler
{
    void HandleFocusChangedEvent(IElement sender);
}
'@

$handle = [IntPtr]::Zero
for ($waited = 0; $handle -eq [IntPtr]::Zero -and $waited -lt $Patience * 4; $waited++) {
    $handle = (Get-Process -Id $Id).MainWindowHandle
    if ($handle -eq [IntPtr]::Zero) { Start-Sleep -Milliseconds 250 }
}
if ($handle -eq [IntPtr]::Zero) { "no window of process $Id"; exit 1 }
$listener = New-Object Listener($handle, (Get-Process -Id $Id).StartTime)

function Save-Picture([string]$Path) {
    $area = New-Object Listener+Edges
    [void][Listener]::GetClientRect($handle, [ref]$area)
    $picture = New-Object System.Drawing.Bitmap($area.Right, $area.Bottom)
    $canvas = [System.Drawing.Graphics]::FromImage($picture)
    $context = $canvas.GetHdc()
    [void][Listener]::PrintWindow($handle, $context, 3)
    $canvas.ReleaseHdc($context)
    $canvas.Dispose()
    $picture.Save($Path, [System.Drawing.Imaging.ImageFormat]::Png)
    $picture.Dispose()
}

foreach ($step in $Steps.Split(';')) {
    $part = $step.Split('|')
    "> $step, at $($listener.Since())"
    switch ($part[0]) {
        'tree' { $listener.Tree() | ForEach-Object { "  $_" } }
        'live' { $listener.Tree() | Where-Object { $_ -match ' live=' } | ForEach-Object { "  $_" } }
        'front' { "  " + $listener.Front() }
        'sleep' { Start-Sleep -Milliseconds ([int]$part[1]) }
        'heard' {
            $line = $null
            if ($listener.Heard.IsEmpty) { "  heard nothing" }
            while ($listener.Heard.TryDequeue([ref]$line)) { "  heard $line" }
        }
        'shot' { Save-Picture $part[1]; "  saved $($part[1])" }
        default { "  unknown step" }
    }
}
$listener.Stop()
