# Signs the packages with a certificate made here, that this computer trusts.
# The Store does this for everyone; without it Windows refuses the package.
param([Parameter(Mandatory)] [string] $Folder)
$ErrorActionPreference = 'Stop'
$certificate = New-SelfSignedCertificate -Type Custom -Subject 'CN=Silene Development' `
    -KeyUsage DigitalSignature -CertStoreLocation 'Cert:\CurrentUser\My' `
    -TextExtension @('2.5.29.37={text}1.3.6.1.5.5.7.3.3', '2.5.29.19={text}')
$file = Join-Path $env:RUNNER_TEMP 'silene.cer'
Export-Certificate -Cert $certificate -FilePath $file | Out-Null
Import-Certificate -FilePath $file -CertStoreLocation 'Cert:\LocalMachine\TrustedPeople' | Out-Null
$signtool = Get-ChildItem "${env:ProgramFiles(x86)}\Windows Kits\10\bin\10.*\x64\signtool.exe" |
    Sort-Object { [version] $_.Directory.Parent.Name } | Select-Object -Last 1
Get-ChildItem $Folder -Filter *.msix | ForEach-Object {
    & $signtool.FullName sign /fd SHA256 /sha1 $certificate.Thumbprint $_.FullName
    if ($LASTEXITCODE) { throw "signtool: $LASTEXITCODE" }
}
