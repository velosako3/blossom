# SPDX-License-Identifier: AGPL-3.0-or-later
# Finds out who holds the app's memory on Windows: every live allocation with where it was made, while idle and while
# playing. For GitHub's computers: it changes debugging flags of blossom.exe in the registry.
param([string]$Bin = 'target\fast', [string[]]$Variants = @('stacks', 'plain'))
$ErrorActionPreference = 'Stop'
$here = (Get-Location).Path
$tools = 'C:\Program Files (x86)\Windows Kits\10\Debuggers\x64'
$flags = 'HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion\Image File Execution Options\blossom.exe'
New-Item -ItemType Directory -Force probe | Out-Null
& "$Bin\m0-fixtures.exe" probe\covers | Out-Null
$server = Start-Process "$Bin\m0-server.exe" 'probe\covers', 'crates\m0\data\loop.webm', '8795' -PassThru -WindowStyle Hidden
$steps = 'size 1920 1080', 'wait 22', 'memory idle', 'say STATE idle', 'wait 14', 'press Library', 'wait 1', 'press A thousand covers', 'wait 2', 'press Song 1', 'wait 1', 'press Home',
    'wait 15', 'memory playing', 'say STATE playing', 'wait 14', 'press Now playing', 'wait 12', 'memory full player', 'press Close player', 'wait 5', 'memory back home', 'quit'
Set-Content -Encoding ascii probe\steps $steps
$env:BLOSSOM_SCRIPT = "$here\probe\steps"
$env:BLOSSOM_TEST_STREAM = 'http://127.0.0.1:8795/audio'
$env:BLOSSOM_SILENT = '1'
$env:BLOSSOM_BLOCKS = '1'
$env:BLOSSOM_LOG = '1'
foreach ($variant in $Variants) {
    Write-Host "=== $variant"
    New-Item -Force $flags | Out-Null
    if ($variant -eq 'segment') { New-ItemProperty $flags FrontEndHeapDebugOptions -PropertyType DWord -Value 8 | Out-Null }
    if ($variant -eq 'stacks') { 
        # One flag at a time, or the last one wins.
        & "$tools\gflags.exe" /i blossom.exe +ust
        & "$tools\gflags.exe" /i blossom.exe /tracedb 1024
        Get-ItemProperty $flags | Out-String
    }
    $env:BLOSSOM_DATA_DIR = "$here\probe\data-$variant"
    & "$Bin\m0-library.exe" $env:BLOSSOM_DATA_DIR 8795 | Out-Null
    # Once for the shaders, which a real user has already.
    'wait 15', 'quit' | Set-Content -Encoding ascii probe\first
    $env:BLOSSOM_SCRIPT = "$here\probe\first"
    Start-Process "$Bin\blossom.exe" -Wait -RedirectStandardError "probe\$variant-first.err" -RedirectStandardOutput "probe\$variant-first.log"
    $env:BLOSSOM_SCRIPT = "$here\probe\steps"
    $app = Start-Process "$Bin\blossom.exe" -PassThru -RedirectStandardError "probe\$variant.err" -RedirectStandardOutput "probe\$variant.log"
    if ($variant -eq 'stacks') {
        $env:_NT_SYMBOL_PATH = "$here\$Bin;srv*$here\probe\symbols*https://msdl.microsoft.com/download/symbols"
        foreach ($state in 'idle', 'playing') {
            while (-not $app.HasExited -and -not (Select-String -Quiet -Path "probe\$variant.log" -Pattern "STATE $state")) { Start-Sleep -Milliseconds 300 }
            & "$tools\umdh.exe" "-p:$($app.Id)" "-f:probe\$state.umdh" | Select-Object -Last 2
        }
    }
    if (-not $app.WaitForExit(150000)) { Stop-Process $app; Write-Host 'did not end' }
    Get-Content "probe\$variant.err"
    Get-Content "probe\$variant.log" -Tail 1
    Remove-Item -Recurse $flags
}
Stop-Process $server
# umdh leaves a code of its own.
exit 0
