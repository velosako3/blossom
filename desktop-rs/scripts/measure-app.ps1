# SPDX-License-Identifier: AGPL-3.0-or-later
<#
.SYNOPSIS
Measures blossom on this computer: start-up time, and RAM in the five states it has to stay under 80 MB in.
.DESCRIPTION
The app runs with a data folder of its own, so your library is neither used nor changed, and plays a test sound that comes
from this computer. RAM is the private working set, which is what Task Manager shows, summed over every process the app
starts. Leave the window alone, on screen and uncovered: it stops drawing when it is covered. Takes about three minutes.
.PARAMETER Long
Also measure after 30 minutes of playback.
.PARAMETER FourK
Once more in a window of 3840x2160, for information.
.PARAMETER App
The program. Default: the installed one, else target\release\blossom.exe.
.PARAMETER Bin
Folder with m0-server, m0-fixtures and m0-library. Default: bin next to this folder, else target\release.
#>
param([switch]$Long, [switch]$FourK, [string]$App, [string]$Bin)
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot -Parent
if (-not $Bin) {
    $Bin = Join-Path $root 'bin'
    if (-not (Test-Path "$Bin\m0-library.exe")) { $Bin = Join-Path $root 'target\release' }
}
if (-not $App) {
    $App = "$env:LOCALAPPDATA\blossom-preview\blossom.exe"
    if (-not (Test-Path $App)) { $App = Join-Path $root 'target\release\blossom.exe' }
}
if (-not (Test-Path $App)) { throw 'Install blossom preview first, or say where it is with -App.' }
$sound = Join-Path $root 'crates\m0\data\loop.webm'
if (-not (Test-Path $sound)) { $sound = Join-Path $root 'loop.webm' }
$port = 8795
$work = Join-Path ([IO.Path]::GetTempPath()) "blossom-measure-$PID"
New-Item -ItemType Directory $work | Out-Null
$report = Join-Path $root ("measure-app-{0:yyyyMMdd-HHmmss}.md" -f (Get-Date))
$script:failed = $false
$script:running = $null
$inv = [Globalization.CultureInfo]::InvariantCulture

function Say([string]$line) { Write-Host $line; Add-Content -Path $report -Value $line -Encoding utf8 }

# Runs the app in a fresh data folder. What it is to do comes from a file, see crates\blossom\src\script.rs.
function Start-App([string[]]$steps) {
    if (Test-Path "$work\data") { Remove-Item -Recurse -Force "$work\data" }
    & "$Bin\m0-library.exe" "$work\data" $port | Out-Null
    if ($LASTEXITCODE) { throw 'm0-library failed' }
    [IO.File]::WriteAllLines("$work\script", $steps)
    $env:BLOSSOM_DATA_DIR = "$work\data"
    $env:BLOSSOM_SCRIPT = "$work\script"
    $env:BLOSSOM_TEST_STREAM = "http://127.0.0.1:$port/audio"
    $env:BLOSSOM_LOG = '1'
    try { $script:running = Start-Process $App -PassThru -RedirectStandardOutput "$work\log" -RedirectStandardError "$work\err" }
    finally { Remove-Item Env:BLOSSOM_DATA_DIR, Env:BLOSSOM_SCRIPT, Env:BLOSSOM_TEST_STREAM, Env:BLOSSOM_LOG }
    # Without this, PowerShell forgets the exit code.
    $script:running.Handle | Out-Null
}

# The process and everything it started.
function Get-Tree([int]$id) {
    $id
    Get-CimInstance Win32_Process -Filter "ParentProcessId=$id" | ForEach-Object { Get-Tree $_.ProcessId }
}

# WMI class names stay English on every Windows, unlike the names Get-Counter wants.
function Get-Memory([int]$id) {
    $sum = @{ Private = 0; Full = 0; Gpu = 0 }
    foreach ($p in Get-Tree $id) {
        $c = Get-CimInstance Win32_PerfRawData_PerfProc_Process -Filter "IDProcess=$p"
        $sum.Private += $c.WorkingSetPrivate / 1MB
        $sum.Full += $c.WorkingSet / 1MB
        Get-CimInstance Win32_PerfRawData_GPUPerformanceCounters_GPUProcessMemory -ErrorAction SilentlyContinue |
            Where-Object Name -Like "pid_${p}_*" | ForEach-Object { $sum.Gpu += ($_.DedicatedUsage + $_.SharedUsage) / 1MB }
    }
    $sum
}

function Measure-States([string]$size, [bool]$limited, [bool]$withLong) {
    $steps = Get-Content (Join-Path $PSScriptRoot 'measure-app.txt')
    if (-not $withLong) {
        $skip = $false
        $steps = $steps | Where-Object { if ($_ -like '# 30 minutes*') { $skip = $true }; if ($_ -like '# end*') { $skip = $false }; -not $skip }
    }
    Start-App ($steps | Where-Object { $_ -notlike '#*' } | ForEach-Object { $_.Replace('@SIZE', $size) })
    Say '| state | private working set MB | working set MB | GPU memory MB | limit | CPU, % of one core | frames per second |'
    Say '|---|---|---|---|---|---|---|'
    $seen = 0
    while (-not $script:running.HasExited) {
        Start-Sleep -Milliseconds 200
        $states = @(Get-Content "$work\log" -ErrorAction SilentlyContinue | Where-Object { $_ -like 'STATE*' })
        if ($states.Count -le $seen) { continue }
        $label = $states[$seen].Substring(6)
        $seen++
        $script:running.Refresh()
        $before = $script:running.TotalProcessorTime.TotalSeconds
        $clock = [Diagnostics.Stopwatch]::StartNew()
        Start-Sleep 3
        $script:running.Refresh()
        $cpu = ($script:running.TotalProcessorTime.TotalSeconds - $before) / $clock.Elapsed.TotalSeconds * 100
        $state = Get-Content "$work\log" | Where-Object { $_ -like 'frames=*' } | Select-Object -Last 1
        $m = Get-Memory $script:running.Id
        $verdict = ''
        if ($limited) {
            if ($m.Private -gt 0 -and $m.Private -lt 80) { $verdict = 'pass' } else { $verdict = '**over 80 MB**'; $script:failed = $true }
            if ($label -like '*playing*' -and $state -notlike '*playing=true*') { $verdict = "nothing plays, doesn't count"; $script:failed = $true }
        }
        $numbers = @($m.Private, $m.Full, $m.Gpu) | ForEach-Object { $_.ToString('F1', $inv) }
        Say "| $label | $($numbers -join ' | ') | $verdict | $($cpu.ToString('F1', $inv)) | $([regex]::Match($state, '^frames=(\d+)').Groups[1].Value) |"
    }
    $script:running.WaitForExit()
    if ($script:running.ExitCode) { Say "The app ended with $($script:running.ExitCode): $(Get-Content "$work\err" -Tail 1)"; $script:failed = $true }
    if ($seen -lt 4) { Say "Only $seen states were reached: $(Get-Content "$work\err" -Tail 1)"; $script:failed = $true }
    Say ''
}

function Measure-FirstFrame {
    Start-App @('wait 1', 'quit')
    if (-not $script:running.WaitForExit(60000)) { Stop-Process $script:running; throw 'the app did not close within a minute' }
    $found = Select-String -Path "$work\err" -Pattern 'first_frame_ms=(\d+)' | Select-Object -First 1
    if (-not $found) { throw "the app drew nothing (exit code $($script:running.ExitCode)): $(Get-Content "$work\err" -Raw)" }
    $found.Matches[0].Groups[1].Value
}

$server = $null
try {
    & "$Bin\m0-fixtures.exe" "$work\covers" | Out-Null
    $server = Start-Process "$Bin\m0-server.exe" @("`"$work\covers`"", "`"$sound`"", "$port") -PassThru -WindowStyle Hidden
    Start-Sleep 1
    $os = Get-CimInstance Win32_OperatingSystem
    Say "# blossom on $($os.Caption) $($os.Version), $(Get-Date -Format 'yyyy-MM-dd HH:mm')"
    Say ''
    $processor = Get-CimInstance Win32_Processor | Select-Object -First 1
    Say "CPU: $($processor.Name) ($($processor.NumberOfLogicalProcessors) threads: Task Manager's CPU figure is the one below divided by that). GPU: $((Get-CimInstance Win32_VideoController | ForEach-Object { "$($_.Name) ($($_.DriverVersion))" }) -join ', ')."
    Say ''
    # Start-up first: straight after a restart the first value is a cold start.
    $starts = 1..5 | ForEach-Object { Measure-FirstFrame }
    $uptime = [int]((Get-Date) - $os.LastBootUpTime).TotalMinutes
    Say "First frame: $($starts -join ', ') ms (limit 500). Windows started $uptime minutes ago; the first value is a cold start only if nothing ran the app since."
    Say ''
    Measure-States '1920 1080' $true $Long
    Say "Covers loaded: $((New-Object Net.WebClient).DownloadString("http://127.0.0.1:$port/count")) of 1000."
    if (-not $Long) { Say 'State (e) was skipped; run with -Long.' }
    Say "Graphics: $((Select-String -Path "$work\err" -Pattern 'renderer=.*' | Select-Object -First 1).Matches.Value)"
    Say ''
    Say 'What the memory goes to:'
    Say ''
    Select-String -Path "$work\err" -Pattern ' MB |memory=' | ForEach-Object { Say "- $($_.Line.Trim())" }
    if ($FourK) { Say ''; Say 'At 3840x2160, for information:'; Say ''; Measure-States '3840 2160' $false $false }
    Write-Host "`nSaved to $report"
} finally {
    foreach ($p in @($script:running, $server)) { if ($p -and -not $p.HasExited) { Stop-Process $p } }
    Remove-Item -Recurse -Force $work -ErrorAction SilentlyContinue
}
if ($script:failed) { exit 1 }
