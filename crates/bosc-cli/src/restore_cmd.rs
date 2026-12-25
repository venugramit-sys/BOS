//! `bosc node restore`: restore a backup onto a NEW database, validate it, and optionally
//! promote it by renaming databases (the previous live database is kept for rollback).

use crate::redact::{mask_db_url, split_password};
use anyhow::{Context, Result};
use bosc_runtime::db_manager::DatabaseManager;
use bosc_runtime::NodeConfig;
use std::fs::File;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

pub(crate) const DEFAULT_AGE_IDENTITY_ENV: &str = "BOS_BACKUP_AGE_IDENTITY_FILE";
const SCRATCH_READY_TIMEOUT: Duration = Duration::from_secs(600);

pub(crate) struct RestoreArgs {
    pub config: PathBuf,
    pub from: String,
    pub target_db: String,
    pub cluster_url: Option<String>,
    pub promote: bool,
    pub confirm: bool,
    pub key_env: String,
    pub jobs: u32,
    pub stanza: Option<String>,
    pub pg_data: Option<PathBuf>,
    pub target_time: Option<String>,
    pub scratch_port: u16,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Encryption {
    None,
    OpenSsl,
    Age,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ArtifactKind {
    pub encryption: Encryption,
    pub gzip: bool,
}

/// Derives the decode pipeline from the file name produced by `backup-postgres.sh`:
/// `*.dump`, `*.dump.gz`, `*.dump.gz.enc` (openssl) or `*.dump.gz.age`.
pub(crate) fn classify_artifact(path: &Path) -> Result<ArtifactKind> {
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| anyhow::anyhow!("backup path has no file name"))?
        .to_ascii_lowercase();
    let (encryption, rest) = if let Some(stem) = name.strip_suffix(".enc") {
        (Encryption::OpenSsl, stem)
    } else if let Some(stem) = name.strip_suffix(".age") {
        (Encryption::Age, stem)
    } else {
        (Encryption::None, name.as_str())
    };
    let (gzip, rest) = match rest.strip_suffix(".gz") {
        Some(stem) => (true, stem),
        None => (false, rest),
    };
    if !rest.ends_with(".dump") {
        anyhow::bail!(
            "unsupported backup artifact '{name}': expected .dump, .dump.gz, .dump.gz.enc or .dump.gz.age (pg_dump -Fc)"
        );
    }
    Ok(ArtifactKind { encryption, gzip })
}

fn command_exists_hint(program: &str, err: std::io::Error) -> anyhow::Error {
    anyhow::anyhow!("failed to start '{program}': {err}. Is it installed and on PATH?")
}

fn spawn_stage(mut cmd: Command, program: &str, stdin: Stdio) -> Result<Child> {
    cmd.stdin(stdin).stdout(Stdio::piped()).stderr(Stdio::inherit());
    cmd.spawn().map_err(|e| command_exists_hint(program, e))
}

fn wait_all(children: Vec<(String, Child)>) -> Result<()> {
    let mut failures = Vec::new();
    for (name, mut child) in children {
        let status = child.wait().with_context(|| format!("waiting for {name}"))?;
        if !status.success() {
            failures.push(format!("{name} exited with {:?}", status.code()));
        }
    }
    if failures.is_empty() {
        Ok(())
    } else {
        anyhow::bail!("restore pipeline failed: {}", failures.join("; "))
    }
}

fn pg_restore_command(target_url: &str, jobs: Option<u32>) -> Command {
    let (url, password) = split_password(target_url);
    let mut cmd = Command::new("pg_restore");
    cmd.arg("--exit-on-error").arg("--no-owner").arg("--dbname").arg(url);
    if let Some(j) = jobs.filter(|j| *j > 1) {
        cmd.arg("--jobs").arg(j.to_string());
    }
    if let Some(pw) = password {
        cmd.env("PGPASSWORD", pw);
    }
    cmd
}

fn restore_logical(file: &Path, target_url: &str, key_env: &str, jobs: u32) -> Result<()> {
    if !file.is_file() {
        anyhow::bail!("backup file '{}' does not exist", file.display());
    }
    let kind = classify_artifact(file)?;
    if kind.encryption == Encryption::None && !kind.gzip {
        let mut cmd = pg_restore_command(target_url, Some(jobs));
        cmd.arg(file);
        let status = cmd.status().map_err(|e| command_exists_hint("pg_restore", e))?;
        if !status.success() {
            anyhow::bail!("pg_restore exited with {:?}", status.code());
        }
        return Ok(());
    }

    let input = File::open(file).with_context(|| format!("opening {}", file.display()))?;
    let mut children: Vec<(String, Child)> = Vec::new();
    let mut next_stdin = Stdio::from(input);

    match kind.encryption {
        Encryption::OpenSsl => {
            if std::env::var(key_env).map(|v| v.is_empty()).unwrap_or(true) {
                anyhow::bail!("{key_env} must hold the backup encryption passphrase to decrypt .enc artifacts");
            }
            let mut cmd = Command::new("openssl");
            cmd.args(["enc", "-d", "-aes-256-cbc", "-pbkdf2", "-iter", "200000", "-md", "sha256"])
                .arg("-pass")
                .arg(format!("env:{key_env}"));
            let mut child = spawn_stage(cmd, "openssl", next_stdin)?;
            next_stdin = take_stdout(&mut child, "openssl")?;
            children.push(("openssl".to_string(), child));
        }
        Encryption::Age => {
            let identity = std::env::var(DEFAULT_AGE_IDENTITY_ENV).map_err(|_| {
                anyhow::anyhow!("{DEFAULT_AGE_IDENTITY_ENV} must point to the age identity file to decrypt .age artifacts")
            })?;
            let mut cmd = Command::new("age");
            cmd.arg("--decrypt").arg("--identity").arg(identity);
            let mut child = spawn_stage(cmd, "age", next_stdin)?;
            next_stdin = take_stdout(&mut child, "age")?;
            children.push(("age".to_string(), child));
        }
        Encryption::None => {}
    }
    if kind.gzip {
        let mut cmd = Command::new("gzip");
        cmd.arg("-dc");
        let mut child = spawn_stage(cmd, "gzip", next_stdin)?;
        next_stdin = take_stdout(&mut child, "gzip")?;
        children.push(("gzip".to_string(), child));
    }
    let mut restore = pg_restore_command(target_url, None);
    restore.stdin(next_stdin).stderr(Stdio::inherit());
    let child = restore.spawn().map_err(|e| command_exists_hint("pg_restore", e))?;
    children.push(("pg_restore".to_string(), child));
    wait_all(children)
}

fn take_stdout(child: &mut Child, name: &str) -> Result<Stdio> {
    child
        .stdout
        .take()
        .map(Stdio::from)
        .ok_or_else(|| anyhow::anyhow!("{name} stdout was not captured"))
}

/// Physical PITR via pgBackRest into a scratch data directory, then a logical copy of the
/// BOS database into `target_url`. The scratch instance runs with archiving disabled so
/// it can never push WAL into the production repository.
fn restore_pgbackrest(
    stanza: &str,
    pg_data: &Path,
    target_time: Option<&str>,
    scratch_port: u16,
    source_db: &str,
    target_url: &str,
) -> Result<()> {
    if pg_data.exists() && pg_data.read_dir().map(|mut d| d.next().is_some()).unwrap_or(true) {
        anyhow::bail!("--pg-data '{}' must be an empty or missing directory", pg_data.display());
    }
    let mut cmd = Command::new("pgbackrest");
    cmd.arg(format!("--stanza={stanza}"))
        .arg(format!("--pg1-path={}", pg_data.display()))
        .arg("--archive-mode=off");
    match target_time {
        Some(t) => {
            cmd.arg("--type=time").arg(format!("--target={t}")).arg("--target-action=promote");
        }
        None => {
            cmd.arg("--type=immediate").arg("--target-action=promote");
        }
    }
    cmd.arg("restore");
    println!("[pgbackrest] restoring stanza '{stanza}' into {}", pg_data.display());
    let status = cmd.status().map_err(|e| command_exists_hint("pgbackrest", e))?;
    if !status.success() {
        anyhow::bail!("pgbackrest restore exited with {:?}", status.code());
    }

    let options = format!(
        "-p {scratch_port} -c listen_addresses=localhost -c archive_mode=off -c archive_command=/bin/false"
    );
    let status = Command::new("pg_ctl")
        .arg("-D")
        .arg(pg_data)
        .arg("-o")
        .arg(&options)
        .arg("-w")
        .arg("-t")
        .arg(SCRATCH_READY_TIMEOUT.as_secs().to_string())
        .arg("start")
        .status()
        .map_err(|e| command_exists_hint("pg_ctl", e))?;
    if !status.success() {
        anyhow::bail!("could not start scratch PostgreSQL on port {scratch_port}");
    }

    let copy_result = (|| -> Result<()> {
        wait_until_promoted(scratch_port, source_db)?;
        let mut dump = Command::new("pg_dump");
        dump.args(["-Fc", "-h", "localhost", "-p"])
            .arg(scratch_port.to_string())
            .arg("-d")
            .arg(source_db);
        let mut dump_child = spawn_stage(dump, "pg_dump", Stdio::null())?;
        let stdin = take_stdout(&mut dump_child, "pg_dump")?;
        let mut restore = pg_restore_command(target_url, None);
        restore.stdin(stdin).stderr(Stdio::inherit());
        let restore_child = restore.spawn().map_err(|e| command_exists_hint("pg_restore", e))?;
        wait_all(vec![
            ("pg_dump".to_string(), dump_child),
            ("pg_restore".to_string(), restore_child),
        ])
    })();

    let stop = Command::new("pg_ctl")
        .arg("-D")
        .arg(pg_data)
        .args(["-m", "fast", "-w", "stop"])
        .status();
    if !matches!(stop, Ok(s) if s.success()) {
        eprintln!("warning: scratch PostgreSQL in {} did not stop cleanly", pg_data.display());
    }
    copy_result
}

fn wait_until_promoted(port: u16, db: &str) -> Result<()> {
    let deadline = Instant::now() + SCRATCH_READY_TIMEOUT;
    loop {
        let out = Command::new("psql")
            .args(["-h", "localhost", "-p"])
            .arg(port.to_string())
            .args(["-d", db, "-Atqc", "SELECT pg_is_in_recovery()"])
            .output()
            .map_err(|e| command_exists_hint("psql", e))?;
        if out.status.success() && String::from_utf8_lossy(&out.stdout).trim() == "f" {
            return Ok(());
        }
        if Instant::now() > deadline {
            anyhow::bail!("scratch instance did not finish recovery within {:?}", SCRATCH_READY_TIMEOUT);
        }
        std::thread::sleep(Duration::from_secs(2));
    }
}

async fn validate_restored(target_url: &str) -> Result<(i64, i64)> {
    let pool = sqlx::postgres::PgPoolOptions::new()
        .max_connections(1)
        .connect(target_url)
        .await
        .context("connecting to the restored database")?;
    let kernel_ok: bool = sqlx::query_scalar(
        "SELECT to_regclass('public._bos_sys_info') IS NOT NULL AND to_regclass('public._bos_meta_objects') IS NOT NULL AND to_regclass('public._bos_meta_packages') IS NOT NULL",
    )
    .fetch_one(&pool)
    .await?;
    if !kernel_ok {
        pool.close().await;
        anyhow::bail!("restored database is missing BOS kernel tables");
    }
    let objects: i64 = sqlx::query_scalar("SELECT COUNT(*)::bigint FROM \"_bos_meta_objects\"")
        .fetch_one(&pool)
        .await?;
    let packages: i64 = sqlx::query_scalar("SELECT COUNT(*)::bigint FROM \"_bos_meta_packages\"")
        .fetch_one(&pool)
        .await?;
    pool.close().await;
    Ok((objects, packages))
}

fn quote_ident(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}

async fn terminate_and_block(pool: &sqlx::PgPool, db: &str) -> Result<()> {
    sqlx::query(&format!("ALTER DATABASE {} ALLOW_CONNECTIONS false", quote_ident(db)))
        .execute(pool)
        .await?;
    sqlx::query("SELECT pg_terminate_backend(pid) FROM pg_stat_activity WHERE datname = $1 AND pid <> pg_backend_pid()")
        .bind(db)
        .execute(pool)
        .await?;
    Ok(())
}

pub(crate) fn rollback_name(live: &str, stamp: &str) -> String {
    let suffix = format!("_pre_restore_{stamp}");
    let keep = 63usize.saturating_sub(suffix.len());
    let prefix: String = live.chars().take(keep).collect();
    format!("{prefix}{suffix}")
}

async fn promote(maint: &sqlx::PgPool, live: &str, target: &str) -> Result<String> {
    let stamp = chrono_like_stamp();
    let previous = rollback_name(live, &stamp);
    terminate_and_block(maint, target).await?;
    terminate_and_block(maint, live).await?;
    sqlx::query(&format!("ALTER DATABASE {} RENAME TO {}", quote_ident(live), quote_ident(&previous)))
        .execute(maint)
        .await
        .context("renaming live database")?;
    if let Err(e) = sqlx::query(&format!("ALTER DATABASE {} RENAME TO {}", quote_ident(target), quote_ident(live)))
        .execute(maint)
        .await
    {
        sqlx::query(&format!("ALTER DATABASE {} RENAME TO {}", quote_ident(&previous), quote_ident(live)))
            .execute(maint)
            .await
            .context("rolling back live database rename after a failed promote")?;
        sqlx::query(&format!("ALTER DATABASE {} ALLOW_CONNECTIONS true", quote_ident(live)))
            .execute(maint)
            .await?;
        return Err(anyhow::anyhow!("promote failed, live database restored: {e}"));
    }
    sqlx::query(&format!("ALTER DATABASE {} ALLOW_CONNECTIONS true", quote_ident(live)))
        .execute(maint)
        .await?;
    Ok(previous)
}

fn chrono_like_stamp() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    secs.to_string()
}

pub(crate) async fn run_node_restore(args: RestoreArgs) -> Result<()> {
    if args.promote && !args.confirm {
        anyhow::bail!("--promote replaces the live database; re-run with --confirm after stopping all bosd replicas");
    }
    DatabaseManager::validate_db_name(&args.target_db).map_err(|e| anyhow::anyhow!("{e}"))?;

    let node_config = match crate::node_cmd::resolve_node_config_path(&args.config) {
        Some(path) => NodeConfig::from_file(&path)?,
        None if args.cluster_url.is_some() => NodeConfig::default(),
        None => anyhow::bail!(
            "config '{}' not found; pass --cluster-url with an owner-role URL (or --config ..\\config\\bos-node.toml from dist/bin)",
            args.config.display()
        ),
    };
    let owner_url = args
        .cluster_url
        .clone()
        .unwrap_or_else(|| node_config.database.get_owner_url().to_string());
    let live_db = DatabaseManager::extract_database_name(&owner_url);
    if live_db == args.target_db {
        anyhow::bail!("--target-db must differ from the live database '{live_db}'");
    }
    let maint_url = DatabaseManager::replace_database_name(&owner_url, "postgres");
    let target_url = DatabaseManager::replace_database_name(&owner_url, &args.target_db);

    println!("========================================================");
    println!("BOS RESTORE");
    println!("Cluster (owner):  {}", mask_db_url(&maint_url));
    println!("Live database:    {live_db}");
    println!("Target database:  {}", args.target_db);
    println!("Source:           {}", args.from);
    println!("Promote:          {}", args.promote);
    println!("========================================================");

    let started = Instant::now();
    let maint = sqlx::postgres::PgPoolOptions::new()
        .max_connections(2)
        .connect(&maint_url)
        .await
        .with_context(|| format!("connecting to {}", mask_db_url(&maint_url)))?;
    let exists: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM pg_database WHERE datname = $1)")
        .bind(&args.target_db)
        .fetch_one(&maint)
        .await?;
    if exists {
        maint.close().await;
        anyhow::bail!("target database '{}' already exists; choose a new name", args.target_db);
    }
    sqlx::query(&format!("CREATE DATABASE {}", quote_ident(&args.target_db)))
        .execute(&maint)
        .await
        .context("creating target database")?;
    println!("[1/4] Created empty database '{}'", args.target_db);

    let restore_result = if args.from.eq_ignore_ascii_case("pgbackrest") {
        let stanza = args.stanza.clone().unwrap_or_else(|| "bos".to_string());
        let pg_data = args
            .pg_data
            .clone()
            .ok_or_else(|| anyhow::anyhow!("--pg-data is required with --from pgbackrest"))?;
        let target_time = args.target_time.clone();
        let source_db = live_db.clone();
        let url = target_url.clone();
        let port = args.scratch_port;
        tokio::task::spawn_blocking(move || {
            restore_pgbackrest(&stanza, &pg_data, target_time.as_deref(), port, &source_db, &url)
        })
        .await
        .map_err(|e| anyhow::anyhow!("restore task failed: {e}"))?
    } else {
        let file = PathBuf::from(&args.from);
        let url = target_url.clone();
        let key_env = args.key_env.clone();
        let jobs = args.jobs;
        tokio::task::spawn_blocking(move || restore_logical(&file, &url, &key_env, jobs))
            .await
            .map_err(|e| anyhow::anyhow!("restore task failed: {e}"))?
    };
    if let Err(e) = restore_result {
        maint.close().await;
        return Err(e.context(format!(
            "restore into '{}' failed; the partial database was left for inspection (DROP DATABASE {} when done)",
            args.target_db,
            quote_ident(&args.target_db)
        )));
    }
    println!("[2/4] Restored backup into '{}'", args.target_db);

    let (objects, packages) = validate_restored(&target_url).await?;
    println!("[3/4] Validated kernel: {objects} meta-objects, {packages} packages");

    if args.promote {
        let previous = promote(&maint, &live_db, &args.target_db).await?;
        println!("[4/4] Promoted '{}' to '{live_db}'. Previous live database kept as '{previous}'.", args.target_db);
        println!("      Rollback: ALTER DATABASE {} RENAME TO <name>; ALTER DATABASE {} RENAME TO {};",
            quote_ident(&live_db), quote_ident(&previous), quote_ident(&live_db));
        println!("      Restart bosd replicas now; PgBouncer reconnects on the next client.");
    } else {
        println!("[4/4] Not promoted. Inspect '{}' then re-run with --promote --confirm, or drop it.", args.target_db);
    }
    maint.close().await;
    println!("Restore finished in {:.1}s (RTO measurement for drills).", started.elapsed().as_secs_f64());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_backup_artifacts_from_backup_script() {
        let k = classify_artifact(Path::new("/b/bos_backup_bos_prod_20261207_020000.dump.gz.enc")).expect("enc");
        assert_eq!(k, ArtifactKind { encryption: Encryption::OpenSsl, gzip: true });
        let k = classify_artifact(Path::new("x.dump.gz.age")).expect("age");
        assert_eq!(k, ArtifactKind { encryption: Encryption::Age, gzip: true });
        let k = classify_artifact(Path::new("x.dump.gz")).expect("gz");
        assert_eq!(k, ArtifactKind { encryption: Encryption::None, gzip: true });
        let k = classify_artifact(Path::new("x.DUMP")).expect("plain");
        assert_eq!(k, ArtifactKind { encryption: Encryption::None, gzip: false });
        assert!(classify_artifact(Path::new("x.sql")).is_err());
        assert!(classify_artifact(Path::new("x.tar.gz")).is_err());
    }

    #[test]
    fn rollback_name_fits_postgres_identifier_limit() {
        let name = rollback_name(&"a".repeat(63), "1765100000");
        assert!(name.len() <= 63, "{name}");
        assert!(name.ends_with("_pre_restore_1765100000"));
        assert_eq!(rollback_name("bos_prod", "1"), "bos_prod_pre_restore_1");
    }

    #[test]
    fn identifiers_are_quoted() {
        assert_eq!(quote_ident("bos\"x"), "\"bos\"\"x\"");
    }
}
