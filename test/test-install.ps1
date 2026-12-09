# SRI Uninstaller â€” test installation script
# Creates registry keys + filesystem entries that a real app would create.
# The paired test-uninstall.ps1 deliberately leaves some of them behind
# so we can verify SRI finds exactly the right leftovers.
#
# App identity:  TestApp  /  publisher: TestCorp
# Uninstall key: HKCU\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\TestApp.TestCorp

param(
    [switch]$Quiet
)

$appName    = "TestApp"
$publisher  = "TestCorp"
$version    = "1.0.0"
$uninstKey  = "HKCU:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\TestApp.TestCorp"
$scriptDir  = Split-Path -Parent $MyInvocation.MyCommand.Path
$uninstPath = "powershell.exe -ExecutionPolicy Bypass -File `"$scriptDir\test-uninstall.ps1`""

# â”€â”€ Registry entries â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€

# 1. Main SOFTWARE key  (will be CLEANED by test-uninstall)
New-Item -Path "HKCU:\SOFTWARE\TestApp" -Force | Out-Null
Set-ItemProperty "HKCU:\SOFTWARE\TestApp" -Name "InstallDir" -Value "C:\TestApp"
Set-ItemProperty "HKCU:\SOFTWARE\TestApp" -Name "Version"    -Value $version

# 2. Nested company\product key  (will be LEFT BEHIND â€” leftover #1)
New-Item -Path "HKCU:\SOFTWARE\TestCorp\TestApp" -Force | Out-Null
Set-ItemProperty "HKCU:\SOFTWARE\TestCorp\TestApp" -Name "DataPath" -Value "%APPDATA%\TestCorp\TestApp"

# 3. Startup / Run value  (will be LEFT BEHIND â€” leftover #2)
$runPath = "HKCU:\SOFTWARE\Microsoft\Windows\CurrentVersion\Run"
Set-ItemProperty -Path $runPath -Name "TestApp" -Value "C:\TestApp\testapp.exe --startup"

# 4. Uninstall entry (will be CLEANED by test-uninstall)
New-Item -Path $uninstKey -Force | Out-Null
Set-ItemProperty $uninstKey -Name "DisplayName"     -Value $appName
Set-ItemProperty $uninstKey -Name "Publisher"       -Value $publisher
Set-ItemProperty $uninstKey -Name "DisplayVersion"  -Value $version
Set-ItemProperty $uninstKey -Name "UninstallString" -Value $uninstPath
Set-ItemProperty $uninstKey -Name "EstimatedSize"   -Value 2048 -Type DWord
Set-ItemProperty $uninstKey -Name "InstallLocation" -Value "$env:LOCALAPPDATA\TestApp"
Set-ItemProperty $uninstKey -Name "DisplayIcon"     -Value "C:\Windows\System32\msiexec.exe"

# â”€â”€ Filesystem entries â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€

# 5. %LOCALAPPDATA%\TestApp\  (will be CLEANED by test-uninstall)
$localDir = "$env:LOCALAPPDATA\TestApp"
New-Item -ItemType Directory -Path $localDir -Force | Out-Null
"config data"    | Set-Content "$localDir\config.json"
"cache data"     | Set-Content "$localDir\cache.bin"

# 6. %APPDATA%\TestCorp\TestApp\  (will be LEFT BEHIND â€” leftover #3)
$roamDir = "$env:APPDATA\TestCorp\TestApp"
New-Item -ItemType Directory -Path $roamDir -Force | Out-Null
"user preferences"  | Set-Content "$roamDir\prefs.json"
"saved state"       | Set-Content "$roamDir\state.dat"

# 7. %PROGRAMDATA%\TestApp\  (will be LEFT BEHIND â€” leftover #4)
$progDataDir = "$env:PROGRAMDATA\TestApp"
New-Item -ItemType Directory -Path $progDataDir -Force | Out-Null
"shared data"    | Set-Content "$progDataDir\shared.db"
"license file"   | Set-Content "$progDataDir\license.lic"

if (-not $Quiet) {
    Write-Host ""
    Write-Host "TestApp installed. Entries created:" -ForegroundColor Cyan
    Write-Host "  [REG]  HKCU\SOFTWARE\TestApp                              <- will be cleaned"
    Write-Host "  [REG]  HKCU\SOFTWARE\TestCorp\TestApp                     <- LEFTOVER #1"
    Write-Host "  [REG]  HKCU\...\Run\TestApp                               <- LEFTOVER #2"
    Write-Host "  [REG]  HKCU\...\Uninstall\TestApp.TestCorp                <- will be cleaned"
    Write-Host "  [DIR]  $localDir           <- will be cleaned"
    Write-Host "  [DIR]  $roamDir     <- LEFTOVER #3"
    Write-Host "  [DIR]  $progDataDir             <- LEFTOVER #4"
    Write-Host ""
    Write-Host "Expected leftovers after uninstall: 4  (2 registry, 2 filesystem)" -ForegroundColor Yellow
    Write-Host ""
    Write-Host "Now open SRI Uninstaller, find 'TestApp', take a snapshot, then uninstall." -ForegroundColor Green
}

