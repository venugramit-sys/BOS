use anyhow::{Context, Result};
use bosc_runtime::{
    create_node_router, leader, BosEngine, LeaderElection, NasWorkerDaemon, NodeConfig, NodeRole,
    PackageManager, PageServiceConfig,
};
use clap::{Parser, Subcommand};
use std::fs;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

mod metrics;
mod settings;
mod setup_link;
mod telemetry;

use settings::{env_flag, is_production, validate_metrics_exposure, DaemonSettings};

#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;

const SETUP_TOKEN_TTL: Duration = Duration::from_secs(30 * 60);
const DEFAULT_SHUTDOWN_TIMEOUT_SECS: u64 = 30;
const POST_SHUTDOWN_CLEANUP_TIMEOUT: Duration = Duration::from_secs(10);
const RUNTIME_SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(2);
/// Session-level advisory lock serialising `bosd migrate` across replicas ("BOS_MIGR").
const MIGRATE_LOCK_KEY: i64 = 0x424F_535F_4D49_4752;

const EXIT_FAILURE: u8 = 1;
const EXIT_MIGRATION_FAILED: u8 = 3;
const EXIT_DRAIN_TIMEOUT: u8 = 4;

#[derive(Parser)]
#[command(name = "bosd")]
#[command(version)]
#[command(about = "BOS Production Server Daemon (Axum, SQLx, QuickJS Execution & BNW Worker)", long_about = None)]
struct Cli {
    #[command(subcommand)]
    command: Option<Commands>,
    /// Server configuration file (used when starting directly without a subcommand)
    #[arg(short, long, default_value = "bos-node.toml")]
    config: PathBuf,
}

#[derive(Subcommand)]
enum Commands {
    /// Start the production BOS server node (runs `migrate` first when BOS_AUTO_MIGRATE=true)
    Run {
        #[arg(short, long, default_value = "bos-node.toml")]
        config: PathBuf,
    },
    /// Validate node configuration and verify PostgreSQL connectivity
    Check {
        #[arg(short, long, default_value = "bos-node.toml")]
        config: PathBuf,
    },
    /// Provision/upgrade the kernel schema and apply .bospkg bundle(s); safe to run from every replica
    Migrate {
        #[arg(short, long, default_value = "bos-node.toml")]
        config: PathBuf,
        /// Path to a .bospkg file or directory of bundles (defaults to BOS_MIGRATE_INPUT / [deploy].migrate_input)
        #[arg(short, long)]
        input: Option<PathBuf>,
        /// Allow destructive schema changes (dropped columns or narrowed types)
        #[arg(long)]
        allow_destructive: bool,
    },
}

/// Graceful drain exceeded `BOS_SHUTDOWN_TIMEOUT_SECS`; in-flight requests were cut off.
#[derive(Debug)]
struct ShutdownTimedOut {
    secs: u64,
}

impl std::fmt::Display for ShutdownTimedOut {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "graceful shutdown drain timed out after {}s", self.secs)
    }
}

impl std::error::Error for ShutdownTimedOut {}

#[derive(Debug)]
struct MigrationFailed;

impl std::fmt::Display for MigrationFailed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("schema migration failed")
    }
}

fn exit_code_for(err: &anyhow::Error) -> u8 {
    if err.downcast_ref::<ShutdownTimedOut>().is_some() {
        EXIT_DRAIN_TIMEOUT
    } else if err.downcast_ref::<MigrationFailed>().is_some() {
        EXIT_MIGRATION_FAILED
    } else {
        EXIT_FAILURE
    }
}

fn mask_db_url(url: &str) -> String {
    if let Some(scheme_end) = url.find("://") {
        let after_scheme = &url[scheme_end + 3..];
        let authority_end = after_scheme
            .find(['/', '?', '#'])
            .unwrap_or(after_scheme.len());
        let authority = &after_scheme[..authority_end];
        if let Some(at_pos) = authority.rfind('@') {
            let user_info = &authority[..at_pos];
            let masked_user = if let Some(colon) = user_info.find(':') {
                format!("{}:****", &user_info[..colon])
            } else {
                user_info.to_string()
            };
            return format!(
                "{}://{}@{}",
                &url[..scheme_end],
                masked_user,
                &after_scheme[at_pos + 1..]
            );
        }
    }
    url.to_string()
}

async fn check_non_superuser_in_prod(pool: &sqlx::PgPool, is_prod: bool) -> Result<()> {
    if !is_prod {
        return Ok(());
    }
    let is_super: bool = sqlx::query_scalar("SELECT rolsuper FROM pg_roles WHERE rolname = current_user")
        .fetch_one(pool)
        .await
        .context("could not verify that the app database role is not a superuser")?;
    if is_super {
        anyhow::bail!(
            "Security violation (SEC-03): App database role is PostgreSQL superuser in production!"
        );
    }
    Ok(())
}

fn resolve_config_path(config: &Path) -> Option<PathBuf> {
    if config.exists() {
        return Some(config.to_path_buf());
    }
    let mut dir = std::env::current_dir().ok();
    while let Some(d) = dir {
        let candidate = d.join(config);
        if candidate.exists() {
            return Some(candidate);
        }
        dir = d.parent().map(Path::to_path_buf);
    }
    None
}

async fn run_check(config: PathBuf) -> Result<()> {
    let resolved = resolve_config_path(&config).unwrap_or_else(|| config.clone());
    println!("Checking production node configuration '{}'...", resolved.display());
    let node_config = NodeConfig::from_file(&resolved)?;
    let daemon = DaemonSettings::load(Some(&resolved))?;
    println!("  OK: Node '{}' ({:?})", node_config.node.name, node_config.node.role);
    println!("  OK: Network {}:{}", node_config.network.host, node_config.network.port);
    validate_metrics_exposure(daemon.metrics_bind, daemon.metrics_token.as_deref(), is_production())?;
    match daemon.metrics_bind {
        Some(addr) => println!(
            "  OK: Metrics listener {addr} (scrape token {})",
            if daemon.metrics_token.is_some() { "required" } else { "not set" }
        ),
        None => println!("  OK: Metrics listener disabled"),
    }

    let app_url = node_config.database.get_app_url();
    println!("Testing PostgreSQL connection to '{}'...", mask_db_url(app_url));
    let pool = sqlx::postgres::PgPoolOptions::new()
        .acquire_timeout(Duration::from_secs(
            node_config.database.connection_timeout_seconds,
        ))
        .max_connections(2)
        .connect(app_url)
        .await?;
    sqlx::query("SELECT 1").execute(&pool).await?;
    let check_res = check_non_superuser_in_prod(&pool, is_production()).await;
    pool.close().await;
    check_res?;
    println!("OK: Configuration and database verified.");
    Ok(())
}

fn load_bundles(input: &Path) -> Result<Vec<bosc_ir::PackageBundleIR>> {
    let mut bundles: Vec<bosc_ir::PackageBundleIR> = Vec::new();
    if input.is_dir() {
        let mut paths: Vec<PathBuf> = fs::read_dir(input)
            .with_context(|| format!("reading migrate input {}", input.display()))?
            .filter_map(|entry| entry.ok().map(|e| e.path()))
            .filter(|p| p.is_file() && p.extension().and_then(|s| s.to_str()) == Some("bospkg"))
            .collect();
        paths.sort();
        for path in paths {
            let file = fs::File::open(&path)?;
            let bundle: bosc_ir::PackageBundleIR =
                serde_json::from_reader(std::io::BufReader::new(file))
                    .with_context(|| format!("parsing bundle {}", path.display()))?;
            bundles.push(bundle);
        }
    } else {
        let file = fs::File::open(input)
            .with_context(|| format!("opening migrate input {}", input.display()))?;
        let bundle: bosc_ir::PackageBundleIR =
            serde_json::from_reader(std::io::BufReader::new(file))?;
        bundles.push(bundle);
    }
    if bundles.is_empty() {
        anyhow::bail!("No .bospkg bundles found at '{}'.", input.display());
    }
    Ok(bundles)
}

async fn verify_kernel(pool: &sqlx::PgPool) -> Result<()> {
    let ok: bool = sqlx::query_scalar(
        "SELECT to_regclass('public._bos_sys_info') IS NOT NULL
            AND to_regclass('public._bos_meta_objects') IS NOT NULL
            AND to_regclass('public._bos_meta_packages') IS NOT NULL
            AND to_regclass('public._bos_job_queue') IS NOT NULL",
    )
    .fetch_one(pool)
    .await?;
    if !ok {
        anyhow::bail!("kernel catalog tables are missing after migration");
    }
    Ok(())
}

/// Provision the kernel when absent, apply kernel migrations, then install bundles in
/// dependency order, all under one cluster-wide advisory lock held on the owner role.
async fn apply_migrations(
    node_config: &NodeConfig,
    input: Option<&Path>,
    allow_destructive: bool,
) -> Result<()> {
    let bundles = match input {
        Some(path) => topo_sort_packages(load_bundles(path)?)?,
        None => Vec::new(),
    };
    bosc_runtime::package_manager::set_signed_package_policy(
        bosc_runtime::package_manager::SignedPackagePolicy {
            require_signed: node_config.security.require_signed_packages,
            public_key_hex: node_config.security.package_public_key.clone(),
        },
    );

    let engine = BosEngine::connect_or_create_db(&node_config.database).await?;
    let owner_pool = engine.get_owner_pool().await;
    let mut lock_conn = owner_pool.acquire().await?;
    sqlx::query("SELECT pg_advisory_lock($1)")
        .bind(MIGRATE_LOCK_KEY)
        .execute(&mut *lock_conn)
        .await
        .context("acquiring migration advisory lock")?;
    tracing::info!("migration lock acquired");

    let strategy = node_config.database.storage_strategy.clone();
    let result: Result<()> = async {
        let status = engine.get_system_status().await?;
        if !status.is_provisioned {
            tracing::info!(strategy = %strategy, "provisioning kernel on empty database");
            engine.provision_system(Some(&strategy)).await?;
        }
        let _ = BosEngine::run_kernel_migrations(&owner_pool).await?;
        verify_kernel(&owner_pool).await?;
        for bundle in bundles {
            let pkg_id = bundle.manifest.package_id.clone();
            let res = PackageManager::install_package(
                &owner_pool,
                bundle,
                Some(&strategy),
                allow_destructive,
                false,
            )
            .await
            .with_context(|| format!("installing package {pkg_id}"))?;
            tracing::info!(package = %pkg_id, message = %res.message, "package migrated");
        }
        Ok(())
    }
    .await;

    if let Err(e) = sqlx::query("SELECT pg_advisory_unlock($1)")
        .bind(MIGRATE_LOCK_KEY)
        .execute(&mut *lock_conn)
        .await
    {
        tracing::warn!(error = %e, "migration advisory unlock failed; the lock ends with the session");
    }
    drop(lock_conn);
    engine.pool().await.close().await;
    owner_pool.close().await;
    result
}

async fn run_migrate(config: PathBuf, input: Option<PathBuf>, allow_destructive: bool) -> Result<()> {
    let path = resolve_config_path(&config)
        .ok_or_else(|| anyhow::anyhow!("Configuration file '{}' not found.", config.display()))?;
    let node_config = NodeConfig::from_file(&path)?;
    let daemon = DaemonSettings::load(Some(&path))?;
    let input = input.or(daemon.migrate_input);
    apply_migrations(&node_config, input.as_deref(), allow_destructive)
        .await
        .context(MigrationFailed)?;
    tracing::info!("migration complete");
    Ok(())
}

/// Topologically sort packages in deterministic order using Kahn's algorithm.
/// External dependencies outside this batch remain validated during DB installation.
fn topo_sort_packages(
    bundles: Vec<bosc_ir::PackageBundleIR>,
) -> Result<Vec<bosc_ir::PackageBundleIR>> {
    use std::cmp::Reverse;
    use std::collections::{BinaryHeap, HashMap};

    let n = bundles.len();
    if n <= 1 {
        return Ok(bundles);
    }

    let mut id_to_idx: HashMap<String, usize> = HashMap::with_capacity(n);
    for (idx, b) in bundles.iter().enumerate() {
        let id = b.manifest.package_id.as_str();
        if id_to_idx.insert(id.to_string(), idx).is_some() {
            anyhow::bail!("Duplicate package_id '{}' in migration batch.", id);
        }
    }

    let mut adj: Vec<Vec<usize>> = vec![Vec::new(); n];
    let mut in_degree: Vec<usize> = vec![0; n];
    for (idx, b) in bundles.iter().enumerate() {
        let mut seen_deps = std::collections::HashSet::new();
        for dep in &b.manifest.dependencies {
            if dep == &b.manifest.package_id {
                anyhow::bail!("Package '{}' declares a self-dependency.", dep);
            }
            if let Some(&dep_idx) = id_to_idx.get(dep.as_str()) {
                if seen_deps.insert(dep_idx) {
                    adj[dep_idx].push(idx);
                    in_degree[idx] += 1;
                }
            }
        }
    }

    let mut ready: BinaryHeap<Reverse<(String, usize)>> = BinaryHeap::new();
    for (idx, &deg) in in_degree.iter().enumerate() {
        if deg == 0 {
            ready.push(Reverse((bundles[idx].manifest.package_id.clone(), idx)));
        }
    }

    let mut slots: Vec<Option<bosc_ir::PackageBundleIR>> = bundles.into_iter().map(Some).collect();
    let mut ordered = Vec::with_capacity(n);
    while let Some(Reverse((_, idx))) = ready.pop() {
        if let Some(bundle) = slots[idx].take() {
            ordered.push(bundle);
        }
        for &next_idx in &adj[idx] {
            in_degree[next_idx] -= 1;
            if in_degree[next_idx] == 0 {
                if let Some(ref b) = slots[next_idx] {
                    ready.push(Reverse((b.manifest.package_id.clone(), next_idx)));
                }
            }
        }
    }

    if ordered.len() < n {
        let mut stuck: Vec<String> = in_degree
            .iter()
            .enumerate()
            .filter_map(|(idx, &deg)| {
                if deg > 0 {
                    slots[idx].as_ref().map(|b| b.manifest.package_id.clone())
                } else {
                    None
                }
            })
            .collect();
        stuck.sort();
        anyhow::bail!(
            "Dependency cycle detected among packages: {}",
            stuck.join(", ")
        );
    }

    Ok(ordered)
}

async fn shutdown_signal() {
    let ctrl_c = async {
        if let Err(e) = tokio::signal::ctrl_c().await {
            tracing::warn!("Console Ctrl+C handler failed: {e}");
            std::future::pending::<()>().await;
        }
    };

    #[cfg(unix)]
    let terminate = async {
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(mut signal) => {
                signal.recv().await;
            }
            Err(e) => {
                tracing::warn!("SIGTERM handler failed: {e}");
                std::future::pending::<()>().await;
            }
        }
    };

    #[cfg(windows)]
    let terminate = async {
        match (
            tokio::signal::windows::ctrl_close(),
            tokio::signal::windows::ctrl_break(),
        ) {
            (Ok(mut close), Ok(mut brk)) => {
                tokio::select! {
                    _ = close.recv() => {}
                    _ = brk.recv() => {}
                }
            }
            _ => {
                std::future::pending::<()>().await;
            }
        }
    };

    tokio::select! {
        _ = ctrl_c => tracing::info!("Shutdown signal received (Ctrl+C)"),
        _ = terminate => tracing::info!("Shutdown signal received (SIGTERM)"),
    }
}

/// Resolves once shutdown was requested; never resolves if the signal task vanished
/// without requesting one.
async fn wait_for_shutdown(mut rx: tokio::sync::watch::Receiver<bool>) {
    if rx.wait_for(|requested| *requested).await.is_err() {
        std::future::pending::<()>().await;
    }
}

fn shutdown_timeout_secs() -> u64 {
    std::env::var("BOS_SHUTDOWN_TIMEOUT_SECS")
        .ok()
        .and_then(|s| s.trim().parse::<u64>().ok())
        .filter(|&n| n > 0)
        .unwrap_or(DEFAULT_SHUTDOWN_TIMEOUT_SECS)
}

fn announce_setup_link(settings: &DaemonSettings, node_config: &NodeConfig, token: &str) {
    let url = setup_link::setup_url(
        settings.public_origin.as_deref(),
        &node_config.network.host,
        node_config.network.port,
        token,
    );
    let path = settings.setup_token_file.display().to_string();
    match setup_link::write_secret_file(&settings.setup_token_file, &format!("{url}\n")) {
        Ok(()) => tracing::warn!(
            setup_link_file = %path,
            expires_in_minutes = SETUP_TOKEN_TTL.as_secs() / 60,
            "First-run setup required: the one-time owner link was written to an owner-only file (or run `bosc setup`)"
        ),
        Err(e) => tracing::error!(
            setup_link_file = %path,
            error = %e,
            "First-run setup required but the setup link file could not be written; run `bosc setup` instead"
        ),
    }
}

async fn run_server(config: PathBuf) -> Result<()> {
    let (node_config, config_path) = match resolve_config_path(&config) {
        Some(path) => {
            let abs_path = path.canonicalize().unwrap_or(path);
            tracing::info!(config = %abs_path.display(), "loading configuration");
            let cfg = NodeConfig::from_file(&abs_path)?;
            if let Some(parent) = abs_path.parent() {
                if let Err(e) = std::env::set_current_dir(parent) {
                    tracing::warn!(error = %e, "could not change directory to the config folder");
                }
            }
            (cfg, Some(abs_path))
        }
        None => {
            if config.as_os_str() != "bos-node.toml" {
                anyhow::bail!("Configuration file '{}' does not exist.", config.display());
            }
            (NodeConfig::default(), None)
        }
    };
    let settings = DaemonSettings::load(config_path.as_deref())?;
    let production = is_production();
    validate_metrics_exposure(settings.metrics_bind, settings.metrics_token.as_deref(), production)?;

    let addr = format!("{}:{}", node_config.network.host, node_config.network.port);
    tracing::info!(
        node = %node_config.node.name,
        role = ?node_config.node.role,
        listen = %addr,
        app_database = %mask_db_url(node_config.database.get_app_url()),
        version = env!("CARGO_PKG_VERSION"),
        data_dir = %settings.data_dir.display(),
        production,
        "starting bosd"
    );

    if env_flag("BOS_AUTO_MIGRATE") {
        tracing::info!("BOS_AUTO_MIGRATE=true: applying migrations before serving");
        apply_migrations(&node_config, settings.migrate_input.as_deref(), false)
            .await
            .context(MigrationFailed)?;
    }

    let engine = {
        let mut attempts = 0;
        let max_attempts = 5;
        let mut delay = Duration::from_millis(500);
        loop {
            attempts += 1;
            match BosEngine::connect_or_create_db(&node_config.database).await {
                Ok(eng) => break eng,
                Err(e) if attempts < max_attempts => {
                    tracing::warn!(attempt = attempts, max_attempts, error = %e, "database connection failed");
                    tokio::time::sleep(delay).await;
                    delay = std::cmp::min(delay * 2, Duration::from_secs(5));
                }
                Err(e) => return Err(e.into()),
            }
        }
    };
    engine.set_email_config(node_config.email.clone());

    let pool = engine.pool().await;
    if let Err(err) = check_non_superuser_in_prod(&pool, production).await {
        pool.close().await;
        return Err(err);
    }

    let (leader_shutdown_tx, leader_shutdown_rx) = tokio::sync::watch::channel(false);
    let election = LeaderElection::new(pool.clone(), leader::BACKGROUND_LEADER_LOCK);
    let election = leader::install_background_leader(election);
    let _leader_task = election.spawn_renew_loop(leader::DEFAULT_RENEW_INTERVAL, leader_shutdown_rx);
    let id_state = bosc_runtime::auth_guard::identity_state(&engine).await;
    let tenants_count: i64 = sqlx::query_scalar("SELECT COUNT(*)::bigint FROM \"_bos_tenants\"")
        .fetch_one(&pool)
        .await
        .unwrap_or(0);

    if tenants_count == 0 || id_state.needs_bootstrap() {
        let setup_tok = engine.setup_guard().issue(SETUP_TOKEN_TTL);
        announce_setup_link(&settings, &node_config, &setup_tok);
    } else {
        if let Err(e) = setup_link::remove_if_exists(&settings.setup_token_file) {
            tracing::warn!(error = %e, "could not remove stale setup link file");
        }
        if let Err(e) = PackageManager::seed_workspace_defaults(&pool).await {
            tracing::warn!("Workspace defaults: {e}");
        }
        if let Err(e) = bosc_runtime::db_manager::DatabaseManager::mirror_missing_tenants(&pool).await {
            tracing::warn!("Tenant records: {e}");
        }
    }

    let engine_arc = Arc::new(engine.clone());
    let should_run_nas = match node_config.node.role {
        NodeRole::AllInOne | NodeRole::NasWorker => node_config.nas_worker.enabled,
        NodeRole::Interactive | NodeRole::ApiGateway => false,
    };
    let nas_handle = if should_run_nas {
        Some(NasWorkerDaemon::start(
            engine_arc,
            node_config.nas_worker.clone(),
        ))
    } else {
        None
    };

    if node_config.pages.enabled {
        let cfg = PageServiceConfig::from_node_config(&node_config);
        match engine.start_page_service(cfg).await {
            Ok(svc) => {
                if let Some(err) = svc.compiler_error() {
                    tracing::warn!("Page compiler unavailable ({err}); serving AOT/pre-compiled pages only.");
                } else {
                    tracing::info!("Page service ready (AOT + lazy on-demand fallback)");
                }
            }
            Err(e) => tracing::warn!("Page service startup warning: {e}"),
        }
    }

    let (shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);

    let metrics_task = match settings.metrics_bind {
        Some(metrics_addr) => {
            let listener = metrics::bind(metrics_addr).await?;
            let state = metrics::MetricsState::new(
                engine.clone(),
                settings.metrics_token.clone(),
                settings.metrics_textfile_dir.clone(),
            );
            let rx = shutdown_rx.clone();
            tracing::info!(
                addr = %metrics_addr,
                scrape_token = settings.metrics_token.is_some(),
                "Prometheus metrics listener ready on /metrics"
            );
            Some(tokio::spawn(async move {
                if let Err(e) = axum::serve(listener, metrics::router(state))
                    .with_graceful_shutdown(wait_for_shutdown(rx))
                    .await
                {
                    tracing::error!(error = %e, "metrics listener stopped");
                }
            }))
        }
        None => None,
    };

    let app = create_node_router(engine, node_config)
        .layer(axum::middleware::from_fn(metrics::track_http));
    let listener = tokio::net::TcpListener::bind(&addr)
        .await
        .with_context(|| format!("cannot bind {addr}"))?;
    tracing::info!(listen = %addr, "bosd ready");

    tokio::spawn(async move {
        shutdown_signal().await;
        let _ = shutdown_tx.send(true);
    });

    let drain_secs = shutdown_timeout_secs();
    let serve_fut = axum::serve(
        listener,
        app.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .with_graceful_shutdown(wait_for_shutdown(shutdown_rx.clone()));
    let drain_rx = shutdown_rx.clone();

    let outcome: Result<()> = tokio::select! {
        res = serve_fut => res.map_err(|e| anyhow::anyhow!("HTTP server error: {e}")),
        _ = async {
            wait_for_shutdown(drain_rx).await;
            tokio::time::sleep(Duration::from_secs(drain_secs)).await;
        } => {
            tracing::error!(timeout_secs = drain_secs, "graceful shutdown drain timed out; forcing exit");
            Err(anyhow::Error::new(ShutdownTimedOut { secs: drain_secs }))
        }
    };

    let cleanup = async {
        let _ = leader_shutdown_tx.send(true);
        if let Some(handle) = nas_handle {
            handle.stop().await;
        }
        if let Some(election) = leader::background_election() {
            let _ = election.resign().await;
        }
        pool.close().await;
    };
    if tokio::time::timeout(POST_SHUTDOWN_CLEANUP_TIMEOUT, cleanup).await.is_err() {
        tracing::warn!("worker/pool cleanup did not finish within {:?}", POST_SHUTDOWN_CLEANUP_TIMEOUT);
    }
    if let Some(task) = metrics_task {
        task.abort();
    }
    outcome
}

async fn dispatch(cli: Cli) -> Result<()> {
    match cli.command {
        Some(Commands::Run { config }) => run_server(config).await,
        Some(Commands::Check { config }) => run_check(config).await,
        Some(Commands::Migrate {
            config,
            input,
            allow_destructive,
        }) => run_migrate(config, input, allow_destructive).await,
        None => run_server(cli.config).await,
    }
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let telemetry = telemetry::init();
    let runtime = match tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
    {
        Ok(rt) => rt,
        Err(e) => {
            tracing::error!(error = %e, "failed to start the Tokio runtime");
            return ExitCode::from(EXIT_FAILURE);
        }
    };
    let result = runtime.block_on(dispatch(cli));
    runtime.shutdown_timeout(RUNTIME_SHUTDOWN_TIMEOUT);
    let code = match result {
        Ok(()) => 0,
        Err(e) => {
            let code = exit_code_for(&e);
            tracing::error!(error = format!("{e:#}"), exit_code = code, "bosd exited with an error");
            eprintln!("Error: {e:#}");
            code
        }
    };
    drop(telemetry);
    ExitCode::from(code)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mask_db_url_handles_at_in_password_and_query() {
        assert_eq!(
            mask_db_url("postgres://app:p@ss@w0rd@db.internal:5432/bos?tag=a@b"),
            "postgres://app:****@db.internal:5432/bos?tag=a@b"
        );
        assert_eq!(
            mask_db_url("postgres://app@db.internal:5432/bos"),
            "postgres://app@db.internal:5432/bos"
        );
        assert_eq!(
            mask_db_url("postgres://db.internal:5432/bos?user=x@y"),
            "postgres://db.internal:5432/bos?user=x@y"
        );
    }

    #[test]
    fn exit_codes_distinguish_drain_timeout_and_migration_failure() {
        let drain = anyhow::Error::new(ShutdownTimedOut { secs: 30 });
        assert_eq!(exit_code_for(&drain), EXIT_DRAIN_TIMEOUT);

        let migrate: anyhow::Error = Err::<(), _>(anyhow::anyhow!("relation missing"))
            .context(MigrationFailed)
            .expect_err("context keeps the error");
        assert_eq!(exit_code_for(&migrate), EXIT_MIGRATION_FAILED);
        assert!(format!("{migrate:#}").contains("relation missing"));

        assert_eq!(exit_code_for(&anyhow::anyhow!("bind failed")), EXIT_FAILURE);
        assert_ne!(EXIT_DRAIN_TIMEOUT, 0);
    }

    fn dummy_bundle(id: &str, deps: &[&str]) -> bosc_ir::PackageBundleIR {
        bosc_ir::PackageBundleIR {
            manifest: bosc_ir::PackageManifestIR {
                package_id: id.to_string(),
                name: id.to_string(),
                version: "1.0.0".to_string(),
                publisher: "BOS".to_string(),
                dependencies: deps.iter().map(|s| s.to_string()).collect(),
                optional_features: vec![],
            },
            objects: vec![],
            page_artifacts: Default::default(),
            wasm_artifacts: Default::default(),
            checksum: String::new(),
            signature: None,
            public_key: None,
        }
    }

    #[test]
    fn topo_sort_packages_orders_chains_and_rejects_cycles() {
        let bundles = vec![
            dummy_bundle("app.sales", &["app.inventory", "bos.core"]),
            dummy_bundle("app.inventory", &["app.base"]),
            dummy_bundle("app.base", &["already.installed.core"]),
        ];
        let ordered = super::topo_sort_packages(bundles).expect("valid DAG must sort");
        let ids: Vec<&str> = ordered
            .iter()
            .map(|b| b.manifest.package_id.as_str())
            .collect();
        assert_eq!(ids, vec!["app.base", "app.inventory", "app.sales"]);

        let cyclic = vec![
            dummy_bundle("pkg.a", &["pkg.b"]),
            dummy_bundle("pkg.b", &["pkg.a"]),
        ];
        let err = super::topo_sort_packages(cyclic).expect_err("cycle must fail");
        assert!(err.to_string().contains("cycle"), "{err}");
    }
}
