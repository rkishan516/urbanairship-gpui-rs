# Prints the accessibility tree of one process's window as JSON, with the
# screen rectangle of every node. scene_shot calls it for each shot.
#
#   pwsh -NoProfile -File uia_tree.ps1 -ProcessId 1234 [-Anchor NAME] [-TimeoutMs 5000]
#
# It only reads. It does not move the pointer, press keys or focus a window.
param(
    [Parameter(Mandatory = $true)][int]$ProcessId,
    # The tree counts as ready when a node with this name is in it.
    [string]$Anchor = "",
    [int]$TimeoutMs = 5000
)

$ErrorActionPreference = "Stop"
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes

# Without this a scaled display reports rectangles divided by its scale, rounded.
Add-Type -Namespace SceneParity -Name Dpi -MemberDefinition @'
[DllImport("user32.dll")]
public static extern System.IntPtr SetThreadDpiAwarenessContext(System.IntPtr context);
'@
[void][SceneParity.Dpi]::SetThreadDpiAwarenessContext([IntPtr](-4))

$automation = [System.Windows.Automation.AutomationElement]
$walker = [System.Windows.Automation.TreeWalker]::RawViewWalker

function Find-Window {
    $ofProcess = New-Object System.Windows.Automation.PropertyCondition(
        $automation::ProcessIdProperty, $ProcessId)
    $automation::RootElement.FindFirst(
        [System.Windows.Automation.TreeScope]::Children, $ofProcess)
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
        } catch [System.Windows.Automation.ElementNotAvailableException] {
            $script:unreadable++
            continue
        }
        $children = New-Object System.Collections.Generic.List[object]
        $child = $walker.GetFirstChild($element)
        while ($null -ne $child) {
            $children.Add($child)
            $child = $walker.GetNextSibling($child)
        }
        for ($i = $children.Count - 1; $i -ge 0; $i--) { $stack.Push(@($children[$i], ($depth + 1))) }
    }
    $nodes
}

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

$json = [ordered]@{ ready = $ready; unreadable = $script:unreadable; nodes = $nodes } |
    ConvertTo-Json -Depth 4 -Compress
# Written as bytes, because text sent to a pipe takes the code page of the console, and that
# turns letters it does not have into others.
$bytes = [System.Text.Encoding]::UTF8.GetBytes($json)
$stdout = [Console]::OpenStandardOutput()
$stdout.Write($bytes, 0, $bytes.Length)
$stdout.Flush()
if (-not $ready) { exit 2 }
