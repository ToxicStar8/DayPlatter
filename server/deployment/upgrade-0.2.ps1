# Run inside a fresh staging folder under the service directory.
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$binary = Join-Path $root 'dayplatter-server.exe'
$backup = Join-Path $root 'backup-0.2'
$web = Join-Path $root 'web'
$service = Get-CimInstance Win32_Service -Filter "Name='DayPlatter'"
if ($service.State -ne 'Running' -or $service.PathName -ne ('"' + $binary + '" --service --public')) {
    throw 'Unexpected DayPlatter service state or path'
}
if ((Test-Path $backup) -or (Test-Path $web)) { throw 'Backup or web folder already exists' }
foreach ($required in @('web\index.html','dayplatter-server.exe')) {
    if (!(Test-Path -LiteralPath (Join-Path $PSScriptRoot $required) -PathType Leaf)) {throw 'Incomplete release'}
}
if (!(Test-Path -LiteralPath (Join-Path $root 'data\identity.sqlite3'))) {throw 'No owner database'}
New-Item -ItemType Directory -Path $backup | Out-Null
Copy-Item -LiteralPath $binary -Destination $backup
$previous = Join-Path $backup 'dayplatter-server.exe'
if ((Get-FileHash -LiteralPath $previous).Hash -ne (Get-FileHash -LiteralPath $binary).Hash) {
    throw 'Backup verification failed'
}
Copy-Item -LiteralPath (Join-Path $PSScriptRoot 'web') -Destination $web -Recurse
Stop-Service -Name DayPlatter
try {
    Copy-Item -LiteralPath (Join-Path $PSScriptRoot 'dayplatter-server.exe') -Destination $binary -Force
    Start-Service -Name DayPlatter
    $active = Get-CimInstance Win32_Service -Filter "Name='DayPlatter'"
    if ($active.State -ne 'Running') {throw 'Startup failed'}
    Write-Output ('DayPlatter 0.3 running, mode=' + $active.StartMode)
} catch {
    $failure = $_
    Stop-Service -Name DayPlatter -ErrorAction SilentlyContinue
    Copy-Item -LiteralPath $previous -Destination $binary -Force
    Start-Service -Name DayPlatter
    throw $failure
}
