<#
.SYNOPSIS
  Runs one benchmark scenario (B0-B8) x terminal x repetition and stores the results.

.DESCRIPTION
  Operator-assisted harness for the MENEL benchmark (see docs/benchmarks/methodology.md).
  It prints the exact commands the operator must run, starts the Windows sampler
  (menel-sample.exe) and the Linux sampler inside WSL (menel-sample) for the scenario
  duration, and writes everything plus meta.json into one results folder.

  Windows PowerShell 5.1 compatible. Build the binaries first: bench/harness/build.sh

.EXAMPLE
  powershell.exe -NoProfile -ExecutionPolicy Bypass -File run-scenario.ps1 -Terminal WindowsTerminal -Scenario B1 -AutoLaunch
.EXAMPLE
  powershell.exe -NoProfile -ExecutionPolicy Bypass -File run-scenario.ps1 -Terminal Warp -Scenario B3 -Sessions 4 -Repetition 2
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory = $true)]
    [ValidateSet('WindowsTerminal', 'Warp', 'VSCode', 'Other')]
    [string]$Terminal,

    [string]$TerminalProcess,

    [Parameter(Mandatory = $true)]
    [ValidateSet('B0', 'B1', 'B2', 'B3', 'B4', 'B5', 'B6', 'B7', 'B8')]
    [string]$Scenario,

    [int]$Sessions = 0,
    [int]$DurationS = 0,
    [int]$Repetition = 1,
    [string]$Distro = '',
    [string]$RepoWsl = '',
    [string]$OutRoot = '',

    # B4 only: which side this run measures.
    [ValidateSet('WSL', 'PowerShell')]
    [string]$Shell = 'WSL',

    [switch]$AutoLaunch,
    [switch]$Latency,
    [switch]$DryRun
)

$ErrorActionPreference = 'Stop'
$HarnessVersion = 'menel-bench-harness 1.0.0'

function Write-Section([string]$text) {
    Write-Host ''
    Write-Host ('== ' + $text) -ForegroundColor Cyan
}

function Fail([string]$text) {
    Write-Host ('ERROR: ' + $text) -ForegroundColor Red
    exit 1
}

# Runs wsl.exe and returns trimmed stdout (first line). Fails on a non-zero exit code.
function Invoke-WslText([string[]]$WslArgs) {
    $out = & wsl.exe @WslArgs
    if ($LASTEXITCODE -ne 0) { Fail ('wsl.exe ' + ($WslArgs -join ' ') + ' failed (exit ' + $LASTEXITCODE + ')') }
    return (@($out) | Select-Object -First 1).ToString().Trim()
}

function Quote-Linux([string]$p) {
    if ($p -match "[\s']") { return "'" + $p.Replace("'", "'\''") + "'" }
    return $p
}

# --- Defaults ----------------------------------------------------------------------------

if (-not $TerminalProcess) {
    switch ($Terminal) {
        'WindowsTerminal' { $TerminalProcess = 'WindowsTerminal.exe' }
        'Warp'            { $TerminalProcess = 'warp.exe' }
        'VSCode'          { $TerminalProcess = 'Code.exe' }
        default           { Fail '-TerminalProcess is required with -Terminal Other.' }
    }
}
if ($AutoLaunch -and $Terminal -ne 'WindowsTerminal') {
    Fail '-AutoLaunch is only supported with -Terminal WindowsTerminal. Start the sessions manually.'
}
if (-not $OutRoot) { $OutRoot = Join-Path $env:LOCALAPPDATA 'menel-bench\results' }

# --- a. Scenarios ------------------------------------------------------------------------

$harnessDir = $PSScriptRoot
$scenariosPath = Join-Path $harnessDir 'scenarios.json'
if (-not (Test-Path $scenariosPath)) { Fail ('scenarios.json not found next to the script: ' + $scenariosPath) }
$all = ConvertFrom-Json (Get-Content -Raw -Encoding UTF8 $scenariosPath)
$sc = $null
foreach ($candidate in $all) { if ($candidate.id -eq $Scenario) { $sc = $candidate } }
if (-not $sc) { Fail ('Scenario ' + $Scenario + ' not found in scenarios.json.') }

$sessionChoices = @($sc.sessions)
if ($Sessions -le 0) {
    if ($sessionChoices.Count -gt 1) {
        Fail ('Scenario ' + $Scenario + ' needs -Sessions with one of: ' + ($sessionChoices -join ', '))
    }
    $Sessions = [int]$sessionChoices[0]
}
if ($sessionChoices -notcontains $Sessions) {
    Fail ('Scenario ' + $Scenario + ' supports -Sessions ' + ($sessionChoices -join ', ') + ' (got ' + $Sessions + ').')
}
if ($DurationS -le 0) { $DurationS = [int]$sc.defaultDurationS }

# B5 has no terminal and no sampling: point to suite-c.
if ($sc.manual -and $Scenario -eq 'B5') {
    Write-Section ($sc.id + ' - ' + $sc.title)
    Write-Host ('Isolates: ' + $sc.isolates)
    Write-Host 'This scenario does not involve a terminal and is not sampled by this harness.'
    Write-Host 'Run it from WSL (repository root):'
    Write-Host '    bash bench/suite-c/run.sh' -ForegroundColor Yellow
    Write-Host 'See bench/suite-c/README.md for options.'
    exit 0
}

# --- Distro and paths --------------------------------------------------------------------

if (-not $Distro) {
    $Distro = Invoke-WslText @('-e', 'sh', '-c', 'echo $WSL_DISTRO_NAME')
    if (-not $Distro) { Fail 'Could not determine the default WSL distro. Pass -Distro.' }
}
$dArgs = @('-d', $Distro)

if (-not $RepoWsl) {
    $repoWin = [System.IO.Path]::GetFullPath((Join-Path $PSScriptRoot '..\..'))
    if ($repoWin -match '^\\\\(wsl\.localhost|wsl\$)\\([^\\]+)(\\.*)?$') {
        $RepoWsl = ($Matches[3] -replace '\\', '/')
        if (-not $RepoWsl) { $RepoWsl = '/' }
    } else {
        $RepoWsl = Invoke-WslText ($dArgs + @('-e', 'wslpath', '-u', $repoWin))
    }
}
$RepoWsl = $RepoWsl.TrimEnd('/')
$RepoWin = Invoke-WslText ($dArgs + @('-e', 'wslpath', '-w', $RepoWsl))

$binRelWin = 'target\x86_64-pc-windows-gnu\release'
$binRelLin = 'target/release'
$winBench   = Join-Path $RepoWin ($binRelWin + '\menel-bench.exe')
$winSample  = Join-Path $RepoWin ($binRelWin + '\menel-sample.exe')
$winLatency = Join-Path $RepoWin ($binRelWin + '\menel-latency.exe')
$linBench   = $RepoWsl + '/' + $binRelLin + '/menel-bench'
$linSample  = $RepoWsl + '/' + $binRelLin + '/menel-sample'

$missing = @()
foreach ($f in @($winBench, $winSample)) { if (-not (Test-Path -LiteralPath $f)) { $missing += $f } }
foreach ($f in @($linBench, $linSample)) {
    & wsl.exe @dArgs -e test -x $f
    if ($LASTEXITCODE -ne 0) { $missing += $f }
}
if ($missing.Count -gt 0) {
    Write-Host 'Missing binaries:' -ForegroundColor Red
    $missing | ForEach-Object { Write-Host ('  ' + $_) }
    Write-Host 'Build them from WSL with:' -ForegroundColor Yellow
    Write-Host ('  wsl.exe -d ' + $Distro + ' -e bash ' + $RepoWsl + '/bench/harness/build.sh')
    exit 1
}
$haveLatency = Test-Path -LiteralPath $winLatency
$doLatency = $false
if ($Latency) {
    if (-not $sc.latency) {
        Write-Host ('WARNING: -Latency is not meaningful for ' + $Scenario + '; ignoring it.') -ForegroundColor Yellow
    } elseif (-not $haveLatency) {
        Write-Host ('WARNING: menel-latency.exe not found (' + $winLatency + '); latency will be skipped.') -ForegroundColor Yellow
    } else {
        $doLatency = $true
    }
}

# --- Commands for the operator -----------------------------------------------------------

# Loads are sized to the run: rate x (duration + 10 s of operator start-up).
$script:Lines = [long]$sc.lineRate * ($DurationS + 10)
$script:Frames = [long]$sc.fps * ($DurationS + 10)
$timeoutS = $DurationS + 30

function Fill-Template([string]$t) {
    if (-not $t) { return $t }
    $t = $t.Replace('{lines}', [string]$script:Lines)
    $t = $t.Replace('{frames}', [string]$script:Frames)
    $t = $t.Replace('{bench}', (Quote-Linux $linBench))
    $t = $t.Replace('{benchExe}', ("& '" + $winBench + "'"))
    return $t
}

$useWindowsShell = ($Scenario -eq 'B4' -and $Shell -eq 'PowerShell')
$sessionKind = 'WSL'
if ($useWindowsShell) { $sessionKind = 'PowerShell' }
$sessionCmd = $null
if ($useWindowsShell) { $sessionCmd = Fill-Template $sc.windowsFixture }
else {
    $sessionCmd = Fill-Template $sc.fixture
    # Safety net: the fixture cannot outlive the measurement by more than 30 s.
    if ($sessionCmd) { $sessionCmd = 'timeout ' + $timeoutS + 's ' + $sessionCmd }
}
$steps = @($sc.operatorSteps | ForEach-Object { Fill-Template $_ })

Write-Section ($sc.id + ' - ' + $sc.title)
Write-Host ('Isolates      : ' + $sc.isolates)
Write-Host ('Terminal      : ' + $Terminal + ' (process ' + $TerminalProcess + ')')
Write-Host ('Sessions      : ' + $Sessions + ' (' + $sessionKind + ')')
Write-Host ('Duration      : ' + $DurationS + ' s')
Write-Host ('Repetition    : ' + $Repetition)
Write-Host ('Distro        : ' + $Distro)
Write-Host ('Repo (WSL)    : ' + $RepoWsl)
Write-Host ('Repo (Windows): ' + $RepoWin)
Write-Host ('Windows sampler: ' + $winSample)
Write-Host ('Linux sampler  : ' + $linSample)
if ($haveLatency) { Write-Host ('Latency tool   : ' + $winLatency) }
else { Write-Host 'Latency tool   : not built (latency unavailable)' }

Write-Section 'Commands to run in each session'
if ($sessionCmd) {
    if ($useWindowsShell) {
        Write-Host ('Open ' + $Sessions + ' PowerShell session(s) in the terminal and run:')
    } else {
        Write-Host ('Open ' + $Sessions + ' WSL (' + $Distro + ') session(s) in the terminal and run:')
    }
    Write-Host ('    ' + $sessionCmd) -ForegroundColor Yellow
    if ($Scenario -eq 'B4') {
        $other = ''
        if ($useWindowsShell) { $other = Fill-Template $sc.fixture } else { $other = Fill-Template $sc.windowsFixture }
        $otherKind = 'PowerShell'
        if ($useWindowsShell) { $otherKind = 'WSL' }
        Write-Host ('Other side (' + $otherKind + ', run with -Shell ' + $otherKind + '): ' + $other)
    }
} else {
    Write-Host 'No fixture: sessions stay idle or are driven by the operator (see steps).'
}

Write-Section 'Operator steps'
$n = 1
foreach ($s in $steps) { Write-Host ('  ' + $n + '. ' + $s); $n++ }
if ($Latency) {
    Write-Host ('  * Latency: before sampling ends, have an IDLE tab/pane of the same terminal window ready.')
    Write-Host ('    At the end of the load phase the harness asks you to focus it, then menel-latency types into the foreground window.')
}

if ($DryRun) {
    Write-Section 'Dry run'
    $stamp = '<yyyyMMdd-HHmmss>'
    $name = $stamp + '-' + $Terminal + '-' + $Scenario
    if ($sessionChoices.Count -gt 1) { $name += '-s' + $Sessions }
    $name += '-r' + $Repetition
    Write-Host ('Results dir would be: ' + (Join-Path $OutRoot $name))
    Write-Host 'Nothing launched, sampled or written.'
    exit 0
}

# --- b. Results dir and meta.json --------------------------------------------------------

$stamp = (Get-Date).ToString('yyyyMMdd-HHmmss')
$name = $stamp + '-' + $Terminal + '-' + $Scenario
if ($sessionChoices.Count -gt 1) { $name += '-s' + $Sessions }
$name += '-r' + $Repetition
$outDir = Join-Path $OutRoot $name
New-Item -ItemType Directory -Force -Path $outDir | Out-Null
$outLin = Invoke-WslText ($dArgs + @('-e', 'wslpath', '-u', $outDir))

# Paths in meta.json are relative to the repository root: no usernames or hostnames.
$meta = [ordered]@{
    harness        = $HarnessVersion
    scenario       = $sc.id
    title          = $sc.title
    isolates       = $sc.isolates
    terminal       = $Terminal
    terminalProcess = $TerminalProcess
    sessions       = $Sessions
    sessionShell   = $sessionKind
    durationS      = $DurationS
    repetition     = $Repetition
    distro         = $Distro
    autoLaunch     = [bool]$AutoLaunch
    latencyRequested = [bool]$Latency
    latencyRun     = $false
    startUtc       = $null
    endUtc         = $null
    binaries       = [ordered]@{
        windowsBench   = $binRelWin.Replace('\', '/') + '/menel-bench.exe'
        windowsSample  = $binRelWin.Replace('\', '/') + '/menel-sample.exe'
        windowsLatency = $binRelWin.Replace('\', '/') + '/menel-latency.exe'
        linuxBench     = $binRelLin + '/menel-bench'
        linuxSample    = $binRelLin + '/menel-sample'
        latencyPresent = [bool]$haveLatency
    }
    fixtureTemplate = $(if ($useWindowsShell) { $sc.windowsFixture } else { $sc.fixture })
    operatorSteps  = @($sc.operatorSteps)
    exitCodes      = [ordered]@{ windowsSampler = $null; wslSampler = $null; latency = $null }
}
function Save-Meta {
    $json = $meta | ConvertTo-Json -Depth 6
    [System.IO.File]::WriteAllText((Join-Path $outDir 'meta.json'), $json, (New-Object System.Text.UTF8Encoding($false)))
}
$meta.startUtc = [DateTime]::UtcNow.ToString('o')
Save-Meta

# --- c. Launch sessions ------------------------------------------------------------------

if ($AutoLaunch) {
    if (-not (Get-Command wt.exe -ErrorAction SilentlyContinue)) { Fail 'wt.exe not found; start the sessions manually (omit -AutoLaunch).' }
    $tabs = @()
    for ($i = 1; $i -le $Sessions; $i++) {
        $title = 'bench-' + $i
        # Only B7 keeps the tab open after the fixture ends (history must stay visible).
        $keep = ($Scenario -eq 'B7')
        if ($useWindowsShell) {
            $noExit = ''
            if ($keep) { $noExit = '-NoExit ' }
            $tabs += ('new-tab --title ' + $title + ' powershell.exe ' + $noExit + '-Command "' + $sessionCmd + '"')
        } elseif ($sessionCmd) {
            $tail = ''
            if ($keep) { $tail = ' && exec bash' }
            $tabs += ('new-tab --title ' + $title + ' wsl.exe -d ' + $Distro + ' -e bash -lc "' + $sessionCmd + $tail + '"')
        } else {
            $tabs += ('new-tab --title ' + $title + ' wsl.exe -d ' + $Distro)
        }
    }
    $wtArgs = '-w new ' + ($tabs -join ' ; ')
    Write-Section 'Launching Windows Terminal'
    Write-Host ('wt.exe ' + $wtArgs)
    Start-Process -FilePath 'wt.exe' -ArgumentList $wtArgs
    Write-Host 'Waiting 5 s for the window and the load to start...'
    Start-Sleep -Seconds 5
} else {
    Write-Section 'Start the sessions'
    Write-Host 'Start the session(s) and the load as described above.'
    [void](Read-Host 'Press Enter when the load is running (sampling starts immediately)')
}

if (-not (Get-Process -Name ([System.IO.Path]::GetFileNameWithoutExtension($TerminalProcess)) -ErrorAction SilentlyContinue)) {
    Write-Host ('WARNING: no running process named ' + $TerminalProcess + '; the Windows sampler will see nothing of the terminal.') -ForegroundColor Yellow
}

# --- d. Samplers -------------------------------------------------------------------------

Write-Section ('Sampling for ' + $DurationS + ' s')
$winCsv = Join-Path $outDir 'samples-windows.csv'
$winArgs = '--terminal "' + $TerminalProcess + '" --out "' + $winCsv + '" --duration-s ' + $DurationS + ' --summary'
$pWin = Start-Process -FilePath $winSample -ArgumentList $winArgs -PassThru -NoNewWindow `
    -RedirectStandardOutput (Join-Path $outDir 'summary-windows.txt')
$null = $pWin.Handle

$wslArgs = '-d ' + $Distro + ' -e "' + $linSample + '" --terminal init --terminal SessionLeader --out "' + $outLin + '/samples-wsl.csv" --duration-s ' + $DurationS + ' --summary'
$pWsl = Start-Process -FilePath 'wsl.exe' -ArgumentList $wslArgs -PassThru -NoNewWindow `
    -RedirectStandardOutput (Join-Path $outDir 'summary-wsl.txt')
$null = $pWsl.Handle

$clock = [System.Diagnostics.Stopwatch]::StartNew()

# --- e. Wait, with B8 timed prompts ------------------------------------------------------

$events = @()
$isB8 = ($Scenario -eq 'B8')
$tMin = [int]($DurationS * 1000 / 3)
$tRes = [int]($DurationS * 2000 / 3)
$didMin = $false
$didRes = $false
$lastTick = 0
while (-not ($pWin.HasExited -and $pWsl.HasExited)) {
    $t = $clock.ElapsedMilliseconds
    if ($isB8 -and (-not $didMin) -and $t -ge $tMin) {
        $didMin = $true
        $events += ('{0},MINIMIZE_PROMPT' -f $t)
        Write-Host ('[t={0:N0}s] >>> MINIMIZE the terminal now <<<' -f ($t / 1000)) -ForegroundColor Yellow
        try { [console]::Beep() } catch { }
    }
    if ($isB8 -and (-not $didRes) -and $t -ge $tRes) {
        $didRes = $true
        $events += ('{0},RESTORE_PROMPT' -f $t)
        Write-Host ('[t={0:N0}s] >>> RESTORE the terminal now <<<' -f ($t / 1000)) -ForegroundColor Yellow
        try { [console]::Beep() } catch { }
    }
    if (($t - $lastTick) -ge 10000) {
        $lastTick = $t
        Write-Host ('  ... {0:N0}/{1} s' -f ($t / 1000), $DurationS)
    }
    Start-Sleep -Milliseconds 200
}
$pWin.WaitForExit()
$pWsl.WaitForExit()
$meta.exitCodes.windowsSampler = $pWin.ExitCode
$meta.exitCodes.wslSampler = $pWsl.ExitCode
if ($isB8) {
    $lines = @('t_ms,event') + @('0,SAMPLING_START') + $events + @(('{0},SAMPLING_END' -f $clock.ElapsedMilliseconds))
    [System.IO.File]::WriteAllText((Join-Path $outDir 'events.csv'), (($lines -join "`r`n") + "`r`n"), (New-Object System.Text.UTF8Encoding($false)))
}
Write-Host ('Samplers finished: windows exit ' + $pWin.ExitCode + ', wsl exit ' + $pWsl.ExitCode)

# --- f. Latency --------------------------------------------------------------------------

if ($doLatency) {
    Write-Section 'Input latency'
    Write-Host 'menel-latency types into the FOREGROUND window. The load must still be running.'
    Write-Host 'Focus an idle tab/pane of the same terminal window (not this console).'
    [void](Read-Host 'Press Enter, then focus the idle pane within 5 s')
    $latCsv = Join-Path $outDir 'latency.csv'
    $latArgs = '--iterations 300 --delay-s 5 --out "' + $latCsv + '" --summary'
    $pLat = Start-Process -FilePath $winLatency -ArgumentList $latArgs -PassThru -NoNewWindow `
        -RedirectStandardOutput (Join-Path $outDir 'summary-latency.txt')
    $null = $pLat.Handle
    $pLat.WaitForExit()
    $meta.exitCodes.latency = $pLat.ExitCode
    $meta.latencyRun = $true
    Write-Host ('menel-latency exit ' + $pLat.ExitCode)
}

# --- i. End ------------------------------------------------------------------------------

$meta.endUtc = [DateTime]::UtcNow.ToString('o')
Save-Meta

Write-Section 'Done'
Write-Host ('Results dir: ' + $outDir)
Write-Host ('Sampler exit codes: windows=' + $meta.exitCodes.windowsSampler + ' wsl=' + $meta.exitCodes.wslSampler)
Get-ChildItem -LiteralPath $outDir | ForEach-Object { Write-Host ('  {0,-24} {1,10} bytes' -f $_.Name, $_.Length) }
if ($meta.exitCodes.windowsSampler -ne 0 -or $meta.exitCodes.wslSampler -ne 0) { exit 2 }
exit 0
