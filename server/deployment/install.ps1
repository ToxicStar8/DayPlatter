# Windows PowerShell 5.1. Run as administrator in a new, private deployment directory.
param([Parameter(Mandatory=$true)][ipaddress]$PublicIp)
$ErrorActionPreference = 'Stop'
$root = $PSScriptRoot
$exe = Join-Path $root 'dayplatter-server.exe'
$data = Join-Path $root 'data'
if (Get-Service -Name DayPlatter -ErrorAction SilentlyContinue) { throw 'DayPlatter already installed' }
if (Test-Path $data) { throw 'Data directory exists. Do not reinstall over existing data.' }
if ((Get-Content -Raw (Join-Path $root 'access.sha256')).Trim() -notmatch '^[a-fA-F0-9]{64}$') {
    throw 'Missing or invalid access verifier'
}
if (Get-NetTCPConnection -LocalPort 17846 -State Listen -ErrorAction SilentlyContinue) {
    throw 'Port 17846 is busy'
}

function Invoke-Checked([string]$Program, [string[]]$Arguments) {
    & $Program @Arguments
    if ($LASTEXITCODE -ne 0) { throw "$Program failed with $LASTEXITCODE" }
}

# No private key or token is shipped with the executable.
Invoke-Checked $exe @('--init-tls', $PublicIp.ToString())
New-Item -ItemType Directory -Path $data | Out-Null
New-Service -Name DayPlatter -DisplayName 'DayPlatter' -StartupType Manual -BinaryPathName ('"' + $exe + '" --service --public') | Out-Null
Invoke-Checked 'sc.exe' @('config','DayPlatter','obj=','NT SERVICE\DayPlatter')
Invoke-Checked 'icacls.exe' @($root,'/grant:r','NT SERVICE\DayPlatter:(OI)(CI)(RX)')
Invoke-Checked 'icacls.exe' @($data,'/grant:r','NT SERVICE\DayPlatter:(OI)(CI)(M)')
Start-Service -Name DayPlatter
Set-Service -Name DayPlatter -StartupType Automatic
Get-CimInstance Win32_Service -Filter "Name='DayPlatter'" | Select-Object Name,State,StartMode,StartName
Get-NetTCPConnection -LocalPort 17846 -State Listen | Select-Object LocalAddress,LocalPort,OwningProcess | Format-List
