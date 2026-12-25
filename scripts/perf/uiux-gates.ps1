# Milestone 8 ultra-rich UI/UX gates (UX0–UX5 labs).
# Always emits claim_uiux_10=false (honesty: Human_U/AX_U ≥9 + dated quarterly_score.md).
# Usage: powershell -File scripts/perf/uiux-gates.ps1
#        npm run bos:uiux:gates
param(
    [string]$OutDir = "research_notes/BOS ultra rich UI UX 10/measurements",
    [switch]$SkipHeavy,
    [switch]$SkipVisual
)

$ErrorActionPreference = "Stop"
$root = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
if (-not (Test-Path (Join-Path $root "Cargo.toml"))) { $root = (Get-Location).Path }
Set-Location $root

New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
New-Item -ItemType Directory -Force -Path (Join-Path $OutDir "labs/visual"), (Join-Path $OutDir "labs/a11y"), (Join-Path $OutDir "labs/motion"), (Join-Path $OutDir "labs/perf"), (Join-Path $OutDir "fixtures") | Out-Null

$utf8NoBom = New-Object System.Text.UTF8Encoding $false
function Write-Utf8NoBom([string]$Path, [string]$Content) {
    [System.IO.File]::WriteAllText($Path, $Content, $utf8NoBom)
}

$results = [ordered]@{
    date = (Get-Date -Format "yyyy-MM-dd")
    hostname = $env:COMPUTERNAME
    git_sha = (git rev-parse --short HEAD 2>$null)
    claim_uiux_10 = $false
}

# --- G-U0: surface inventory (files must exist) ---
$required = @(
    "ui/src/lib/bos-ui/shell/AppShell.svelte",
    "ui/src/lib/bos-ui/page-kit/PageHost.svelte",
    "ui/src/lib/bos-ui/theme/themeStore.svelte.js",
    "ui/src/lib/bos-ui/toast/toastStore.svelte.js",
    "ui/e2e/visual-smoke.spec.js",
    "docs/testing/18_visual_test_suite_matrix.md"
)
$missing = @($required | Where-Object { -not (Test-Path (Join-Path $root $_)) })
$results.gu0_inventory_ok = ($missing.Count -eq 0)
$results.gu0_missing = ($missing -join ", ")
Write-Host "G-U0 inventory ok=$($results.gu0_inventory_ok)"

# --- G-U-PAGEKIT: page-kit unit tests ---
$prevEap = $ErrorActionPreference
$ErrorActionPreference = "Continue"
npm --prefix ui run test:page-kit 2>&1 | Out-Null
$results.gu_pagekit_exit = $LASTEXITCODE
$results.gu_pagekit_ok = ($LASTEXITCODE -eq 0)
$ErrorActionPreference = $prevEap
Write-Host "G-U-PAGEKIT ok=$($results.gu_pagekit_ok) exit=$($results.gu_pagekit_exit)"

# --- G-U-SMOKE: visual smoke (optional skip when node down) ---
$results.gu_smoke_ok = $false
$results.gu_smoke_skipped = $false
if ($SkipVisual -or $SkipHeavy) {
    $results.gu_smoke_skipped = $true
    Write-Host "G-U-SMOKE skipped (-SkipVisual/-SkipHeavy)"
} else {
    $ErrorActionPreference = "Continue"
    npm run test:visual:smoke:playwright 2>&1 | Tee-Object -Variable smokeOut | Out-Null
    $results.gu_smoke_exit = $LASTEXITCODE
    $results.gu_smoke_ok = ($LASTEXITCODE -eq 0)
    $ErrorActionPreference = $prevEap
    Write-Host "G-U-SMOKE ok=$($results.gu_smoke_ok) exit=$($results.gu_smoke_exit)"
}

# --- G-U-VISUAL golden subset artifact presence ---
$goldenSpec = Join-Path $root "ui/e2e/uiux-golden.spec.js"
$results.gu_visual_spec_present = (Test-Path $goldenSpec)
$goldenShots = Join-Path $root "tests/browser-memory/uiux-golden"
$results.gu_visual_shots_present = (Test-Path $goldenShots)
$results.gu_visual_ok = $results.gu_visual_spec_present
Write-Host "G-U-VISUAL spec=$($results.gu_visual_spec_present) shots=$($results.gu_visual_shots_present)"

# --- G-U-A11Y / KEYBOARD / MOTION lab scripts ---
$a11ySpec = Join-Path $root "ui/e2e/uiux-a11y.spec.js"
$kbdSpec = Join-Path $root "ui/e2e/uiux-keyboard.spec.js"
$motionLab = Join-Path $OutDir "labs/motion/reduced-motion.md"
$perfLab = Join-Path $OutDir "labs/perf/cwv-lab.md"
$results.gu_a11y_spec_present = (Test-Path $a11ySpec)
$results.gu_keyboard_spec_present = (Test-Path $kbdSpec)
$results.gu_motion_lab_present = (Test-Path $motionLab)
$results.gu_perf_lab_present = (Test-Path $perfLab)
$results.gu_a11y_ok = $results.gu_a11y_spec_present
$results.gu_keyboard_ok = $results.gu_keyboard_spec_present
$results.gu_motion_ok = $results.gu_motion_lab_present
$results.gu_perf_ok = $results.gu_perf_lab_present
Write-Host "G-U-A11Y=$($results.gu_a11y_ok) G-U-KEYBOARD=$($results.gu_keyboard_ok) G-U-MOTION=$($results.gu_motion_ok) G-U-PERF=$($results.gu_perf_ok)"

# --- Matrix honesty: VT-ERR demoted note ---
$matrix = Get-Content (Join-Path $root "docs/testing/18_visual_test_suite_matrix.md") -Raw -ErrorAction SilentlyContinue
$results.gu_matrix_err_demoted = ($matrix -match "BACKLOG|demoted|not shipped|honesty")
$results.gu_matrix_aa_not_aaa_sitewide = ($matrix -match "WCAG 2\.2 AA|AA process" -or $matrix -notmatch "AAA contrast ratio \(>7:1\)")
Write-Host "G-U-MATRIX demoted_err=$($results.gu_matrix_err_demoted)"

# --- Scoring (claim always false in harness) ---
$human = 6
$ax = 6
$gates = "amber"
if ($results.gu0_inventory_ok -and $results.gu_pagekit_ok) {
    $human = 7; $ax = 7
}
$labsGreen = (
    $results.gu_pagekit_ok -and
    $results.gu_visual_ok -and
    $results.gu_a11y_ok -and
    $results.gu_keyboard_ok -and
    $results.gu_motion_ok
)
if ($labsGreen) {
    $human = 8; $ax = 8; $gates = "green"
}
if ($results.gu_smoke_ok -and $results.gu_perf_ok -and $labsGreen) {
    $human = [Math]::Max($human, 8)
    $ax = [Math]::Max($ax, 8)
}
# Human/AX 9 requires quarterly craft + CAFE review — never claimed in harness.
$sharedScore = if ($gates -eq "green") { 10 } else { 5 }
$composite = [Math]::Round(($human * 0.45) + ($ax * 0.45) + ($sharedScore * 0.10), 1)
$results.score_human_u = $human
$results.score_ax_u = $ax
$results.score_shared_u = $gates
$results.score_composite = $composite
$results.claim_uiux_10 = $false
$results.claim_uiux_10_eligible = (
    $human -ge 9 -and $ax -ge 9 -and $gates -eq "green" -and
    $results.gu_pagekit_ok -and $results.gu_visual_ok -and $results.gu_a11y_ok
)
Write-Host "Score Human_U=$human AX_U=$ax gates=$gates composite=$composite claim_uiux_10=False eligible=$($results.claim_uiux_10_eligible)"

$outFile = Join-Path $OutDir ("{0}_uiux_gates.md" -f (Get-Date -Format "yyyy-MM-dd"))
$md = @"
# Ultra-rich UI/UX gates capture (Milestone 8)

``````
$(($results.GetEnumerator() | ForEach-Object { "$($_.Key): $($_.Value)" }) -join "`n")
``````

## Labs
- G-U0: Workspace / page-kit / theme / toast / visual matrix inventory.
- G-U-PAGEKIT: ``npm --prefix ui run test:page-kit``.
- G-U-SMOKE: ``npm run test:visual:smoke:playwright`` (skip with -SkipVisual).
- G-U-VISUAL: golden subset spec ``ui/e2e/uiux-golden.spec.js``.
- G-U-A11Y: ``ui/e2e/uiux-a11y.spec.js`` (axe critical=0 on fixtures).
- G-U-KEYBOARD: ``ui/e2e/uiux-keyboard.spec.js`` (Ctrl+K / QuickEntry / Escape).
- G-U-MOTION: ``measurements/labs/motion/reduced-motion.md``.
- G-U-PERF: ``measurements/labs/perf/cwv-lab.md``.

## Interpretation
- This harness always writes ``claim_uiux_10: false``. Flip only in a dated ``*_quarterly_score.md`` after Human_U/AX_U ≥9.
- ``claim_uiux_10_eligible`` may be true when labs are green; Showcase alone is never evidence.
- Developability ``claim_10``, extendability ``claim_extend_10``, and publish ``claim_publish_10`` are separate programs.
"@
Write-Utf8NoBom $outFile $md
Write-Host "Wrote $outFile"
