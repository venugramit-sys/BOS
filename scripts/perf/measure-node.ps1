# Measure cold start to /api/health and idle working-set RSS for a bosd/bosc process.
# Usage:
#   powershell -File scripts/perf/measure-node.ps1 -BaseUrl http://127.0.0.1:3000
#   powershell -File scripts/perf/measure-node.ps1 -LaunchCmd 'cargo run -p bosc-server -- --config nodes/dev.toml' -ProcessName bosd
param(
    [string]$BaseUrl = "http://127.0.0.1:3000",
    [string]$HealthPath = "/api/health",
    [string]$LaunchCmd = "",
    [string]$ProcessName = "bosd",
    [int]$TimeoutSec = 60
)

$ErrorActionPreference = "Stop"
$healthUrl = "$BaseUrl$HealthPath"
$started = Get-Date
$proc = $null

if ($LaunchCmd -ne "") {
    Write-Host "Launching: $LaunchCmd"
    $proc = Start-Process -FilePath "powershell" -ArgumentList @("-NoProfile", "-Command", $LaunchCmd) -PassThru
}

$deadline = (Get-Date).AddSeconds($TimeoutSec)
$readyAt = $null
while ((Get-Date) -lt $deadline) {
    try {
        $resp = Invoke-WebRequest -Uri $healthUrl -UseBasicParsing -TimeoutSec 2
        if ($resp.StatusCode -eq 200) {
            $readyAt = Get-Date
            break
        }
    } catch {
        Start-Sleep -Milliseconds 100
    }
}

if (-not $readyAt) {
    Write-Error "Timed out waiting for $healthUrl"
    exit 1
}

$coldMs = [math]::Round(($readyAt - $started).TotalMilliseconds, 1)
Write-Host "cold_start_ms=$coldMs"

$target = Get-Process -Name $ProcessName -ErrorAction SilentlyContinue | Select-Object -First 1
if (-not $target -and $proc) {
    $target = $proc
}
if ($target) {
    $rssMb = [math]::Round($target.WorkingSet64 / 1MB, 2)
    Write-Host "idle_rss_mb=$rssMb pid=$($target.Id) name=$($target.ProcessName)"
} else {
    Write-Host "idle_rss_mb=n/a (process '$ProcessName' not found; pass -ProcessName or -LaunchCmd)"
}

Write-Host "health_url=$healthUrl status=200"
Write-Host "fingerprint=$([System.Environment]::MachineName) os=$([System.Environment]::OSVersion.VersionString)"
