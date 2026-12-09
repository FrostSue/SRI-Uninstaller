# Remove all TestApp test artifacts (run after testing is complete)

if (Test-Path "HKCU:\SOFTWARE\TestApp")            { Remove-Item "HKCU:\SOFTWARE\TestApp" -Recurse -Force }
if (Test-Path "HKCU:\SOFTWARE\TestCorp")           { Remove-Item "HKCU:\SOFTWARE\TestCorp" -Recurse -Force }
if (Test-Path "HKCU:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\TestApp.TestCorp") {
    Remove-Item "HKCU:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\TestApp.TestCorp" -Recurse -Force
}
$run = "HKCU:\SOFTWARE\Microsoft\Windows\CurrentVersion\Run"
if ((Get-ItemProperty $run -EA SilentlyContinue).TestApp) {
    Remove-ItemProperty $run -Name "TestApp" -Force
}
if (Test-Path "$env:LOCALAPPDATA\TestApp")  { Remove-Item "$env:LOCALAPPDATA\TestApp"  -Recurse -Force }
if (Test-Path "$env:APPDATA\TestCorp")      { Remove-Item "$env:APPDATA\TestCorp"      -Recurse -Force }
if (Test-Path "$env:PROGRAMDATA\TestApp")   { Remove-Item "$env:PROGRAMDATA\TestApp"   -Recurse -Force }

Write-Host "All TestApp test artifacts removed." -ForegroundColor Green
