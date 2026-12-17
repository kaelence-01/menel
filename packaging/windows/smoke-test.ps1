# Installs, upgrades and uninstalls MENEL-Setup.exe on a clean Windows machine (ADR-0011).
# Run by CI only: it changes the current user's profile and registry.
param(
    [Parameter(Mandatory)][string]$Setup,
    [string]$Version = '0.0.0',
    [switch]$CheckPath
)
$ErrorActionPreference = 'Stop'

function Check($cond, $msg) {
    if (-not $cond) { throw "FAILED: $msg" }
    Write-Host "ok: $msg"
}

function Invoke-Wait($file, $arguments) {
    $p = Start-Process $file -ArgumentList $arguments -PassThru
    if (-not $p.WaitForExit(600000)) {
        $p.Kill()
        throw "FAILED: $file did not finish within 10 minutes"
    }
    return $p.ExitCode
}

function Count-PathEntry($entry) {
    $path = (Get-Item HKCU:\Environment).GetValue('Path', '', 'DoNotExpandEnvironmentNames')
    return @($path -split ';' | Where-Object { $_ -ieq $entry }).Count
}

$dir = Join-Path $env:LOCALAPPDATA 'menel'
$bin = "$dir\bin"
$key = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\MENEL'
$lnk = "$env:APPDATA\Microsoft\Windows\Start Menu\Programs\MENEL.lnk"

Write-Host '1. clean machine'
Check (-not (Test-Path $bin)) "$bin does not exist yet (not a clean machine otherwise)"

function Assert-Installed {
    foreach ($f in 'bin\menel.exe', 'bin\menel-host.exe', 'bin\menel-cli.exe', 'uninstall.exe') {
        Check (Test-Path "$dir\$f") "$f is installed"
    }
    $guest = @(Get-ChildItem $dir -Recurse -Filter 'menel-guest' -ErrorAction SilentlyContinue)
    Check ($guest.Count -eq 0) 'menel-guest is not left under the install folder'
}

Write-Host '2. silent install'
Check ((Invoke-Wait $Setup '/S') -eq 0) 'setup exits 0'

Write-Host '3. installed files'
Assert-Installed

Write-Host '4. uninstall key'
$k = Get-ItemProperty $key
Check ($k.DisplayName -eq 'MENEL') 'DisplayName is MENEL'
Check ($k.DisplayVersion -eq $Version) "DisplayVersion is $Version"
Check ($k.UninstallString -like '*uninstall.exe*') 'UninstallString points to uninstall.exe'

Write-Host '5. Start menu shortcut'
Check (Test-Path $lnk) 'Start menu shortcut exists'

if ($CheckPath) {
    Write-Host '6. user Path'
    Check ((Count-PathEntry $bin) -eq 1) "Path holds $bin once"
    Check ((Get-Item HKCU:\Environment).GetValueKind('Path') -eq 'ExpandString') 'Path stays REG_EXPAND_SZ'
}

Write-Host '7. install over the existing one'
Check ((Invoke-Wait $Setup '/S') -eq 0) 'second setup exits 0'
Assert-Installed
if ($CheckPath) {
    Check ((Count-PathEntry $bin) -eq 1) "Path still holds $bin once"
}

Write-Host '8. host data'
Set-Content -Path "$dir\state.json" -Value '{}'
# What an interrupted in-app update leaves; the uninstaller must still remove `bin`.
Set-Content -Path "$bin\menel.exe.1.new" -Value ''

Write-Host '9. silent uninstall'
Check ((Invoke-Wait "$dir\uninstall.exe" @('/S', "_?=$dir")) -eq 0) 'uninstaller exits 0'

Write-Host '10. after uninstall'
Check (-not (Test-Path $bin)) 'bin folder is gone'
Check (-not (Test-Path $key)) 'uninstall key is gone'
Check (-not (Test-Path $lnk)) 'Start menu shortcut is gone'
Check (Test-Path "$dir\state.json") 'state.json is kept'
if ($CheckPath) {
    Check ((Count-PathEntry $bin) -eq 0) 'Path no longer holds the entry'
}

Write-Host '11. cleanup'
Remove-Item "$dir\uninstall.exe" -Force -ErrorAction SilentlyContinue
Write-Host 'setup smoke test passed'
