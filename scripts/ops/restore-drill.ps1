# Restore a backup into a scratch database, read _bos_meta_packages, then drop the scratch database.
# Fails when the backup path is missing. Does not report success unless the restore and the read both succeed.
param(
    [Parameter(Mandatory = $true)]
    [string]$BackupPath
)

$ErrorActionPreference = "Stop"

if (-not (Test-Path -LiteralPath $BackupPath)) {
    [Console]::Error.WriteLine("Restore drill failed: backup path not found: $BackupPath")
    exit 2
}

$url = $env:BOS_DATABASE_URL
if ([string]::IsNullOrWhiteSpace($url)) {
    [Console]::Error.WriteLine("Restore drill failed: BOS_DATABASE_URL is not set.")
    exit 2
}

function Convert-DatabaseUrl([string]$Source, [string]$Database) {
    $parts = $Source -split "/", 4
    if ($parts.Length -lt 4) {
        throw "Restore drill failed: BOS_DATABASE_URL has no database name."
    }
    $query = ""
    $name = $parts[3]
    $q = $name.IndexOf("?")
    if ($q -ge 0) {
        $query = $name.Substring($q)
    }
    return (($parts[0..2] -join "/") + "/" + $Database + $query)
}

$scratch = "bos_restore_drill_" + [guid]::NewGuid().ToString("N").Substring(0, 12)
$adminUrl = Convert-DatabaseUrl $url "postgres"
$scratchUrl = Convert-DatabaseUrl $url $scratch
$created = $false

try {
    & psql $adminUrl -v ON_ERROR_STOP=1 -c "CREATE DATABASE $scratch"
    if ($LASTEXITCODE -ne 0) {
        throw "Restore drill failed: could not create the scratch database."
    }
    $created = $true

    $extension = [System.IO.Path]::GetExtension($BackupPath).ToLowerInvariant()
    if ($extension -eq ".sql") {
        & psql $scratchUrl -v ON_ERROR_STOP=1 -f $BackupPath
    } else {
        & pg_restore --dbname $scratchUrl --no-owner --no-privileges $BackupPath
    }
    if ($LASTEXITCODE -ne 0) {
        throw "Restore drill failed: the backup did not restore."
    }

    $count = & psql $scratchUrl -v ON_ERROR_STOP=1 -tAc "SELECT COUNT(*) FROM _bos_meta_packages"
    if ($LASTEXITCODE -ne 0) {
        throw "Restore drill failed: _bos_meta_packages is not readable."
    }
    if ($null -eq $count -or $count.Trim() -eq "") {
        throw "Restore drill failed: _bos_meta_packages returned no result."
    }

    if ($created) {
        & psql $adminUrl -v ON_ERROR_STOP=1 -c "DROP DATABASE IF EXISTS $scratch WITH (FORCE)" | Out-Null
        if ($LASTEXITCODE -ne 0) {
            throw "Restore drill failed: the scratch database was not dropped."
        }
        $created = $false
    }

    Write-Output "Restore drill passed. Package catalog rows: $($count.Trim())"
    exit 0
}
finally {
    if ($created) {
        & psql $adminUrl -v ON_ERROR_STOP=1 -c "DROP DATABASE IF EXISTS $scratch WITH (FORCE)" | Out-Null
    }
}
