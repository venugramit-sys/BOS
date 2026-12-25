use anyhow::{Context, Result};
use bosc_runtime::{create_node_router, BosEngine, NasWorkerDaemon, NodeConfig};
use std::fs;
use std::path::{Path, PathBuf};
use crate::script_tools::mask_db_url;

/// Resolve a node config path from dist/bin, repo root, or parent walk.
/// Dist layout: `bos-server/{bin,config,ui}` — from `bin/` try `../config/bos-node.toml`.
pub(crate) fn resolve_node_config_path(config: &Path) -> Option<PathBuf> {
    if config.exists() {
        return Some(config.to_path_buf());
    }
    let name = config.file_name().unwrap_or_else(|| std::ffi::OsStr::new("bos-node.toml"));
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Ok(cwd) = std::env::current_dir() {
        candidates.push(cwd.join(config));
        candidates.push(cwd.join("config").join(name));
        candidates.push(cwd.join("..").join("config").join(name));
        candidates.push(cwd.join("..").join(name));
        let mut dir = Some(cwd);
        while let Some(d) = dir {
            candidates.push(d.join(config));
            candidates.push(d.join("config").join(name));
            dir = d.parent().map(|p| p.to_path_buf());
        }
    }
    candidates.into_iter().find(|p| p.is_file())
}

/// Load node config for CLI commands (`setup-token`, `setup`, `doctor`). Chdirs to dist root when
/// the resolved file lives under `config/`.
/// Connection settings of a node command: the node's own, or only `--db` when it is given.
pub(crate) fn database_for_cli(
    node: &NodeConfig,
    db: Option<String>,
) -> bosc_runtime::node_config::DatabaseSection {
    match db {
        Some(url) => bosc_runtime::node_config::DatabaseSection {
            url,
            ..Default::default()
        },
        None => node.database.clone(),
    }
}

pub(crate) fn load_node_config_for_cli(config: &Path) -> Result<(PathBuf, NodeConfig)> {
    let resolved = resolve_node_config_path(config).with_context(|| {
        format!(
            "Configuration '{}' not found.\n  From dist/bos-server/bin run:\n    .\\bosc.exe setup-token --config ..\\config\\bos-node.toml\n  Or cd to dist/bos-server and pass --config config\\bos-node.toml",
            config.display()
        )
    })?;
    let abs = resolved.canonicalize().unwrap_or_else(|_| resolved.clone());
    let cfg = NodeConfig::from_file(&abs)
        .with_context(|| format!("Failed to load node config '{}'", abs.display()))?;
    if let Some(parent) = abs.parent() {
        let base = if parent
            .file_name()
            .and_then(|s| s.to_str())
            .is_some_and(|n| n.eq_ignore_ascii_case("config"))
        {
            parent.parent().unwrap_or(parent)
        } else {
            parent
        };
        let _ = std::env::set_current_dir(base);
    }
    Ok((abs, cfg))
}

/// Persist the setup URL next to the process CWD so operators can find it after scrollback loss.
pub(crate) fn write_first_run_setup_file(
    public_origin: Option<&str>,
    host: &str,
    port: u16,
    token: &str,
) -> Option<PathBuf> {
    let url = bosc_runtime::setup_token::setup_url(public_origin, host, port, token);
    let dir = PathBuf::from("data");
    let _ = fs::create_dir_all(&dir);
    let path = dir.join("FIRST_RUN_SETUP.txt");
    let body = format!(
        "BOS FIRST-TIME SETUP (one-time owner link · expires in ~30 minutes)\r\n\r\nOpen in browser:\r\n  {url}\r\n\r\nRaw token (paste into Setup Token field):\r\n  {token}\r\n\r\nRe-issue:\r\n  bosc setup-token --config config/bos-node.toml\r\n"
    );
    fs::write(&path, body).ok()?;
    Some(path)
}

/// Svelte compiler for `package build`: `$BOS_UI_RUNTIME/svelte-compiler.js`, the built UI runtime, or
/// the compiler of the UI's installed dependencies.
pub(crate) fn locate_svelte_compiler() -> Option<PathBuf> {
    let mut candidates = Vec::new();
    if let Ok(dir) = std::env::var("BOS_UI_RUNTIME") {
        candidates.push(PathBuf::from(dir).join(bosc_runtime::page_compiler::COMPILER_FILE));
    }
    for base in [".", "..", "../.."] {
        candidates.push(PathBuf::from(base).join("ui/dist/bos-runtime").join(bosc_runtime::page_compiler::COMPILER_FILE));
        candidates.push(PathBuf::from(base).join("ui/node_modules/svelte/compiler/index.js"));
    }
    candidates.into_iter().find(|p| p.is_file())
}

/// Starts the compiled page service; a failure is reported but does not stop the API server.
async fn start_pages(engine: &BosEngine, config: &NodeConfig) {
    let cfg = bosc_runtime::PageServiceConfig::from_node_config(config);
    println!("Resolving pages (artifacts: {}, compiler: {})...", cfg.artifact_root.display(), cfg.runtime_dir.display());
    match engine.start_page_service(cfg).await {
        Ok(service) => match service.compiler_error() {
            None => println!("✓ Page service ready ({} compiler workers).", service.config().workers),
            Some(e) => println!("⚠ Pages are listed but cannot be compiled: {e}"),
        },
        Err(e) => println!("⚠ Page service failed to start: {e}"),
    }
}

/// Binds a TCP listener to the given address. If the port is already occupied by a stale
/// process (common during rapid dev restarts or Ctrl+C residue), automatically terminates
/// the stale process, waits for socket release, and cleanly binds.
async fn bind_listener_with_port_recovery(addr: &str, port: u16) -> Result<tokio::net::TcpListener> {
    match tokio::net::TcpListener::bind(addr).await {
        Ok(l) => Ok(l),
        Err(e)
            if e.kind() == std::io::ErrorKind::AddrInUse
                || e.raw_os_error() == Some(10048)
                || e.raw_os_error() == Some(98) =>
        {
            println!("⚠️  PORT CONFLICT: Port {} is currently occupied.", port);
            println!("🔄 Reclaiming port {} by terminating stale instance...", port);

            #[cfg(target_os = "windows")]
            {
                let cmd = format!(
                    "Get-NetTCPConnection -LocalPort {port} -ErrorAction SilentlyContinue | ForEach-Object {{ Stop-Process -Id $_.OwningProcess -Force -ErrorAction SilentlyContinue }}"
                );
                let _ = std::process::Command::new("powershell")
                    .args(["-NoProfile", "-Command", &cmd])
                    .status();
                tokio::time::sleep(std::time::Duration::from_millis(1500)).await;
            }

            #[cfg(not(target_os = "windows"))]
            {
                let cmd = format!("lsof -ti :{port} | xargs kill -9 2>/dev/null || true");
                let _ = std::process::Command::new("sh")
                    .args(["-c", &cmd])
                    .status();
                tokio::time::sleep(std::time::Duration::from_millis(1500)).await;
            }

            match tokio::net::TcpListener::bind(addr).await {
                Ok(l) => {
                    println!("✓ Successfully reclaimed port {} and initialized listener.", port);
                    Ok(l)
                }
                Err(retry_err) => {
                    anyhow::bail!(
                        "Port {port} is occupied by another process and could not be reclaimed: {retry_err}.\n\
                        Remediation:\n  \
                        - Check active processes with: netstat -ano | findstr :{port}\n  \
                        - Run 'npm run node:kill' to force-stop all stale node processes.\n  \
                        - Or change the port in 'bos-node.toml'."
                    );
                }
            }
        }
        Err(e) => Err(anyhow::anyhow!("Failed to bind to {addr}: {e}")),
    }
}

pub(crate) async fn run_node_init(output: PathBuf, force: bool, db: Option<String>) -> Result<()> {
                if output.exists() && !force {
                    anyhow::bail!("Configuration file '{}' already exists. Use --force to overwrite.", output.display());
                }
                if let Some(parent) = output.parent() {
                    let _ = fs::create_dir_all(parent);
                }
                fs::write(&output, NodeConfig::default_template())?;
                if let Some(ref db_url) = db {
                    println!("Connecting to database for node initialization: {}...", mask_db_url(db_url));
                    let engine = BosEngine::connect(db_url).await?;
                    let pool = engine.pool().await;
                    // Never seed an administrator password here. Day-0 credentials are set only
                    // by first-run provision / `bosc setup`. Apply non-password workspace defaults.
                    if let Err(e) = bosc_runtime::PackageManager::seed_workspace_defaults(&pool).await {
                        eprintln!("⚠️  Workspace defaults: {e}");
                    } else {
                        println!("✓ Applied workspace defaults (no admin password seeded).");
                    }
                }
                println!("========================================================");
                println!("🚀 BOS SERVER NODE CONFIGURATION CREATED");
                println!("========================================================");
                println!("Path: {}", output.display());
                println!("To validate: bosc node check --config {}", output.display());
                println!("To run node: bosc node run --config {}", output.display());
                println!("========================================================");
    Ok(())
}

pub(crate) async fn run_node_check(config: PathBuf) -> Result<()> {
                let resolved_path = resolve_node_config_path(&config).unwrap_or_else(|| config.clone());

                println!("Checking server node configuration profile '{}'...", resolved_path.display());
                let node_config = NodeConfig::from_file(&resolved_path)?;
                println!("  ✓ TOML schema valid");
                println!("  ✓ Node ID: {}", node_config.node.id);
                println!("  ✓ Node Name: {}", node_config.node.name);
                println!("  ✓ Role: {:?}", node_config.node.role);
                println!("  ✓ Network: {}:{}", node_config.network.host, node_config.network.port);
                println!("  ✓ UI Static Hosting: {} (path: {})", if node_config.ui.enabled { "ENABLED" } else { "DISABLED" }, node_config.ui.static_dir);
                println!("  ✓ BNW Worker Daemon: {}", if node_config.nas_worker.enabled { "ENABLED" } else { "DISABLED" });
                println!("  ✓ Default Tenant: {}", node_config.defaults.default_tenant);
                println!("  ✓ Default Company: {}", node_config.defaults.default_company);

                println!("\nTesting database connection to '{}'...", mask_db_url(node_config.database.get_app_url()));
                let pool = sqlx::postgres::PgPoolOptions::new()
                    .acquire_timeout(std::time::Duration::from_secs(node_config.database.connection_timeout_seconds))
                    .max_connections(2)
                    .connect(node_config.database.get_app_url())
                    .await?;

                sqlx::query("SELECT 1").execute(&pool).await?;
                println!("  ✓ App database connection established successfully!");

                let is_super: bool = sqlx::query_scalar("SELECT rolsuper FROM pg_roles WHERE rolname = current_user")
                    .fetch_one(&pool)
                    .await
                    .unwrap_or(false);
                let is_prod = std::env::var("BOS_ENV").map(|v| v.eq_ignore_ascii_case("production")).unwrap_or(false)
                    || std::env::var("NODE_ENV").map(|v| v.eq_ignore_ascii_case("production")).unwrap_or(false);
                if is_super {
                    if is_prod {
                        anyhow::bail!("Security violation (A08/SEC-03): App database role is PostgreSQL superuser in production!");
                    } else {
                        println!("  ⚠️  Notice: App database role is superuser (development mode only; use non-superuser role in production)");
                    }
                } else {
                    println!("  ✓ App database role is non-superuser (SEC-03 verified)");
                }
                pool.close().await;

                if node_config.database.owner_url.is_some() {
                    println!("Testing owner database connection to '{}'...", mask_db_url(node_config.database.get_owner_url()));
                    let opool = sqlx::postgres::PgPoolOptions::new()
                        .acquire_timeout(std::time::Duration::from_secs(node_config.database.connection_timeout_seconds))
                        .max_connections(2)
                        .connect(node_config.database.get_owner_url())
                        .await?;
                    sqlx::query("SELECT 1").execute(&opool).await?;
                    println!("  ✓ Owner database connection established successfully!");
                    opool.close().await;
                }

                println!("\n========================================================");
                println!("✅ NODE CONFIGURATION VERIFIED - READY FOR PRODUCTION");
                println!("========================================================");
    Ok(())
}

pub(crate) async fn run_node_run(config: PathBuf) -> Result<()> {
                let resolved_path = resolve_node_config_path(&config);

                let node_config = match resolved_path {
                    Some(ref path) => {
                        let abs_path = path.canonicalize().unwrap_or_else(|_| path.clone());
                        println!("Loading node configuration from '{}'...", abs_path.display());
                        let cfg = NodeConfig::from_file(&abs_path)?;
                        // Dist layout is `dist/bos-server/{config,ui,bin}/`. Config lives in
                        // `config/`, but relative paths like `./ui/dist` are authored from the
                        // dist root — so chdir to the parent of `config/`, not into `config/`.
                        if let Some(parent) = abs_path.parent() {
                            let base = if parent
                                .file_name()
                                .and_then(|s| s.to_str())
                                .is_some_and(|n| n.eq_ignore_ascii_case("config"))
                            {
                                parent.parent().unwrap_or(parent)
                            } else {
                                parent
                            };
                            let _ = std::env::set_current_dir(base);
                        }
                        cfg
                    }
                    None => {
                        let is_default = config.as_os_str() == "bos-node.toml";
                        if !is_default {
                            anyhow::bail!(
                                "Configuration file '{}' does not exist in the current directory or parent directory.\n  Hint: If you are inside 'dist/bos-server/bin', run: ..\\config\\bos-node.toml or cd .. to 'dist/bos-server'",
                                config.display()
                            );
                        }
                        println!("Configuration '{}' not found, running with default production node profile...", config.display());
                        NodeConfig::default()
                    }
                };

                let addr = format!("{}:{}", node_config.network.host, node_config.network.port);
                let masked_app_url = mask_db_url(node_config.database.get_app_url());
                let masked_owner_url = mask_db_url(node_config.database.get_owner_url());

                println!("========================================================");
                println!("🚀 STARTING BOS SERVER NODE: {}", node_config.node.name);
                println!("========================================================");
                println!("Node ID:          {}", node_config.node.id);
                println!("Role:             {:?}", node_config.node.role);
                println!("Listening On:     http://{}", addr);
                println!("App Database:     {}", masked_app_url);
                if node_config.database.owner_url.is_some() {
                    println!("Owner Database:   {}", masked_owner_url);
                }
                println!("Storage Strategy: {}", node_config.database.storage_strategy);
                println!("Default Tenant:   {}", node_config.defaults.default_tenant);
                println!("Default Company:  {}", node_config.defaults.default_company);
                println!("UI Static Files:  {} (dir: {})", if node_config.ui.enabled { "ACTIVE" } else { "OFF" }, node_config.ui.static_dir);
                println!("BNW Batch Worker: {}", if node_config.nas_worker.enabled { "ACTIVE" } else { "OFF" });
                println!("========================================================");

                println!("Connecting BOS Engine to database with pool knobs...");
                let engine = {
                    let mut attempts = 0;
                    let max_attempts = 5;
                    let mut delay = std::time::Duration::from_millis(500);
                    loop {
                        attempts += 1;
                        match BosEngine::connect_or_create_db(&node_config.database).await {
                            Ok(eng) => break eng,
                            Err(e) if attempts < max_attempts => {
                                eprintln!("⚠️  Failed to connect to database at {} (attempt {}/{}): {}. Retrying in {:?}...", 
                                    masked_app_url, attempts, max_attempts, e, delay);
                                tokio::time::sleep(delay).await;
                                delay = std::cmp::min(delay * 2, std::time::Duration::from_secs(5));
                            }
                            Err(e) => {
                                eprintln!("❌ Fatal: Could not connect to database after {} attempts: {}", attempts, e);
                                return Err(e.into());
                            }
                        }
                    }
                };
                engine.set_email_config(node_config.email.clone());
                let pool = engine.pool().await;

                // B02: Do not reset password on boot. Issue one-time setup token if uninitialized.
                let id_state = bosc_runtime::auth_guard::identity_state(&engine).await;
                let tenants_count: i64 = sqlx::query_scalar("SELECT COUNT(*)::bigint FROM \"_bos_tenants\"")
                    .fetch_one(&pool)
                    .await
                    .unwrap_or(0);

                let mut pending_setup_token = String::new();
                let needs_setup = tenants_count == 0 || id_state.needs_bootstrap();
                if needs_setup {
                    println!(
                        "⏳ First-run setup required (tenants={}, users={}, roles={}). Issuing one-time setup token...",
                        tenants_count, id_state.users, id_state.roles
                    );
                    engine.hydrate_setup_guard_from_db().await;
                    match engine
                        .issue_setup_token(std::time::Duration::from_secs(30 * 60))
                        .await
                    {
                        Ok(tok) => pending_setup_token = tok,
                        Err(e) => {
                            eprintln!("⚠️  Setup token not issued: {e}");
                            eprintln!("   Fix: .\\bosc.exe setup-token --config ..\\config\\bos-node.toml");
                        }
                    }
                } else {
                    println!("✓ Identity state verified: {} user(s), {} role(s). Boot password reset bypassed.", id_state.users, id_state.roles);
                    if let Err(e) = bosc_runtime::PackageManager::seed_workspace_defaults(&pool).await {
                        eprintln!("⚠️  Workspace defaults: {e}");
                    }
                    if let Err(e) = bosc_runtime::db_manager::DatabaseManager::mirror_missing_tenants(&pool).await {
                        tracing::warn!("Tenant records: {e}");
                    }
                }

                let engine_arc = std::sync::Arc::new(engine.clone());

                let should_run_nas = match node_config.node.role {
                    bosc_runtime::NodeRole::AllInOne | bosc_runtime::NodeRole::NasWorker => {
                        node_config.nas_worker.enabled
                    }
                    bosc_runtime::NodeRole::Interactive | bosc_runtime::NodeRole::ApiGateway => false,
                };

                let _nas_handle = if should_run_nas {
                    Some(NasWorkerDaemon::start(
                        engine_arc.clone(),
                        node_config.nas_worker.clone(),
                    ))
                } else {
                    None
                };

                if node_config.pages.enabled {
                    start_pages(&engine, &node_config).await;
                }

                let app = create_node_router(engine, node_config.clone());
                let listener = bind_listener_with_port_recovery(&addr, node_config.network.port).await?;

                // Print setup banner LAST so it is not buried under page-service noise.
                if !pending_setup_token.is_empty() {
                    let config_hint = resolved_path
                        .as_ref()
                        .map(|p| p.display().to_string())
                        .unwrap_or_else(|| config.display().to_string());
                    bosc_runtime::setup_token::print_setup_banner(
                        node_config.network.public_origin.as_deref(),
                        &node_config.network.host,
                        node_config.network.port,
                        &pending_setup_token,
                        &config_hint,
                    );
                    if let Some(path) = write_first_run_setup_file(
                        node_config.network.public_origin.as_deref(),
                        &node_config.network.host,
                        node_config.network.port,
                        &pending_setup_token,
                    ) {
                        println!("✓ Setup link also saved to {}", path.display());
                    }
                    println!("✓ Server Node ready — complete first-run setup before signing in.");
                } else if needs_setup {
                    println!("✓ Server Node ready — but NO setup token was issued.");
                    println!("  Run: .\\bosc.exe setup-token --config ..\\config\\bos-node.toml");
                } else {
                    println!("✓ Server Node ready. Clients can connect with User ID & Password.");
                }
                println!("Press Ctrl+C to stop the server node.\n");

                async fn shutdown_signal() {
                    let ctrl_c = async {
                        if let Err(e) = tokio::signal::ctrl_c().await {
                            eprintln!("⚠️  Console Ctrl+C handler failed to install: {e}");
                        }
                    };

                    #[cfg(unix)]
                    let terminate = async {
                        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
                            Ok(mut signal) => signal.recv().await,
                            Err(e) => {
                                eprintln!("⚠️  SIGTERM handler failed to install: {e}");
                                std::future::pending::<Option<()>>().await
                            }
                        };
                    };

                    #[cfg(windows)]
                    let terminate = async {
                        let mut close = tokio::signal::windows::ctrl_close()
                            .expect("Windows Ctrl+Close handler");
                        let mut brk = tokio::signal::windows::ctrl_break()
                            .expect("Windows Ctrl+Break handler");
                        tokio::select! {
                            _ = close.recv() => {}
                            _ = brk.recv() => {}
                        }
                    };

                    tokio::select! {
                        _ = ctrl_c => {
                            println!("\n🛑 Shutdown signal received (Ctrl+C). Draining in-flight requests...");
                        }
                        _ = terminate => {
                            println!("\n🛑 Shutdown signal received (SIGTERM). Draining in-flight requests...");
                        }
                    }
                }

                let serve_result = axum::serve(listener, app)
                    .with_graceful_shutdown(shutdown_signal())
                    .await;

                if let Err(ref e) = serve_result {
                    eprintln!("🛑 Server encountered fatal error: {}", e);
                }

                if let Some(nas_handle) = _nas_handle {
                    println!("Stopping BNW worker daemon...");
                    nas_handle.stop().await;
                }
                println!("Closing database connection pool...");
                pool.close().await;
                println!("✓ BOS Server Node shutdown complete.");
                serve_result?;
    Ok(())
}
