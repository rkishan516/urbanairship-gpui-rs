"""Runs the functions of uia_tree.ps1 on stand-ins for the elements of UI Automation.

    python -m unittest discover -s tools/scene-parity -p "test_uia_tree.py"
"""

import json
import shutil
import subprocess
import sys
import unittest
from pathlib import Path

SCRIPT = Path(__file__).resolve().parent / "uia_tree.ps1"

# An element has a name and children. When `leaves` is set it is gone after that many readings of
# `Current`, and PowerShell gives null for each member of an element that is gone.
STAND_INS = """
param([string]$Script)
$ErrorActionPreference = "Stop"
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
$parsed = [System.Management.Automation.Language.Parser]::ParseFile($Script, [ref]$null, [ref]$null)
$parsed.FindAll({ $args[0] -is [System.Management.Automation.Language.FunctionDefinitionAst] }, $true) |
    ForEach-Object { Invoke-Expression $_.Extent.Text }

function New-Element($name, $children = @(), [int]$leaves = -1, $broken = $false) {
    $made = [pscustomobject]@{ Label = $name; Children = $children; Leaves = $leaves; Broken = $broken }
    $made | Add-Member ScriptProperty Current {
        if ($this.Leaves -eq 0) { return [pscustomobject]@{ BoundingRectangle = $null } }
        if ($this.Leaves -gt 0) { $this.Leaves-- }
        [pscustomobject]@{
            ControlType = [System.Windows.Automation.ControlType]::Text; Name = $this.Label
            BoundingRectangle = [pscustomobject]@{ IsEmpty = $false; X = 1; Y = 2; Width = 3; Height = 4 }
            IsEnabled = $true; IsOffscreen = $false; HasKeyboardFocus = $false; HelpText = ""
        }
    }
    $made | Add-Member ScriptMethod TryGetCurrentPattern { $false }
    $made
}
$walker = [pscustomobject]@{ Siblings = @{} }
$walker | Add-Member ScriptMethod GetFirstChild {
    param($of)
    if ($of.Broken) { throw [System.Windows.Automation.ElementNotAvailableException]::new() }
    for ($i = 0; $i -lt $of.Children.Count; $i++) {
        $this.Siblings[$of.Children[$i].Label] = if ($i + 1 -lt $of.Children.Count) { $of.Children[$i + 1] }
    }
    if ($of.Children.Count) { $of.Children[0] }
}
$walker | Add-Member ScriptMethod GetNextSibling { param($of) $this.Siblings[$of.Label] }

$said = [ordered]@{}
foreach ($case in @(
    @("whole", (New-Element "b" @((New-Element "c")))),
    @("gone", (New-Element "b" @((New-Element "c")) 0)),
    @("leaves", (New-Element "b" @((New-Element "c")) 1)),
    @("broken", (New-Element "b" @((New-Element "c")) -1 $true))
)) {
    $script:unreadable = 0
    $nodes = @(Read-Tree (New-Element "a" @($case[1], (New-Element "d"))))
    $said[$case[0]] = @{ nodes = @($nodes | ForEach-Object { "$($_.depth) $($_.type) $($_.name)" }); unreadable = $script:unreadable }
}
ConvertTo-Json $said -Depth 4 -Compress
"""


@unittest.skipUnless(sys.platform == "win32", "UI Automation is a part of Windows")
class Elements(unittest.TestCase):
    def test_an_element_that_vanishes_is_counted_and_costs_no_other_one(self):
        shell = shutil.which("powershell") or "pwsh"
        done = subprocess.run(
            [shell, "-NoProfile", "-NonInteractive", "-Command",
             f"& {{ {STAND_INS} }} '{SCRIPT}'"],
            capture_output=True, text=True, encoding="utf-8", timeout=120,
        )

        self.assertEqual(done.returncode, 0, done.stderr)
        said = json.loads(done.stdout)
        whole = ["0 Text a", "1 Text b", "2 Text c", "1 Text d"]
        self.assertEqual(said["whole"], {"nodes": whole, "unreadable": 0})
        for name in ("gone", "leaves"):
            with self.subTest(name=name):
                self.assertEqual(said[name], {"nodes": ["0 Text a", "1 Text d"], "unreadable": 1})
        self.assertEqual(said["broken"],
                         {"nodes": ["0 Text a", "1 Text b", "1 Text d"], "unreadable": 1})


if __name__ == "__main__":
    unittest.main()
