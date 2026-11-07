# Code-signing hook for `bundle.windows.signCommand`. Tauri passes the file as the first argument.
# Signs with signtool (SHA-256, RFC 3161 timestamp) when OLUZA_SIGN_THUMBPRINT is set;
# otherwise prints "unsigned build" and succeeds.
param([Parameter(Mandatory = $true)][string]$File)

$ErrorActionPreference = 'Stop'

if (-not $env:OLUZA_SIGN_THUMBPRINT) {
    Write-Host 'unsigned build'
    exit 0
}

$timestamp = if ($env:OLUZA_SIGN_TIMESTAMP_URL) { $env:OLUZA_SIGN_TIMESTAMP_URL } else { 'http://timestamp.digicert.com' }
$signtool = Get-Command signtool.exe -ErrorAction SilentlyContinue
if (-not $signtool) {
    $found = Get-ChildItem "${env:ProgramFiles(x86)}\Windows Kits\10\bin\*\x64\signtool.exe" -ErrorAction SilentlyContinue |
        Sort-Object FullName -Descending | Select-Object -First 1
    if (-not $found) { Write-Error 'signtool.exe not found (install the Windows SDK).'; exit 1 }
    $signtool = $found.FullName
} else { $signtool = $signtool.Source }

& $signtool sign /sha1 $env:OLUZA_SIGN_THUMBPRINT /fd SHA256 /tr $timestamp /td SHA256 $File
exit $LASTEXITCODE
