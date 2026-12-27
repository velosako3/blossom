# SPDX-License-Identifier: AGPL-3.0-or-later
<#
.SYNOPSIS
Measures the M0 app on this machine: RAM in every state M0 has, start-up time and frame times.
.DESCRIPTION
RAM is the private working set summed over every process the app starts; the limit is 80 MB. The full working set is
shown for reference. The test server is not part of the app and not counted. Leave the window alone, on screen and
uncovered, while this runs.
.PARAMETER Long
Also measure after 30 minutes of playback.
.PARAMETER FourK
Repeat the states at 3840x2160.
.PARAMETER Bin
Folder with the binaries. Default: bin next to this folder (a downloaded build), else target\release, built when missing.
#>
param([switch]$Long, [switch]$FourK, [string]$Bin)
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot -Parent
if (-not $Bin) {
    $Bin = Join-Path $root 'bin'
    if (-not (Test-Path "$Bin\blossom-m0.exe")) {
        Push-Location $root
        cargo build --release -p blossom-m0 --bins
        if ($LASTEXITCODE) { throw 'cargo build failed' }
        Pop-Location
        $Bin = Join-Path $root 'target\release'
    }
}
$audio = Join-Path $root 'crates\m0\data\loop.webm'
if (-not (Test-Path $audio)) { $audio = Join-Path $root 'loop.webm' }
$port = 8795
$work = Join-Path ([IO.Path]::GetTempPath()) "blossom-m0-$PID"
New-Item -ItemType Directory $work | Out-Null
$report = Join-Path $root ("measure-{0:yyyyMMdd-HHmmss}.md" -f (Get-Date))
$script:failed = $false
$script:app = $null
$inv = [Globalization.CultureInfo]::InvariantCulture

function Say([string]$line) { Write-Host $line; Add-Content -Path $report -Value $line -Encoding utf8 }

function Start-App([string[]]$more) {
    $arguments = @('--base', "http://127.0.0.1:$port", '--scale', '1') + $more
    Start-Process "$Bin\blossom-m0.exe" $arguments -PassThru -RedirectStandardOutput "$work\log" -RedirectStandardError "$work\err"
}

# The process and everything it started.
function Get-Tree([int]$id) {
    $id
    Get-CimInstance Win32_Process -Filter "ParentProcessId=$id" | ForEach-Object { Get-Tree $_.ProcessId }
}

# WMI class names stay English on every Windows, unlike the names Get-Counter wants.
function Get-Memory([int]$id) {
    $sum = @{ Private = 0; Full = 0; Commit = 0; Gpu = 0 }
    foreach ($p in Get-Tree $id) {
        $c = Get-CimInstance Win32_PerfRawData_PerfProc_Process -Filter "IDProcess=$p"
        $sum.Private += $c.WorkingSetPrivate / 1MB
        $sum.Full += $c.WorkingSet / 1MB
        $sum.Commit += $c.PrivateBytes / 1MB
        Get-CimInstance Win32_PerfRawData_GPUPerformanceCounters_GPUProcessMemory -ErrorAction SilentlyContinue |
            Where-Object Name -Like "pid_${p}_*" | ForEach-Object { $sum.Gpu += ($_.DedicatedUsage + $_.SharedUsage) / 1MB }
    }
    $sum
}

function Measure-State([string]$label, [int]$wait, [bool]$limited, [string[]]$more = @()) {
    $script:app = Start-App ($more + @('--log-every', "$($wait - 4)"))
    Start-Sleep $wait
    if ($script:app.HasExited) {
        Say "| $label | the app quit: $(Get-Content "$work\err" -Tail 1) | | | | | | |"
        $script:failed = $true
        return
    }
    $m = Get-Memory $script:app.Id
    $verdict = ''
    if ($limited) { if ($m.Private -gt 0 -and $m.Private -lt 80) { $verdict = 'pass' } else { $verdict = '**over 80 MB**'; $script:failed = $true } }
    $log = Get-Content "$work\log"
    $frames = ($log | Select-String 'drawing: [^;]*; between: [^;]*' | Select-Object -Last 1).Matches.Value
    $covers = ($log | Select-String 'loaded=\d+ failed=\d+' | Select-Object -Last 1).Matches.Value
    if (($more -contains '--play') -and -not ($log -match 'audio=Some')) { $verdict = "no sound, doesn't count"; $script:failed = $true }
    $script:window = $log | Where-Object { $_ -like 'window=*' } | Select-Object -Last 1
    $sound = ($log | Select-String 'audio=.*' | Select-Object -Last 1).Matches.Value
    if ($sound) { $script:sound = $sound }
    $numbers = @($m.Private, $m.Full, $m.Commit, $m.Gpu) | ForEach-Object { $_.ToString('F1', $inv) }
    Say "| $label | $($numbers -join ' | ') | $verdict | $covers | $frames |"
    Stop-Process $script:app
    $script:app.WaitForExit()
}

function Measure-FirstFrame {
    $p = Start-App @('--exit-after', '1')
    if (-not $p.WaitForExit(60000)) { Stop-Process $p; throw 'the app did not close within a minute' }
    $line = Get-Content "$work\log" | Where-Object { $_ -like 'first_frame_ms=*' } | Select-Object -First 1
    if (-not $line) { throw "the app drew nothing (exit code $($p.ExitCode)): $(Get-Content "$work\err" -Raw)" }
    $line.Substring('first_frame_ms='.Length)
}

$server = $null
try {
    & "$Bin\m0-fixtures.exe" "$work\covers" | Out-Null
    $server = Start-Process "$Bin\m0-server.exe" @("`"$work\covers`"", "`"$audio`"", "$port") -PassThru -WindowStyle Hidden
    Start-Sleep 1
    $os = Get-CimInstance Win32_OperatingSystem
    Say "# blossom M0 on $($os.Caption) $($os.Version), $(Get-Date -Format 'yyyy-MM-dd HH:mm')"
    Say ''
    Say "CPU: $((Get-CimInstance Win32_Processor | Select-Object -First 1).Name). GPU: $((Get-CimInstance Win32_VideoController | ForEach-Object { "$($_.Name) ($($_.DriverVersion))" }) -join ', ')."
    Say ''
    # Start-up first: straight after a restart the first value is a cold start.
    $starts = 1..5 | ForEach-Object { Measure-FirstFrame }
    $uptime = [int]((Get-Date) - $os.LastBootUpTime).TotalMinutes
    Say "First frame: $($starts -join ', ') ms (limit 500). Windows started $uptime minutes ago; the first value is a cold start only if nothing ran the app since."
    Say ''
    Say '| state | private working set MB | working set MB | private bytes MB | GPU memory MB | limit | covers | frame times |'
    Say '|---|---|---|---|---|---|---|---|'
    Measure-State '(a) idle on Home, FULL glass, 1080p' 15 $true
    Measure-State '(b) playing' 15 $true @('--play')
    Measure-State '(d) after scrolling 1,000 covers, playing' 25 $true @('--play', '--covers', '1000', '--sweep')
    if ($Long) { Measure-State '(e) after 30 minutes of playback' 1800 $true @('--play') }
    if ($FourK) {
        $size = @('--size', '3840x2160', '--scale', '2')
        Measure-State '4K: idle' 15 $false $size
        Measure-State '4K: playing' 15 $false ($size + '--play')
        Measure-State '4K: after 1,000 covers' 25 $false ($size + @('--play', '--covers', '1000', '--sweep'))
    }
    Say ''
    Say 'State (c), the full player with word-by-word lyrics, does not exist before M5.'
    if (-not $Long) { Say 'State (e) was skipped; run with -Long.' }
    Say ''
    Say "Renderer: $script:window"
    Say ''
    Say "Sound: $script:sound"
    Write-Host "`nSaved to $report"
} finally {
    foreach ($p in @($script:app, $server)) { if ($p -and -not $p.HasExited) { Stop-Process $p } }
    Remove-Item -Recurse -Force $work -ErrorAction SilentlyContinue
}
if ($script:failed) { exit 1 }
