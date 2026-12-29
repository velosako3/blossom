# SPDX-License-Identifier: AGPL-3.0-or-later
# How the app's memory on Windows goes over a few minutes: idle, playing, song after song, the full player, paused.
# "kept" leaves out the sweep for memory that isn't used, and "turns" tells what the sweep costs. For GitHub's computers.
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
$env:BLOSSOM_LOG = '1'
if ($Variant -eq 'kept') { $env:BLOSSOM_KEEP = '1' }
$env:BLOSSOM_DATA_DIR = "$here\probe\data"
& "$Bin\m0-library.exe" $env:BLOSSOM_DATA_DIR 8795 | Out-Null
# Once for the shaders, which a real user has already.
foreach ($run in $(if ($Variant -eq 'turns') { @('first') } else { @('first', 'steps') })) {
    Write-Host "=== $Variant $run"
    $env:BLOSSOM_SCRIPT = "$here\probe\$run"
    $app = Start-Process "$Bin\blossom.exe" -PassThru -RedirectStandardError "probe\$run.err" -RedirectStandardOutput "probe\$run.log"
    if (-not $app.WaitForExit(400000)) { Stop-Process $app; Write-Host 'did not end' }
}
if ($Variant -ne 'turns') {
    Write-Host '--- when'
    Get-Content "$env:BLOSSOM_DATA_DIR\blossom.log" | Select-String '^ +\d+\.\d+ ' | ForEach-Object { $_.Line.Substring(0, [Math]::Min(170, $_.Line.Length)) }
    Write-Host '--- frames and megabytes in each second'
    (Get-Content probe\steps.log | Select-String -Pattern '^frames=(\d+) memory=(\d+)' | ForEach-Object { $_.Matches[0].Groups[1].Value + '/' + $_.Matches[0].Groups[2].Value }) -join ' '
    Stop-Process $server
    exit
}
# What the sweep costs: the same half minute in turn with and without it, on one computer.
'wait 5', 'say BEGIN', 'wait 20', 'quit' | Set-Content -Encoding ascii probe\turn
$env:BLOSSOM_SCRIPT = "$here\probe\turn"
Write-Host '--- in turn: frames in 20 s, seconds of processor time, megabytes at the end'
foreach ($turn in 'kept', 'swept', 'kept', 'swept', 'kept', 'swept') {
    if ($turn -eq 'kept') { $env:BLOSSOM_KEEP = '1' } else { Remove-Item Env:BLOSSOM_KEEP -ErrorAction Ignore }
    $app = Start-Process "$Bin\blossom.exe" -PassThru -RedirectStandardError probe\turn.err -RedirectStandardOutput probe\turn.log
    $null = $app.Handle
    $app.WaitForExit(90000) | Out-Null
    $lines = Get-Content probe\turn.log
    $from = ($lines | Select-String -Pattern 'BEGIN' | Select-Object -First 1).LineNumber
    $seen = $lines | Select-Object -Skip $from | Select-String -Pattern '^frames=(\d+) memory=(\d+)'
    $frames = ($seen | ForEach-Object { [int]$_.Matches[0].Groups[1].Value } | Measure-Object -Sum).Sum
    Write-Host "$turn $frames $($app.TotalProcessorTime.TotalSeconds.ToString('F1')) $($seen[-1].Matches[0].Groups[2].Value)"
}
Stop-Process $server
