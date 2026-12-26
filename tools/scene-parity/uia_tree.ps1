# Prints the accessibility tree of one process's window as JSON, with the
# screen rectangle of every node. scene_shot starts it once for a run.
#
#   powershell -NoProfile -File uia_tree.ps1 -ProcessId 1234 [-Anchor NAME] [-TimeoutMs 20000]
#
# The first line it prints says that it has started. Then it answers each line it is sent with
# the tree of that moment on one line, until its input or that process ends.
#
# It only reads. It does not move the pointer, press keys or focus a window.
param(
    [Parameter(Mandatory = $true)][int]$ProcessId,
    # The tree counts as ready when a node with this name is in it.
    [string]$Anchor = "",
    [int]$TimeoutMs = 20000
)

$ErrorActionPreference = "Stop"

# A program that is killed cannot stop this script, which holds its output files open too. The
# end of the input is seen only between two readings, so a thread of its own waits for the program.
$guard = [PowerShell]::Create().AddScript({
    param($id)
    try { [System.Diagnostics.Process]::GetProcessById($id).WaitForExit() } catch { }
    [System.Diagnostics.Process]::GetCurrentProcess().Kill()
}).AddArgument($ProcessId)
[void]$guard.BeginInvoke()

Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes

# Without this a scaled display reports rectangles divided by its scale, rounded.
Add-Type -Namespace SceneParity -Name Dpi -MemberDefinition @'
[DllImport("user32.dll")]
public static extern System.IntPtr SetThreadDpiAwarenessContext(System.IntPtr context);
'@

# A search below the root element asks each window of the desktop from the top down, so any other
# program that hangs would hold it up, for 15 seconds and more. This asks no window.
Add-Type -Namespace SceneParity -Name Windows -MemberDefinition @'
delegate bool Each(System.IntPtr window, System.IntPtr unused);
[DllImport("user32.dll")]
static extern bool EnumWindows(Each each, System.IntPtr unused);
[DllImport("user32.dll")]
static extern bool IsWindowVisible(System.IntPtr window);
[DllImport("user32.dll")]
static extern uint GetWindowThreadProcessId(System.IntPtr window, out int process);

public static System.IntPtr Of(int process) {
    System.IntPtr found = System.IntPtr.Zero;
    EnumWindows((window, unused) => {
        int owner;
        GetWindowThreadProcessId(window, out owner);
        if (owner != process || !IsWindowVisible(window)) return true;
        found = window;
        return false;
    }, System.IntPtr.Zero);
    return found;
}
'@
[void][SceneParity.Dpi]::SetThreadDpiAwarenessContext([IntPtr](-4))

$automation = [System.Windows.Automation.AutomationElement]
$walker = [System.Windows.Automation.TreeWalker]::RawViewWalker

function Find-Window {
    $window = [SceneParity.Windows]::Of($ProcessId)
    if ($window -eq [IntPtr]::Zero) { return $null }
    # A window that has closed since, or that answers too late, is looked for again.
    try { $automation::FromHandle($window) } catch { $null }
}

function Read-Node($element, [int]$depth) {
    $now = $element.Current
    $rect = $now.BoundingRectangle
    $node = [ordered]@{
        depth     = $depth
        type      = $now.ControlType.ProgrammaticName -replace '^ControlType\.', ''
        name      = $now.Name
        x         = $null
        y         = $null
        w         = $null
        h         = $null
        enabled   = $now.IsEnabled
        offscreen = $now.IsOffscreen
        focused   = $now.HasKeyboardFocus
        value     = $null
        # AccessKit reports the placeholder of a field here.
        placeholder = $now.HelpText
        toggle    = $null
        selected  = $null
    }
    if (-not $rect.IsEmpty) {
        $node.x = $rect.X; $node.y = $rect.Y; $node.w = $rect.Width; $node.h = $rect.Height
    }
    $pattern = $null
    if ($element.TryGetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern, [ref]$pattern)) {
        $node.value = $pattern.Current.Value
    }
    if ($element.TryGetCurrentPattern([System.Windows.Automation.TogglePattern]::Pattern, [ref]$pattern)) {
        $node.toggle = $pattern.Current.ToggleState.ToString()
    }
    if ($element.TryGetCurrentPattern([System.Windows.Automation.SelectionItemPattern]::Pattern, [ref]$pattern)) {
        $node.selected = $pattern.Current.IsSelected
    }
    # PowerShell gives null for a member of an element that is gone, and no error.
    if ($null -eq $element.Current.ControlType) { throw "the element is gone" }
    $node
}

# A node can leave the tree between being listed and being read. It is counted, not hidden.
$script:unreadable = 0

function Read-Tree($root) {
    $nodes = New-Object System.Collections.Generic.List[object]
    $stack = New-Object System.Collections.Generic.Stack[object]
    $stack.Push(@($root, 0))
    $script:unreadable = 0
    while ($stack.Count -gt 0) {
        $element, $depth = $stack.Pop()
        try {
            $nodes.Add((Read-Node $element $depth))
        } catch {
            $script:unreadable++
            continue
        }
        $children = New-Object System.Collections.Generic.List[object]
        try {
            $child = $walker.GetFirstChild($element)
            while ($null -ne $child) {
                $children.Add($child)
                $child = $walker.GetNextSibling($child)
            }
        } catch {
            $script:unreadable++
        }
        for ($i = $children.Count - 1; $i -ge 0; $i--) { $stack.Push(@($children[$i], ($depth + 1))) }
    }
    $nodes
}

function Read-Window {
    $deadline = [DateTime]::UtcNow.AddMilliseconds($TimeoutMs)
    $nodes = @()
    $ready = $false
    do {
        $window = Find-Window
        if ($null -ne $window) {
            $nodes = @(Read-Tree $window)
            $ready = ($Anchor -eq "") -or (@($nodes | Where-Object { $_.name -eq $Anchor }).Count -gt 0)
        }
        if (-not $ready) { Start-Sleep -Milliseconds 150 }
    } while (-not $ready -and [DateTime]::UtcNow -lt $deadline)
    [ordered]@{ ready = $ready; unreadable = $script:unreadable; nodes = $nodes }
}

# Written as bytes, because text sent to a pipe takes the code page of the console, and that
# turns letters it does not have into others.
$stdout = [Console]::OpenStandardOutput()

function Write-Line($value) {
    $json = ConvertTo-Json -InputObject $value -Depth 4 -Compress
    $bytes = [System.Text.Encoding]::UTF8.GetBytes($json + "`n")
    $stdout.Write($bytes, 0, $bytes.Length)
    $stdout.Flush()
}

Write-Line @{ started = $true }
while ($null -ne [Console]::In.ReadLine()) { Write-Line (Read-Window) }
