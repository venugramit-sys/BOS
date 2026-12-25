<#
.SYNOPSIS
    Simulates cloud Linux VM profiles for BOS inside local WSL 2 Ubuntu + Docker.
.DESCRIPTION
    Manages .wslconfig CPU/RAM limits, syncs source code onto fast Linux ext4 (/home/aziz/bos-sim),
    generates non-committed .env secrets inside WSL, builds the BOS Docker image, and runs
    either the 2 vCPU / 4-8 GB single-VM stack or the full Multi-Node cluster stack.
.EXAMPLE
    .\scripts\cloud\sim-wsl-vm.ps1 -Profile build
    .\scripts\cloud\sim-wsl-vm.ps1 -Profile 4gb
    .\scripts\cloud\sim-wsl-vm.ps1 -Profile multinode
    .\scripts\cloud\sim-wsl-vm.ps1 -Profile status
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory = $true)]
    [ValidateSet('build', '4gb', '8gb', 'multinode', 'status', 'stop', 'sync')]
    [string]$Profile
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

$Distro = 'Ubuntu'
$WslUser = 'aziz'
$WslSimDir = "/home/$WslUser/bos-sim"
$WslConfigPath = Join-Path $env:USERPROFILE '.wslconfig'
$RepoWinPath = (Resolve-Path (Join-Path $PSScriptRoot '..\..')).Path
$RepoWslPath = '/mnt/' + ($RepoWinPath.Substring(0, 1).ToLower()) + ($RepoWinPath.Substring(2) -replace '\\', '/')
$KeepAlivePidFile = Join-Path $env:TEMP 'bos-wsl-keepalive.pid'

function Start-WslKeepAlive {
    if (Test-Path $KeepAlivePidFile) {
        $rawPid = (Get-Content $KeepAlivePidFile -Raw -ErrorAction SilentlyContinue)
        $parsedPid = 0
        if ($rawPid -and [int]::TryParse($rawPid.Trim(), [ref]$parsedPid)) {
            $existing = Get-Process -Id $parsedPid -ErrorAction SilentlyContinue
            if ($null -ne $existing -and $existing.ProcessName -eq 'wsl') {
                return
            }
        }
    }
    Write-Host "[+] Starting background WSL 2 keepalive so http://localhost:8080 stays reachable..." -ForegroundColor Cyan
    $proc = Start-Process -FilePath 'wsl.exe' -ArgumentList @('-d', $Distro, '-u', $WslUser, '--', 'bash', '-lc', 'exec sleep infinity') -WindowStyle Hidden -PassThru
    [System.IO.File]::WriteAllText($KeepAlivePidFile, $proc.Id.ToString())
}

function Stop-WslKeepAlive {
    if (Test-Path $KeepAlivePidFile) {
        $rawPid = (Get-Content $KeepAlivePidFile -Raw -ErrorAction SilentlyContinue)
        $parsedPid = 0
        if ($rawPid -and [int]::TryParse($rawPid.Trim(), [ref]$parsedPid)) {
            $existing = Get-Process -Id $parsedPid -ErrorAction SilentlyContinue
            if ($null -ne $existing -and $existing.ProcessName -eq 'wsl') {
                Stop-Process -Id $parsedPid -Force -ErrorAction SilentlyContinue
            }
        }
        Remove-Item $KeepAlivePidFile -Force -ErrorAction SilentlyContinue
    }
}

function Wait-HttpHealth {
    param([int]$TimeoutSeconds = 30)
    Write-Host "[+] Waiting for BOS proxy at http://localhost:8080/api/health..." -ForegroundColor Cyan
    for ($i = 1; $i -le $TimeoutSeconds; $i++) {
        try {
            $resp = Invoke-RestMethod -Uri 'http://localhost:8080/api/health' -TimeoutSec 2
            if ($resp.status -eq 'ready') {
                Write-Host "[+] BOS endpoint ready: http://localhost:8080 (status=$($resp.status), database=$($resp.database))" -ForegroundColor Green
                return
            }
        } catch {}
        Start-Sleep -Seconds 1
    }
    Write-Warning "Timed out waiting for http://localhost:8080/api/health after ${TimeoutSeconds}s."
}

function Invoke-WslBash {
    param(
        [Parameter(Mandatory = $true)][string]$Command,
        [string]$User = $WslUser
    )
    $unixCommand = $Command -replace "`r", ""
    $b64 = [Convert]::ToBase64String([System.Text.Encoding]::UTF8.GetBytes($unixCommand))
    & wsl.exe -d $Distro -u $User -- bash -lc "printf '%s' '$b64' | base64 -d | bash"
    if ($LASTEXITCODE -ne 0) {
        throw "WSL command failed (exit $LASTEXITCODE): $unixCommand"
    }
}

function Set-WslResourceConfig {
    param(
        [int]$Processors,
        [string]$Memory,
        [string]$Swap
    )
    $desired = @"
[wsl2]
processors=$Processors
memory=$Memory
swap=$Swap
"@
    $current = if (Test-Path $WslConfigPath) { Get-Content $WslConfigPath -Raw } else { '' }
    if ($current.Trim() -ne $desired.Trim()) {
        Write-Host "[+] Updating $WslConfigPath (processors=$Processors, memory=$Memory, swap=$Swap)..." -ForegroundColor Cyan
        $utf8NoBom = [System.Text.UTF8Encoding]::new($false)
        [System.IO.File]::WriteAllText($WslConfigPath, ($desired.Trim() + "`n"), $utf8NoBom)
        Write-Host "[+] Restarting WSL 2 to apply hardware limits..." -ForegroundColor Yellow
        Stop-WslKeepAlive
        & wsl.exe --shutdown
        Start-Sleep -Seconds 2
        return $true
    }
    return $false
}

function Wait-DockerReady {
    Write-Host "[+] Waiting for WSL 2 Ubuntu & Docker daemon..." -ForegroundColor Cyan
    for ($i = 1; $i -le 30; $i++) {
        $ok = $false
        try {
            & wsl.exe -d $Distro -u $WslUser -- docker info *> $null
            if ($LASTEXITCODE -eq 0) { $ok = $true }
        } catch {}
        if ($ok) {
            Write-Host "[+] Docker is ready inside WSL 2." -ForegroundColor Green
            return
        }
        if ($i -eq 5) {
            & wsl.exe -d $Distro -u root -- systemctl start docker *> $null
        }
        Start-Sleep -Seconds 2
    }
    throw "Docker daemon did not become ready inside WSL 2 Ubuntu within 60 seconds."
}

function Sync-SourceToWsl {
    Write-Host "[+] Syncing repository from '$RepoWslPath' to native ext4 '$WslSimDir'..." -ForegroundColor Cyan
    $syncCmd = @"
set -euo pipefail
mkdir -p '$WslSimDir'
rsync -a --delete \
  --exclude '/target*' \
  --exclude '/ui/node_modules' \
  --exclude '/ui/dist' \
  --exclude '.git' \
  --exclude '/.agents' \
  --exclude '/stale-docs*' \
  --exclude '/scratch' \
  --exclude '/reports' \
  --exclude '/data' \
  --exclude '/dist' \
  --exclude '.env*' \
  --exclude '*.bospkg' \
  '$RepoWslPath/' '$WslSimDir/'
sed -i 's/\r$//' '$WslSimDir'/scripts/cloud/*.sh
chmod +x '$WslSimDir'/scripts/cloud/*.sh
"@
    Invoke-WslBash -Command $syncCmd
}

function Ensure-WslEnvFile {
    $envCheckCmd = @'
set -euo pipefail
ENV_FILE='__WSL_SIM_DIR__/.env'
if [ ! -f "$ENV_FILE" ]; then
  PG_PASS=$(openssl rand -hex 20)
  PG_APP_PASS=$(openssl rand -hex 20)
  cat <<EOF > "$ENV_FILE"
POSTGRES_USER=postgres
POSTGRES_PASSWORD=${PG_PASS}
POSTGRES_APP_USER=bos_app
POSTGRES_APP_PASSWORD=${PG_APP_PASS}
POSTGRES_DB=bos_prod
TZ=Asia/Kolkata
EOF
  chmod 600 "$ENV_FILE"
  echo "[+] Created $ENV_FILE with generated database credentials (open the one-time setup link in bos-app logs to create your admin)."
else
  chmod 600 "$ENV_FILE"
  echo "[+] Using existing $ENV_FILE."
fi
'@.Replace('__WSL_SIM_DIR__', $WslSimDir)
    Invoke-WslBash -Command $envCheckCmd
}

function Assert-BosImageBuilt {
    & wsl.exe -d $Distro -u $WslUser -- docker image inspect bos/business-operating-system:latest *> $null
    if ($LASTEXITCODE -ne 0) {
        throw "Docker image 'bos/business-operating-system:latest' not found. Run '.\scripts\cloud\sim-wsl-vm.ps1 -Profile build' first."
    }
}

function Stop-AllSimStacks {
    $stopCmd = @"
set -euo pipefail
cd '$WslSimDir'
if [ -f docker-compose.sim-4gb.yml ]; then
  docker compose -f docker-compose.sim-4gb.yml down --remove-orphans || true
fi
if [ -f docker-compose.sim-multinode.yml ]; then
  docker compose -f docker-compose.sim-multinode.yml down --remove-orphans || true
fi
"@
    Invoke-WslBash -Command $stopCmd
}

switch ($Profile) {
    'sync' {
        Wait-DockerReady
        Sync-SourceToWsl
        Ensure-WslEnvFile
    }
    'build' {
        # Never cap RAM to 4 GB during release Rust compilation
        $null = Set-WslResourceConfig -Processors 10 -Memory '16GB' -Swap '4GB'
        Wait-DockerReady
        Sync-SourceToWsl
        Ensure-WslEnvFile
        Write-Host "[+] Building Docker image 'bos/business-operating-system:latest' inside WSL 2..." -ForegroundColor Cyan
        Invoke-WslBash -Command "cd '$WslSimDir' && docker build --build-arg CARGO_PROFILE_RELEASE_LTO=thin --build-arg CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16 -t bos/business-operating-system:latest ."
        Write-Host "[+] Build complete." -ForegroundColor Green
    }
    '4gb' {
        $null = Set-WslResourceConfig -Processors 2 -Memory '4GB' -Swap '1GB'
        Wait-DockerReady
        Sync-SourceToWsl
        Ensure-WslEnvFile
        Assert-BosImageBuilt
        Stop-AllSimStacks
        Write-Host "[+] Starting Single-VM 2 vCPU / 4 GB simulation..." -ForegroundColor Cyan
        Invoke-WslBash -Command "cd '$WslSimDir' && POSTGRES_CONF=./scripts/cloud/postgres-tuning-4gb.conf docker compose -f docker-compose.sim-4gb.yml up -d"
        Start-WslKeepAlive
        Wait-HttpHealth
        Write-Host "[+] BOS Single-VM (4 GB) is running at http://localhost:8080" -ForegroundColor Green
    }
    '8gb' {
        $null = Set-WslResourceConfig -Processors 2 -Memory '8GB' -Swap '2GB'
        Wait-DockerReady
        Sync-SourceToWsl
        Ensure-WslEnvFile
        Assert-BosImageBuilt
        Stop-AllSimStacks
        Write-Host "[+] Starting Single-VM 2 vCPU / 8 GB simulation..." -ForegroundColor Cyan
        Invoke-WslBash -Command "cd '$WslSimDir' && POSTGRES_CONF=./scripts/cloud/postgres-tuning.conf docker compose -f docker-compose.sim-4gb.yml up -d"
        Start-WslKeepAlive
        Wait-HttpHealth
        Write-Host "[+] BOS Single-VM (8 GB) is running at http://localhost:8080" -ForegroundColor Green
    }
    'multinode' {
        $null = Set-WslResourceConfig -Processors 6 -Memory '12GB' -Swap '2GB'
        Wait-DockerReady
        Sync-SourceToWsl
        Ensure-WslEnvFile
        Assert-BosImageBuilt
        Stop-AllSimStacks
        Write-Host "[+] Starting Multi-Node cluster simulation (2x Interactive + 1x NAS + PgBouncer + PG18 + Caddy LB)..." -ForegroundColor Cyan
        Invoke-WslBash -Command "cd '$WslSimDir' && docker compose -f docker-compose.sim-multinode.yml up -d"
        Start-WslKeepAlive
        Wait-HttpHealth
        Write-Host "[+] BOS Multi-Node cluster is running at http://localhost:8080" -ForegroundColor Green
    }
    'stop' {
        Wait-DockerReady
        Stop-AllSimStacks
        Stop-WslKeepAlive
        Write-Host "[+] All BOS simulation stacks stopped." -ForegroundColor Yellow
    }
    'status' {
        Wait-DockerReady
        Write-Host "`n--- WSL 2 VM Allocation ---" -ForegroundColor Cyan
        Invoke-WslBash -Command 'echo "CPUs: $(nproc)" && free -h'
        Write-Host "`n--- Running Containers ---" -ForegroundColor Cyan
        Invoke-WslBash -Command "docker ps --format 'table {{.Names}}\t{{.Status}}\t{{.Ports}}'"
        Write-Host "`n--- Container Resource Usage ---" -ForegroundColor Cyan
        Invoke-WslBash -Command "docker stats --no-stream --format 'table {{.Name}}\t{{.CPUPerc}}\t{{.MemUsage}}\t{{.MemPerc}}'"
        Write-Host "`n--- Windows -> WSL Health Endpoint (http://localhost:8080/api/health) ---" -ForegroundColor Cyan
        try {
            $resp = Invoke-RestMethod -Uri 'http://localhost:8080/api/health' -TimeoutSec 5
            $resp | ConvertTo-Json -Compress
        } catch {
            Write-Warning "Health endpoint not reachable: $($_.Exception.Message)"
        }
    }
}
