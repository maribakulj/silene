# Installs and uninstalls Silene with the buttons a person sees, answering
# that the data must go.
param([Parameter(Mandatory)] [string] $Package, [Parameter(Mandatory)] [string] $Shots)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes, System.Windows.Forms, System.Drawing
Add-Type -Namespace Silene -Name Mouse -MemberDefinition @'
[DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
[DllImport("user32.dll")] public static extern void mouse_event(uint what, uint x, uint y, uint data, UIntPtr extra);
'@
New-Item -ItemType Directory $Shots -Force | Out-Null
$program = "$env:LOCALAPPDATA\Programs\Silene"

function Save-Screen($name) {
    $bounds = [Windows.Forms.SystemInformation]::VirtualScreen
    $image = New-Object Drawing.Bitmap $bounds.Width, $bounds.Height
    [Drawing.Graphics]::FromImage($image).CopyFromScreen($bounds.Location, [Drawing.Point]::Empty, $bounds.Size)
    $image.Save("$((Resolve-Path $Shots).Path)\$name.png")
}
function Wait-Until($text, [scriptblock] $condition) {
    foreach ($try in 1..60) { if (& $condition) { "ok: $text"; return }; Start-Sleep 1 }
    Save-Screen 'clicks-failed'
    throw "after 60 s, not true: $text"
}
# The first button of that name in the window of that name.
function Find-Button($window, $button) {
    $element = [Windows.Automation.AutomationElement]
    $scope = [Windows.Automation.TreeScope]
    $any = [Windows.Automation.Condition]::TrueCondition
    foreach ($candidate in $element::RootElement.FindAll($scope::Children, $any)) {
        if ($candidate.Current.Name -notmatch $window) { continue }
        foreach ($inside in $candidate.FindAll($scope::Descendants, $any)) {
            # A window that closes meanwhile has buttons without a name.
            if ("$($inside.Current.Name)".Replace('&', '') -eq $button -and $inside.Current.IsEnabled -and
                -not $inside.Current.BoundingRectangle.IsEmpty) { return $inside }
        }
    }
}
function Click($window, $button) {
    Wait-Until "the button $button is there" { $script:found = Find-Button $window $button; $script:found }
    Save-Screen "clicks-$button"
    $place = $found.Current.BoundingRectangle
    [Silene.Mouse]::SetCursorPos($place.X + $place.Width / 2, $place.Y + $place.Height / 2) | Out-Null
    [Silene.Mouse]::mouse_event(2, 0, 0, 0, [UIntPtr]::Zero)
    [Silene.Mouse]::mouse_event(4, 0, 0, 0, [UIntPtr]::Zero)
    Start-Sleep 1
}

Start-Process (Resolve-Path $Package).Path
Click 'Silene' 'Install'
Click 'Silene' 'Finish'
Wait-Until 'Silene has opened by itself' { & "$program\silene.exe" status | Out-Null; -not $LASTEXITCODE }
Wait-Until 'the browser has opened the page' {
    Select-String -Quiet 'session opened' "$env:LOCALAPPDATA\Silene\logs\*.log"
}
Start-Process "$program\unins000.exe"
Click 'Silene' 'Yes'
Click 'Silene' 'Yes'
Click 'Silene' 'OK'
Wait-Until 'the program is gone' { -not (Test-Path $program) }
Wait-Until 'the data are gone' { -not (Test-Path "$env:LOCALAPPDATA\Silene") }
