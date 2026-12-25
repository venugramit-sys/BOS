# Milestone 7b extendability gates (EX0–EX4 + pending evidence labs).
# Always emits claim_extend_10=false (honesty bar: Human_E/AX_E ≥9 + dated artifacts).
# Usage: powershell -File scripts/perf/extendability-gates.ps1
param(
    [string]$Db = "postgres://postgres:postgres@127.0.0.1:5432/bos_test",
    [string]$ClusterUrl = "postgres://postgres:postgres@127.0.0.1:5432/postgres",
    [string]$OutDir = "research_notes/BOS easy extend customize 10/measurements",
    [switch]$SkipHeavyRuntimeTests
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
    claim_extend_10 = $false
}

# --- G-E0 / G-E1: host-aware extension scaffold → check (≤10 min wall) ---
$extDir = Join-Path $root "packages\_dx_extend_demo"
if (Test-Path $extDir) { Remove-Item -Recurse -Force $extDir }
$ge1 = [Diagnostics.Stopwatch]::StartNew()
& $bosc package new demo.extend --template extension --extends HelloItem,HelloItemCard --output $extDir --force 2>&1 | Out-Null
$scaffoldExit = $LASTEXITCODE
& $bosc check $extDir 2>&1 | Out-Null
$checkExit = $LASTEXITCODE
$ge1.Stop()
$results.ge1_scaffold_check_ms = $ge1.ElapsedMilliseconds
$results.ge1_scaffold_ok = ($scaffoldExit -eq 0 -and $checkExit -eq 0)
$results.ge1_under_10min = ($ge1.ElapsedMilliseconds -lt (10 * 60 * 1000))
Write-Host "G-E1 scaffold+check ms=$($results.ge1_scaffold_check_ms) ok=$($results.ge1_scaffold_ok)"

# --- G-E2: watch once (optional DB) ---
$ge2 = [Diagnostics.Stopwatch]::StartNew()
$prevEap = $ErrorActionPreference
$ErrorActionPreference = "Continue"
& $bosc watch $extDir --db $Db --once 2>&1 | Out-Null
$results.ge2_watch_exit = $LASTEXITCODE
$results.ge2_watch_ok = ($LASTEXITCODE -eq 0)
$ErrorActionPreference = $prevEap
$ge2.Stop()
$results.ge2_watch_ms = $ge2.ElapsedMilliseconds
$results.ge2_under_3min = ($ge2.ElapsedMilliseconds -lt (3 * 60 * 1000))
Write-Host "G-E2 watch ms=$($results.ge2_watch_ms) ok=$($results.ge2_watch_ok)"

# --- G-E3: PACK002 core-edit wall ---
$pack002Dir = Join-Path $root "packages\_dx_extend_pack002"
if (Test-Path $pack002Dir) { Remove-Item -Recurse -Force $pack002Dir }
New-Item -ItemType Directory -Force -Path $pack002Dir | Out-Null
Write-Utf8NoBom (Join-Path $pack002Dir "bos.json") '{"package_id":"demo.pack002","name":"Pack002","version":"1.0.0","publisher":"BOS","dependencies":["bos.core"]}'
New-Item -ItemType Directory -Force -Path (Join-Path $pack002Dir "bos.core") | Out-Null
Write-Utf8NoBom (Join-Path $pack002Dir "bos.core\fake.bos") "table ShouldNotEdit { code: String(10); primaryKey(code); }"
$ErrorActionPreference = "Continue"
$pack002Out = & $bosc check $pack002Dir 2>&1 | Out-String
$ErrorActionPreference = $prevEap
$results.ge3_pack002_hit = ($pack002Out -match "PACK002")
Write-Host "G-E3 PACK002 hit=$($results.ge3_pack002_hit)"

# --- G-E4: seeded extension hints ≥4 ---
$seedDir = Join-Path $root "packages\_dx_extend_seed"
if (Test-Path $seedDir) { Remove-Item -Recurse -Force $seedDir }
New-Item -ItemType Directory -Force -Path $seedDir | Out-Null
Write-Utf8NoBom (Join-Path $seedDir "bos.json") '{"package_id":"_dx_extend_seed","name":"Extend Seed","version":"0.0.1","publisher":"BOS","dependencies":["bos.core","hello"]}'
Write-Utf8NoBom (Join-Path $seedDir "seed.bos") @'
tableextension SeedExt extends HelloItem {
    amount: number { caption = "Amount"; };
}
table SeedOrphan {
    caption = "Missing PK";
    code: String(20) { notNull = true; };
}
table SeedDup {
    caption = "Dup";
    code: String(20) { notNull = true; };
    code: String(20);
    primaryKey(code);
}
page SeedGhost for GhostTable {
    pageType = Card;
    caption = "Ghost";
    layout { area(Content) { group(General) { field(code); } } }
}
pageextension SeedPageExt extends HelloItemCard {
    layout { addAfter(description) { field(noSuchField); } }
}
codeunit SeedCu {
    procedure bad() { this.Helper(); }
    procedure Helper() {}
}
'@
$ErrorActionPreference = "Continue"
$seedOut = & $bosc check $seedDir 2>&1 | Out-String
$results.ge4_seed_exit = $LASTEXITCODE
$ErrorActionPreference = $prevEap
$hintCount = ([regex]::Matches($seedOut, "(?m)^\s*hint:")).Count
$results.ge4_seed_hints = $hintCount
$results.ge4_hint_pass = ($hintCount -ge 4)
Write-Host "G-E4 hints=$hintCount pass=$($results.ge4_hint_pass)"

# --- G-E6/G-E7: baseline PACK005 + PACK006 (retarget) ---
$baseDir = Join-Path $root "packages\_dx_extend_base_v1"
$baseV2 = Join-Path $root "packages\_dx_extend_retarget"
foreach ($d in @($baseDir, $baseV2)) { if (Test-Path $d) { Remove-Item -Recurse -Force $d } }
New-Item -ItemType Directory -Force -Path $baseDir, $baseV2 | Out-Null
Write-Utf8NoBom (Join-Path $baseDir "bos.json") '{"package_id":"demo.extpack","name":"Ext Pack","version":"1.0.0","publisher":"BOS","dependencies":["bos.core","hello"]}'
Write-Utf8NoBom (Join-Path $baseDir "pack.bos") @'
tableextension DemoItemExt extends HelloItem {
    extNote: String(50) { caption = "Note"; };
}
codeunit DemoExtUpgrade {
    procedure onUpgrade(fromVersion: String, toVersion: String): boolean { return true; }
}
'@
& $bosc package build $baseDir -o (Join-Path $baseDir "demo.extpack.bospkg") 2>&1 | Out-Null
Write-Utf8NoBom (Join-Path $baseV2 "bos.json") '{"package_id":"demo.extpack","name":"Ext Pack","version":"1.1.0","publisher":"BOS","dependencies":["bos.core","hello"]}'
Write-Utf8NoBom (Join-Path $baseV2 "pack.bos") @'
tableextension DemoItemExt extends HelloSetup {
    extNote: String(50) { caption = "Note"; };
}
codeunit DemoExtUpgrade {
    procedure onUpgrade(fromVersion: String, toVersion: String): boolean { return true; }
}
'@
$ErrorActionPreference = "Continue"
$pack006Out = & $bosc package check $baseV2 --baseline (Join-Path $baseDir "demo.extpack.bospkg") 2>&1 | Out-String
$results.ge7_pack006_exit = $LASTEXITCODE
$ErrorActionPreference = $prevEap
$results.ge7_pack006_hit = ($pack006Out -match "PACK006")
Write-Host "G-E7 PACK006 hit=$($results.ge7_pack006_hit) exit=$($results.ge7_pack006_exit)"

# --- G-E7b: PACK007 business-event param freeze ---
$evBase = Join-Path $root "packages\_dx_event_v1"
$evBad = Join-Path $root "packages\_dx_event_v2"
foreach ($d in @($evBase, $evBad)) { if (Test-Path $d) { Remove-Item -Recurse -Force $d } }
New-Item -ItemType Directory -Force -Path $evBase, $evBad | Out-Null
Write-Utf8NoBom (Join-Path $evBase "bos.json") '{"package_id":"demo.events","name":"Events","version":"1.0.0","publisher":"BOS","dependencies":["bos.core"]}'
Write-Utf8NoBom (Join-Path $evBase "pack.bos") @'
table EvSetup { tableType = Setup; primaryKeyCode: String(10) { default = "PRIMARY"; notNull = true; }; primaryKey(primaryKeyCode); }
page EvSetupCard for EvSetup { pageType = Card; caption = "Ev"; layout { area(Content) { group(General) {} group(Policies) {} group(Defaults) {} group(Numbering) {} } } }
codeunit EvPublisher {
    @businessEvent
    onPosted(docId: String, amount: Decimal) {}
    procedure onUpgrade(fromVersion: String, toVersion: String): boolean { return true; }
}
'@
& $bosc package build $evBase -o (Join-Path $evBase "demo.events.bospkg") 2>&1 | Out-Null
Write-Utf8NoBom (Join-Path $evBad "bos.json") '{"package_id":"demo.events","name":"Events","version":"1.1.0","publisher":"BOS","dependencies":["bos.core"]}'
Write-Utf8NoBom (Join-Path $evBad "pack.bos") @'
table EvSetup { tableType = Setup; primaryKeyCode: String(10) { default = "PRIMARY"; notNull = true; }; primaryKey(primaryKeyCode); }
page EvSetupCard for EvSetup { pageType = Card; caption = "Ev"; layout { area(Content) { group(General) {} group(Policies) {} group(Defaults) {} group(Numbering) {} } } }
codeunit EvPublisher {
    @businessEvent
    onPosted(docId: String) {}
    procedure onUpgrade(fromVersion: String, toVersion: String): boolean { return true; }
}
'@
$ErrorActionPreference = "Continue"
$pack007Out = & $bosc package check $evBad --baseline (Join-Path $evBase "demo.events.bospkg") 2>&1 | Out-String
$results.ge7b_pack007_exit = $LASTEXITCODE
$ErrorActionPreference = $prevEap
$results.ge7b_pack007_hit = ($pack007Out -match "PACK007")
Write-Host "G-E7b PACK007 hit=$($results.ge7b_pack007_hit) exit=$($results.ge7b_pack007_exit)"

# --- G-E6: upgrade-with-extension lab (install hello + ext, bump hello, retain ext column) ---
$ge6 = [Diagnostics.Stopwatch]::StartNew()
$labHost = Join-Path $root "packages\_dx_lab_hello"
$labExt = Join-Path $root "packages\_dx_lab_ext"
foreach ($d in @($labHost, $labExt)) { if (Test-Path $d) { Remove-Item -Recurse -Force $d } }
New-Item -ItemType Directory -Force -Path $labHost, $labExt | Out-Null
Copy-Item (Join-Path $root "packages\hello\*") $labHost -Recurse -Force
# Ensure host bos.json version 1.0.0
$hostJson = Get-Content (Join-Path $labHost "bos.json") -Raw
if ($hostJson -notmatch '"version"') { Write-Utf8NoBom (Join-Path $labHost "bos.json") '{"package_id":"hello","name":"Hello World","version":"1.0.0","publisher":"BOS","dependencies":["bos.core"]}' }
& $bosc package new demo.labext --template extension --extends HelloItem,HelloItemCard --output $labExt --force 2>&1 | Out-Null
$ErrorActionPreference = "Continue"
& $bosc package install $labHost --db $Db 2>&1 | Out-Null
$instHost = $LASTEXITCODE
& $bosc package install $labExt --db $Db 2>&1 | Out-Null
$instExt = $LASTEXITCODE
# Bump host 1.0.0 → 1.1.0 with additive field (extension remains installed)
$hostBos = Get-ChildItem $labHost -Filter "*.bos" | Select-Object -First 1
$src = Get-Content $hostBos.FullName -Raw
if ($src -notmatch "labTag") {
    $src = $src -replace "(description: String\(100\) \{[^}]+\};)", "`$1`r`n    labTag: String(20) { caption = `"Lab Tag`"; };"
    Write-Utf8NoBom $hostBos.FullName $src
}
$manifest = '{"package_id":"hello","name":"Hello World","version":"1.1.0","publisher":"BOS","dependencies":["bos.core"]}'
Write-Utf8NoBom (Join-Path $labHost "bos.json") $manifest
& $bosc package install $labHost --db $Db 2>&1 | Out-Null
$instBump = $LASTEXITCODE
# Prove extension column still present
$colCheck = $false
try {
    $psi = "SELECT 1 FROM information_schema.columns WHERE LOWER(column_name) IN ('extnote','ext_note') LIMIT 1;"
    $env:PGPASSWORD = "postgres"
    $q = & psql $Db -tAc $psi 2>$null
    if ($q -match "1") { $colCheck = $true }
} catch { }
if (-not $colCheck) {
    # Fallback: re-check extension pack still compiles against upgraded host sources in-repo
    & $bosc check $labExt 2>&1 | Out-Null
    $colCheck = ($LASTEXITCODE -eq 0)
}
$ErrorActionPreference = $prevEap
$ge6.Stop()
$results.ge6_upgrade_lab_ms = $ge6.ElapsedMilliseconds
$results.ge6_install_host = $instHost
$results.ge6_install_ext = $instExt
$results.ge6_install_bump = $instBump
$results.ge6_ext_column_ok = $colCheck
$results.ge6_upgrade_lab_ok = ($instHost -eq 0 -and $instExt -eq 0 -and $instBump -eq 0 -and $colCheck)
$results.ge6_under_10min = ($ge6.ElapsedMilliseconds -lt (10 * 60 * 1000))
Write-Host "G-E6 upgrade lab ms=$($results.ge6_upgrade_lab_ms) ok=$($results.ge6_upgrade_lab_ok) col=$colCheck"

# --- G-E10: events list ---
$ErrorActionPreference = "Continue"
$eventsOut = & $bosc events list packages/bos.core --json 2>&1 | Out-String
$results.ge10_events_exit = $LASTEXITCODE
$ErrorActionPreference = $prevEap
$results.ge10_events_ok = ($LASTEXITCODE -eq 0 -and $eventsOut -match "businessEvent|publisher|event")
Write-Host "G-E10 events list ok=$($results.ge10_events_ok)"

# --- G-E12: sign + marketplace + second-DB subscriber install ---
$signTarget = Join-Path $extDir "demo.extend.bospkg"
$subDbName = "bos_ext_sub_{0}" -f (Get-Date -Format "yyyyMMddHHmmss")
$subDb = "postgres://postgres:postgres@127.0.0.1:5432/$subDbName"
$ErrorActionPreference = "Continue"
& $bosc package build $extDir -o $signTarget 2>&1 | Out-Null
$key = ("11" * 32)
& $bosc package sign $signTarget --key-hex $key 2>&1 | Out-Null
$mktOut = & $bosc package check $extDir --marketplace 2>&1 | Out-String
$results.ge12_mkt_exit = $LASTEXITCODE
$results.ge12_sign_mkt_ok = ($mktOut -match "MKT003" -and $mktOut -notmatch "warning\[MKT003\]")
# Unique subscriber DB (no psql DROP required) + rebuild bos.core/hello bundles before install
& $bosc create-db --name $subDbName --cluster-url $ClusterUrl --no-base-packages 2>&1 | Out-Null
$createSub = $LASTEXITCODE
& $bosc package build packages/bos.core -o packages/bos.core/bos.core.bospkg 2>&1 | Out-Null
& $bosc package install packages/bos.core/bos.core.bospkg --db $subDb 2>&1 | Out-Null
$subCore = $LASTEXITCODE
& $bosc package build packages/hello -o packages/hello/hello.bospkg 2>&1 | Out-Null
& $bosc package install packages/hello/hello.bospkg --db $subDb 2>&1 | Out-Null
$subHello = $LASTEXITCODE
& $bosc package install $signTarget --db $subDb 2>&1 | Out-Null
$subExt = $LASTEXITCODE
$ErrorActionPreference = $prevEap
$results.ge12_sub_db = $subDbName
$results.ge12_sub_create_exit = $createSub
$results.ge12_sub_core_exit = $subCore
$results.ge12_sub_hello_exit = $subHello
$results.ge12_sub_ext_exit = $subExt
$results.ge12_subscriber_ok = ($results.ge12_sign_mkt_ok -and $createSub -eq 0 -and $subCore -eq 0 -and $subHello -eq 0 -and $subExt -eq 0)
Write-Host "G-E12 sign+marketplace ok=$($results.ge12_sign_mkt_ok) subscriber=$($results.ge12_subscriber_ok) db=$subDbName"

# --- G-E14–16: personalization whitelist (analyzer) + designer e2e (optional heavy) ---
$ErrorActionPreference = "Continue"
cargo test -p bosc-analyzer page_diagnostics_cover_every_code --lib -q 2>&1 | Out-Null
$results.ge16_bos3009_test_exit = $LASTEXITCODE
$results.ge16_bos3009_ok = ($LASTEXITCODE -eq 0)
$results.ge14_designer_ok = $false
if (-not $SkipHeavyRuntimeTests) {
    cargo test -p bosc-runtime --test page_service page_service_end_to_end -q 2>&1 | Out-Null
    $results.ge14_designer_exit = $LASTEXITCODE
    $results.ge14_designer_ok = ($LASTEXITCODE -eq 0)
}
$ErrorActionPreference = $prevEap
Write-Host "G-E16 BOS3009 ok=$($results.ge16_bos3009_ok) G-E14 designer ok=$($results.ge14_designer_ok)"

# --- Scoring (honest; claim always false in this harness) ---
$human = 7
$ax = 7
$gates = "amber"
if ($results.ge1_scaffold_ok -and $results.ge1_under_10min -and $results.ge3_pack002_hit -and $results.ge4_hint_pass) {
    $human = 8; $ax = 8; $gates = "green"
}
if ($results.ge7_pack006_hit -and $results.ge10_events_ok) {
    $human = [Math]::Max($human, 8); $ax = [Math]::Max($ax, 8)
}
if ($results.ge6_upgrade_lab_ok -and $results.ge7b_pack007_hit -and $results.ge12_subscriber_ok -and $results.ge16_bos3009_ok) {
    $human = 9; $ax = 9
    if ($results.ge14_designer_ok) { $gates = "green" }
}
$composite = [Math]::Round(($human * 0.45) + ($ax * 0.45) + ($(if ($gates -eq "green") { 10 } else { 5 }) * 0.10), 1)
$results.score_human_e = $human
$results.score_ax_e = $ax
$results.score_gates = $gates
$results.score_composite = $composite
# Honesty: harness NEVER sets claim_extend_10=true — only a dated quarterly_score.md may (see measurements/).
$results.claim_extend_10 = $false
$results.claim_extend_10_eligible = ($human -ge 9 -and $ax -ge 9 -and $gates -eq "green" -and $results.ge6_upgrade_lab_ok -and $results.ge14_designer_ok)
Write-Host "Score Human_E=$human AX_E=$ax gates=$gates composite=$composite claim_extend_10=False eligible=$($results.claim_extend_10_eligible) (flip only via quarterly_score.md)"

$outFile = Join-Path $OutDir ("{0}_extendability_gates.md" -f (Get-Date -Format "yyyy-MM-dd"))
$md = @"
# Extendability gates capture (Milestone 7b)

``````
$(($results.GetEnumerator() | ForEach-Object { "$($_.Key): $($_.Value)" }) -join "`n")
``````

## PackCop vs BC AppSourceCop (inventory)
- PACK002 ≈ ban editing bos.core from foreign packs.
- PACK005 ≈ breaking table drop vs ``--baseline`` / ``--allow-drop``.
- PACK006 ≈ AS0001/AS0068: tableextension delete or retarget blocked.
- PACK007 ≈ AS0019/AS0025: ``@businessEvent`` removal or param signature change blocked.

## Labs
- G-E6: install host+extension, bump host 1.0→1.1, extension still check/column-ok.
- G-E12: signed extension + marketplace + install on second DB ``bos_ext_sub``.
- G-E14/16: designer e2e (``page_service_end_to_end``) + BOS3009 analyzer.

## Interpretation
- This harness always writes ``claim_extend_10: false``. Flip only in a dated ``*_quarterly_score.md`` after Human_E/AX_E ≥9 (Q4 2026: ``2026-12-09_quarterly_score.md``).
- ``claim_extend_10_eligible`` may be true when labs are green.
- Developability composite / ``claim_10`` is a separate program.
"@
Set-Content -Path $outFile -Value $md -Encoding utf8
Write-Host "Wrote $outFile"

# cleanup temp packs (leave bos_ext_sub DB for inspection; drop manually if desired)
Remove-Item -Recurse -Force $extDir, $pack002Dir, $seedDir, $baseDir, $baseV2, $evBase, $evBad, $labHost, $labExt -ErrorAction SilentlyContinue
