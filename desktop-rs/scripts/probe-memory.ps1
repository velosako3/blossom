# SPDX-License-Identifier: AGPL-3.0-or-later
# Finds out what the app's memory on Windows is made of, while idle and while playing, and what the start spends its
# time on. For GitHub's computers: it changes debugging flags of blossom.exe in the registry.
param([string]$Bin = 'target\fast', [string[]]$Variants = @('plain', 'old-heap'))
$ErrorActionPreference = 'Stop'
$here = (Get-Location).Path
$flags = 'HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion\Image File Execution Options\blossom.exe'
New-Item -ItemType Directory -Force probe | Out-Null
& "$Bin\m0-fixtures.exe" probe\covers | Out-Null
$server = Start-Process "$Bin\m0-server.exe" 'probe\covers', 'crates\m0\data\loop.webm', '8795' -PassThru -WindowStyle Hidden
$steps = 'size 1920 1080', 'wait 16', 'memory idle', 'press Library', 'wait 1', 'press A thousand covers', 'wait 2', 'press Song 1', 'wait 1', 'press Home',
    'wait 12', 'memory playing', 'press Now playing', 'wait 12', 'memory full player', 'press Close player', 'wait 5', 'memory back home', 'quit'
Set-Content -Encoding ascii probe\steps $steps
$env:BLOSSOM_SCRIPT = "$here\probe\steps"
$env:BLOSSOM_TEST_STREAM = 'http://127.0.0.1:8795/audio'
$env:BLOSSOM_SILENT = '1'
$env:BLOSSOM_BLOCKS = '1'
$env:BLOSSOM_LOG = '1'
foreach ($variant in $Variants) {
    Write-Host "=== $variant"
    New-Item -Force $flags | Out-Null
    if ($variant -eq 'old-heap') { New-ItemProperty $flags FrontEndHeapDebugOptions -PropertyType DWord -Value 4 | Out-Null }
    $env:BLOSSOM_DATA_DIR = "$here\probe\data-$variant"
    & "$Bin\m0-library.exe" $env:BLOSSOM_DATA_DIR 8795 | Out-Null
    # Once for the shaders, which a real user has already.
    'wait 15', 'quit' | Set-Content -Encoding ascii probe\first
    $env:BLOSSOM_SCRIPT = "$here\probe\first"
    Start-Process "$Bin\blossom.exe" -Wait -RedirectStandardError "probe\$variant-first.err" -RedirectStandardOutput "probe\$variant-first.log"
    Get-Content "probe\$variant-first.err"
    $env:BLOSSOM_SCRIPT = "$here\probe\steps"
    $app = Start-Process "$Bin\blossom.exe" -PassThru -RedirectStandardError "probe\$variant.err" -RedirectStandardOutput "probe\$variant.log"
    if (-not $app.WaitForExit(150000)) { Stop-Process $app; Write-Host 'did not end' }
    Get-Content "probe\$variant.err"
    Get-Content "probe\$variant.log" -Tail 1
    Write-Host "--- when"
    Get-Content "$env:BLOSSOM_DATA_DIR\blossom.log" | Select-String "^ +\d+\.\d+ " | ForEach-Object { $_.Line.Substring(0, [Math]::Min(110, $_.Line.Length)) }
    Remove-Item -Recurse $flags
}
Stop-Process $server
