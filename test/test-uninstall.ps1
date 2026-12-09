# SRI Uninstaller - test uninstall script
# Simulates an INCOMPLETE uninstaller: cleans some entries, deliberately leaves others.
# Run this via SRI Uninstaller's "Uninstall" button (or directly) to test leftover detection.
#
# CLEANED  (should NOT appear in SRI's scan results)
#   HKCU\SOFTWARE\TestApp
#   HKCU\...\Uninstall\TestApp.TestCorp
#   %LOCALAPPDATA%\TestApp\
#
# LEFT BEHIND  (SHOULD appear in SRI's scan results)
#   HKCU\SOFTWARE\TestCorp\TestApp                   <- leftover #1
#   HKCU\...\Run\TestApp                             <- leftover #2
#   %APPDATA%\TestCorp\TestApp\                      <- leftover #3
#   %PROGRAMDATA%\TestApp\                           <- leftover #4

param(
    [switch]$Quiet
)

# ── Clean: main software key ───────────────────────────────────────────────────
if (Test-Path "HKCU:\SOFTWARE\TestApp") {
    Remove-Item "HKCU:\SOFTWARE\TestApp" -Recurse -Force
}

# ── Clean: uninstall entry ─────────────────────────────────────────────────────
$uninstKey = "HKCU:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\TestApp.TestCorp"
if (Test-Path $uninstKey) {
    Remove-Item $uninstKey -Recurse -Force
}

# ── Clean: local app data folder ──────────────────────────────────────────────
$localDir = "$env:LOCALAPPDATA\TestApp"
if (Test-Path $localDir) {
    Remove-Item $localDir -Recurse -Force
}

# ── NOT cleaned (intentional leftovers) ───────────────────────────────────────
# HKCU\SOFTWARE\TestCorp\TestApp   — left behind
# HKCU\...\Run\TestApp             — left behind
# %APPDATA%\TestCorp\TestApp\      — left behind
# %PROGRAMDATA%\TestApp\           — left behind

if (-not $Quiet) {
    Write-Host ""
    Write-Host "TestApp uninstalled (incomplete - intentional leftovers)." -ForegroundColor Cyan
    Write-Host ""
    Write-Host "Cleaned:" -ForegroundColor Green
    Write-Host "  HKCU\SOFTWARE\TestApp"
    Write-Host "  HKCU\...\Uninstall\TestApp.TestCorp"
    Write-Host "  $localDir"
    Write-Host ""
    Write-Host "Left behind (SRI should detect these):" -ForegroundColor Red
    Write-Host "  HKCU\SOFTWARE\TestCorp\TestApp"
    Write-Host "  HKCU\...\CurrentVersion\Run\TestApp"
    Write-Host "  $env:APPDATA\TestCorp\TestApp"
    Write-Host "  $env:PROGRAMDATA\TestApp"
    Write-Host ""
    Write-Host "Now use SRI to scan / compare snapshot." -ForegroundColor Yellow
}
