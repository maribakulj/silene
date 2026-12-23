# Makes the MSIX package of a version. The Store signs it itself; to try it on
# a computer, sign it with a certificate that computer trusts.
param(
    [Parameter(Mandatory)] [string] $Binaries,
    [Parameter(Mandatory)] [string] $Out,
    [Parameter(Mandatory)] [string] $Version,
    [string] $Name = 'Silene.Development',
    [string] $Publisher = 'CN=Silene Development',
    [string] $PublisherName = 'Silene'
)
$ErrorActionPreference = 'Stop'
$here = $PSScriptRoot
$work = Join-Path ([IO.Path]::GetTempPath()) ([Guid]::NewGuid())
New-Item -ItemType Directory $work, $Out -Force | Out-Null
Copy-Item "$Binaries\silene.exe", "$Binaries\silene-desktop.exe", "$here\..\icons\msix-*.png" $work
Copy-Item "$here\..\..\LICENSE", "$here\..\..\NOTICE" $work
$manifest = Get-Content "$here\AppxManifest.xml" -Raw -Encoding utf8
foreach ($pair in @(('@NAME@', $Name), ('@PUBLISHER@', $Publisher), ('@PUBLISHER_NAME@', $PublisherName), ('@VERSION@', $Version))) {
    $manifest = $manifest.Replace($pair[0], [Security.SecurityElement]::Escape($pair[1]))
}
[IO.File]::WriteAllText("$work\AppxManifest.xml", $manifest)
$makeappx = Get-ChildItem "${env:ProgramFiles(x86)}\Windows Kits\10\bin\10.*\x64\makeappx.exe" |
    Sort-Object { [version] $_.Directory.Parent.Name } | Select-Object -Last 1
& $makeappx.FullName pack /o /d $work /p "$Out\silene-$Version-windows-x64.msix"
if ($LASTEXITCODE) { throw "makeappx: $LASTEXITCODE" }
Remove-Item $work -Recurse
