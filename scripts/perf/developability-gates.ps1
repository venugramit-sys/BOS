# Milestone 7 developability gates: G0, HelloWorld path, seeded hint corpus, scoring snapshot.
# Usage: powershell -File scripts/perf/developability-gates.ps1
param(
    [string]$Db = "postgres://postgres:postgres@127.0.0.1:5432/bos_test",
    [string]$OutDir = "research_notes/BOS super easy developability/measurements"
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
$results = [ordered]@{
    date = (Get-Date -Format "yyyy-MM-dd")
    hostname = $env:COMPUTERNAME
    git_sha = (git rev-parse --short HEAD 2>$null)
    bosc = $bosc
}

# --- G0: test.procurement edit→check→build wall clock (install optional if DB up) ---
$g0 = [Diagnostics.Stopwatch]::StartNew()
& $bosc check packages/test.procurement | Out-Null
$checkMs = $g0.ElapsedMilliseconds
& $bosc package build packages/test.procurement -o packages/test.procurement/test.procurement.bospkg | Out-Null
$g0.Stop()
$results.g0_check_ms = $checkMs
$results.g0_check_build_ms = $g0.ElapsedMilliseconds
Write-Host "G0 check+build ms=$($results.g0_check_build_ms)"

# --- HelloWorld timed path (check + build + watch once) ---
$hw = [Diagnostics.Stopwatch]::StartNew()
& $bosc check packages/hello | Out-Null
& $bosc package build packages/hello -o packages/hello/hello.bospkg | Out-Null
try {
    & $bosc watch packages/hello --db $Db --once | Out-Null
    $results.hello_watch_ok = $true
} catch {
    $results.hello_watch_ok = $false
    $results.hello_watch_error = "$_"
}
$hw.Stop()
$results.hello_path_ms = $hw.ElapsedMilliseconds
$results.hello_path_under_15min = ($hw.ElapsedMilliseconds -lt (15 * 60 * 1000))
Write-Host "HelloWorld path ms=$($results.hello_path_ms) under15=$($results.hello_path_under_15min)"

# --- Seeded hint corpus (≥4/5 must print hint:) ---
$seedDir = Join-Path $root "packages/_dx_seed_errors"
New-Item -ItemType Directory -Force -Path $seedDir | Out-Null
$utf8NoBom = New-Object System.Text.UTF8Encoding $false
function Write-Utf8NoBom([string]$Path, [string]$Content) {
    [System.IO.File]::WriteAllText($Path, $Content, $utf8NoBom)
}
Write-Utf8NoBom (Join-Path $seedDir "bos.json") @'
{
  "package_id": "_dx_seed_errors",
  "name": "DX Seed Errors",
  "version": "0.0.1",
  "publisher": "BOS",
  "dependencies": ["bos.core"]
}
'@

# 5 intentional footguns — analyzer/PackCop should emit `hint:` lines for ≥4.
Write-Utf8NoBom (Join-Path $seedDir "seed.bos") @'
table SeedSetup {
    caption = "Seed Setup";
    tableType = Setup;
    primaryKeyCode: String(10) { default = "PRIMARY"; notNull = true; };
    primaryKey(primaryKeyCode);
}
page SeedSetupCard for SeedSetup {
    pageType = Card;
    caption = "Seed Setup";
    layout { area(Content) { group(General) {} group(Policies) {} group(Defaults) {} group(Numbering) {} } }
}
table SeedItem {
    caption = "Seed Item";
    code: String(20) { notNull = true; };
    amount: number { caption = "Amount"; };
    primaryKey(code);
}
table SeedOrphan {
    caption = "Missing PK";
    code: String(20) { notNull = true; };
}
table SeedDup {
    caption = "Dup fields";
    code: String(20) { notNull = true; };
    code: String(20);
    primaryKey(code);
}
page SeedList for SeedItem {
    pageType = List;
    caption = "Seed List";
    layout { area(Content) { repeater(Lines) { field(code); field(missingCol); } } }
}
page SeedGhost for GhostTable {
    pageType = Card;
    caption = "Ghost";
    layout { area(Content) { group(General) { field(code); } } }
}
codeunit SeedCu {
    procedure bad() {
        this.Helper();
    }
    procedure Helper() {}
}
'@

# Intentional footguns: check is expected to fail — capture stdout/stderr without Stop.
$prevEap = $ErrorActionPreference
$ErrorActionPreference = "Continue"
$checkOut = & $bosc check $seedDir 2>&1 | Out-String
$results.seed_check_exit = $LASTEXITCODE
$ErrorActionPreference = $prevEap
$hintCount = ([regex]::Matches($checkOut, "(?m)^\s*hint:")).Count
# Count diagnostics: emoji markers, PackCop/error lines, or BOS codes.
$diagLines = ([regex]::Matches($checkOut, "(?m)^(❌|⚠️ |error\[|warning\[)")).Count
$results.seed_hint_lines = $hintCount
$results.seed_diag_lines = $diagLines
$results.seed_hint_pass = ($hintCount -ge 4)
Write-Host "Seed hints=$hintCount diags=$diagLines pass4of5=$($results.seed_hint_pass) exit=$($results.seed_check_exit)"

# --- Scoring snapshot (45/45/10 contract — evidence-based self score from gates) ---
$human = 8
$ax = 8
$gates = "green"
if (-not $results.hello_path_under_15min) { $human = [Math]::Min($human, 6) }
if (-not $results.seed_hint_pass) { $ax = [Math]::Min($ax, 6); $gates = "amber" }
if ($results.g0_check_build_ms -gt 180000) { $human = [Math]::Min($human, 7) }
$composite = [Math]::Round(($human * 0.45) + ($ax * 0.45) + ($(if ($gates -eq "green") { 10 } else { 5 }) * 0.10), 1)
$results.score_human = $human
$results.score_ax = $ax
$results.score_gates = $gates
$results.score_composite = $composite
# Honesty: never auto-claim 10 from this harness; eligibility flags quarterly review readiness only.
$results.claim_10 = $false
$results.claim_10_eligible = ($human -ge 9 -and $ax -ge 9 -and $gates -eq "green")
Write-Host "Score human=$human ax=$ax gates=$gates composite=$composite claim10=False eligible=$($results.claim_10_eligible)"

$outFile = Join-Path $OutDir ("{0}_developability_gates.md" -f (Get-Date -Format "yyyy-MM-dd"))
$md = @"
# Developability gates capture

``````
$(($results.GetEnumerator() | ForEach-Object { "$($_.Key): $($_.Value)" }) -join "`n")
``````

## Interpretation
- Composite uses 45% human + 45% AX + 10% shared gates.
- ``claim_10`` stays false until human≥9, ax≥9, gates green (Milestone 7 honesty bar).
- Seed pack ``packages/_dx_seed_errors`` is intentional bad input for hint coverage; do not install in prod.
"@
Set-Content -Path $outFile -Value $md -Encoding utf8
Write-Host "Wrote $outFile"

# cleanup seed (keep for CI inspection — comment out to retain)
Remove-Item -Recurse -Force $seedDir -ErrorAction SilentlyContinue
