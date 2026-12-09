# SRI Uninstaller â€” end-to-end leftover detection test
# Runs entirely from PowerShell without the GUI.
# Exercises the same paths that scan_leftovers and snapshot::diff_leftovers check.
#
# Usage:  powershell -ExecutionPolicy Bypass -File run-test.ps1

$ErrorActionPreference = "Stop"
$pass = 0
$fail = 0
$issues = @()

function ok   { param($msg) Write-Host "  PASS  $msg" -ForegroundColor Green; $script:pass++ }
function fail { param($msg) Write-Host "  FAIL  $msg" -ForegroundColor Red;   $script:fail++; $script:issues += $msg }
function section { param($t) Write-Host "`n=== $t ===" -ForegroundColor Cyan }

# â”€â”€â”€ 0. Fresh install â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€
section "0 Â· Install"
$scriptDir = Split-Path -Parent $MyInvocation.MyCommand.Path
& "$scriptDir\test-install.ps1" -Quiet
Write-Host "  test-install.ps1 ran"

# â”€â”€â”€ 1. Verify all 7 entries were created â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€
section "1 Â· Before-state (all entries must exist)"

$checks = @(
    @{ label="REG HKCU\SOFTWARE\TestApp";              test={ Test-Path "HKCU:\SOFTWARE\TestApp" } },
    @{ label="REG HKCU\SOFTWARE\TestCorp\TestApp";     test={ Test-Path "HKCU:\SOFTWARE\TestCorp\TestApp" } },
    @{ label="REG Run\TestApp value";                  test={ $r = Get-ItemProperty "HKCU:\SOFTWARE\Microsoft\Windows\CurrentVersion\Run" -EA SilentlyContinue; $null -ne $r.TestApp } },
    @{ label="REG Uninstall\TestApp.TestCorp";         test={ Test-Path "HKCU:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\TestApp.TestCorp" } },
    @{ label="DIR LocalAppData\TestApp";               test={ Test-Path "$env:LOCALAPPDATA\TestApp" } },
    @{ label="DIR AppData\TestCorp\TestApp";           test={ Test-Path "$env:APPDATA\TestCorp\TestApp" } },
    @{ label="DIR ProgramData\TestApp";                test={ Test-Path "$env:PROGRAMDATA\TestApp" } }
)
foreach ($c in $checks) {
    if (& $c.test) { ok $c.label } else { fail "MISSING: $($c.label)" }
}

# â”€â”€â”€ 2. Simulate scan_leftovers BEFORE uninstall â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€
section "2 Â· Scan for leftovers BEFORE uninstall (should find 0 actionable)"
# scan_leftovers matches by app name against SOFTWARE keys and known dirs.
# Before uninstall the app is still installed â€” scan would still find leftover
# candidates (registry keys under SOFTWARE matching "testapp" / "testcorp").
# We just capture the before-state for comparison.

$beforeReg = @()
$beforeFs  = @()

# Mirror snapshot.rs capture_registry: enumerate SOFTWARE 1+2 levels
$swPaths = @(
    @{ root="HKCU"; base="SOFTWARE" }
)
function Collect-RegSnapshot { param($root, $base)
    $entries = @()
    Get-ChildItem "${root}:\${base}" -EA SilentlyContinue | ForEach-Object {
        $l1 = $_.PSChildName
        $entries += "$root\$base\$l1"
        Get-ChildItem "${root}:\${base}\${l1}" -EA SilentlyContinue | ForEach-Object {
            $entries += "$root\$base\$l1\$($_.PSChildName)"
        }
    }
    # Run values
    $runPath = "${root}:\SOFTWARE\Microsoft\Windows\CurrentVersion\Run"
    $runVals = Get-ItemProperty $runPath -EA SilentlyContinue
    if ($runVals) {
        $runVals.PSObject.Properties | Where-Object { $_.Name -notmatch '^PS' } | ForEach-Object {
            $entries += "$root\SOFTWARE\Microsoft\Windows\CurrentVersion\Run\$($_.Name)"
        }
    }
    return $entries
}
$beforeReg += Collect-RegSnapshot "HKCU" "SOFTWARE"
# Mirror snapshot.rs capture_filesystem: APPDATA depth â‰¤ 3, PROGRAMDATA depth â‰¤ 2
function Get-FsEntries { param($base, $depth)
    if (-not (Test-Path $base)) { return }
    Get-ChildItem $base -Recurse -Depth ($depth-1) -Force -EA SilentlyContinue | ForEach-Object { $_.FullName }
}
$beforeFs += Get-FsEntries $env:APPDATA 3
$beforeFs += Get-FsEntries $env:LOCALAPPDATA 3
$beforeFs += Get-FsEntries $env:PROGRAMDATA 2
Write-Host "  Before snapshot: $($beforeReg.Count) reg keys, $($beforeFs.Count) fs entries"

# â”€â”€â”€ 3. Run uninstaller â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€
section "3 Â· Run test-uninstall.ps1"
& "$scriptDir\test-uninstall.ps1" -Quiet
Write-Host "  test-uninstall.ps1 ran"

# â”€â”€â”€ 4. Expected leftovers ground truth â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€
section "4 Â· After-state (leftovers must still exist, cleaned must be gone)"

$mustExist = @(
    @{ label="LEFTOVER #1  HKCU\SOFTWARE\TestCorp\TestApp"; test={ Test-Path "HKCU:\SOFTWARE\TestCorp\TestApp" } },
    @{ label="LEFTOVER #2  Run\TestApp";                    test={ $r = Get-ItemProperty "HKCU:\SOFTWARE\Microsoft\Windows\CurrentVersion\Run" -EA SilentlyContinue; $null -ne $r.TestApp } },
    @{ label="LEFTOVER #3  AppData\TestCorp\TestApp";       test={ Test-Path "$env:APPDATA\TestCorp\TestApp" } },
    @{ label="LEFTOVER #4  ProgramData\TestApp";            test={ Test-Path "$env:PROGRAMDATA\TestApp" } }
)
$mustBeGone = @(
    @{ label="CLEANED      HKCU\SOFTWARE\TestApp";          test={ -not (Test-Path "HKCU:\SOFTWARE\TestApp") } },
    @{ label="CLEANED      Uninstall\TestApp.TestCorp";     test={ -not (Test-Path "HKCU:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\TestApp.TestCorp") } },
    @{ label="CLEANED      LocalAppData\TestApp";           test={ -not (Test-Path "$env:LOCALAPPDATA\TestApp") } }
)
foreach ($c in ($mustExist + $mustBeGone)) {
    if (& $c.test) { ok $c.label } else { fail $c.label }
}

# â”€â”€â”€ 5. Rule-based scanner simulation â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€
section "5 Â· Rule-based scan_leftovers simulation"
# Mirrors the exact logic in lib.rs scan_leftovers:
# - Enumerate SOFTWARE keys, match normalize(key) against normalize("testapp") / normalize("testcorp")
# - Check AppData dirs by safe_dirname("TestApp") = "TestApp"

$appName   = "TestApp"
$publisher = "TestCorp"
$nameNorm  = ($appName.ToLower() -replace '[^a-z0-9]', '')
$pubNorm   = ($publisher.ToLower() -replace '[^a-z0-9]', '')

$ruleResults = @()

# SOFTWARE keys HKCU
Get-ChildItem "HKCU:\SOFTWARE" -EA SilentlyContinue | ForEach-Object {
    $kn = ($_.PSChildName.ToLower() -replace '[^a-z0-9]', '')
    if ($kn.Length -ge 3 -and ($kn -eq $nameNorm -or $kn.StartsWith($nameNorm) -or $nameNorm.StartsWith($kn) -or
                                $kn -eq $pubNorm  -or $kn.StartsWith($pubNorm)  -or $pubNorm.StartsWith($kn))) {
        $ruleResults += "REG  HKCU\SOFTWARE\$($_.PSChildName)"
    }
}
# Run values HKCU
$runVals = Get-ItemProperty "HKCU:\SOFTWARE\Microsoft\Windows\CurrentVersion\Run" -EA SilentlyContinue
if ($runVals) {
    $runVals.PSObject.Properties | Where-Object { $_.Name -ne 'PSPath' -and $_.Name -ne 'PSParentPath' -and $_.Name -ne 'PSChildName' -and $_.Name -ne 'PSProvider' -and $_.Name -ne 'PSDrive' } | ForEach-Object {
        $vn = ($_.Name.ToLower() -replace '[^a-z0-9]', '')
        if ($nameNorm.Length -ge 3 -and ($vn -like "*$nameNorm*" -or $nameNorm -like "*$vn*")) {
            $ruleResults += "REG  HKCU\...\Run\$($_.Name)"
        }
    }
}
# Filesystem: AppName direct + PublisherName\AppName nested (mirrors updated lib.rs)
foreach ($dir in @("$env:APPDATA\TestApp", "$env:LOCALAPPDATA\TestApp", "$env:PROGRAMDATA\TestApp")) {
    if (Test-Path $dir) { $ruleResults += "DIR  $dir" }
}
# Nested publisher folder: AppData\TestCorp\TestApp
foreach ($env_base in @($env:APPDATA, $env:LOCALAPPDATA, $env:PROGRAMDATA)) {
    $nested = "$env_base\TestCorp\TestApp"
    $pubDir = "$env_base\TestCorp"
    if (Test-Path $nested)      { $ruleResults += "DIR  $nested" }
    elseif (Test-Path $pubDir)  { $ruleResults += "DIR  $pubDir" }
}

Write-Host "  Rule-based scan found $($ruleResults.Count) items:"
foreach ($r in $ruleResults) { Write-Host "    $r" }

$expected = @("testcorp", "testapp", "run")  # partial match check
$ruleFound_1 = $ruleResults | Where-Object { $_ -like "*TestCorp*" }
$ruleFound_2 = $ruleResults | Where-Object { $_ -like "*Run*TestApp*" -or $_ -like "*TestApp*Run*" }
$ruleFound_3 = $ruleResults | Where-Object { $_ -like "*AppData*TestCorp*" -or $_ -like "*TestCorp*TestApp*" }
$ruleFound_4 = $ruleResults | Where-Object { $_ -like "*ProgramData*TestApp*" }

if ($ruleFound_1) { ok "Rule-based finds LEFTOVER #1 (HKCU\SOFTWARE\TestCorp)" } else { fail "Rule-based MISSES LEFTOVER #1 (HKCU\SOFTWARE\TestCorp\TestApp)" }
if ($ruleFound_2) { ok "Rule-based finds LEFTOVER #2 (Run\TestApp)" }             else { fail "Rule-based MISSES LEFTOVER #2 (Run\TestApp)" }
if ($ruleFound_3) { ok "Rule-based finds LEFTOVER #3 (AppData\TestCorp\TestApp)" } else { fail "Rule-based MISSES LEFTOVER #3 (AppData\TestCorp\TestApp)" }
if ($ruleFound_4) { ok "Rule-based finds LEFTOVER #4 (ProgramData\TestApp)" }     else { fail "Rule-based MISSES LEFTOVER #4 (ProgramData\TestApp)" }

# â”€â”€â”€ 6. Snapshot diff simulation â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€
section "6 Â· Snapshot diff simulation"

$afterReg = @()
$afterFs  = @()
$afterReg += Collect-RegSnapshot "HKCU" "SOFTWARE"
$afterFs += Get-FsEntries $env:APPDATA 3
$afterFs += Get-FsEntries $env:LOCALAPPDATA 3
$afterFs += Get-FsEntries $env:PROGRAMDATA 2

Write-Host "  After snapshot: $($afterReg.Count) reg keys, $($afterFs.Count) fs entries"

# Intersection: survived the uninstall
$survivedReg = $beforeReg | Where-Object { $afterReg -contains $_ }
$survivedFs  = $beforeFs  | Where-Object { $afterFs  -contains $_ }

# Filter by app name (mirror snapshot.rs matches_app)
$diffReg = $survivedReg | Where-Object {
    $leaf = ($_ -split '\\')[-1]
    $ln = ($leaf.ToLower() -replace '[^a-z0-9]','')
    $fn = ($_.ToLower()   -replace '[^a-z0-9]','')
    ($ln -like "*$nameNorm*") -or ($fn -like "*$nameNorm*") -or
    ($ln -like "*$pubNorm*")  -or ($fn -like "*$pubNorm*")
}
$diffFs = $survivedFs | Where-Object {
    $parts = $_ -split '[/\\]'
    $parts | Where-Object { $n = ($_.ToLower() -replace '[^a-z0-9]',''); ($n -like "*$nameNorm*") -or ($n -like "*$pubNorm*") } | Select-Object -First 1
}

Write-Host "  Snapshot diff found:"
Write-Host "    Registry: $($diffReg.Count) survived+matched items"
foreach ($r in $diffReg | Select-Object -First 10) { Write-Host "      $r" }
Write-Host "    Filesystem: $($diffFs.Count) survived+matched items"
foreach ($f in $diffFs | Select-Object -First 10) { Write-Host "      $f" }

$diffFound_1 = $diffReg | Where-Object { $_ -like "*TestCorp*" }
$diffFound_2 = $diffReg | Where-Object { $_ -like "*Run*" }
$diffFound_3 = $diffFs  | Where-Object { $_ -like "*TestCorp*" -or $_ -like "*AppData*TestApp*" }
$diffFound_4 = $diffFs  | Where-Object { $_ -like "*ProgramData*TestApp*" }

if ($diffFound_1) { ok "Snapshot diff finds LEFTOVER #1 (TestCorp registry key)" } else { fail "Snapshot diff MISSES LEFTOVER #1 (TestCorp registry key)" }
if ($diffFound_2) { ok "Snapshot diff finds LEFTOVER #2 (Run value)" }             else { fail "Snapshot diff MISSES LEFTOVER #2 (Run value)" }
if ($diffFound_3) { ok "Snapshot diff finds LEFTOVER #3 (AppData\TestCorp)" }      else { fail "Snapshot diff MISSES LEFTOVER #3 (AppData\TestCorp)" }
if ($diffFound_4) { ok "Snapshot diff finds LEFTOVER #4 (ProgramData\TestApp)" }   else { fail "Snapshot diff MISSES LEFTOVER #4 (ProgramData\TestApp)" }

# â”€â”€â”€ 7. Cleanup prompt â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€
section "7 Â· Summary"
Write-Host ""
Write-Host "  PASSED: $pass" -ForegroundColor Green
if ($fail -gt 0) {
    Write-Host "  FAILED: $fail" -ForegroundColor Red
    foreach ($i in $issues) { Write-Host "    - $i" -ForegroundColor Red }
} else {
    Write-Host "  All checks passed." -ForegroundColor Green
}

Write-Host ""
Write-Host "  Leftovers still on disk. Run test-cleanup.ps1 to remove them." -ForegroundColor Yellow

