<#
.SYNOPSIS
  MENEL benchmark inventory, Windows side. Read-only, no admin required.
.DESCRIPTION
  Collects OS, hardware, power, WSL, terminal, shell, runtime and agent versions and writes
  inventory-windows-<yyyyMMdd-HHmmss>.json. No personal data is collected: no user name,
  computer name, user-profile path, serial number, network data or license key.
  Compatible with Windows PowerShell 5.1.
.PARAMETER OutDir
  Output directory (default: %LOCALAPPDATA%\menel-bench\inventory).
#>
param(
    [string]$OutDir = (Join-Path $env:LOCALAPPDATA 'menel-bench\inventory')
)

$ErrorActionPreference = 'Stop'
$script:Notes = New-Object System.Collections.ArrayList

# Strip anything that could identify the user or machine from a string.
function Protect-Text {
    param($Text)
    if ($null -eq $Text) { return $null }
    $s = [string]$Text
    foreach ($v in @($env:USERPROFILE, $env:USERNAME, $env:COMPUTERNAME)) {
        if ($v -and $v.Length -gt 0) {
            $s = [regex]::Replace($s, [regex]::Escape($v), '<redacted>', 'IgnoreCase')
        }
    }
    return $s.Trim()
}

# Run a probe; on failure record a note and return $null.
function Invoke-Probe {
    param([string]$Name, [scriptblock]$Block)
    try {
        $r = & $Block
        if ($r -is [string]) { $r = Protect-Text $r }
        return $r
    } catch {
        [void]$script:Notes.Add("probe failed: $Name")
        return $null
    }
}

# Run "<exe> <args>" with a 10 s timeout in a background job; first output line or $null.
function Get-ToolVersion {
    param([string]$Exe, [string[]]$ToolArgs = @('--version'))
    $cmd = Get-Command $Exe -ErrorAction SilentlyContinue | Select-Object -First 1
    if (-not $cmd) { return $null }
    $job = Start-Job -ScriptBlock {
        param($p, $a)
        $ErrorActionPreference = 'Continue'
        (& $p @a 2>&1 | Select-Object -First 1 | Out-String)
    } -ArgumentList $cmd.Source, (, $ToolArgs)
    try {
        if (Wait-Job $job -Timeout 10) {
            $out = Receive-Job $job
            $line = (Protect-Text $out)
            if ($line) { return $line }
            [void]$script:Notes.Add("$Exe : no version output")
            return $null
        }
        [void]$script:Notes.Add("$Exe : timed out after 10 s")
        return $null
    } finally {
        Stop-Job $job -ErrorAction SilentlyContinue
        Remove-Job $job -Force -ErrorAction SilentlyContinue
    }
}

function Get-InstalledVersion {
    param([string]$NamePattern)
    $keys = @(
        'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\*',
        'HKLM:\Software\Microsoft\Windows\CurrentVersion\Uninstall\*',
        'HKLM:\Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall\*'
    )
    foreach ($k in $keys) {
        $hit = Get-ItemProperty -Path $k -ErrorAction SilentlyContinue |
            Where-Object { $_.DisplayName -like $NamePattern } | Select-Object -First 1
        if ($hit) { return [string]$hit.DisplayVersion }
    }
    return $null
}

# Run a native command that writes UTF-16LE and return its decoded text.
function Invoke-Utf16 {
    param([string]$Exe, [string[]]$ToolArgs)
    $old = [Console]::OutputEncoding
    try {
        [Console]::OutputEncoding = [System.Text.Encoding]::Unicode
        $out = & $Exe @ToolArgs 2>&1 | Out-String
        return ($out -replace "`0", '')
    } finally {
        [Console]::OutputEncoding = $old
    }
}

# ---- OS ----------------------------------------------------------------------
$os = Invoke-Probe 'os' {
    $cv = Get-ItemProperty 'HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion'
    $w = Get-CimInstance Win32_OperatingSystem
    [ordered]@{
        caption         = $w.Caption
        version         = $w.Version
        build_number    = [string]$cv.CurrentBuild
        ubr             = $cv.UBR
        display_version = $cv.DisplayVersion
        architecture    = $w.OSArchitecture
    }
}

# ---- Hardware ----------------------------------------------------------------
$hardware = Invoke-Probe 'hardware' {
    $cpu = @(Get-CimInstance Win32_Processor)[0]
    $ram = (Get-CimInstance Win32_ComputerSystem).TotalPhysicalMemory
    $gpus = @(Get-CimInstance Win32_VideoController | ForEach-Object {
        [ordered]@{ name = $_.Name; driver_version = $_.DriverVersion }
    })
    $displays = @(Get-CimInstance Win32_VideoController | ForEach-Object {
        [ordered]@{
            controller         = $_.Name
            refresh_rate_hz    = $_.CurrentRefreshRate
            resolution_h       = $_.CurrentHorizontalResolution
            resolution_v       = $_.CurrentVerticalResolution
        }
    })
    [ordered]@{
        cpu_name           = $cpu.Name.Trim()
        cores              = $cpu.NumberOfCores
        logical_processors = $cpu.NumberOfLogicalProcessors
        total_ram_gb       = [math]::Round($ram / 1GB, 2)
        gpus               = $gpus
        displays           = $displays
    }
}

# ---- Power -------------------------------------------------------------------
$power = Invoke-Probe 'power' {
    $scheme = $null
    $raw = (& powercfg /getactivescheme 2>&1 | Out-String)
    if ($raw -match '\(([^)]+)\)') { $scheme = $Matches[1] }
    $bat = @(Get-CimInstance Win32_Battery -ErrorAction SilentlyContinue)
    $source = 'ac_no_battery'
    if ($bat.Count -gt 0) {
        # BatteryStatus 1 = discharging (on battery); others imply external power.
        if ($bat[0].BatteryStatus -eq 1) { $source = 'battery' } else { $source = 'ac' }
    }
    [ordered]@{ active_scheme = $scheme; power_source = $source }
}

# ---- Defender ----------------------------------------------------------------
$defender = Invoke-Probe 'defender' { (Get-MpComputerStatus).RealTimeProtectionEnabled }

# ---- WSL ---------------------------------------------------------------------
$wsl = Invoke-Probe 'wsl' {
    $verText = $null
    try { $verText = Protect-Text (Invoke-Utf16 'wsl.exe' @('--version')) } catch { [void]$script:Notes.Add('wsl --version failed') }
    $versions = $null
    if ($verText) {
        $versions = [ordered]@{}
        foreach ($l in ($verText -split "`r?`n")) {
            if ($l -match '^\s*([^:]+?)\s*:\s*(.+?)\s*$') { $versions[$Matches[1]] = $Matches[2] }
        }
    }
    $distros = @()
    try {
        $lv = Invoke-Utf16 'wsl.exe' @('-l', '-v')
        $lines = @($lv -split "`r?`n" | Where-Object { $_.Trim() -ne '' })
        foreach ($l in ($lines | Select-Object -Skip 1)) {
            $t = ($l -replace '^\s*\*?\s*', '') -split '\s+'
            if ($t.Count -ge 3) {
                $distros += [ordered]@{ name = $t[0]; state = $t[1]; version = $t[2] }
            }
        }
    } catch { [void]$script:Notes.Add('wsl -l -v failed') }
    $cfg = $null
    $cfgPath = Join-Path $env:USERPROFILE '.wslconfig'
    if (Test-Path $cfgPath) {
        $cfg = [ordered]@{}
        $section = ''
        foreach ($l in (Get-Content $cfgPath)) {
            $l = ($l -replace '[#;].*$', '').Trim()
            if (-not $l) { continue }
            if ($l -match '^\[(.+)\]$') { $section = $Matches[1]; continue }
            if ($l -match '^([^=]+?)\s*=\s*(.*)$') {
                $v = $Matches[2]
                # Values that are paths may embed the user profile: redact.
                if ($v -match '[\\/]') { $v = '<path-redacted>' }
                $cfg[($section + '.' + $Matches[1])] = $v
            }
        }
    }
    [ordered]@{ version_info = $versions; distros = $distros; wslconfig = $cfg }
}

# ---- Terminals ---------------------------------------------------------------
$terminals = [ordered]@{
    windows_terminal = Invoke-Probe 'windows_terminal' {
        $p = Get-AppxPackage 'Microsoft.WindowsTerminal*' | Select-Object -First 1
        if ($p) { [string]$p.Version } else { $null }
    }
    warp = Invoke-Probe 'warp' { Get-InstalledVersion 'Warp*' }
    vscode = Invoke-Probe 'vscode' { Get-InstalledVersion 'Microsoft Visual Studio Code*' }
}

# ---- Shells and runtimes -----------------------------------------------------
$runtimes = [ordered]@{
    powershell = [string]$PSVersionTable.PSVersion
    pwsh       = Invoke-Probe 'pwsh' { Get-ToolVersion 'pwsh' }
    git        = Invoke-Probe 'git' { Get-ToolVersion 'git' }
    node       = Invoke-Probe 'node' { Get-ToolVersion 'node' }
}

# ---- Agents ------------------------------------------------------------------
$agents = [ordered]@{}
foreach ($a in @('claude', 'codex', 'qwen', 'opencode')) {
    $agents[$a] = Invoke-Probe "agent:$a" { Get-ToolVersion $a }
}

# ---- Output ------------------------------------------------------------------
$result = [ordered]@{
    schema        = 'menel-inventory/1'
    side          = 'windows'
    collected_utc = (Get-Date).ToUniversalTime().ToString('yyyy-MM-ddTHH:mm:ssZ')
    privacy       = 'No username, computer name, user-profile path, serial number, MAC/IP address or license key is collected.'
    os            = $os
    hardware      = $hardware
    power         = $power
    defender_realtime_protection = $defender
    wsl           = $wsl
    terminals     = $terminals
    runtimes      = $runtimes
    agents        = $agents
    notes         = @($script:Notes)
}

if (-not (Test-Path $OutDir)) { [void](New-Item -ItemType Directory -Path $OutDir -Force) }
$file = Join-Path $OutDir ('inventory-windows-{0}.json' -f (Get-Date -Format 'yyyyMMdd-HHmmss'))
$json = $result | ConvertTo-Json -Depth 6
[System.IO.File]::WriteAllText($file, $json, (New-Object System.Text.UTF8Encoding($false)))
Write-Output $file
