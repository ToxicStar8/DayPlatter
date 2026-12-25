# Run from a private staging directory inside the existing DayPlatter directory.
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$binary = Join-Path $root 'dayplatter-server.exe'
$backup = Join-Path $root 'backup-0.1'
$identity = Join-Path $root 'data\identity.sqlite3'
$ledger = Join-Path $root 'data\snapshot.sqlite3'
$source = Join-Path $PSScriptRoot 'dayplatter-server.exe'
$account = Join-Path $PSScriptRoot 'identity.sqlite3'
$service = Get-CimInstance Win32_Service -Filter "Name='DayPlatter'"
if ($service.PathName -ne ('"' + $binary + '" --service --public') -or $service.State -ne 'Running') {
    throw 'Check the existing DayPlatter service path and status.'
}
if ((Test-Path $backup) -or (Test-Path $identity)) { throw 'Backup or identity exists. Update cancelled.' }
foreach ($item in @($source,$account,$binary,$ledger)) {
    if (!(Test-Path -LiteralPath $item -PathType Leaf)) { throw 'Required file missing' }
}
New-Item -ItemType Directory -Path $backup | Out-Null
Stop-Service -Name DayPlatter
try {
    Copy-Item -LiteralPath $binary -Destination $backup
    Copy-Item -LiteralPath $ledger -Destination $backup
    $original = (Get-FileHash -LiteralPath $ledger -ErrorAction Stop).Hash
    $saved = (Get-FileHash -LiteralPath (Join-Path $backup 'snapshot.sqlite3') -ErrorAction Stop).Hash
    if (!$original -or $original -ne $saved) { throw 'Ledger backup verification failed' }
    Write-Output 'Ledger backup verified'
    Copy-Item -LiteralPath $account -Destination $identity
    Copy-Item -LiteralPath $source -Destination $binary -Force
    Start-Service DayPlatter
    $active = Get-CimInstance Win32_Service -Filter "Name='DayPlatter'"
    if ($active.State -ne 'Running') { throw 'Service did not start' }
    Write-Output ('DayPlatter 0.2 running, mode=' + $active.StartMode)
} catch {
    $failure = $_
    Stop-Service DayPlatter -ErrorAction SilentlyContinue
    $previous = Join-Path $backup 'dayplatter-server.exe'
    if (Test-Path $previous) { Copy-Item -LiteralPath $previous -Destination $binary -Force }
    Start-Service DayPlatter
    throw $failure
}
