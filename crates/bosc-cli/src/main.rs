use anyhow::{Context, Result};
use package_cmd::check_package_with_deps;
use bosc_analyzer::SemanticAnalyzer;
use bosc_codegen_db::PostgresGenerator;
use bosc_runtime::{
    BosEngine, FirstRunProvisionRequest, QuickJsEngine, SchemaSyncOptions, SchemaSyncRequest,
    SessionContext,
};
use bosc_syntax::{Lexer, Parser};
use clap::{Parser as ClapParser, Subcommand};
use std::fs;
use std::path::PathBuf;
use uuid::Uuid;

mod lsp;
mod redact;
mod script_tools;
mod doctor;
mod node_cmd;
mod package_cmd;
mod package_scaffold;
mod packcop;
mod watch_cmd;
mod audit_cmd;
mod events_cmd;
mod restore_cmd;
mod test_live;

#[derive(ClapParser)]
#[command(name = "bosc")]
#[command(about = "BOS Script Compiler and Infrastructure Engine", long_about = None)]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// Compile BOS script files into PostgreSQL DDL or JSON Bytecode IR
    Build {
        #[arg(short, long)]
        input: PathBuf,
        #[arg(short, long)]
        output: Option<PathBuf>,
        #[arg(long)]
        emit_ir: bool,
    },
    /// Execute a Codeunit procedure bytecode against PostgreSQL database
    Run {
        #[arg(short, long)]
        codeunit: String,
        #[arg(short, long)]
        method: String,
        #[arg(short, long, default_value = "{}")]
        params: String,
        #[arg(short, long)]
        file: Option<PathBuf>,
        #[arg(short, long, default_value = "postgres://postgres:postgres@localhost:5432/bos_dev")]
        db: String,
    },
    /// Compile and synchronize the schema of a BOS script into PostgreSQL (one transaction)
    Deploy {
        #[arg(short, long)]
        input: PathBuf,
        #[arg(short, long, default_value = "postgres://postgres:postgres@localhost:5432/bos_dev")]
        db: String,
        /// Package that owns the deployed objects
        #[arg(long, default_value = "bos.app")]
        package: String,
        /// Permit changes that delete or truncate data (dropped fields, narrowed types)
        #[arg(long)]
        allow_destructive: bool,
        /// Show the planned schema changes, then roll everything back
        #[arg(long)]
        dry_run: bool,
    },
    /// Run verification tests against live PostgreSQL infrastructure
    TestLive {
        #[arg(short, long, default_value = "postgres://postgres:postgres@localhost:5432/bos_dev")]
        db: String,
    },
    /// Detect locally installed and running database providers (PostgreSQL, MySQL, SQL Server, Redis, ClickHouse, SQLite)
    DetectDb,
    /// Provision BOS System Kernel on a PostgreSQL database
    Provision {
        #[arg(short, long, default_value = "postgres://postgres:postgres@localhost:5432/bos_dev")]
        db: String,
        #[arg(short, long, default_value = "shared_rls")]
        strategy: String,
    },
    /// Create a new database in PostgreSQL cluster
    CreateDb {
        #[arg(short, long)]
        name: String,
        #[arg(short, long, default_value = "postgres://postgres:postgres@localhost:5432/postgres")]
        cluster_url: String,
        #[arg(short, long, default_value = "shared_rls")]
        strategy: String,
        #[arg(long, default_value = "DEFAULT")]
        tenant: String,
        #[arg(long, default_value = "MAIN")]
        company: String,
        /// Skip automatic bos.core import (not recommended — Day-0 admin setup needs identity tables)
        #[arg(long)]
        no_base_packages: bool,
        /// Additional package IDs to import at creation (comma-separated or multiple)
        #[arg(short, long, value_delimiter = ',')]
        packages: Vec<String>,
    },
    /// Manage BOS Packages (.bospkg bundles)
    Package {
        #[command(subcommand)]
        action: PackageCommands,
    },
    /// Manage and run configurable Server Nodes (MS Navision NAS / NST Equivalent)
    Node {
        #[command(subcommand)]
        action: NodeCommands,
    },
    /// Auth emergency / recovery helpers
    Auth {
        #[command(subcommand)]
        action: AuthCommands,
    },
    /// Run the Language Server Protocol (LSP) daemon for IDE integration
    Lsp,
    /// Export TypeScript ambient declarations (.d.ts) for the QuickJS `ctx` surface
    Dts {
        #[arg(short, long)]
        output: Option<PathBuf>,
    },
    /// Format `.bos` sources (`--check` for CI)
    Fmt {
        #[arg(value_name = "FILES", required = true)]
        files: Vec<PathBuf>,
        #[arg(long)]
        check: bool,
    },
    /// First-run workspace provisioning (DB → tenant → company → superadmin)
    Setup {
        #[arg(short, long, default_value = "bos-node.toml")]
        config: PathBuf,
        #[arg(long)]
        db: Option<String>,
        #[arg(long, default_value = "DEFAULT")]
        tenant: String,
        #[arg(long, default_value = "Default Organization")]
        tenant_name: String,
        #[arg(long, default_value = "MAIN")]
        company: String,
        #[arg(long, default_value = "Main Company")]
        company_name: String,
        #[arg(long, default_value = "admin")]
        admin_username: String,
        #[arg(long)]
        admin_password: Option<String>,
        #[arg(long, default_value = "admin@bos.local")]
        admin_email: String,
    },
    /// Re-issue / print the one-time Day-0 setup token (refuses after workspace is claimed)
    SetupToken {
        #[arg(short, long, default_value = "bos-node.toml")]
        config: PathBuf,
        #[arg(long)]
        db: Option<String>,
    },
    /// Reset a local user's password (Day-0 repair when setup password did not stick)
    ResetAdminPassword {
        #[arg(short, long, default_value = "bos-node.toml")]
        config: PathBuf,
        #[arg(long)]
        db: Option<String>,
        #[arg(long, default_value = "admin")]
        username: String,
        /// Prefer `BOS_ADMIN_PASSWORD` env instead of passing on the command line
        #[arg(long)]
        password: Option<String>,
    },
    /// Node/environment health report
    Doctor {
        #[arg(short, long, default_value = "bos-node.toml")]
        config: PathBuf,
        #[arg(long)]
        offline: bool,
        #[arg(long)]
        json: bool,
    },
    /// Disaster-recovery restore drill (scratch DB validate; DBI-08)
    RestoreDrill {
        #[arg(short, long, default_value = "bos-node.toml")]
        config: PathBuf,
        #[arg(long)]
        backup_file: Option<PathBuf>,
        #[arg(long)]
        scratch_db: Option<String>,
        #[arg(long)]
        cluster_url: Option<String>,
        #[arg(long)]
        keep_scratch_db: bool,
    },
    /// Cryptographic audit-trail verification (ADR-0007)
    Audit {
        #[command(subcommand)]
        action: AuditCommands,
    },
    /// Discover `@businessEvent` publishers (Milestone 7b event catalog)
    Events {
        #[command(subcommand)]
        action: EventsCommands,
    },
    /// Fast offline lex/parse/semantic check on a BOS package directory or .bos file (includes PackCop lite)
    Check {
        #[arg(value_name = "PATH", default_value = ".")]
        path: PathBuf,
        #[arg(long)]
        deny_warnings: bool,
        #[arg(long)]
        json: bool,
    },
    /// Lint BOS script files for N+1 and quality heuristics
    Lint {
        #[arg(value_name = "FILES", required = true)]
        files: Vec<PathBuf>,
        #[arg(long)]
        deny_warnings: bool,
    },
    /// Watch a package directory: on change → check → non-destructive install
    Watch {
        #[arg(value_name = "PATH", default_value = ".")]
        path: PathBuf,
        #[arg(short, long, visible_alias = "database-url", env = "DATABASE_URL", hide_env_values = true)]
        db: String,
        #[arg(long, default_value_t = 1000)]
        interval_ms: u64,
        #[arg(long)]
        once: bool,
    },
}

#[derive(Subcommand)]
enum AuditCommands {
    /// Verify the SHA-256 hash chain
    Verify {
        #[arg(short, long, visible_alias = "database-url", env = "DATABASE_URL", hide_env_values = true)]
        db: String,
        #[arg(short, long)]
        tenant: Option<Uuid>,
        #[arg(long)]
        all_tenants: bool,
    },
}

#[derive(Subcommand)]
enum EventsCommands {
    /// List `@businessEvent` methods under a package directory or workspace
    List {
        /// Package directory, `packages/`, or repo root
        #[arg(value_name = "PATH", default_value = ".")]
        path: PathBuf,
        /// Filter by package_id
        #[arg(long = "package")]
        package: Option<String>,
        #[arg(long)]
        json: bool,
    },
}

#[derive(Subcommand)]
enum AuthCommands {
    /// Enable or disable emergency maintenance login (stamp + BOS_EMERGENCY_PASSWORD)
    BreakGlass {
        #[arg(short, long, default_value = "bos-node.toml")]
        config: PathBuf,
        /// Create `.bos-break-glass` next to the node config (node restart required)
        #[arg(long, conflicts_with = "disable")]
        enable: bool,
        /// Remove the break-glass stamp
        #[arg(long)]
        disable: bool,
    },
}

#[derive(Subcommand)]
enum NodeCommands {
    /// Initialize a new server node configuration template (bos-node.toml)
    Init {
        #[arg(short, long, default_value = "bos-node.toml")]
        output: PathBuf,
        /// Force overwrite if file already exists
        #[arg(short, long)]
        force: bool,
    },
    /// Validate node configuration profile and test database connectivity
    Check {
        #[arg(short, long, default_value = "bos-node.toml")]
        config: PathBuf,
    },
    /// Start the configurable BOS Server Node (serving UI, API, and BNW worker)
    Run {
        #[arg(short, long, default_value = "bos-node.toml")]
        config: PathBuf,
    },
    /// Restore a backup onto a new database (optional promote)
    Restore {
        #[arg(short, long, default_value = "bos-node.toml")]
        config: PathBuf,
        /// Backup artifact path, or `pgbackrest`
        #[arg(long)]
        from: String,
        /// New database name (must differ from live)
        #[arg(long)]
        target_db: String,
        /// Owner-role cluster URL (overrides config)
        #[arg(long)]
        cluster_url: Option<String>,
        /// After validate, rename target into live (keeps old live for rollback)
        #[arg(long)]
        promote: bool,
        /// Required with --promote
        #[arg(long)]
        confirm: bool,
        #[arg(long, default_value = "BOS_BACKUP_ENCRYPTION_KEY")]
        key_env: String,
        #[arg(long, default_value_t = 4)]
        jobs: u32,
        #[arg(long)]
        stanza: Option<String>,
        #[arg(long)]
        pg_data: Option<PathBuf>,
        #[arg(long)]
        target_time: Option<String>,
        #[arg(long, default_value_t = 5433)]
        scratch_port: u16,
    },
}

#[derive(Subcommand)]
enum PackageCommands {
    /// Scaffold a new package directory (bos.json + starter .bos)
    New {
        /// Package id (e.g. demo.foo)
        #[arg(value_name = "PACKAGE_ID")]
        package_id: String,
        /// Template: empty | vertical | extension
        #[arg(long, default_value = "vertical")]
        template: String,
        /// Output directory (default: packages/<package_id>)
        #[arg(short, long)]
        output: Option<PathBuf>,
        /// Overwrite scaffold files if the directory already exists
        #[arg(long)]
        force: bool,
        /// For `--template extension`: host `Table` or `Table,Page` (default HelloItem,HelloItemCard)
        #[arg(long = "extends", value_name = "TABLE[,PAGE]")]
        extends: Option<String>,
    },
    /// Compile a BOS package directory or script into a verified .bospkg package bundle
    Build {
        /// Package directory (containing bos.json) or path to .bos script
        #[arg(value_name = "PATH")]
        path: Option<PathBuf>,
        #[arg(short, long)]
        input: Option<PathBuf>,
        #[arg(short, long)]
        output: Option<PathBuf>,
        #[arg(long)]
        package_id: Option<String>,
        #[arg(long)]
        name: Option<String>,
        #[arg(long)]
        version: Option<String>,
        #[arg(long)]
        publisher: Option<String>,
    },
    /// Package-level PackCop / marketplace metadata checklist (not a store)
    Check {
        /// Package directory or .bospkg
        #[arg(value_name = "PATH")]
        path: PathBuf,
        /// Require marketplace metadata fields (deps, publisher, version, signature slot)
        #[arg(long)]
        marketplace: bool,
        /// Prior .bospkg baseline — fail if tables were dropped (upgrade PackCop)
        #[arg(long)]
        baseline: Option<PathBuf>,
        /// Allow intentional table drops vs baseline (repeatable)
        #[arg(long = "allow-drop", value_name = "TABLE")]
        allow_drop: Vec<String>,
        #[arg(long)]
        deny_warnings: bool,
    },
    /// Sign a .bospkg with an ed25519 private key (hex or 32-byte file)
    Sign {
        /// Path to .bospkg
        #[arg(value_name = "BOSPKG")]
        path: PathBuf,
        /// Hex-encoded 32-byte ed25519 seed/private key
        #[arg(long)]
        key_hex: Option<String>,
        /// Path to 32-byte raw or hex key file (or env BOS_PACKAGE_SIGNING_KEY)
        #[arg(long)]
        key_file: Option<PathBuf>,
        /// Write signed bundle here (default: overwrite input)
        #[arg(short, long)]
        output: Option<PathBuf>,
    },
    /// Install a .bospkg package bundle, package directory, or BOS script into PostgreSQL database
    Install {
        /// Package directory (containing bos.json), .bospkg bundle, or .bos script
        #[arg(value_name = "PATH")]
        path: Option<PathBuf>,
        #[arg(short, long)]
        input: Option<PathBuf>,
        #[arg(short, long, default_value = "postgres://postgres:postgres@localhost:5432/bos_dev")]
        db: String,
        #[arg(long)]
        package_id: Option<String>,
        #[arg(long)]
        name: Option<String>,
        #[arg(long)]
        version: Option<String>,
        #[arg(long)]
        publisher: Option<String>,
        /// Permit schema changes that delete or truncate data
        #[arg(long)]
        allow_destructive: bool,
        /// Preview SchemaSync + onUpgrade without mutating catalog/vault
        #[arg(long)]
        dry_run: bool,
    },
    /// One-shot ship: check → (optional baseline) → build → sign → preview → install → verify
    Release {
        /// Package directory containing bos.json
        #[arg(value_name = "PATH")]
        path: PathBuf,
        #[arg(short, long, default_value = "postgres://postgres:postgres@localhost:5432/bos_dev")]
        db: String,
        /// Prior .bospkg for PackCop baseline
        #[arg(long)]
        baseline: Option<PathBuf>,
        #[arg(long = "allow-drop", value_name = "TABLE")]
        allow_drop: Vec<String>,
        /// Hex ed25519 key (or env BOS_PACKAGE_SIGNING_KEY / --key-file)
        #[arg(long)]
        key_hex: Option<String>,
        #[arg(long)]
        key_file: Option<PathBuf>,
        /// Skip signing (dev only; staging gates should sign)
        #[arg(long)]
        skip_sign: bool,
        /// Preview only (stop after install --dry-run)
        #[arg(long)]
        dry_run: bool,
        #[arg(long)]
        allow_destructive: bool,
        #[arg(long)]
        marketplace: bool,
        #[arg(long)]
        deny_warnings: bool,
    },
    /// Uninstall a package from the catalog (wraps engine uninstall; prefer forward-fix for upgrades)
    Uninstall {
        #[arg(value_name = "PACKAGE_ID")]
        package_id: String,
        #[arg(short, long, default_value = "postgres://postgres:postgres@localhost:5432/bos_dev")]
        db: String,
        #[arg(long)]
        allow_destructive: bool,
        #[arg(long)]
        dry_run: bool,
    },
    /// Reinstall a prior vault version (schema expand is NOT auto-undone; forward-fix preferred)
    Rollback {
        #[arg(value_name = "PACKAGE_ID")]
        package_id: String,
        /// Target version previously stored in the package vault
        #[arg(long = "to", value_name = "VERSION")]
        to_version: String,
        #[arg(short, long, default_value = "postgres://postgres:postgres@localhost:5432/bos_dev")]
        db: String,
        #[arg(long)]
        allow_destructive: bool,
        #[arg(long)]
        dry_run: bool,
    },
    /// List installed packages from catalog
    List {
        #[arg(short, long, default_value = "postgres://postgres:postgres@localhost:5432/bos_dev")]
        db: String,
    },
}

fn parse_cli() -> Cli {
    // Windows default stack (~1 MiB) is too small for clap derive on the full Commands tree.
    let handle = match std::thread::Builder::new()
        .name("bosc-cli-parse".into())
        .stack_size(16 * 1024 * 1024)
        .spawn(Cli::parse)
    {
        Ok(h) => h,
        Err(e) => {
            eprintln!("fatal: failed to spawn CLI parse thread: {e}");
            std::process::exit(1);
        }
    };
    match handle.join() {
        Ok(cli) => cli,
        Err(_) => {
            eprintln!("fatal: CLI parse thread panicked (likely stack overflow)");
            std::process::exit(1);
        }
    }
}

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::fmt::init();
    let cli = parse_cli();

    match cli.command {
        Commands::Build { input, output, emit_ir } => {
            let source = fs::read_to_string(&input)?;
            let mut lexer = Lexer::new(&source);
            let tokens = lexer.tokenize()?;
            let mut parser = Parser::with_source(tokens, source.clone());
            let program = parser.parse_program()?;

            let package_name = input
                .file_stem()
                .and_then(|stem| stem.to_str())
                .filter(|stem| !stem.is_empty())
                .unwrap_or("package");
            let analyzer = SemanticAnalyzer::new(package_name);
            let model_ir = analyzer.analyze_and_lower(&program)?;

            if emit_ir {
                let json_ir = serde_json::to_string_pretty(&model_ir)?;
                if let Some(out_path) = output {
                    fs::write(&out_path, &json_ir)?;
                    println!("Compiled Bytecode IR written to {:?}", out_path);
                } else {
                    println!("{}", json_ir);
                }
            } else {
                let codegen = PostgresGenerator::new();
                let ddl = codegen.generate_ddl(&model_ir);

                if let Some(out_path) = output {
                    fs::write(&out_path, &ddl)?;
                    println!("Compiled DDL written to {:?}", out_path);
                } else {
                    println!("{}", ddl);
                }
            }
        }
        Commands::Run { codeunit, method, params, file, db } => {
            println!("Connecting to PostgreSQL database at {}...", crate::redact::mask_db_url(&db));
            let engine = BosEngine::connect(&db).await?;

            if let Some(file_path) = file {
                let content = fs::read_to_string(&file_path)?;
                if file_path.extension().and_then(|s| s.to_str()) == Some("json") {
                    if let Ok(cu) = serde_json::from_str::<bosc_ir::CodeunitIR>(&content) {
                        println!("Registering Codeunit from JSON IR: {}", cu.name);
                        engine.register_codeunit(cu).await?;
                    }
                } else {
                    let mut lexer = Lexer::new(&content);
                    let tokens = lexer.tokenize()?;
                    let mut parser = Parser::with_source(tokens, content.clone());
                    let program = parser.parse_program()?;
                    let analyzer = SemanticAnalyzer::new("script-runner");
                    let model_ir = analyzer.analyze_and_lower(&program)?;
                    for cu in model_ir.codeunits {
                        println!("Registering Codeunit from script: {}", cu.name);
                        engine.register_codeunit(cu).await?;
                    }
                }
            }

            let params_val: serde_json::Value = serde_json::from_str(&params)
                .map_err(|e| anyhow::anyhow!("Invalid params JSON: {}", e))?;

            let ctx = SessionContext {
                tenant_id: Uuid::nil(),
                company_id: Uuid::nil(),
                user_id: Uuid::new_v4(),
                roles: vec!["Admin".to_string()],
            };

            println!("Executing procedure {}.{}...", codeunit, method);
            let result = engine.execute_procedure(&codeunit, &method, params_val, &ctx).await?;

            println!("\n=== EXECUTION RESULT ===");
            println!("Status: {}", if result.success { "SUCCESS" } else { "FAILED" });
            println!("Codeunit: {}", result.codeunit);
            println!("Method: {}", result.method);
            println!("\nMutated Payload Data:\n{}", serde_json::to_string_pretty(&result.mutated_data)?);
            println!("\nBytecode Evaluation Logs:");
            for log in &result.logs {
                println!("  ✓ {}", log);
            }
        }
        Commands::Deploy { input, db, package, allow_destructive, dry_run } => {
            println!("Connecting to PostgreSQL database...");
            let engine = BosEngine::connect(&db).await?;

            let (bundle, ddl, model_ir) = package_cmd::compile_package_from_path(
                &input,
                Some(package.clone()),
                None,
                None,
                None,
            )?;

            println!("Synchronizing schema{}...", if dry_run { " (dry run)" } else { "" });
            let report = engine
                .sync_schema(
                    &SchemaSyncRequest {
                        package_name: package.clone(),
                        source: "cli".to_string(),
                        tables: model_ir.tables.clone(),
                        extensions: model_ir.table_extensions.clone(),
                        ddl,
                        applied_by: None,
                    },
                    &SchemaSyncOptions { allow_destructive, dry_run },
                )
                .await?;
            script_tools::print_schema_report(&report);
            if dry_run {
                if !report.blocked.is_empty() {
                    println!("Re-run with --allow-destructive to apply the blocked changes.");
                }
                println!("Dry run complete: nothing was changed.");
                return Ok(());
            }

            let res = engine.install_package(bundle, allow_destructive).await?;
            println!(
                "Deployment successful! {} meta-objects from package '{}' provisioned and activated.",
                res.objects_installed, res.package_id
            );
        }
        Commands::TestLive { db } => {
            test_live::run_test_live(db).await?;
        }
        Commands::DetectDb => {
            use bosc_runtime::DatabaseDetector;
            println!("Scanning local system for installed and running database providers...\n");
            let dbs = DatabaseDetector::scan_all();

            println!("{:<32} {:<10} {:<16} {:<32}", "DATABASE PROVIDER", "STATUS", "ENDPOINT", "DETAILS");
            println!("{:-<95}", "");

            for db in dbs {
                let status = if db.is_running { "RUNNING" } else { "OFFLINE" };
                let endpoint = if db.port > 0 {
                    format!("{}:{}", db.host, db.port)
                } else {
                    "embedded".to_string()
                };

                println!("{:<32} {:<10} {:<16} {:<32}", db.display_name, status, endpoint, db.details);
                if let Some(bin) = db.binary_path {
                    println!("    -> Binary path: {}", bin.display());
                }
            }
            println!("\nBOS Default Connection String:");
            println!("  postgres://postgres:postgres@localhost:5432/bos_dev\n");
        }
        Commands::Provision { db, strategy } => {
            println!("Connecting to PostgreSQL database at {}...", crate::redact::mask_db_url(&db));
            let engine = BosEngine::connect(&db).await?;
            println!("Provisioning BOS System Kernel with strategy '{}'...", strategy);
            let status = engine.provision_system(Some(&strategy)).await?;
            println!("========================================================");
            println!("🚀 BOS SYSTEM KERNEL PROVISIONED");
            println!("========================================================");
            println!("Kernel Version:    {}", status.kernel_version.unwrap_or_default());
            println!("Storage Strategy:  {}", status.storage_strategy.unwrap_or_default());
            println!("Status:            {}", status.status.unwrap_or_default());
            println!("Meta-Objects:      {}", status.meta_objects_count);
            println!("Tenants:           {}", status.tenants_count);
            println!("Companies:         {}", status.companies_count);
            println!("========================================================");
        }
        Commands::CreateDb { name, cluster_url, strategy, tenant, company, no_base_packages, packages } => {
            println!("Connecting to PostgreSQL cluster at {}...", crate::redact::mask_db_url(&cluster_url));
            let engine = BosEngine::connect(&cluster_url).await?;
            let req = bosc_runtime::db_manager::CreateDatabaseRequest {
                name: name.clone(),
                init_extensions: true,
                provision_system: true,
                storage_strategy: Some(strategy.clone()),
                tenant_id: None,
                tenant_code: Some(tenant.clone()),
                tenant_name: Some(format!("Tenant {}", tenant)),
                company_id: None,
                company_code: Some(company.clone()),
                company_name: Some(format!("Company {}", company)),
                import_base_packages: !no_base_packages,
                packages: packages.clone(),
                template: None,
                base_currency: None,
                country_code: None,
                fiscal_year_start_month: None,
            };
            println!(
                "Creating new database '{}' with strategy '{}' (base packages: {})...",
                name,
                strategy,
                if !no_base_packages {
                    "bos.core required"
                } else {
                    "disabled (--no-base-packages)"
                }
            );
            let res = engine.create_database(&req).await?;
            let pkgs: Vec<String> = res
                .get("packages_installed")
                .and_then(|v| v.as_array())
                .map(|a| {
                    a.iter()
                        .filter_map(|v| v.as_str().map(str::to_string))
                        .collect()
                })
                .unwrap_or_default();
            if !no_base_packages && !pkgs.iter().any(|p| p.eq_ignore_ascii_case("bos.core")) {
                anyhow::bail!(
                    "create-db finished without bos.core in packages_installed (got [{}]). Re-run from repo/dist root so packages/bos.core is visible, or set BOS_PACKAGES_DIR.",
                    pkgs.join(", ")
                );
            }
            println!("========================================================");
            println!("🚀 NEW DATABASE CREATED SUCCESSFULLY");
            println!("========================================================");
            println!("Database Name:    {}", name);
            println!("Storage Strategy: {}", strategy);
            println!(
                "Packages:          {}",
                if pkgs.is_empty() {
                    "(none)".to_string()
                } else {
                    pkgs.join(", ")
                }
            );
            if !no_base_packages {
                println!("Identity tables:  public.\"user\" + public.\"role\" (verified)");
            }
            println!("Result:           {}", res);
            println!("========================================================");
            if !no_base_packages {
                println!();
                println!("NEXT (Day-0 — create first admin via setup token, not a baked password):");
                println!("  Repo:  set [database].url in nodes/dev.toml → cargo run -p bosc-cli -q -- node run --config nodes/dev.toml");
                println!("         re-issue: cargo run -p bosc-cli -q -- setup-token --config nodes/dev.toml");
                println!("  Dist:  set [database].url in config/bos-node.toml → .\\bosc.exe node run --config ..\\config\\bos-node.toml");
                println!("         (from bin/) re-issue: .\\bosc.exe setup-token");
                println!("  Copy the FIRST-TIME SETUP URL at end of boot (also data/FIRST_RUN_SETUP.txt).");
                println!("  See scripts/cloud/DAY0_SETUP.md");
            }
        }
        Commands::Package { action } => match action {
            PackageCommands::New {
                package_id,
                template,
                output,
                force,
                extends,
            } => {
                let tmpl = package_scaffold::PackageTemplate::parse(&template)?;
                let out = output.unwrap_or_else(|| PathBuf::from("packages").join(&package_id));
                package_scaffold::scaffold_package(
                    &package_id,
                    tmpl,
                    &out,
                    force,
                    extends.as_deref(),
                )?;
            }
            PackageCommands::Check {
                path,
                marketplace,
                baseline,
                allow_drop,
                deny_warnings,
            } => {
                packcop::run_package_check(
                    &path,
                    marketplace,
                    baseline.as_deref(),
                    &allow_drop,
                    deny_warnings,
                )?;
            }
            PackageCommands::Sign {
                path,
                key_hex,
                key_file,
                output,
            } => {
                packcop::sign_bospkg(&path, key_hex.as_deref(), key_file.as_deref(), output.as_deref())?;
            }
            PackageCommands::Build { path, input, output, package_id, name, version, publisher } => {
                let target = path.or(input).unwrap_or_else(|| PathBuf::from("."));
                let (bundle, _ddl, model_ir) = package_cmd::compile_package_from_path(
                    &target,
                    package_id,
                    name,
                    version,
                    publisher,
                )?;
                let resolved_id = bundle.manifest.package_id.clone();

                let dist_pkg_dir = PathBuf::from("dist").join("packages").join(&resolved_id);
                let bytecode_dir = dist_pkg_dir.join("bytecode");
                let schema_dir = dist_pkg_dir.join("schema");
                let pages_dir = dist_pkg_dir.join("pages");
                let _ = fs::create_dir_all(&bytecode_dir);
                let _ = fs::create_dir_all(&schema_dir);
                let _ = fs::create_dir_all(&pages_dir);

                // 1. Ahead-of-Time QuickJS Bytecode (.qbc) Compilation with Magic Header & CRC32
                let mut bytecodes = Vec::new();
                for cu in &model_ir.codeunits {
                    if let Ok(art) = bosc_analyzer::BytecodeCompiler::compile_codeunit(cu) {
                        let out_file = bytecode_dir.join(format!("{}.qbc", cu.name));
                        let _ = fs::write(&out_file, art.to_binary_envelope());
                        bytecodes.push(art);
                    }
                }
                for tl in &model_ir.table_logics {
                    if let Ok(art) = bosc_analyzer::BytecodeCompiler::compile_tablelogic(tl) {
                        let out_file = bytecode_dir.join(format!("{}.qbc", tl.name));
                        let _ = fs::write(&out_file, art.to_binary_envelope());
                        bytecodes.push(art);
                    }
                }
                for sm in &model_ir.state_machines {
                    if let Ok(art) = bosc_analyzer::BytecodeCompiler::compile_statemachine(sm) {
                        let out_file = bytecode_dir.join(format!("{}.qbc", sm.name));
                        let _ = fs::write(&out_file, art.to_binary_envelope());
                        bytecodes.push(art);
                    }
                }
                if let Ok(bundle_art) = bosc_analyzer::BytecodeCompiler::compile_package_bundle(&resolved_id, &model_ir) {
                    let out_file = bytecode_dir.join("package.bundle.qbc");
                    let _ = fs::write(&out_file, bundle_art.to_binary_envelope());
                    bytecodes.push(bundle_art);
                }

                // 2. Ahead-of-Time Prepared SQL Statements
                let codegen = PostgresGenerator::new();
                let prepared_queries = codegen.generate_aot_prepared_queries(&model_ir.tables);
                let pq_file = schema_dir.join("prepared_queries.json");
                let pq_json = serde_json::to_string_pretty(&prepared_queries)?;
                fs::write(&pq_file, &pq_json)?;

                // 3. Schema DDL
                let tables_ddl = codegen.generate_tables(&model_ir.tables);
                let ddl_file = schema_dir.join("tables.sql");
                fs::write(&ddl_file, &tables_ddl)?;

                // 4. Page descriptors (read by the legacy PageSurface renderer until the page kit replaces it)
                let mut page_count = 0;
                for page in &model_ir.pages {
                    let page_file = pages_dir.join(format!("{}.json", page.name));
                    if let Ok(page_json) = serde_json::to_string_pretty(page) {
                        let _ = fs::write(&page_file, page_json);
                        page_count += 1;
                    }
                }

                // 5. Pre-compiled Svelte 5 page modules (content-addressed; seeds the node's artifact store)
                let compiler = node_cmd::locate_svelte_compiler().and_then(|path| {
                    match bosc_runtime::SvelteCompiler::start(&path, bosc_runtime::SvelteCompiler::default_workers()) {
                        Ok(c) => Some(c),
                        Err(e) => {
                            println!("⚠ Svelte compiler unavailable ({e}); page modules will be compiled by the node.");
                            None
                        }
                    }
                });
                if compiler.is_none() {
                    println!("⚠ No Svelte compiler found (build ui/ or set BOS_UI_RUNTIME); page modules will be compiled by the node.");
                }
                let built_pages = bosc_runtime::page_artifacts::build_model_pages(&model_ir, compiler.as_ref(), &pages_dir)
                    .await
                    .map_err(|e| anyhow::anyhow!("page build failed: {e}"))?;
                let compiled_pages = built_pages.iter().filter(|p| p.compiled).count();
                let page_errors: usize = built_pages.iter().map(|p| p.errors).sum();

                // 6. Cryptographic Merkle Root and Manifest
                let full_artifacts = bosc_ir::PackageArtifactsIR {
                    manifest: bundle.manifest.clone(),
                    bytecodes: bytecodes.clone(),
                    prepared_queries,
                    tables_ddl,
                    views_ddl: String::new(),
                    merkle_root: String::new(),
                    signature: None,
                    public_key: None,
                };
                let merkle_root = full_artifacts.compute_merkle_root();

                let manifest_file = dist_pkg_dir.join("manifest.json");
                let manifest_json = serde_json::json!({
                    "package_id": bundle.manifest.package_id,
                    "name": bundle.manifest.name,
                    "version": bundle.manifest.version,
                    "publisher": bundle.manifest.publisher,
                    "merkle_root": merkle_root,
                    "checksum": bundle.checksum,
                    "bytecode_modules": bytecodes.len(),
                    "pages": page_count,
                    "page_modules": compiled_pages,
                });
                fs::write(&manifest_file, serde_json::to_string_pretty(&manifest_json)?)?;

                let out_path = output.unwrap_or_else(|| {
                    if target.is_dir() {
                        target.join(format!("{}.bospkg", resolved_id))
                    } else if let Some(parent) = target.parent() {
                        parent.join(format!("{}.bospkg", resolved_id))
                    } else {
                        PathBuf::from(format!("{}.bospkg", resolved_id))
                    }
                });

                if let Some(parent) = out_path.parent() {
                    let _ = fs::create_dir_all(parent);
                }

                let bundle_json = serde_json::to_string_pretty(&bundle)?;
                fs::write(&out_path, &bundle_json)?;

                println!("========================================================");
                println!("📦 BOS PACKAGE COMPILED SUCCESSFULLY (AOT STATIC ARTIFACTS)");
                println!("========================================================");
                println!("Package ID:        {}", bundle.manifest.package_id);
                println!("Name:              {}", bundle.manifest.name);
                println!("Version:           {}", bundle.manifest.version);
                println!("Publisher:         {}", bundle.manifest.publisher);
                println!("Checksum:          {}", bundle.checksum);
                println!("Merkle Root:       {}", merkle_root);
                println!("Bytecode Modules:  {} (.qbc generated)", bytecodes.len());
                println!("Page Modules:      {} of {} compiled ({} page errors)", compiled_pages, built_pages.len(), page_errors);
                println!("Meta-Objects:      {}", bundle.objects.len());
                println!("Bundle Artifact:   {:?}", out_path);
                println!("Static Directory:  {:?}", dist_pkg_dir);
                println!("========================================================");
            }
            PackageCommands::Install { path, input, db, package_id, name, version, publisher, allow_destructive, dry_run } => {
                let target = path.or(input).unwrap_or_else(|| PathBuf::from("."));
                println!("Connecting to PostgreSQL database at {}...", crate::redact::mask_db_url(&db));
                let engine = BosEngine::connect(&db).await?;

                let sys_status = engine.get_system_status().await?;
                if !sys_status.is_provisioned {
                    println!("New database detected. Auto-provisioning BOS System Kernel...");
                    engine.provision_system(None).await?;
                    println!("✓ BOS System Kernel provisioned successfully.");
                }

                let bundle = if target.is_dir() {
                    let (resolved_id, resolved_name, resolved_ver, resolved_pub) =
                        package_cmd::resolve_package_metadata(&target, package_id.clone(), name.clone(), version.clone(), publisher.clone());
                    let pkg_bundle_path = target.join(format!("{}.bospkg", resolved_id));
                    if !pkg_bundle_path.exists() {
                        println!("Building package '{}' before installation...", resolved_id);
                        let (built_bundle, _ddl, _model) = package_cmd::compile_package_from_path(
                            &target,
                            Some(resolved_id.clone()),
                            Some(resolved_name.clone()),
                            Some(resolved_ver.clone()),
                            Some(resolved_pub.clone()),
                        )?;
                        let bundle_json = serde_json::to_string_pretty(&built_bundle)?;
                        fs::write(&pkg_bundle_path, &bundle_json)?;
                    }
                    let content = fs::read_to_string(&pkg_bundle_path)?;
                    serde_json::from_str::<bosc_ir::PackageBundleIR>(&content)?
                } else {
                    let content = fs::read_to_string(&target)?;
                    if target.extension().and_then(|s| s.to_str()) == Some("bospkg") || content.trim_start().starts_with('{') {
                        serde_json::from_str::<bosc_ir::PackageBundleIR>(&content)?
                    } else {
                        let (b, ddl, _model) = package_cmd::compile_package_from_path(
                            &target,
                            package_id,
                            name,
                            version,
                            publisher,
                        )?;
                        let tables: Vec<bosc_ir::TableIR> = b
                            .objects
                            .iter()
                            .filter(|obj| obj.get("object_type").and_then(|v| v.as_str()).unwrap_or("table") == "table")
                            .filter_map(|obj| serde_json::from_value(obj.get("definition").unwrap_or(obj).clone()).ok())
                            .collect();
                        let report = engine
                            .sync_schema(
                                &SchemaSyncRequest {
                                    package_name: b.manifest.package_id.clone(),
                                    source: "cli".to_string(),
                                    tables,
                                    extensions: Vec::new(),
                                    ddl,
                                    applied_by: None,
                                },
                                &SchemaSyncOptions { allow_destructive, dry_run },
                            )
                            .await?;
                        script_tools::print_schema_report(&report);
                        if dry_run {
                            println!("(script path dry-run stopped after SchemaSync preview)");
                            return Ok(());
                        }
                        b
                    }
                };

                let res = engine
                    .install_package_ex(bundle, allow_destructive, dry_run)
                    .await?;
                println!("========================================================");
                if dry_run {
                    println!("🔎 PACKAGE INSTALL PREVIEW (dry-run)");
                } else {
                    println!("✅ PACKAGE INSTALLED & ACTIVATED");
                }
                println!("========================================================");
                println!("Package ID:        {}", res.package_id);
                println!("Name:              {}", res.name);
                println!("Version:           {}", res.version);
                println!("Publisher:         {}", res.publisher);
                println!("Objects Installed: {}", res.objects_installed);
                println!("Status:            {}", res.status);
                println!("Message:           {}", res.message);
                if let Some(from) = &res.from_version {
                    println!("From Version:      {}", from);
                }
                if let Some(wu) = &res.would_run_on_upgrade {
                    println!(
                        "Would onUpgrade:   {} → {} ({})",
                        wu.from,
                        wu.to,
                        wu.codeunit.as_deref().unwrap_or("(none)")
                    );
                }
                if let Some(pid) = &res.publish_id {
                    println!("Publish ID:        {}", pid);
                }
                if let Some(preview) = &res.schema_preview {
                    script_tools::print_schema_report(preview);
                }
                println!("========================================================");
                if res.status == "preview_blocked" {
                    anyhow::bail!("install dry-run blocked; re-run with --allow-destructive if intentional");
                }
            }
            PackageCommands::Release {
                path,
                db,
                baseline,
                allow_drop,
                key_hex,
                key_file,
                skip_sign,
                dry_run,
                allow_destructive,
                marketplace,
                deny_warnings,
            } => {
                println!("== bosc package release ==");
                packcop::run_package_check(
                    &path,
                    marketplace,
                    baseline.as_deref(),
                    &allow_drop,
                    deny_warnings,
                )?;
                let (built_bundle, _ddl, _model) = package_cmd::compile_package_from_path(
                    &path, None, None, None, None,
                )?;
                let resolved_id = built_bundle.manifest.package_id.clone();
                let pkg_bundle_path = path.join(format!("{}.bospkg", resolved_id));
                fs::write(
                    &pkg_bundle_path,
                    serde_json::to_string_pretty(&built_bundle)?,
                )?;
                println!("Built {}", pkg_bundle_path.display());
                if !skip_sign {
                    packcop::sign_bospkg(
                        &pkg_bundle_path,
                        key_hex.as_deref(),
                        key_file.as_deref(),
                        None,
                    )?;
                    println!("Signed {}", pkg_bundle_path.display());
                } else {
                    println!("Skipped signing (--skip-sign)");
                }
                let content = fs::read_to_string(&pkg_bundle_path)?;
                let bundle: bosc_ir::PackageBundleIR = serde_json::from_str(&content)?;
                let engine = BosEngine::connect(&db).await?;
                let sys_status = engine.get_system_status().await?;
                if !sys_status.is_provisioned {
                    engine.provision_system(None).await?;
                }
                let preview = engine
                    .install_package_ex(bundle.clone(), allow_destructive, true)
                    .await?;
                println!("Preview: {}", preview.message);
                if let Some(wu) = &preview.would_run_on_upgrade {
                    println!(
                        "Would onUpgrade: {} → {} ({})",
                        wu.from,
                        wu.to,
                        wu.codeunit.as_deref().unwrap_or("(none)")
                    );
                }
                if preview.status == "preview_blocked" {
                    anyhow::bail!("release preview blocked; pass --allow-destructive if intentional");
                }
                if dry_run {
                    println!("Release dry-run complete (install not applied).");
                    return Ok(());
                }
                let res = engine
                    .install_package_ex(bundle, allow_destructive, false)
                    .await?;
                println!("========================================================");
                println!("✅ PACKAGE RELEASED & INSTALLED");
                println!("========================================================");
                println!("Package ID:  {}", res.package_id);
                println!("Version:     {}", res.version);
                println!("Status:      {}", res.status);
                println!("Message:     {}", res.message);
                if let Some(pid) = &res.publish_id {
                    println!("Publish ID:  {}", pid);
                }
            }
            PackageCommands::Uninstall {
                package_id,
                db,
                allow_destructive,
                dry_run,
            } => {
                let engine = BosEngine::connect(&db).await?;
                let res = engine
                    .uninstall_package(&package_id, allow_destructive, dry_run)
                    .await?;
                println!("========================================================");
                println!(
                    "{} PACKAGE UNINSTALL",
                    if dry_run { "🔎" } else { "✅" }
                );
                println!("========================================================");
                println!("{}", serde_json::to_string_pretty(&res)?);
            }
            PackageCommands::Rollback {
                package_id,
                to_version,
                db,
                allow_destructive,
                dry_run,
            } => {
                eprintln!(
                    "WARNING: rollback reinstalls vault version {to_version}; schema expand from newer versions is NOT auto-undone. Prefer forward-fix."
                );
                let engine = BosEngine::connect(&db).await?;
                let pool = engine.get_owner_pool().await;
                let Some((_manifest, _merkle, bytes, _artifacts)) =
                    bosc_runtime::package_vault::PackageVault::fetch_package(
                        &pool,
                        &package_id,
                        Some(&to_version),
                    )
                    .await?
                else {
                    anyhow::bail!(
                        "PKG_ROLLBACK: package '{package_id}' version '{to_version}' not found in vault"
                    );
                };
                let bundle: bosc_ir::PackageBundleIR = serde_json::from_slice(&bytes)
                    .context("PKG_ROLLBACK: vault bytes are not a valid .bospkg JSON bundle")?;
                let res = engine
                    .install_package_ex(bundle, allow_destructive, dry_run)
                    .await?;
                println!("========================================================");
                println!(
                    "{} PACKAGE ROLLBACK → v{}",
                    if dry_run { "🔎" } else { "✅" },
                    to_version
                );
                println!("========================================================");
                println!("Package ID: {}", res.package_id);
                println!("Version:    {}", res.version);
                println!("Status:     {}", res.status);
                println!("Message:    {}", res.message);
            }
            PackageCommands::List { db } => {
                println!("Connecting to PostgreSQL database at {}...", crate::redact::mask_db_url(&db));
                let engine = BosEngine::connect(&db).await?;
                let pkgs = engine.list_packages().await?;

                println!("========================================================");
                println!("📦 INSTALLED BOS PACKAGES ({})", pkgs.len());
                println!("========================================================");
                for p in pkgs {
                    println!("• {} (v{}) - {} [status: {}] installed at {}", p.package_id, p.version, p.name, p.status, p.installed_at);
                }
            }
        },
        Commands::Auth { action } => match action {
            AuthCommands::BreakGlass {
                config,
                enable,
                disable,
            } => {
                let stamp = bosc_runtime::break_glass_stamp_path(&config);
                if disable {
                    if stamp.exists() {
                        std::fs::remove_file(&stamp).with_context(|| {
                            format!("Failed to remove break-glass stamp {}", stamp.display())
                        })?;
                        println!("✓ Removed break-glass stamp {}", stamp.display());
                    } else {
                        println!("Break-glass stamp not present at {}", stamp.display());
                    }
                    println!(
                        "Restart the node. Emergency login stays off unless BOS_BREAK_GLASS=1 is set."
                    );
                } else if enable {
                    if let Some(parent) = stamp.parent() {
                        std::fs::create_dir_all(parent).ok();
                    }
                    std::fs::write(
                        &stamp,
                        "# Set BOS_EMERGENCY_PASSWORD before restarting the node.\n# Sign in as emergency.admin (or security.emergency_username).\n",
                    )
                    .with_context(|| {
                        format!("Failed to write break-glass stamp {}", stamp.display())
                    })?;
                    println!("✓ Break-glass enabled via {}", stamp.display());
                    println!("1. Export BOS_EMERGENCY_PASSWORD to a strong secret.");
                    println!("2. Restart `bosc node run` so maintenance_mode activates.");
                    println!(
                        "3. Sign in as emergency.admin (or [security].emergency_username) with that password."
                    );
                    println!("4. Repair with `bosc reset-admin-password`, then `bosc auth break-glass --disable`.");
                } else {
                    anyhow::bail!("Specify --enable or --disable");
                }
            }
        },
        Commands::Node { action } => match action {
            // Delegate to node_cmd — the only path that issues Day-0 setup tokens.
            NodeCommands::Init { output, force } => {
                node_cmd::run_node_init(output, force, None).await?;
            }
            NodeCommands::Check { config } => {
                node_cmd::run_node_check(config).await?;
            }
            NodeCommands::Run { config } => {
                node_cmd::run_node_run(config).await?;
            }
            NodeCommands::Restore {
                config,
                from,
                target_db,
                cluster_url,
                promote,
                confirm,
                key_env,
                jobs,
                stanza,
                pg_data,
                target_time,
                scratch_port,
            } => {
                restore_cmd::run_node_restore(restore_cmd::RestoreArgs {
                    config,
                    from,
                    target_db,
                    cluster_url,
                    promote,
                    confirm,
                    key_env,
                    jobs,
                    stanza,
                    pg_data,
                    target_time,
                    scratch_port,
                })
                .await?;
            }
        },
        Commands::Lsp => {
            lsp::run_lsp_server().await?;
        }
        Commands::Dts { output } => {
            let dts = QuickJsEngine::generate_ambient_dts();
            if let Some(path) = output {
                fs::write(&path, dts.as_bytes())
                    .with_context(|| format!("write {}", path.display()))?;
                println!("Wrote ambient dts to {}", path.display());
            } else {
                print!("{}", dts);
            }
        }
        Commands::Fmt { files, check } => {
            let bos_files = script_tools::collect_bos_files(&files);
            let mut dirty = 0usize;
            for path in &bos_files {
                let src = fs::read_to_string(path)
                    .with_context(|| format!("read {}", path.display()))?;
                let formatted = script_tools::format_bos_script(&src);
                if formatted != src {
                    dirty += 1;
                    if check {
                        println!("needs format: {}", path.display());
                    } else {
                        fs::write(path, formatted)
                            .with_context(|| format!("write {}", path.display()))?;
                        println!("formatted: {}", path.display());
                    }
                }
            }
            if check && dirty > 0 {
                anyhow::bail!("{} file(s) need formatting", dirty);
            }
            println!(
                "✓ fmt {} file(s), {} {}",
                bos_files.len(),
                dirty,
                if check { "dirty" } else { "rewritten" }
            );
        }
        Commands::Setup {
            config,
            db,
            tenant,
            tenant_name,
            company,
            company_name,
            admin_username,
            admin_password,
            admin_email,
        } => {
            let (resolved_config, node) = node_cmd::load_node_config_for_cli(&config)?;
            let database = node_cmd::database_for_cli(&node, db);
            let db_url = database.get_app_url().to_string();
            if db_url.trim().is_empty() {
                anyhow::bail!(
                    "Database URL is empty in '{}'. Set [database].url or pass --db postgres://...",
                    resolved_config.display()
                );
            }
            let password = admin_password
                .or_else(|| std::env::var("BOS_ADMIN_PASSWORD").ok())
                .context("Pass --admin-password or set BOS_ADMIN_PASSWORD")?;
            let engine = BosEngine::connect_with_config(&database).await?;
            engine.set_email_config(node.email.clone());
            let body = FirstRunProvisionRequest {
                database: None,
                storage_strategy: Some(node.database.storage_strategy.clone()),
                storage_strategy_confirmed: true,
                india_residency_confirmed: false,
                india_backup_checklist_confirmed: false,
                import_base_packages: true,
                packages: vec![],
                tenant_code: Some(tenant),
                tenant_name: Some(tenant_name),
                company_code: Some(company),
                company_name: Some(company_name),
                company_template: Some("setup_only".to_string()),
                base_currency: None,
                country_code: None,
                fiscal_year_start_month: None,
                admin_username: Some(admin_username),
                admin_password: Some(password),
                admin_display_name: Some("System Super Administrator".to_string()),
                admin_email: Some(admin_email),
                setup_token: None,
                email_configure_later: false,
                email_connector: Some(node.email.connector.clone()),
                email_from_name: Some(node.email.from_name.clone()),
                email_from_address: Some(node.email.from_email.clone()),
                email_reply_to: node.email.reply_to.clone(),
                email_smtp_host: node.email.smtp_host.clone(),
                email_smtp_port: Some(node.email.smtp_port),
                email_smtp_tls_mode: Some(node.email.smtp_tls_mode.clone()),
                email_smtp_username: node.email.smtp_username.clone(),
                email_smtp_password: node.email.smtp_password.clone(),
                email_api_endpoint: node.email.api_endpoint.clone(),
                email_api_key: node.email.api_key.clone(),
                email_public_base_url: node.email.public_base_url.clone(),
            };
            let res = engine.first_run_provision(body).await?;
            println!("{}", serde_json::to_string_pretty(&res)?);
        }
        Commands::SetupToken { config, db } => {
            let (resolved_config, node) = node_cmd::load_node_config_for_cli(&config)?;
            let database = node_cmd::database_for_cli(&node, db);
            let db_url = database.get_app_url().to_string();
            if db_url.trim().is_empty() {
                anyhow::bail!(
                    "Database URL is empty in '{}'. Set [database].url or pass --db postgres://...\n  From dist/bos-server/bin: .\\bosc.exe setup-token --config ..\\config\\bos-node.toml",
                    resolved_config.display()
                );
            }
            println!(
                "Using config {} → {}",
                resolved_config.display(),
                crate::redact::mask_db_url(&db_url)
            );
            let engine = BosEngine::connect_with_config(&database).await?;
            engine.hydrate_setup_guard_from_db().await;
            let tok = engine
                .issue_setup_token(std::time::Duration::from_secs(30 * 60))
                .await
                .context("Cannot issue setup token (workspace may already be claimed)")?;
            bosc_runtime::setup_token::print_setup_banner(
                node.network.public_origin.as_deref(),
                &node.network.host,
                node.network.port,
                &tok,
                &resolved_config.display().to_string(),
            );
            if let Some(path) = node_cmd::write_first_run_setup_file(
                node.network.public_origin.as_deref(),
                &node.network.host,
                node.network.port,
                &tok,
            ) {
                println!("✓ Setup link also saved to {}", path.display());
            }
        }
        Commands::ResetAdminPassword {
            config,
            db,
            username,
            password,
        } => {
            let (resolved_config, node) = node_cmd::load_node_config_for_cli(&config)?;
            let db_url = db.unwrap_or_else(|| node.database.get_app_url().to_string());
            if db_url.trim().is_empty() {
                anyhow::bail!(
                    "Database URL is empty in '{}'. Set [database].url or pass --db postgres://...",
                    resolved_config.display()
                );
            }
            let password = password
                .or_else(|| std::env::var("BOS_ADMIN_PASSWORD").ok())
                .context("Pass --password or set BOS_ADMIN_PASSWORD")?;
            println!(
                "Resetting password for '{}' via {} → {}",
                username,
                resolved_config.display(),
                crate::redact::mask_db_url(&db_url)
            );
            let engine = BosEngine::connect(&db_url).await?;
            let res = engine
                .reset_local_user_password(&username, &password)
                .await
                .context("Password reset failed")?;
            println!("✓ {}", res["message"].as_str().unwrap_or("Password updated."));
        }
        Commands::Doctor { config, offline, json } => {
            doctor::run_doctor(&config, offline, json).await?;
        }
        Commands::RestoreDrill {
            config,
            backup_file,
            scratch_db,
            cluster_url,
            keep_scratch_db,
        } => {
            script_tools::execute_restore_drill(
                config,
                backup_file,
                scratch_db,
                cluster_url,
                keep_scratch_db,
            )
            .await?;
        }
        Commands::Audit { action } => match action {
            AuditCommands::Verify { db, tenant, all_tenants } => {
                audit_cmd::run_audit_verify(&db, tenant, all_tenants).await?;
            }
        },
        Commands::Events { action } => match action {
            EventsCommands::List { path, package, json } => {
                events_cmd::list_events(&path, package.as_deref(), json)?;
            }
        },
        Commands::Check {
            path,
            deny_warnings,
            json,
        } => {
            let outcome = check_package_with_deps(&path)?;
            let model_ir = &outcome.model;
            let object_count = model_ir.tables.len()
                + model_ir.codeunits.len()
                + model_ir.pages.len()
                + model_ir.enums.len()
                + model_ir.table_logics.len()
                + model_ir.permission_sets.len()
                + model_ir.table_extensions.len()
                + model_ir.page_extensions.len();
            let mut errors = 0usize;
            let mut warnings = 0usize;
            let mut diags: Vec<serde_json::Value> = Vec::new();
            for d in outcome
                .pre_diagnostics
                .iter()
                .chain(model_ir.diagnostics.iter())
            {
                let sev = d.severity.as_str();
                if sev == "error" {
                    errors += 1;
                } else if sev == "warning" {
                    warnings += 1;
                }
                diags.push(serde_json::json!({
                    "severity": sev,
                    "code": d.code,
                    "file": d.file,
                    "line": d.line,
                    "column": d.column,
                    "message": d.message,
                    "hint": d.hint,
                }));
            }
            if json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&serde_json::json!({
                        "package_id": outcome.pkg_id,
                        "objects": object_count,
                        "errors": errors,
                        "warnings": warnings,
                        "diagnostics": diags,
                    }))?
                );
            } else {
                for d in &diags {
                    let sev = d["severity"].as_str().unwrap_or("info");
                    let icon = match sev {
                        "error" => "❌",
                        "warning" => "⚠️ ",
                        _ => "ℹ️ ",
                    };
                    println!(
                        "{} [{}:{}:{}] ({}) {}",
                        icon,
                        d["file"].as_str().unwrap_or(&outcome.source_label),
                        d["line"].as_u64().unwrap_or(1),
                        d["column"].as_u64().unwrap_or(1),
                        d["code"].as_str().unwrap_or("BOS"),
                        d["message"].as_str().unwrap_or("")
                    );
                    if let Some(hint) = d["hint"].as_str().filter(|h| !h.is_empty()) {
                        println!("   hint: {}", hint);
                    } else if let Some(hint) =
                        fallback_diag_hint(d["code"].as_str().unwrap_or(""))
                    {
                        println!("   hint: {}", hint);
                    }
                }
                println!(
                    "Check '{}': {} object(s), {} error(s), {} warning(s).",
                    outcome.pkg_id, object_count, errors, warnings
                );
            }
            if errors > 0 || (deny_warnings && warnings > 0) {
                anyhow::bail!(
                    "Check failed with {} error(s) and {} warning(s).",
                    errors,
                    warnings
                );
            }
        }
        Commands::Lint {
            files,
            deny_warnings,
        } => {
            let mut warnings = 0usize;
            let bos_files = script_tools::collect_bos_files(&files);
            for path in bos_files {
                let src = fs::read_to_string(&path)
                    .with_context(|| format!("read {}", path.display()))?;
                script_tools::lint_script_heuristics(&path, &src, &mut warnings);
            }
            if deny_warnings && warnings > 0 {
                anyhow::bail!("Lint failed with {} warning(s).", warnings);
            }
            println!("✓ Lint complete ({} warning(s)).", warnings);
        }
        Commands::Watch {
            path,
            db,
            interval_ms,
            once,
        } => {
            watch_cmd::run_watch(path, db, interval_ms, once).await?;
        }
    }

    Ok(())
}

fn fallback_diag_hint(code: &str) -> Option<&'static str> {
    match code {
        "BOS1003" => Some(
            "Never use `this.Method()` in codeunits — call `ctx.call(\"Codeunit\", \"Method\", params)` or a table proxy.",
        ),
        "BOS3015" => Some(
            "Multi-record pages must use `pageType = Worksheet;` (not List) and set `cardPage = <Card>;`.",
        ),
        "PACK001" => Some(
            "Add a Setup table (`tableType = Setup`) via `bosc package new`, or run with warnings allowed for fixture packs.",
        ),
        "PACK002" => Some(
            "Move sources out of packages/bos.core and use tableextension/pageextension in your own package.",
        ),
        "PACK003" => Some("Use `Decimal` fields and `ctx.decimal(...)` for money and quantities."),
        _ => None,
    }
}
