# Installs, runs and uninstalls Silene as an account without any right on this
# computer.
param([Parameter(Mandatory)] [string] $Package)
$ErrorActionPreference = 'Stop'
$name = 'silene-visitor'
$password = 'V!' + [Guid]::NewGuid().ToString('N').Substring(0, 20)
$secret = ConvertTo-SecureString $password -AsPlainText -Force
New-LocalUser $name -Password $secret | Out-Null
Add-LocalGroupMember -SID 'S-1-5-32-545' -Member $name
$credential = [pscredential]::new($name, $secret)
$shared = 'C:\silene-visitor-test'
New-Item -ItemType Directory $shared -Force | Out-Null
icacls $shared /grant "${name}:(OI)(CI)M" | Out-Null
Copy-Item $Package "$shared\silene.exe"

# In place of a browser: another account may read its command line.
'@>"%~dp0link.txt" echo %~1' | Set-Content "$shared\browser.cmd"

@'
$ErrorActionPreference = 'Stop'
trap { "failed: $_"; exit 1 }
function Check($condition, $text) { if (-not $condition) { throw $text }; "ok: $text" }
# This process inherits the environment of the account that started it.
$env:USERNAME = [Environment]::UserName
$env:USERPROFILE = [Environment]::GetFolderPath('UserProfile', 'DoNotVerify')
$env:LOCALAPPDATA = "$env:USERPROFILE\AppData\Local"
$env:APPDATA = "$env:USERPROFILE\AppData\Roaming"
$env:TEMP = $env:TMP = "$env:LOCALAPPDATA\Temp"
$principal = [Security.Principal.WindowsPrincipal]::new([Security.Principal.WindowsIdentity]::GetCurrent())
Check (-not $principal.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) "$env:USERNAME is not an administrator"
New-Item -ItemType Directory $env:TEMP -Force | Out-Null
$setup = Start-Process C:\silene-visitor-test\silene.exe '/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART', '/LOG=C:\silene-visitor-test\setup.log' -Wait -PassThru
Get-Content C:\silene-visitor-test\setup.log | Select-String 'Dest filename|Exit|error'
Check (-not $setup.ExitCode) "the installer ends well ($($setup.ExitCode))"
$silene = "$env:LOCALAPPDATA\Programs\Silene\silene.exe"
Check (Test-Path $silene) "installed in $silene"
$env:SILENE_BROWSER = 'C:\silene-visitor-test\browser.cmd'
Start-Process "$env:LOCALAPPDATA\Programs\Silene\silene-desktop.exe" '--background'
foreach ($try in 1..30) { & $silene status; if (-not $LASTEXITCODE) { break }; Start-Sleep 1 }
Check (-not $LASTEXITCODE) 'Silene answers'
& $silene doctor
Check (-not $LASTEXITCODE) 'Silene finds nothing wrong'
& $silene open
$tried = 'C:\silene-visitor-test\tried.txt'
foreach ($try in 1..25) { if (Test-Path $tried) { break }; Start-Sleep 1 }
$status = Get-Content $tried
Check ($status -eq '403') "the link is no use to another account ($status)"
$status = curl.exe -s -o NUL -w '%{http_code}' (Get-Content C:\silene-visitor-test\link.txt).Trim()
Check ($status -eq '303') "it opens the page for the account of Silene ($status)"
Start-Process "$env:LOCALAPPDATA\Programs\Silene\unins000.exe" '/VERYSILENT', '/SUPPRESSMSGBOXES', '/ERASEDATA' -Wait
foreach ($try in 1..30) { if (-not (Test-Path $silene)) { break }; Start-Sleep 1 }
Check (-not (Test-Path $silene)) 'uninstalled while it was running'
Check (-not (Test-Path "$env:LOCALAPPDATA\Silene")) 'the data are gone'
'done'
'@ | Set-Content "$shared\visit.ps1"

$visit = Start-Process powershell.exe -Credential $credential -LoadUserProfile -WorkingDirectory $shared -PassThru `
    -ArgumentList '-NoProfile', '-ExecutionPolicy', 'Bypass', '-Command', "& $shared\visit.ps1 *> $shared\said.txt"
while (-not $visit.HasExited -and -not (Get-Content "$shared\link.txt" -ErrorAction Ignore)) { Start-Sleep -Milliseconds 200 }
if (Test-Path "$shared\link.txt") {
    $status = curl.exe -s -o NUL -w '%{http_code}' (Get-Content "$shared\link.txt").Trim()
    # Whole at once: the visitor waits for it.
    Set-Content "$shared\trying.txt" $status
    Rename-Item "$shared\trying.txt" 'tried.txt'
}
$visit.WaitForExit()
Get-Content "$shared\said.txt"
if ((Get-Content "$shared\said.txt") -notcontains 'done') { throw "the visit failed: $($visit.ExitCode)" }
