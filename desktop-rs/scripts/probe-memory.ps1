# SPDX-License-Identifier: AGPL-3.0-or-later
# How the app's memory on Windows goes over a few minutes: idle, playing, song after song, the full player, paused.
# "kept" leaves out the sweep for memory that isn't used. For GitHub's computers.
param([string]$Bin = 'target\fast', [string]$Variant = 'swept')
$ErrorActionPreference = 'Stop'
$here = (Get-Location).Path
New-Item -ItemType Directory -Force probe | Out-Null
& "$Bin\m0-fixtures.exe" probe\covers | Out-Null
$server = Start-Process "$Bin\m0-server.exe" 'probe\covers', 'crates\m0\data\loop.webm', '8795' -PassThru -WindowStyle Hidden
@'
wait 14
memory idle 0
wait 20
memory idle 20
wait 20
memory idle 40
press Library
wait 1
press A thousand covers
wait 2
press Song 1
wait 1
press Home
wait 8
memory playing 0
wait 20
memory playing 20
wait 20
memory playing 40
wait 20
memory playing 60
press Next
wait 1
press Next
wait 1
press Next
wait 1
press Next
wait 1
press Next
wait 1
press Next
wait 1
press Next
wait 1
press Next
wait 1
wait 7
memory skipped 8
press Next
wait 1
press Next
wait 1
press Next
wait 1
press Next
wait 1
press Next
wait 1
press Next
wait 1
press Next
wait 1
press Next
wait 1
wait 7
memory skipped 16
press Next
wait 1
press Next
wait 1
press Next
wait 1
press Next
wait 1
press Next
wait 1
press Next
wait 1
press Next
wait 1
press Next
wait 1
wait 7
memory skipped 24
press Now playing
wait 12
memory full player
press Close player
wait 8
memory back home
press Pause
wait 10
memory paused
wait 25
memory paused 25
quit
'@ | Set-Content -Encoding ascii probe\steps
'wait 15', 'quit' | Set-Content -Encoding ascii probe\first
$env:BLOSSOM_TEST_STREAM = 'http://127.0.0.1:8795/audio'
$env:BLOSSOM_SILENT = '1'
$env:BLOSSOM_BLOCKS = '1'
$env:BLOSSOM_LOG = '1'
if ($Variant -eq 'kept') { $env:BLOSSOM_KEEP = '1' }
$env:BLOSSOM_DATA_DIR = "$here\probe\data"
& "$Bin\m0-library.exe" $env:BLOSSOM_DATA_DIR 8795 | Out-Null
# Once for the shaders, which a real user has already.
foreach ($run in 'first', 'steps') {
    Write-Host "=== $Variant $run"
    $env:BLOSSOM_SCRIPT = "$here\probe\$run"
    $app = Start-Process "$Bin\blossom.exe" -PassThru -RedirectStandardError "probe\$run.err" -RedirectStandardOutput "probe\$run.log"
    if (-not $app.WaitForExit(400000)) { Stop-Process $app; Write-Host 'did not end' }
}
Get-Content probe\steps.err | Where-Object { $_ -match '^heap 0|^blocks|^MEMORY' }
Write-Host '--- when'
Get-Content "$env:BLOSSOM_DATA_DIR\blossom.log" | Select-String '^ +\d+\.\d+ ' | ForEach-Object { $_.Line.Substring(0, [Math]::Min(170, $_.Line.Length)) }
Write-Host '--- frames in each second'
(Get-Content probe\steps.log | Select-String -Pattern '^frames=(\d+)' | ForEach-Object { $_.Matches[0].Groups[1].Value }) -join ' '
Stop-Process $server
