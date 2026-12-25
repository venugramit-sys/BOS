# Milestone 7c publish-updates gates (PU0–PU4 labs).
# Always emits claim_publish_10=false (honesty: Human_P/AX_P ≥9 + dated quarterly_score.md).
# Usage: powershell -File scripts/perf/publish-gates.ps1
param(
    [string]$Db = "postgres://postgres:postgres@127.0.0.1:5432/bos_publish_gates",
    [string]$ClusterUrl = "postgres://postgres:postgres@127.0.0.1:5432/postgres",
    [string]$OutDir = "research_notes/BOS easy publish updates 10/measurements",
    [switch]$SkipSign,
    [switch]$SkipHeavy
)

$ErrorActionPreference = "Stop"
$root = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
if (-not (Test-Path (Join-Path $root "Cargo.toml"))) { $root = (Get-Location).Path }
Set-Location $root

$boscCandidates = @(
    (Join-Path $root "target\debug\bosc.exe"),
    (Join-Path $root "target\release\bosc.exe")
) | Where-Object { Test-Path $_ } | Sort-Object { (Get-Item $_).LastWriteTime } -Descending
if (-not $boscCandidates) { throw "bosc.exe not found — run cargo build -p bosc-cli" }
$bosc = $boscCandidates[0]
Write-Host "Using $bosc"

New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
$utf8NoBom = New-Object System.Text.UTF8Encoding $false
function Write-Utf8NoBom([string]$Path, [string]$Content) {
    [System.IO.File]::WriteAllText($Path, $Content, $utf8NoBom)
}

$results = [ordered]@{
    date = (Get-Date -Format "yyyy-MM-dd")
    hostname = $env:COMPUTERNAME
    git_sha = (git rev-parse --short HEAD 2>$null)
    bosc = $bosc
    claim_publish_10 = $false
}

# --- G-P0: inventory of publish surface ---
$helpOut = & $bosc package --help 2>&1 | Out-String
$results.gp0_has_release = ($helpOut -match "(?m)^\s+release\b")
$results.gp0_has_uninstall = ($helpOut -match "(?m)^\s+uninstall\b")
$results.gp0_has_rollback = ($helpOut -match "(?m)^\s+rollback\b")
$installHelp = & $bosc package install --help 2>&1 | Out-String
$results.gp0_install_dry_run = ($installHelp -match "--dry-run")
$results.gp0_ok = ($results.gp0_has_release -and $results.gp0_has_uninstall -and $results.gp0_has_rollback -and $results.gp0_install_dry_run)
Write-Host "G-P0 inventory ok=$($results.gp0_ok) release=$($results.gp0_has_release) dry-run=$($results.gp0_install_dry_run)"

# Ensure scratch DB exists; clear prior lab package so dry-run/install stay additive
$prevEap = $ErrorActionPreference
$ErrorActionPreference = "Continue"
& $bosc create-db --name bos_publish_gates --cluster-url $ClusterUrl 2>&1 | Out-Null
& $bosc package uninstall demo.publish.lab --db $Db --allow-destructive 2>&1 | Out-Null
$ErrorActionPreference = $prevEap

# --- G-P1/G-P3/G-P4: bump → check → build → sign → preview → install ---
$labDir = Join-Path $root "packages\_dx_publish_lab"
if (Test-Path $labDir) { Remove-Item -Recurse -Force $labDir }
New-Item -ItemType Directory -Force -Path $labDir | Out-Null
Write-Utf8NoBom (Join-Path $labDir "bos.json") '{"package_id":"demo.publish.lab","name":"Publish Lab","version":"1.0.0","publisher":"BOS","dependencies":["bos.core"]}'
Write-Utf8NoBom (Join-Path $labDir "lab.bos") @'
table PublishLabItem {
    caption = "Publish Lab Item";
    code: String(20) { notNull = true; };
    description: String(100);
    primaryKey(code);
}
codeunit PublishLabUpgrade {
    procedure onUpgrade(fromVersion: String, toVersion: String) {
        // no-op data upgrade for gate lab
    }
}
'@

$gp1 = [Diagnostics.Stopwatch]::StartNew()
$ErrorActionPreference = "Continue"
& $bosc package check $labDir --deny-warnings 2>&1 | Out-Null
$results.gp2_check_exit = $LASTEXITCODE
& $bosc package build $labDir 2>&1 | Out-Null
$results.gp1_build_exit = $LASTEXITCODE
$bospkg = Join-Path $labDir "demo.publish.lab.bospkg"
# Prefer built artifact path from package id
$built = Get-ChildItem $labDir -Filter "*.bospkg" -ErrorAction SilentlyContinue | Select-Object -First 1
if ($built) { $bospkg = $built.FullName }

$signOk = $false
if (-not $SkipSign) {
    if ($env:BOS_PACKAGE_SIGNING_KEY) {
        & $bosc package sign $bospkg 2>&1 | Out-Null
        $signOk = ($LASTEXITCODE -eq 0)
    } else {
        # Ephemeral key for lab (hex 32 bytes)
        $bytes = New-Object byte[] 32
        [System.Security.Cryptography.RandomNumberGenerator]::Create().GetBytes($bytes)
        $hex = ($bytes | ForEach-Object { $_.ToString("x2") }) -join ""
        $env:BOS_PACKAGE_SIGNING_KEY = $hex
        & $bosc package sign $bospkg 2>&1 | Out-Null
        $signOk = ($LASTEXITCODE -eq 0)
    }
} else {
    $signOk = $true
}
$results.gp4_sign_ok = $signOk

& $bosc package install $bospkg --db $Db --dry-run 2>&1 | Out-Null
$results.gp3_preview_exit = $LASTEXITCODE
$results.gp3_preview_ok = ($LASTEXITCODE -eq 0)

& $bosc package install $bospkg --db $Db 2>&1 | Out-Null
$results.gp4_install_v1_exit = $LASTEXITCODE
$results.gp4_install_v1_ok = ($LASTEXITCODE -eq 0)

# Bump to 1.1.0 and release
Write-Utf8NoBom (Join-Path $labDir "bos.json") '{"package_id":"demo.publish.lab","name":"Publish Lab","version":"1.1.0","publisher":"BOS","dependencies":["bos.core"]}'
Write-Utf8NoBom (Join-Path $labDir "lab.bos") @'
table PublishLabItem {
    caption = "Publish Lab Item";
    code: String(20) { notNull = true; };
    description: String(100);
    note: String(50);
    primaryKey(code);
}
codeunit PublishLabUpgrade {
    procedure onUpgrade(fromVersion: String, toVersion: String) {
        // no-op data upgrade for gate lab
    }
}
'@
$baseline = $bospkg
$releaseArgs = @("package", "release", $labDir, "--db", $Db, "--baseline", $baseline)
if ($SkipSign) { $releaseArgs += "--skip-sign" }
& $bosc @releaseArgs 2>&1 | Out-Null
$results.gp1_release_exit = $LASTEXITCODE
$results.gp1_release_ok = ($LASTEXITCODE -eq 0)
$gp1.Stop()
$results.gp1_stopwatch_ms = $gp1.ElapsedMilliseconds
$results.gp1_under_10min = ($gp1.ElapsedMilliseconds -lt (10 * 60 * 1000))
Write-Host "G-P1 release ms=$($results.gp1_stopwatch_ms) ok=$($results.gp1_release_ok) preview_ok=$($results.gp3_preview_ok)"

# --- G-P6: rollback lab (vault prior version; schema contract needs --allow-destructive) ---
$rb = [Diagnostics.Stopwatch]::StartNew()
& $bosc package rollback demo.publish.lab --to 1.0.0 --db $Db --dry-run 2>&1 | Out-Null
$results.gp6_preview_exit = $LASTEXITCODE
# Preview may be preview_blocked (exit≠0) when shrinking schema — that is honest.
& $bosc package rollback demo.publish.lab --to 1.0.0 --db $Db --allow-destructive 2>&1 | Out-Null
$results.gp6_rollback_exit = $LASTEXITCODE
$results.gp6_rollback_ok = ($LASTEXITCODE -eq 0)
$rb.Stop()
$results.gp6_mttr_ms = $rb.ElapsedMilliseconds
Write-Host "G-P6 rollback ok=$($results.gp6_rollback_ok) mttr_ms=$($results.gp6_mttr_ms) preview_exit=$($results.gp6_preview_exit)"

# --- G-P7: CI-shaped check fails on intentional break ---
$badDir = Join-Path $root "packages\_dx_publish_bad"
if (Test-Path $badDir) { Remove-Item -Recurse -Force $badDir }
New-Item -ItemType Directory -Force -Path $badDir | Out-Null
Write-Utf8NoBom (Join-Path $badDir "bos.json") '{"package_id":"demo.publish.bad","name":"Bad","version":"1.0.0","publisher":"BOS","dependencies":["bos.core"]}'
Write-Utf8NoBom (Join-Path $badDir "bad.bos") "table BadNoPk { code: String(10); }"
$ErrorActionPreference = "Continue"
& $bosc package check $badDir --deny-warnings 2>&1 | Out-Null
$results.gp7_check_fails = ($LASTEXITCODE -ne 0)
$ErrorActionPreference = $prevEap
Write-Host "G-P7 CI check fails on bad pack=$($results.gp7_check_fails)"

# --- Scoring (claim always false in harness) ---
$human = 6
$ax = 6
$gates = "amber"
if ($results.gp0_ok -and $results.gp3_preview_ok) {
    $human = 7; $ax = 7
}
if ($results.gp1_release_ok -and $results.gp1_under_10min -and $results.gp4_sign_ok) {
    $human = 8; $ax = 8; $gates = "green"
}
if ($results.gp6_rollback_ok -and $results.gp7_check_fails) {
    $human = [Math]::Max($human, 8)
    $ax = [Math]::Max($ax, 8)
}
# Human/AX 9 requires Studio ship parity lab (G-P8) — not claimed here without UI evidence.
$results.gp8_studio_ship_noted = $false
$composite = [Math]::Round(($human * 0.45) + ($ax * 0.45) + ($(if ($gates -eq "green") { 10 } else { 5 }) * 0.10), 1)
$results.score_human_p = $human
$results.score_ax_p = $ax
$results.score_gates = $gates
$results.score_composite = $composite
$results.claim_publish_10 = $false
$results.claim_publish_10_eligible = ($human -ge 9 -and $ax -ge 9 -and $gates -eq "green" -and $results.gp1_release_ok -and $results.gp6_rollback_ok)
Write-Host "Score Human_P=$human AX_P=$ax gates=$gates composite=$composite claim_publish_10=False eligible=$($results.claim_publish_10_eligible)"

$outFile = Join-Path $OutDir ("{0}_publish_gates.md" -f (Get-Date -Format "yyyy-MM-dd"))
$md = @"
# Publish-updates gates capture (Milestone 7c)

``````
$(($results.GetEnumerator() | ForEach-Object { "$($_.Key): $($_.Value)" }) -join "`n")
``````

## Labs
- G-P0: CLI surface inventory (release / uninstall / rollback / install --dry-run).
- G-P1: stopwatch check→build→sign→preview→install / package release ≤10 min.
- G-P3: install --dry-run preview.
- G-P4: signed install path (ephemeral key when env unset).
- G-P6: vault rollback to prior version (schema non-undo warned).
- G-P7: CI-shaped package check fails on broken pack.

## Interpretation
- This harness always writes ``claim_publish_10: false``. Flip only in a dated ``*_quarterly_score.md`` after Human_P/AX_P ≥9.
- ``claim_publish_10_eligible`` may be true when labs are green; Studio ship parity still required for a honest 9+.
- Developability ``claim_10`` and extendability ``claim_extend_10`` are separate programs.
"@
Set-Content -Path $outFile -Value $md -Encoding utf8
Write-Host "Wrote $outFile"

Remove-Item -Recurse -Force $labDir, $badDir -ErrorAction SilentlyContinue
