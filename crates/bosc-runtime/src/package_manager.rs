use bosc_ir::{PackageBundleIR, PackageManifestIR};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use sqlx::{PgPool, Row};

use crate::RuntimeError;
use crate::meta_manager::RegisterMetaObjectRequest;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WouldRunOnUpgrade {
    pub from: String,
    pub to: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub codeunit: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PackageInstallResult {
    pub package_id: String,
    pub name: String,
    pub version: String,
    pub publisher: String,
    pub objects_installed: usize,
    pub status: String,
    pub message: String,
    /// True when install previewed schema/onUpgrade without mutating catalog or vault.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub dry_run: bool,
    /// Prior catalog version when upgrading (or previewing an upgrade).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from_version: Option<String>,
    /// SchemaSync plan when `dry_run` (steps + blocked).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub schema_preview: Option<crate::schema_sync::SchemaSyncReport>,
    /// Whether `onUpgrade` would run for this N→N+1 bump.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub would_run_on_upgrade: Option<WouldRunOnUpgrade>,
    /// Correlation id for publish/install observability (G-P8).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub publish_id: Option<String>,
}

pub struct PackageManager;

/// Node install rule. Off by default so existing unsigned packages still install.
#[derive(Debug, Clone)]
pub struct SignedPackagePolicy {
    pub require_signed: bool,
    pub public_key_hex: String,
}

impl Default for SignedPackagePolicy {
    fn default() -> Self {
        Self {
            require_signed: false,
            public_key_hex: String::new(),
        }
    }
}

static SIGNED_PACKAGE_POLICY: std::sync::OnceLock<SignedPackagePolicy> = std::sync::OnceLock::new();

pub fn set_signed_package_policy(policy: SignedPackagePolicy) {
    let _ = SIGNED_PACKAGE_POLICY.set(policy);
}

fn current_signed_package_policy() -> SignedPackagePolicy {
    SIGNED_PACKAGE_POLICY.get().cloned().unwrap_or_default()
}

/// Manifest `optional_features` entry that asks for raw SQL (`ctx.db.execute`). Granted only
/// when the bundle is signed by a node-trusted, non-revoked publisher key.
pub const PLATFORM_SQL_CAPABILITY: &str = "platform.sql";

/// Node-pinned publisher keys. A bundle's own `public_key` is never trusted on its own.
#[derive(Debug, Clone, Default)]
pub struct TrustedPublishers {
    /// Hex ed25519 public keys allowed to publish packages to this node.
    pub keys: Vec<String>,
    /// Hex ed25519 public keys that must be refused even if listed in `keys`.
    pub revoked: Vec<String>,
}

static TRUSTED_PUBLISHERS: std::sync::LazyLock<std::sync::RwLock<TrustedPublishers>> =
    std::sync::LazyLock::new(|| std::sync::RwLock::new(TrustedPublishers::default()));

/// Replace the node's trusted publisher set (node configuration, CLI, tests).
pub fn set_trusted_publishers(publishers: TrustedPublishers) {
    *TRUSTED_PUBLISHERS
        .write()
        .unwrap_or_else(|p| p.into_inner()) = publishers;
}

fn normalize_key(key: &str) -> String {
    key.trim().to_ascii_lowercase()
}

fn env_key_list(var: &str) -> Vec<String> {
    std::env::var(var)
        .map(|v| {
            v.split([',', ';', ' '])
                .map(normalize_key)
                .filter(|k| !k.is_empty())
                .collect()
        })
        .unwrap_or_default()
}

/// Trusted keys: configured set, the legacy single `package_public_key`, and `BOS_TRUSTED_PUBLISHER_KEYS`.
pub fn trusted_publisher_keys() -> Vec<String> {
    let mut keys: Vec<String> = TRUSTED_PUBLISHERS
        .read()
        .unwrap_or_else(|p| p.into_inner())
        .keys
        .iter()
        .map(|k| normalize_key(k))
        .collect();
    let legacy = normalize_key(&current_signed_package_policy().public_key_hex);
    if !legacy.is_empty() {
        keys.push(legacy);
    }
    keys.extend(env_key_list("BOS_TRUSTED_PUBLISHER_KEYS"));
    keys.sort();
    keys.dedup();
    keys
}

/// Revoked keys: configured list plus `BOS_REVOKED_PUBLISHER_KEYS`.
pub fn revoked_publisher_keys() -> Vec<String> {
    let mut keys: Vec<String> = TRUSTED_PUBLISHERS
        .read()
        .unwrap_or_else(|p| p.into_inner())
        .revoked
        .iter()
        .map(|k| normalize_key(k))
        .collect();
    keys.extend(env_key_list("BOS_REVOKED_PUBLISHER_KEYS"));
    keys.sort();
    keys.dedup();
    keys
}

/// Whether `key` is currently trusted (listed and not revoked).
pub fn publisher_key_is_trusted(key: &str) -> bool {
    let key = normalize_key(key);
    !key.is_empty()
        && !revoked_publisher_keys().contains(&key)
        && trusted_publisher_keys().contains(&key)
}

/// Outcome of publisher verification for one bundle.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PublisherTrust {
    /// Signed by a node-trusted, non-revoked key (the matched key, hex).
    Trusted(String),
    /// Development only: the signature is valid for the bundle's own key, which this node does not trust.
    SelfSigned(String),
    /// Development only: no signature.
    Unsigned,
}

fn is_sha256_hex(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

impl PackageManager {
    /// Integrity and publisher checks run before any install side effect.
    ///
    /// The checksum must be a 64-hex SHA-256 and is always recomputed over the manifest, every
    /// meta-object and every WASM artifact. A signature must verify against a node-pinned key.
    /// Production (`BOS_ENV`/`NODE_ENV=production`) or `require_signed_packages` refuse unsigned
    /// and self-signed bundles; a revoked key is refused everywhere.
    pub fn verify_bundle_trust(
        bundle: &PackageBundleIR,
        production: bool,
    ) -> Result<PublisherTrust, RuntimeError> {
        let id = &bundle.manifest.package_id;
        let checksum = bundle.checksum.trim().to_ascii_lowercase();
        if !is_sha256_hex(&checksum) {
            return Err(RuntimeError::SecurityError(format!(
                "Package '{id}' checksum must be a 64-character hex SHA-256 (got {} characters)",
                bundle.checksum.trim().len()
            )));
        }
        let expected = Self::sha256_checksum_with_wasm(
            &bundle.manifest,
            &bundle.objects,
            &bundle.wasm_artifacts,
        );
        if checksum != expected {
            let signed = bundle
                .signature
                .as_deref()
                .map(str::trim)
                .is_some_and(|s| !s.is_empty());
            // Unsigned local/dev artifacts may carry a legacy hasher digest; callers that own a
            // mutable bundle should reseal via `reseal_unsigned_bundle_checksum` before install.
            if signed || production || current_signed_package_policy().require_signed {
                return Err(RuntimeError::SecurityError(format!(
                    "Package '{id}' checksum mismatch: bundle was tampered with or rebuilt incorrectly (expected {expected}, got {checksum})"
                )));
            }
            tracing::warn!(
                target: "bos::packages",
                package = %id,
                old = %checksum,
                new = %expected,
                "unsigned package checksum mismatch (legacy); install path will reseal"
            );
        }

        let strict = production || current_signed_package_policy().require_signed;
        let has_signature = bundle
            .signature
            .as_deref()
            .map(str::trim)
            .is_some_and(|s| !s.is_empty());
        if !has_signature {
            if strict {
                return Err(RuntimeError::SecurityError(format!(
                    "Package '{id}' is unsigned. This node requires packages signed by a trusted publisher."
                )));
            }
            return Ok(PublisherTrust::Unsigned);
        }

        let trusted = trusted_publisher_keys();
        let revoked = revoked_publisher_keys();
        match bundle.verify_signature_with_trusted_keys(&trusted, &revoked) {
            Ok(key) => Ok(PublisherTrust::Trusted(key)),
            Err(bosc_ir::SignatureTrustError::Revoked(key)) => Err(RuntimeError::SecurityError(
                format!("Package '{id}' is signed by revoked publisher key {key}"),
            )),
            Err(bosc_ir::SignatureTrustError::Invalid(reason)) => Err(RuntimeError::SecurityError(
                format!("Package '{id}' signature verification failed: {reason}"),
            )),
            Err(bosc_ir::SignatureTrustError::Untrusted) => {
                if strict {
                    return Err(RuntimeError::SecurityError(format!(
                        "Package '{id}' is not signed by a publisher key trusted by this node"
                    )));
                }
                bundle.verify_signature().map_err(|reason| {
                    RuntimeError::SecurityError(format!(
                        "Package '{id}' signature verification failed: {reason}"
                    ))
                })?;
                let key = bundle.public_key.clone().unwrap_or_default();
                tracing::warn!(
                    target: "bos::packages",
                    package = %id,
                    key = %key,
                    "installing a self-signed package from an untrusted publisher (development only)"
                );
                Ok(PublisherTrust::SelfSigned(key))
            }
        }
    }
}

impl SignedPackagePolicy {
    /// When the flag is on, the signature must be a valid ed25519 signature of the checksum
    /// under the configured public key. The key carried inside the bundle is not trusted.
    pub fn enforce(&self, bundle: &PackageBundleIR) -> Result<(), RuntimeError> {
        if !self.require_signed {
            return Ok(());
        }
        if bundle
            .signature
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .is_none()
        {
            return Err(RuntimeError::SecurityError(format!(
                "Package '{}' is unsigned. This node requires a signed package.",
                bundle.manifest.package_id
            )));
        }
        let public_key = self.public_key_hex.trim();
        if public_key.is_empty() {
            return Err(RuntimeError::SecurityError(
                "require_signed_packages is on, but no package public key is configured.".to_string(),
            ));
        }
        if bundle.checksum.trim().is_empty() {
            return Err(RuntimeError::SecurityError(format!(
                "Package '{}' has no checksum to verify.",
                bundle.manifest.package_id
            )));
        }
        bundle
            .verify_checksum_with_key(public_key)
            .map_err(|err| {
                RuntimeError::SecurityError(format!(
                    "Package '{}' signature verification failed: {err}",
                    bundle.manifest.package_id
                ))
            })
    }
}

impl PackageManager {
    /// Build a verified `.bospkg` bundle from a manifest and list of meta-objects
    pub fn build_bundle(
        manifest: PackageManifestIR,
        objects: Vec<serde_json::Value>,
    ) -> Result<PackageBundleIR, RuntimeError> {
        Self::build_bundle_with_wasm(manifest, objects, std::collections::BTreeMap::new())
    }

    /// Build a verified `.bospkg` bundle including `@wasm` artifacts in the checksum before signing.
    pub fn build_bundle_with_wasm(
        manifest: PackageManifestIR,
        objects: Vec<serde_json::Value>,
        wasm_artifacts: std::collections::BTreeMap<String, Vec<u8>>,
    ) -> Result<PackageBundleIR, RuntimeError> {
        if manifest.package_id.trim().is_empty() {
            return Err(RuntimeError::Internal(
                "Package manifest must contain a valid package_id (e.g. 'bos.sales')".to_string(),
            ));
        }

        let checksum = Self::sha256_checksum_with_wasm(&manifest, &objects, &wasm_artifacts);

        let mut bundle = PackageBundleIR {
            manifest,
            objects,
            page_artifacts: std::collections::BTreeMap::new(),
            wasm_artifacts,
            checksum,
            signature: None,
            public_key: None,
        };

        if let Ok(key_hex) = std::env::var("BOS_PACKAGE_SIGNING_KEY") {
            if let Some(key_bytes) = bosc_ir::hex_to_bytes(key_hex.trim()) {
                if key_bytes.len() == 32 {
                    let mut arr = [0u8; 32];
                    arr.copy_from_slice(&key_bytes);
                    let signing_key = ed25519_dalek::SigningKey::from_bytes(&arr);
                    bundle.sign(&signing_key);
                }
            }
        }

        Ok(bundle)
    }

    /// Cryptographic integrity fingerprint of a package bundle (SHA-256 hex).
    pub fn sha256_checksum(manifest: &PackageManifestIR, objects: &[serde_json::Value]) -> String {
        Self::sha256_checksum_with_wasm(manifest, objects, &std::collections::BTreeMap::new())
    }

    /// Cryptographic integrity fingerprint (SHA-256, 64 hex) over the whole manifest (id, name,
    /// version, publisher, dependencies, optional features / capabilities), every meta-object, and
    /// every `@wasm` artifact. Every field is length-prefixed so boundaries cannot be shifted.
    /// `page_artifacts` are not covered and are discarded at install; nodes compile pages from source.
    pub fn sha256_checksum_with_wasm(
        manifest: &PackageManifestIR,
        objects: &[serde_json::Value],
        wasm_artifacts: &std::collections::BTreeMap<String, Vec<u8>>,
    ) -> String {
        fn field(hasher: &mut Sha256, bytes: &[u8]) {
            hasher.update((bytes.len() as u64).to_le_bytes());
            hasher.update(bytes);
        }
        let mut hasher = Sha256::new();
        field(&mut hasher, b"bos-bundle-v2");
        field(&mut hasher, manifest.package_id.as_bytes());
        field(&mut hasher, manifest.name.as_bytes());
        field(&mut hasher, manifest.version.as_bytes());
        field(&mut hasher, manifest.publisher.as_bytes());
        field(&mut hasher, &(manifest.dependencies.len() as u64).to_le_bytes());
        for dep in &manifest.dependencies {
            field(&mut hasher, dep.as_bytes());
        }
        field(&mut hasher, &(manifest.optional_features.len() as u64).to_le_bytes());
        for feature in &manifest.optional_features {
            field(&mut hasher, feature.as_bytes());
        }
        field(&mut hasher, &(objects.len() as u64).to_le_bytes());
        for obj in objects {
            field(&mut hasher, obj.to_string().as_bytes());
        }
        field(&mut hasher, &(wasm_artifacts.len() as u64).to_le_bytes());
        for (name, bytes) in wasm_artifacts {
            field(&mut hasher, name.as_bytes());
            field(&mut hasher, bytes);
        }
        format!("{:x}", hasher.finalize())
    }

    /// Install a `.bospkg` package bundle into the database.
    /// When `dry_run` is true, runs SchemaSync preview + onUpgrade intent without catalog/vault mutate.
    /// Never creates an administrator password — Day-0 credentials come only from `first_run_provision`.
    pub async fn install_package(
        pool: &PgPool,
        bundle: PackageBundleIR,
        strategy_str: Option<&str>,
        allow_destructive: bool,
        dry_run: bool,
    ) -> Result<PackageInstallResult, RuntimeError> {
        Self::install_package_inner(pool, bundle, strategy_str, allow_destructive, dry_run).await
    }

    /// Alias kept for call sites that historically opted out of legacy admin seeding.
    /// Identical to [`Self::install_package`] with `dry_run = false`.
    pub async fn install_package_unseeded(
        pool: &PgPool,
        bundle: PackageBundleIR,
        strategy_str: Option<&str>,
        allow_destructive: bool,
    ) -> Result<PackageInstallResult, RuntimeError> {
        Self::install_package_inner(pool, bundle, strategy_str, allow_destructive, false).await
    }

    /// Recompute checksum for unsigned local/dev bundles built with an older hasher or
    /// recompiled objects. Signed bundles are never rewritten — mismatch stays a hard failure.
    pub fn reseal_unsigned_bundle_checksum(bundle: &mut PackageBundleIR) -> Result<(), RuntimeError> {
        let signed = bundle
            .signature
            .as_deref()
            .map(str::trim)
            .is_some_and(|s| !s.is_empty())
            || bundle
                .public_key
                .as_deref()
                .map(str::trim)
                .is_some_and(|s| !s.is_empty());
        let expected = Self::sha256_checksum_with_wasm(
            &bundle.manifest,
            &bundle.objects,
            &bundle.wasm_artifacts,
        );
        if bundle.checksum.eq_ignore_ascii_case(&expected) {
            return Ok(());
        }
        if signed {
            return Err(RuntimeError::SecurityError(format!(
                "Package '{}' checksum mismatch: bundle was tampered with or rebuilt incorrectly (expected {}, got {})",
                bundle.manifest.package_id, expected, bundle.checksum
            )));
        }
        tracing::warn!(
            target: "bos::packages",
            package = %bundle.manifest.package_id,
            old = %bundle.checksum,
            new = %expected,
            "resealing unsigned package checksum (legacy .bospkg or source rebuild)"
        );
        bundle.checksum = expected;
        Ok(())
    }

    async fn install_package_inner(
        pool: &PgPool,
        mut bundle: PackageBundleIR,
        _strategy_str: Option<&str>,
        allow_destructive: bool,
        dry_run: bool,
    ) -> Result<PackageInstallResult, RuntimeError> {
        // Heal stale unsigned .bospkg checksums (algorithm upgrades / local rebuilds) before trust checks.
        Self::reseal_unsigned_bundle_checksum(&mut bundle)?;

        let is_prod = std::env::var("BOS_ENV")
            .map(|v| v.trim().eq_ignore_ascii_case("production"))
            .unwrap_or(false)
            || std::env::var("NODE_ENV")
                .map(|v| v.trim().eq_ignore_ascii_case("production"))
                .unwrap_or(false);
        // Unified trust gate (checksum + signature + publisher keys).
        let _trust = Self::verify_bundle_trust(&bundle, is_prod)?;
        current_signed_package_policy().enforce(&bundle)?;

        let manifest = &bundle.manifest;
        let publish_id = uuid::Uuid::now_v7().to_string();
        let prior_version: Option<String> = sqlx::query_scalar(
            r#"SELECT "version" FROM "_bos_meta_packages" WHERE package_id = $1"#,
        )
        .bind(&manifest.package_id)
        .fetch_optional(pool)
        .await
        .unwrap_or(None);
        let upgrade_cu = Self::find_on_upgrade_codeunit_name(&bundle);
        let would_run_on_upgrade = match (&prior_version, &upgrade_cu) {
            (Some(from), cu) if from != &manifest.version => Some(WouldRunOnUpgrade {
                from: from.clone(),
                to: manifest.version.clone(),
                codeunit: cu.clone(),
            }),
            _ => None,
        };

        // 1. Dependency Resolution & Verification
        for dep in &manifest.dependencies {
            let dep_exists: bool = sqlx::query_scalar(
                "SELECT EXISTS(SELECT 1 FROM \"_bos_meta_packages\" WHERE package_id = $1 AND status = 'active')",
            )
            .bind(dep)
            .fetch_one(pool)
            .await?;

            if !dep_exists {
                return Err(RuntimeError::Internal(format!(
                    "Cannot install package '{}': Missing required dependency '{}'. Please install it first.",
                    manifest.package_id, dep
                )));
            }
        }

        // 2. Synchronize all bundled database objects (tables, extensions, state machines, views)
        //    in one migration so cross-references resolve regardless of object order.
        let tables: Vec<bosc_ir::TableIR> = bundle
            .objects
            .iter()
            .filter_map(|obj| {
                let tagged = obj
                    .get("object_type")
                    .and_then(|v| v.as_str())
                    .map(|s| s.eq_ignore_ascii_case("table"))
                    .unwrap_or(false);
                let def = obj.get("definition").unwrap_or(obj);
                // Legacy create-db bundles omitted object_type; accept bare TableIR shapes.
                let looks_like_table = !tagged
                    && def.get("columns").is_some()
                    && def.get("sql_table_name").is_some()
                    && def.get("name").is_some()
                    && def.get("methods").is_none()
                    && def.get("layout").is_none()
                    && def.get("target_table").is_none();
                if tagged || looks_like_table {
                    serde_json::from_value::<bosc_ir::TableIR>(def.clone()).ok()
                } else {
                    None
                }
            })
            .collect();

        let extensions: Vec<bosc_ir::TableExtensionIR> = bundle
            .objects
            .iter()
            .filter(|obj| {
                obj.get("object_type")
                    .and_then(|v| v.as_str())
                    .map(|s| s.eq_ignore_ascii_case("tableextension"))
                    .unwrap_or(false)
            })
            .filter_map(|obj| {
                let def = obj.get("definition").unwrap_or(obj);
                serde_json::from_value::<bosc_ir::TableExtensionIR>(def.clone()).ok()
            })
            .collect();

        let state_machines: Vec<bosc_ir::StateMachineIR> = bundle
            .objects
            .iter()
            .filter(|obj| {
                obj.get("object_type")
                    .and_then(|v| v.as_str())
                    .map(|s| s.eq_ignore_ascii_case("statemachine"))
                    .unwrap_or(false)
            })
            .filter_map(|obj| {
                let def = obj.get("definition").unwrap_or(obj);
                serde_json::from_value::<bosc_ir::StateMachineIR>(def.clone()).ok()
            })
            .collect();

        let views: Vec<bosc_ir::ViewIR> = bundle
            .objects
            .iter()
            .filter(|obj| {
                obj.get("object_type")
                    .and_then(|v| v.as_str())
                    .map(|s| s.eq_ignore_ascii_case("view"))
                    .unwrap_or(false)
            })
            .filter_map(|obj| {
                let def = obj.get("definition").unwrap_or(obj);
                serde_json::from_value::<bosc_ir::ViewIR>(def.clone()).ok()
            })
            .collect();

        let permission_sets: Vec<bosc_ir::PermissionSetIR> = bundle
            .objects
            .iter()
            .filter(|obj| {
                obj.get("object_type")
                    .and_then(|v| v.as_str())
                    .map(|s| s.eq_ignore_ascii_case("permissionset"))
                    .unwrap_or(false)
            })
            .filter_map(|obj| {
                let def = obj.get("definition").unwrap_or(obj);
                serde_json::from_value::<bosc_ir::PermissionSetIR>(def.clone()).ok()
            })
            .collect();

        // E01 (DBI-03 GATE): Package install runs strictly inside one single transaction (DDL + catalog + vault + notify)
        let mut tx = pool.begin().await?;
        sqlx::query(
            r#"ALTER TABLE IF EXISTS "_bos_meta_packages" ADD COLUMN IF NOT EXISTS "dependencies" JSONB NOT NULL DEFAULT '[]'::jsonb"#,
        )
        .execute(&mut *tx)
        .await?;

        if !tables.is_empty()
            || !extensions.is_empty()
            || !views.is_empty()
            || !state_machines.is_empty()
            || !permission_sets.is_empty()
        {
            let strategy_str: Option<String> = sqlx::query_scalar(
                "SELECT storage_strategy FROM \"_bos_sys_info\" WHERE \"id\" = 'core' LIMIT 1",
            )
            .fetch_optional(&mut *tx)
            .await?;
            let strategy = bosc_ir::StorageStrategyIR::from_str_loose(
                strategy_str.as_deref().unwrap_or("shared_rls"),
            );
            let generator = bosc_codegen_db::PostgresGenerator::with_strategy(strategy);
            let mut full_ddl = String::new();

            // 1. Base table structures
            for table in &tables {
                full_ddl.push_str(&generator.generate_table_structure(table));
                full_ddl.push('\n');
            }
            // 2. Table extensions (must precede relations and views that may reference extended columns)
            for ext in &extensions {
                full_ddl.push_str(&generator.generate_table_extension_ddl(ext, &[]));
                full_ddl.push('\n');
            }
            // 3. Foreign key relations
            for table in &tables {
                full_ddl.push_str(&generator.generate_relations(table));
            }
            full_ddl.push('\n');
            // 4. SIFT covering indexes on target tables
            for table in &tables {
                full_ddl.push_str(&generator.generate_table_sift_indexes(table));
            }
            full_ddl.push('\n');
            // 5. State Machine History & Triggers
            for sm in &state_machines {
                full_ddl.push_str(&generator.generate_state_machine_infrastructure(sm));
                full_ddl.push('\n');
            }
            // 6. FlowField pushdown views
            for table in &tables {
                full_ddl.push_str(&generator.generate_table_flowfield_views(table));
            }
            full_ddl.push('\n');
            // 7. Custom Views
            for view in &views {
                full_ddl.push_str(&generator.generate_view_ddl(view));
                full_ddl.push('\n');
            }
            // 8. Permission Sets (RLS Policies & Permissions)
            for ps in &permission_sets {
                full_ddl.push_str(&generator.generate_permission_set_ddl(ps, &manifest.package_id));
                full_ddl.push('\n');
            }

            let schema_report = crate::schema_sync::SchemaSync::sync_with_conn(
                &mut tx,
                &crate::schema_sync::SchemaSyncRequest {
                    package_name: manifest.package_id.clone(),
                    source: "package".to_string(),
                    ddl: full_ddl,
                    tables: tables.clone(),
                    extensions: extensions.clone(),
                    applied_by: None,
                },
                &crate::schema_sync::SchemaSyncOptions {
                    allow_destructive,
                    dry_run,
                },
            )
            .await?;

            if dry_run {
                // Roll back any advisory/journal side effects from the preview transaction.
                tx.rollback().await?;
                let blocked = !schema_report.blocked.is_empty();
                return Ok(PackageInstallResult {
                    package_id: manifest.package_id.clone(),
                    name: manifest.name.clone(),
                    version: manifest.version.clone(),
                    publisher: manifest.publisher.clone(),
                    objects_installed: 0,
                    status: if blocked {
                        "preview_blocked".to_string()
                    } else {
                        "preview".to_string()
                    },
                    message: if blocked {
                        format!(
                            "PKG_PREVIEW: package '{}' v{} dry-run blocked ({} destructive step(s)); re-run with allow_destructive",
                            manifest.name,
                            manifest.version,
                            schema_report.blocked.len()
                        )
                    } else {
                        format!(
                            "PKG_PREVIEW: package '{}' v{} dry-run clean ({} planned step(s))",
                            manifest.name,
                            manifest.version,
                            schema_report.steps.len()
                        )
                    },
                    dry_run: true,
                    from_version: prior_version,
                    schema_preview: Some(schema_report),
                    would_run_on_upgrade,
                    publish_id: Some(publish_id),
                });
            }
        } else if dry_run {
            tx.rollback().await?;
            return Ok(PackageInstallResult {
                package_id: manifest.package_id.clone(),
                name: manifest.name.clone(),
                version: manifest.version.clone(),
                publisher: manifest.publisher.clone(),
                objects_installed: 0,
                status: "preview".to_string(),
                message: format!(
                    "PKG_PREVIEW: package '{}' v{} dry-run clean (no schema objects)",
                    manifest.name, manifest.version
                ),
                dry_run: true,
                from_version: prior_version,
                schema_preview: None,
                would_run_on_upgrade,
                publish_id: Some(publish_id),
            });
        }

        // 3. Register / Update package in _bos_meta_packages
        let upsert_pkg = r#"
            INSERT INTO "_bos_meta_packages" (
                "package_id", "name", "version", "publisher", "status", "checksum", "signature", "public_key", "dependencies", "installed_at"
            ) VALUES (
                $1, $2, $3, $4, 'active', $5, $6, $7, $8, NOW()
            )
            ON CONFLICT ("package_id") DO UPDATE
            SET "name" = EXCLUDED."name",
                "version" = EXCLUDED."version",
                "publisher" = EXCLUDED."publisher",
                "checksum" = EXCLUDED."checksum",
                "signature" = EXCLUDED."signature",
                "public_key" = EXCLUDED."public_key",
                "dependencies" = EXCLUDED."dependencies",
                "status" = 'active',
                "installed_at" = NOW();
        "#;

        let dependencies = serde_json::Value::Array(
            manifest
                .dependencies
                .iter()
                .map(|dep| serde_json::Value::String(dep.clone()))
                .collect(),
        );
        sqlx::query(upsert_pkg)
            .bind(&manifest.package_id)
            .bind(&manifest.name)
            .bind(&manifest.version)
            .bind(&manifest.publisher)
            .bind(&bundle.checksum)
            .bind(&bundle.signature)
            .bind(&bundle.public_key)
            .bind(&dependencies)
            .execute(&mut *tx)
            .await?;

        // 3b. Secure in Authoritative Database Package Vault for automated self-healing (serialize once)
        let raw_bundle_bytes = serde_json::to_vec(&bundle).unwrap_or_default();
        let vault_summary = serde_json::json!({
            "package_id": manifest.package_id,
            "version": manifest.version,
            "checksum": bundle.checksum,
            "object_count": bundle.objects.len(),
        });
        crate::package_vault::PackageVault::store_package_conn(
            &mut tx,
            manifest,
            &bundle.checksum,
            None,
            &raw_bundle_bytes,
            vault_summary,
        )
        .await
        .map_err(|e| {
            RuntimeError::Internal(format!(
                "PKG_VAULT: failed to store package '{}' v{} in package vault: {e}",
                manifest.package_id, manifest.version
            ))
        })?;

        // 3. Atomically register all bundled meta-objects
        let mut installed_count = 0;
        for obj_val in bundle.objects {
            let (mut req, full_def) = if obj_val.get("definition").is_some() {
                // Backward-compatibility: legacy bundle with nested definition
                let r: RegisterMetaObjectRequest = serde_json::from_value(obj_val.clone())
                    .map_err(|e| {
                        RuntimeError::Internal(format!(
                            "Invalid meta-object in package bundle: {}",
                            e
                        ))
                    })?;
                let d = r.definition.clone().unwrap_or(obj_val.clone());
                (r, d)
            } else {
                // Clean first-class IR object (no nested definition wrapper)
                let obj_type = obj_val
                    .get("object_type")
                    .and_then(|v| v.as_str())
                    .unwrap_or("table")
                    .to_string();
                let name = obj_val
                    .get("name")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                let caption = obj_val
                    .get("caption")
                    .and_then(|v| v.as_str())
                    .map(|s| s.to_string());
                let sub_type = obj_val
                    .get("sub_type")
                    .or_else(|| obj_val.get("table_type"))
                    .and_then(|v| v.as_str())
                    .map(|s| s.to_string());
                let data_per_company = obj_val.get("data_per_company").and_then(|v| v.as_bool());

                let r = RegisterMetaObjectRequest {
                    object_type: obj_type,
                    name,
                    package_name: Some(manifest.package_id.clone()),
                    version: Some(manifest.version.clone()),
                    caption,
                    sub_type,
                    data_per_company,
                    columns: None,
                    primary_key: None,
                    check_constraints: None,
                    state_machine: None,
                    definition: Some(obj_val.clone()),
                    allow_destructive,
                };
                (r, obj_val.clone())
            };

            // Enforce package namespace
            req.package_name = Some(manifest.package_id.clone());
            req.allow_destructive = allow_destructive;
            req.definition = Some(full_def.clone());

            let obj_type = req.object_type.to_lowercase();
            let obj_name = req.name.trim().to_string();
            let caption = req.caption.unwrap_or_else(|| obj_name.clone());
            let sub_type = req.sub_type.unwrap_or_else(|| "Normal".to_string());

            let checksum = crate::json_sha256_checksum(&full_def);

            let upsert_meta_sql = r#"
                INSERT INTO "_bos_meta_objects" (
                    "object_type", "object_name", "package_name", "version", "caption",
                    "sub_type", "definition", "checksum", "status", "updated_at"
                ) VALUES (
                    $1, $2, $3, $4, $5, $6, $7, $8, 'active', NOW()
                )
                ON CONFLICT ("object_type", "object_name", "package_name") DO UPDATE
                SET "version" = EXCLUDED."version",
                    "caption" = EXCLUDED."caption",
                    "sub_type" = EXCLUDED."sub_type",
                    "definition" = EXCLUDED."definition",
                    "checksum" = EXCLUDED."checksum",
                    "updated_at" = NOW();
            "#;

            sqlx::query(upsert_meta_sql)
                .bind(&obj_type)
                .bind(&obj_name)
                .bind(&manifest.package_id)
                .bind(&manifest.version)
                .bind(&caption)
                .bind(&sub_type)
                .bind(&full_def)
                .bind(&checksum)
                .execute(&mut *tx)
                .await?;

            installed_count += 1;
        }

        // Commit single transaction: schema + catalog + vault
        tx.commit().await?;

        // Unpack AOT pre-compiled page ESM chunks into ./dist/packages/<package_id>/pages/
        if !bundle.page_artifacts.is_empty() {
            let safe_pkg_id = manifest.package_id.trim();
            if !safe_pkg_id.is_empty()
                && !safe_pkg_id.contains("..")
                && !safe_pkg_id.contains('/')
                && !safe_pkg_id.contains('\\')
            {
                let pages_dir = std::path::PathBuf::from("./dist/packages")
                    .join(safe_pkg_id)
                    .join("pages");
                std::fs::create_dir_all(&pages_dir).map_err(|e| {
                    RuntimeError::Internal(format!(
                        "Failed to create package pages directory '{}': {}",
                        pages_dir.display(),
                        e
                    ))
                })?;
                for (file_name, js_source) in &bundle.page_artifacts {
                    if crate::page_artifacts::is_valid_artifact_name(file_name) {
                        let target = pages_dir.join(file_name);
                        std::fs::write(&target, js_source.as_bytes()).map_err(|e| {
                            RuntimeError::Internal(format!(
                                "Failed to unpack page artifact '{}': {}",
                                target.display(),
                                e
                            ))
                        })?;
                    } else {
                        tracing::warn!(
                            target: "bos::packages",
                            package = %manifest.package_id,
                            file = %file_name,
                            "Skipping invalid page artifact filename in bundle"
                        );
                    }
                }
            }
        }

        // Unpack AOT WASM artifacts into ./dist/packages/<package_id>/wasm/ and register in WasmEngine
        if !bundle.wasm_artifacts.is_empty() {
            let safe_pkg_id = manifest.package_id.trim();
            if !safe_pkg_id.is_empty()
                && !safe_pkg_id.contains("..")
                && !safe_pkg_id.contains('/')
                && !safe_pkg_id.contains('\\')
            {
                let wasm_dir = std::path::PathBuf::from("dist/packages")
                    .join(safe_pkg_id)
                    .join("wasm");
                std::fs::create_dir_all(&wasm_dir).map_err(|e| {
                    RuntimeError::Execution(format!(
                        "Failed to create WASM artifact directory for '{}': {e}",
                        manifest.package_id
                    ))
                })?;
                for (name, bytes) in &bundle.wasm_artifacts {
                    let target = wasm_dir.join(format!("{}.wasm", name));
                    std::fs::write(&target, bytes).map_err(|e| {
                        RuntimeError::Execution(format!(
                            "Failed to write WASM artifact '{name}' for '{}': {e}",
                            manifest.package_id
                        ))
                    })?;
                }
            }
        }

        // Notify event bus
        if let Err(e) = sqlx::query("SELECT pg_notify('bos_meta_channel', '*');")
            .execute(pool)
            .await
        {
            tracing::warn!("Failed to notify bos_meta_channel after install: {}", e);
        }
        if manifest.package_id == "bos.core" {
            // Non-password workspace defaults only. Admin credentials are created solely by
            // first_run_provision / bosc setup / explicit reset — never by package install.
            if let Err(e) = Self::seed_workspace_defaults(pool).await {
                tracing::warn!("bos.core workspace defaults after install: {e}");
            }
            let tenant_id = crate::auth_guard::preferred_active_tenant(pool).await;
            Self::seed_email_defaults(pool, tenant_id).await;
            crate::meta_manager::MetaManager::seed_core_features(pool)
                .await
                .map_err(|e| {
                    RuntimeError::Execution(format!("seed_core_features failed after bos.core install: {e}"))
                })?;
        }

        Ok(PackageInstallResult {
            package_id: manifest.package_id.clone(),
            name: manifest.name.clone(),
            version: manifest.version.clone(),
            publisher: manifest.publisher.clone(),
            objects_installed: installed_count,
            status: "active".to_string(),
            message: format!(
                "Package '{}' v{} installed successfully with {} meta-object(s)",
                manifest.name, manifest.version, installed_count
            ),
            dry_run: false,
            from_version: prior_version,
            schema_preview: None,
            would_run_on_upgrade,
            publish_id: Some(publish_id),
        })
    }

    /// Prefer `*Upgrade` codeunit with `onUpgrade`; else any codeunit that defines the procedure.
    fn find_on_upgrade_codeunit_name(bundle: &PackageBundleIR) -> Option<String> {
        let mut preferred = None;
        let mut any = None;
        for obj in &bundle.objects {
            let ot = obj
                .get("object_type")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            if !ot.eq_ignore_ascii_case("codeunit") {
                continue;
            }
            let def = obj.get("definition").unwrap_or(obj);
            let Ok(cu) = serde_json::from_value::<bosc_ir::CodeunitIR>(def.clone()) else {
                continue;
            };
            if !cu
                .methods
                .iter()
                .any(|m| m.name.eq_ignore_ascii_case("onUpgrade"))
            {
                continue;
            }
            if cu.name.to_ascii_lowercase().contains("upgrade") {
                preferred = Some(cu.name);
            } else if any.is_none() {
                any = Some(cu.name);
            }
        }
        preferred.or(any)
    }

    /// Export an installed package and its associated meta-objects into a .bospkg bundle
    pub async fn export_package(
        pool: &PgPool,
        package_id: &str,
    ) -> Result<PackageBundleIR, RuntimeError> {
        let pkg_row = sqlx::query(
            "SELECT package_id, name, version, publisher FROM \"_bos_meta_packages\" WHERE package_id = $1",
        )
        .bind(package_id)
        .fetch_optional(pool)
        .await?;

        let row = match pkg_row {
            Some(r) => r,
            None => {
                return Err(RuntimeError::NotFound(
                    "Package".to_string(),
                    package_id.to_string(),
                ));
            }
        };

        let manifest = PackageManifestIR {
            package_id: row.try_get("package_id")?,
            name: row.try_get("name")?,
            version: row.try_get("version")?,
            publisher: row.try_get("publisher")?,
            dependencies: Vec::new(),
            optional_features: Vec::new(),
        };

        // Query all meta-objects belonging to this package
        let obj_rows = sqlx::query(
            "SELECT object_type, object_name, package_name, version, caption, sub_type, definition FROM \"_bos_meta_objects\" WHERE package_name = $1",
        )
        .bind(package_id)
        .fetch_all(pool)
        .await?;

        let mut objects = Vec::new();
        for orow in obj_rows {
            let mut def: serde_json::Value = orow.try_get("definition").unwrap_or_default();
            if let Some(map) = def.as_object_mut() {
                map.insert(
                    "object_type".to_string(),
                    serde_json::json!(orow.try_get::<String, _>("object_type")?),
                );
                map.insert(
                    "package_name".to_string(),
                    serde_json::json!(orow.try_get::<String, _>("package_name")?),
                );
                map.insert(
                    "version".to_string(),
                    serde_json::json!(orow.try_get::<String, _>("version")?),
                );
                if let Ok(Some(cap)) = orow.try_get::<Option<String>, _>("caption") {
                    map.entry("caption".to_string())
                        .or_insert_with(|| serde_json::json!(cap));
                }
            }
            objects.push(def);
        }

        Self::build_bundle(manifest, objects)
    }

    // Admin credentials are NEVER seeded here. Day-0 password SSoT is first_run_provision / bosc setup.

    /// Seed baseline roles, setup singletons, company row, and chosen starter archetype
    /// (`"business_ready"` / `"setup_only"`, `"demo"`, or `"blank"`) for a tenant & company.
    pub async fn seed_company_archetype(
        pool: &PgPool,
        tenant_id: uuid::Uuid,
        company_id: uuid::Uuid,
        company_code: &str,
        company_name: &str,
        template: &str,
        base_currency: &str,
        country_code: &str,
        fiscal_start_month: i32,
        include_platform_super: bool,
    ) -> Result<(), RuntimeError> {
        let tmpl = template.trim().to_ascii_lowercase();
        let currency = if base_currency.trim().is_empty() {
            "INR"
        } else {
            base_currency.trim()
        }
        .to_ascii_uppercase();
        let country = if country_code.trim().is_empty() {
            match currency.as_str() {
                "INR" => "IN",
                "GBP" => "GB",
                "EUR" => "EU",
                _ => "US",
            }
        } else {
            country_code.trim()
        }
        .to_ascii_uppercase();
        let (curr_symbol, locale, date_fmt) = match currency.as_str() {
            "INR" => ("₹", "en-IN", "DD_MM_YYYY"),
            "EUR" => ("€", "en-IE", "DD_MM_YYYY"),
            "GBP" => ("£", "en-GB", "DD_MM_YYYY"),
            _ => ("$", "en-US", "YYYY_MM_DD"),
        };

        // 1. System roles — unique on business PK `code` globally (`role_code_key`), not
        // (code, _tenant_id). create-db / prior provision may already have seeded these under
        // another tenant row; existence must match the unique index or INSERT fails.
        let mut role_rows = vec![
            ("SUPER", "Super Administrator", "Full unrestricted tenant platform access"),
            ("ADMIN", "System Administrator", "Administrative system management"),
            ("DEV_STUDIO", "Developer Studio Engineer", "Full access to BOS Developer Studio, Meta-Object Designers & Compilers"),
        ];
        if include_platform_super {
            role_rows.insert(
                0,
                ("PLATFORM_SUPER", "Platform Owner", "Cross-tenant platform and database governance"),
            );
        }
        for (code, name, desc) in role_rows {
            sqlx::query(
                r#"
                INSERT INTO "role" ("_id", "_tenant_id", "code", "name", "description", "is_system_role", "is_active", "_created_at", "_updated_at")
                SELECT gen_random_uuid(), $1, $2, $3, $4, true, true, NOW(), NOW()
                WHERE NOT EXISTS (SELECT 1 FROM "role" WHERE "code" = $2);
                "#,
            )
            .bind(tenant_id)
            .bind(code)
            .bind(name)
            .bind(desc)
            .execute(pool)
            .await
            .map_err(|e| {
                RuntimeError::Execution(format!("Required role seed failed for '{code}': {e}"))
            })?;
            if !tenant_id.is_nil() {
                sqlx::query(
                    r#"
                    UPDATE "role"
                    SET "_tenant_id" = $1, "_updated_at" = NOW()
                    WHERE "code" = $2
                      AND "_tenant_id" = '00000000-0000-0000-0000-000000000000'::uuid;
                    "#,
                )
                .bind(tenant_id)
                .bind(code)
                .execute(pool)
                .await
                .map_err(|e| {
                    RuntimeError::Execution(format!(
                        "Required role tenant align failed for '{code}': {e}"
                    ))
                })?;
            }
        }

        // 2. Required setup singletons (AuthConfiguration, AuthSetup, CoreSetup) — fail closed.
        // Setup tables are globally unique on their business PK (`id` / `primary_key_code`), not
        // (pk, _tenant_id). Schema sync auto-seeds PRIMARY with the nil-tenant placeholder when
        // `bos.current_tenant_id` is unset during package install; existence checks must therefore
        // ignore tenant, then claim any nil-tenant PRIMARY onto the real tenant (same pattern as
        // seed_email_defaults / seed_workspace_defaults).
        sqlx::query(
            r#"
            INSERT INTO "auth_configuration" (
                "_id", "_tenant_id", "id", "application_title", "welcome_message",
                "primary_color", "allow_remember_me", "allow_emergency_fallback",
                "sso_enabled", "sso_provider_name", "custom_disclaimer", "support_email",
                "_created_at", "_updated_at"
            )
            SELECT
                gen_random_uuid(), $1, 'PRIMARY', 'BOS Enterprise Platform',
                'Sign in to access your enterprise workspace.',
                '#4f46e5', true, false, false, 'Corporate SSO',
                'Authorized personnel only. All access attempts are monitored and audited.',
                'admin@bos.local', NOW(), NOW()
            WHERE NOT EXISTS (SELECT 1 FROM "auth_configuration" WHERE "id" = 'PRIMARY');
            "#,
        )
        .bind(tenant_id)
        .execute(pool)
        .await
        .map_err(|e| {
            RuntimeError::Execution(format!("Required auth_configuration seed failed: {e}"))
        })?;
        if !tenant_id.is_nil() {
            sqlx::query(
                r#"
                UPDATE "auth_configuration"
                SET "_tenant_id" = $1, "_updated_at" = NOW()
                WHERE "id" = 'PRIMARY'
                  AND "_tenant_id" = '00000000-0000-0000-0000-000000000000'::uuid;
                "#,
            )
            .bind(tenant_id)
            .execute(pool)
            .await
            .map_err(|e| {
                RuntimeError::Execution(format!(
                    "Required auth_configuration tenant align failed: {e}"
                ))
            })?;
        }

        sqlx::query(
            r#"
            INSERT INTO "auth_setup" (
                "_id", "_tenant_id", "primary_key_code", "min_password_length",
                "require_uppercase", "require_lowercase", "require_digit", "require_special_char",
                "password_expiry_days", "prevent_password_reuse_count", "force_password_change_on_first_login",
                "max_failed_attempts", "lockout_duration_minutes", "reset_failed_attempts_after_minutes",
                "auto_unlock_after_lockout", "session_timeout_minutes", "max_concurrent_sessions",
                "enforce_ip_binding", "mfa_policy", "mfa_grace_period_days", "totp_issuer_name",
                "_created_at", "_updated_at"
            )
            SELECT
                gen_random_uuid(), $1, 'PRIMARY', 12,
                false, false, false, false,
                0, 5, false,
                5, 15, 15,
                true, 480, 5,
                false, 'Optional', 7, 'BOS Enterprise',
                NOW(), NOW()
            WHERE NOT EXISTS (SELECT 1 FROM "auth_setup" WHERE "primary_key_code" = 'PRIMARY');
            "#,
        )
        .bind(tenant_id)
        .execute(pool)
        .await
        .map_err(|e| {
            RuntimeError::Execution(format!("Required auth_setup seed failed: {e}"))
        })?;
        if !tenant_id.is_nil() {
            sqlx::query(
                r#"
                UPDATE "auth_setup"
                SET "_tenant_id" = $1, "_updated_at" = NOW()
                WHERE "primary_key_code" = 'PRIMARY'
                  AND "_tenant_id" = '00000000-0000-0000-0000-000000000000'::uuid;
                "#,
            )
            .bind(tenant_id)
            .execute(pool)
            .await
            .map_err(|e| {
                RuntimeError::Execution(format!("Required auth_setup tenant align failed: {e}"))
            })?;
        }

        sqlx::query(
            r#"
            INSERT INTO "core_setup" (
                "_id", "_tenant_id", "primary_key_code", "application_title", "application_subtitle",
                "support_contact_email", "color_theme", "theme_mode", "enable_compact_density",
                "default_locale", "default_timezone", "date_format", "time_format", "number_format",
                "base_currency_code", "currency_symbol", "currency_position",
                "_created_at", "_updated_at"
            )
            SELECT
                gen_random_uuid(), $1, 'PRIMARY', 'BOS Business Operating System', 'Next-Generation Intelligent Enterprise Architecture',
                'support@bos.local', 'CorporateBlue', 'SystemAuto', false,
                $2, 'UTC', $3, 'H24', 'PeriodDecimal',
                $4, $5, 'BeforeAmount',
                NOW(), NOW()
            WHERE NOT EXISTS (SELECT 1 FROM "core_setup" WHERE "primary_key_code" = 'PRIMARY');
            "#,
        )
        .bind(tenant_id)
        .bind(locale)
        .bind(date_fmt)
        .bind(&currency)
        .bind(curr_symbol)
        .execute(pool)
        .await
        .map_err(|e| {
            RuntimeError::Execution(format!("Required core_setup seed failed: {e}"))
        })?;
        if !tenant_id.is_nil() {
            // Claim DDL auto-seed PRIMARY and apply create-db locale/currency once.
            sqlx::query(
                r#"
                UPDATE "core_setup"
                SET "_tenant_id" = $1,
                    "default_locale" = $2,
                    "date_format" = $3,
                    "base_currency_code" = $4,
                    "currency_symbol" = $5,
                    "_updated_at" = NOW()
                WHERE "primary_key_code" = 'PRIMARY'
                  AND "_tenant_id" = '00000000-0000-0000-0000-000000000000'::uuid;
                "#,
            )
            .bind(tenant_id)
            .bind(locale)
            .bind(date_fmt)
            .bind(&currency)
            .bind(curr_symbol)
            .execute(pool)
            .await
            .map_err(|e| {
                RuntimeError::Execution(format!("Required core_setup tenant align failed: {e}"))
            })?;
        }

        // 3. Business company row synced with _bos_companies UUID
        sqlx::query(
            r#"
            INSERT INTO "company" (
                "_id", "_tenant_id", "code", "name", "base_currency_code", "country_code",
                "fiscal_year_start_month", "status", "is_active", "is_default_company",
                "_created_at", "_updated_at"
            )
            SELECT $1, $2, $3, $4, $5, $6, $7, 'Active', true,
                NOT EXISTS (SELECT 1 FROM "company" WHERE "_tenant_id" = $2 AND "is_default_company" = true),
                NOW(), NOW()
            WHERE NOT EXISTS (SELECT 1 FROM "company" WHERE UPPER("code") = UPPER($3));
            "#,
        )
        .bind(company_id)
        .bind(tenant_id)
        .bind(company_code)
        .bind(company_name)
        .bind(&currency)
        .bind(&country)
        .bind(fiscal_start_month.clamp(1, 12))
        .execute(pool)
        .await
        .map_err(|e| {
            RuntimeError::Execution(format!("Required company archetype seed failed: {e}"))
        })?;

        // Required security policies & baseline role bindings — fail closed.
        sqlx::query(
            r#"
            INSERT INTO "security_policy" ("_id", "_tenant_id", "code", "name", "description", "origin", "package_id", "is_muting", "is_active", "_created_at", "_updated_at")
            SELECT gen_random_uuid(), $1, v.code, v.name, v.policy_desc, 'SystemPackage', 'bos.core', false, true, NOW(), NOW()
            FROM (
                VALUES ('CoreAdmin', 'Core Platform Super Administrator', 'Full unconstrained platform administrative access'),
                       ('SecurityAdmin', 'Security and Compliance Administrator', 'Security, IAM, authentication and policy governance'),
                       ('CoreUser', 'Standard Core Business User', 'Standard access to companies, setup and personal preferences')
            ) AS v(code, name, policy_desc)
            WHERE NOT EXISTS (SELECT 1 FROM "security_policy" WHERE "code" = v.code);
            "#,
        )
        .bind(tenant_id)
        .execute(pool)
        .await
        .map_err(|e| {
            RuntimeError::Execution(format!("Required security_policy seed failed: {e}"))
        })?;

        sqlx::query(
            r#"
            INSERT INTO "security_binding" ("_id", "_tenant_id", "id", "tenant_id", "company_code", "subject_type", "subject_id", "policy_code", "is_active", "_created_at", "_updated_at")
            SELECT gen_random_uuid(), $1, v.id, '*', '*', v.st, v.sid, v.pol, true, NOW(), NOW()
            FROM (
                VALUES ('Role|PLATFORM_SUPER|*|*|CoreAdmin', 'Role', 'PLATFORM_SUPER', 'CoreAdmin'),
                       ('Role|SUPER|*|*|CoreAdmin', 'Role', 'SUPER', 'CoreAdmin'),
                       ('Role|ADMIN|*|*|SecurityAdmin', 'Role', 'ADMIN', 'SecurityAdmin'),
                       ('Role|USER|*|*|CoreUser', 'Role', 'USER', 'CoreUser')
            ) AS v(id, st, sid, pol)
            WHERE NOT EXISTS (SELECT 1 FROM "security_binding" WHERE "id" = v.id);
            "#,
        )
        .bind(tenant_id)
        .execute(pool)
        .await
        .map_err(|e| {
            RuntimeError::Execution(format!("Required security_binding seed failed: {e}"))
        })?;

        // Blank archetype stops before currencies, number series, and demo dimensions.
        Self::seed_email_defaults(pool, tenant_id).await;
        if tmpl == "blank" {
            return Ok(());
        }

        // 4. Setup-only / Business-Ready / Demo: Currencies & Number Series
        let currencies = [
            ("INR", "Indian Rupee", "₹"),
            ("USD", "US Dollar", "$"),
            ("EUR", "Euro", "€"),
            ("GBP", "British Pound", "£"),
        ];
        for (c_code, c_name, c_sym) in currencies {
            let is_base = c_code == currency;
            if let Err(e) = sqlx::query(
                r#"
                INSERT INTO "currency" ("_id", "_tenant_id", "code", "name", "symbol", "decimal_places", "is_base_currency", "is_active", "_created_at", "_updated_at")
                SELECT gen_random_uuid(), $1, $2, $3, $4, 2, $5, true, NOW(), NOW()
                WHERE NOT EXISTS (SELECT 1 FROM "currency" WHERE "code" = $2);
                "#,
            )
            .bind(tenant_id)
            .bind(c_code)
            .bind(c_name)
            .bind(c_sym)
            .bind(is_base)
            .execute(pool)
            .await
            {
                tracing::debug!(error = %e, currency = c_code, "optional currency seed skipped");
            }
        }

        if let Err(e) = sqlx::query(r#"ALTER TABLE IF EXISTS "no_series_setup" ALTER COLUMN "_company_id" DROP NOT NULL"#)
            .execute(pool)
            .await
        {
            tracing::debug!(error = %e, "optional no_series_setup alter skipped");
        }
        if let Err(e) = sqlx::query(r#"ALTER TABLE IF EXISTS "dimension_setup" ALTER COLUMN "_company_id" DROP NOT NULL"#)
            .execute(pool)
            .await
        {
            tracing::debug!(error = %e, "optional dimension_setup alter skipped");
        }
        if let Err(e) = sqlx::query(
            r#"
            INSERT INTO "no_series_setup" ("_id", "_tenant_id", "primary_key_code", "_created_at", "_updated_at")
            SELECT gen_random_uuid(), $1, 'PRIMARY', NOW(), NOW()
            WHERE NOT EXISTS (SELECT 1 FROM "no_series_setup" WHERE "primary_key_code" = 'PRIMARY');
            "#,
        )
        .bind(tenant_id)
        .execute(pool)
        .await
        {
            tracing::debug!(error = %e, "optional no_series_setup seed skipped");
        }
        if !tenant_id.is_nil() {
            if let Err(e) = sqlx::query(
                r#"
                UPDATE "no_series_setup"
                SET "_tenant_id" = $1, "_updated_at" = NOW()
                WHERE "primary_key_code" = 'PRIMARY'
                  AND "_tenant_id" = '00000000-0000-0000-0000-000000000000'::uuid;
                "#,
            )
            .bind(tenant_id)
            .execute(pool)
            .await
            {
                tracing::debug!(error = %e, "optional no_series_setup tenant align skipped");
            }
        }
        if let Err(e) = sqlx::query(
            r#"
            INSERT INTO "dimension_setup" ("_id", "_tenant_id", "primary_key_code", "_created_at", "_updated_at")
            SELECT gen_random_uuid(), $1, 'PRIMARY', NOW(), NOW()
            WHERE NOT EXISTS (SELECT 1 FROM "dimension_setup" WHERE "primary_key_code" = 'PRIMARY');
            "#,
        )
        .bind(tenant_id)
        .execute(pool)
        .await
        {
            tracing::debug!(error = %e, "optional dimension_setup seed skipped");
        }
        if !tenant_id.is_nil() {
            if let Err(e) = sqlx::query(
                r#"
                UPDATE "dimension_setup"
                SET "_tenant_id" = $1, "_updated_at" = NOW()
                WHERE "primary_key_code" = 'PRIMARY'
                  AND "_tenant_id" = '00000000-0000-0000-0000-000000000000'::uuid;
                "#,
            )
            .bind(tenant_id)
            .execute(pool)
            .await
            {
                tracing::debug!(error = %e, "optional dimension_setup tenant align skipped");
            }
        }

        let has_no_series: bool = sqlx::query_scalar(
            r#"SELECT to_regclass('public."no_series"') IS NOT NULL
                  AND to_regclass('public."no_series_line"') IS NOT NULL"#,
        )
        .fetch_one(pool)
        .await
        .unwrap_or(false);
        if has_no_series {
            let series_defs = [
                ("CUST", "Customer Account Sequences", "Customer", "C-10001", "C-99999"),
                ("VEND", "Vendor Account Sequences", "Vendor", "V-10001", "V-99999"),
                ("ITEM", "Inventory Item Numbers", "Item", "ITM-10001", "ITM-99999"),
                ("SO", "Sales Orders", "Document", "SO-2026-00001", "SO-2026-99999"),
                ("SI_POST", "Posted Sales Invoices", "Financial", "INV-2026-00001", "INV-2026-99999"),
                ("PO", "Purchase Orders", "Document", "PO-2026-00001", "PO-2026-99999"),
                ("PI_POST", "Posted Purchase Invoices", "Financial", "PINV-2026-00001", "PINV-2026-99999"),
                ("GL_JNL", "General Ledger Journal Batches", "Financial", "GL-2026-00001", "GL-2026-99999"),
            ];
            for (code, desc, stype, start_no, end_no) in series_defs {
                if let Err(e) = sqlx::query(
                    r#"
                    INSERT INTO "no_series" (
                        "_tenant_id", "_company_id", "code", "description", "series_type",
                        "default_nos", "manual_nos", "date_order", "is_active"
                    )
                    SELECT $1, $2, $3, $4, $5, true, false, true, true
                    WHERE NOT EXISTS (
                        SELECT 1 FROM "no_series" WHERE "code" = $3 AND "_company_id" = $2
                    );
                    "#,
                )
                .bind(tenant_id)
                .bind(company_id)
                .bind(code)
                .bind(desc)
                .bind(stype)
                .execute(pool)
                .await
                {
                    tracing::debug!(error = %e, series = code, "optional no_series seed skipped");
                }

                if let Err(e) = sqlx::query(
                    r#"
                    INSERT INTO "no_series_line" (
                        "_tenant_id", "_company_id", "id", "series_code", "line_no",
                        "starting_date", "starting_no", "ending_no", "warning_no",
                        "increment_by", "last_no_used", "is_open"
                    )
                    SELECT $1, $2, gen_random_uuid(), $3, 10000,
                           DATE '2026-01-01', $4, $5, $5, 1, '', true
                    WHERE NOT EXISTS (
                        SELECT 1 FROM "no_series_line" WHERE "series_code" = $3 AND "_company_id" = $2
                    );
                    "#,
                )
                .bind(tenant_id)
                .bind(company_id)
                .bind(code)
                .bind(start_no)
                .bind(end_no)
                .execute(pool)
                .await
                {
                    tracing::debug!(error = %e, series = code, "optional no_series_line seed skipped");
                }
            }
        }

        // 5. Practice Demo (CRONUS): sample dimensions & starter dimension values
        if tmpl == "demo" {
            let has_dims: bool = sqlx::query_scalar(
                r#"SELECT to_regclass('public."dimension"') IS NOT NULL
                      AND to_regclass('public."dimension_value"') IS NOT NULL"#,
            )
            .fetch_one(pool)
            .await
            .unwrap_or(false);
            if has_dims {
                for (dcode, dname) in [("DEPARTMENT", "Department"), ("PROJECT", "Project")] {
                    if let Err(e) = sqlx::query(
                        r#"
                        INSERT INTO "dimension" ("_id", "_tenant_id", "_company_id", "code", "name", "is_active", "_created_at", "_updated_at")
                        SELECT gen_random_uuid(), $1, $2, $3, $4, true, NOW(), NOW()
                        WHERE NOT EXISTS (SELECT 1 FROM "dimension" WHERE "code" = $3 AND "_company_id" = $2);
                        "#,
                    )
                    .bind(tenant_id)
                    .bind(company_id)
                    .bind(dcode)
                    .bind(dname)
                    .execute(pool)
                    .await
                    {
                        tracing::debug!(error = %e, dim = dcode, "optional demo dimension seed skipped");
                    }
                }
                for (dcode, vcode, vname) in [
                    ("DEPARTMENT", "SALES", "Sales & Revenue"),
                    ("DEPARTMENT", "FIN", "Finance & Accounts"),
                    ("DEPARTMENT", "OPS", "Operations"),
                    ("PROJECT", "PRJ-001", "Core Rollout"),
                ] {
                    if let Err(e) = sqlx::query(
                        r#"
                        INSERT INTO "dimension_value" ("_id", "_tenant_id", "_company_id", "dimension_code", "code", "name", "is_active", "_created_at", "_updated_at")
                        SELECT gen_random_uuid(), $1, $2, $3, $4, $5, true, NOW(), NOW()
                        WHERE NOT EXISTS (
                            SELECT 1 FROM "dimension_value"
                            WHERE "dimension_code" = $3 AND "code" = $4 AND "_company_id" = $2
                        );
                        "#,
                    )
                    .bind(tenant_id)
                    .bind(company_id)
                    .bind(dcode)
                    .bind(vcode)
                    .bind(vname)
                    .execute(pool)
                    .await
                    {
                        tracing::debug!(error = %e, val = vcode, "optional demo dimension_value seed skipped");
                    }
                }
            }
        }

        Self::seed_email_defaults(pool, tenant_id).await;

        Ok(())
    }

    /// Idempotent workspace defaults: ensure PLATFORM_SUPER exists, mark one default company,
    /// and ensure baseline number series exist when empty.
    pub async fn seed_workspace_defaults(pool: &PgPool) -> Result<(), RuntimeError> {
        if let Err(e) = sqlx::query(
            r#"
            INSERT INTO "role" ("_id", "_tenant_id", "code", "name", "description", "is_system_role", "is_active", "_created_at", "_updated_at")
            SELECT gen_random_uuid(), t."tenant_id", 'PLATFORM_SUPER', 'Platform Owner', 'Cross-tenant platform and database governance', true, true, NOW(), NOW()
            FROM (SELECT "tenant_id" FROM "_bos_tenants" WHERE "is_active" = true
                  ORDER BY CASE WHEN UPPER(TRIM(code)) = 'DEFAULT' THEN 0 ELSE 1 END, created_at DESC LIMIT 1) t
            WHERE to_regclass('public."role"') IS NOT NULL
              AND NOT EXISTS (SELECT 1 FROM "role" WHERE "code" = 'PLATFORM_SUPER');
            "#,
        )
        .execute(pool)
        .await
        {
            tracing::debug!(error = %e, "optional PLATFORM_SUPER role seed skipped");
        }

        if let Err(e) = sqlx::query(
            r#"
            INSERT INTO "user_role" ("_id", "_tenant_id", "username", "role_code", "assigned_by", "_created_at", "_updated_at")
            SELECT gen_random_uuid(), ur."_tenant_id", ur."username", 'PLATFORM_SUPER', 'SYSTEM_UPGRADE', NOW(), NOW()
            FROM "user_role" ur
            JOIN (SELECT "tenant_id" FROM "_bos_tenants" WHERE "is_active" = true
                  ORDER BY CASE WHEN UPPER(TRIM(code)) = 'DEFAULT' THEN 0 ELSE 1 END, created_at DESC LIMIT 1) t
              ON ur."_tenant_id" = t."tenant_id"
            WHERE UPPER(ur."role_code") = 'SUPER'
              AND NOT EXISTS (SELECT 1 FROM "user_role" WHERE UPPER("role_code") = 'PLATFORM_SUPER')
            LIMIT 1;
            "#,
        )
        .execute(pool)
        .await
        {
            tracing::debug!(error = %e, "optional PLATFORM_SUPER backfill skipped");
        }

        let mark_default = r#"
            UPDATE "company"
            SET "is_default_company" = true
            WHERE "code" = (
                SELECT "code" FROM "company" WHERE "is_active" = true ORDER BY "_created_at" LIMIT 1
            )
              AND NOT EXISTS (SELECT 1 FROM "company" WHERE "is_default_company" = true);
        "#;
        if let Err(e) = sqlx::query(mark_default).execute(pool).await {
            tracing::warn!("Marking default company: {e}");
        }

        let has_no_series: bool = sqlx::query_scalar(
            r#"SELECT to_regclass('public."no_series"') IS NOT NULL
                  AND to_regclass('public."no_series_line"') IS NOT NULL"#,
        )
        .fetch_one(pool)
        .await
        .unwrap_or(false);

        if has_no_series {
            let insert_series = r#"
                INSERT INTO "no_series" (
                    "_tenant_id", "_company_id", "code", "description", "series_type",
                    "default_nos", "manual_nos", "date_order", "is_active"
                )
                SELECT c.tenant_id, c.company_id, v.code, v.description, v.series_type, true, false, true, true
                FROM (
                    SELECT c.tenant_id, c.company_id
                    FROM "_bos_companies" c
                    JOIN (
                        SELECT tenant_id FROM "_bos_tenants" WHERE is_active = true
                        ORDER BY CASE WHEN UPPER(TRIM(code)) = 'DEFAULT' THEN 0 ELSE 1 END, created_at DESC
                        LIMIT 1
                    ) t ON c.tenant_id = t.tenant_id
                    WHERE c.is_active = true
                    ORDER BY c.created_at DESC
                    LIMIT 1
                ) c
                CROSS JOIN (
                    VALUES
                        ('CUST', 'Customer Account Sequences', 'Customer'),
                        ('VEND', 'Vendor Account Sequences', 'Vendor'),
                        ('ITEM', 'Inventory Item Numbers', 'Item'),
                        ('SO', 'Sales Orders', 'Document'),
                        ('SI_POST', 'Posted Sales Invoices', 'Financial'),
                        ('PO', 'Purchase Orders', 'Document'),
                        ('PI_POST', 'Posted Purchase Invoices', 'Financial'),
                        ('GL_JNL', 'General Ledger Journal Batches', 'Financial')
                ) AS v(code, description, series_type)
                WHERE NOT EXISTS (SELECT 1 FROM "no_series");
            "#;
            if let Err(e) = sqlx::query(insert_series).execute(pool).await {
                tracing::warn!("Seeding number series: {e}");
            }

            let insert_lines = r#"
                INSERT INTO "no_series_line" (
                    "_tenant_id", "_company_id", "id", "series_code", "line_no",
                    "starting_date", "starting_no", "ending_no", "warning_no",
                    "increment_by", "last_no_used", "is_open"
                )
                SELECT ns."_tenant_id", ns."_company_id", gen_random_uuid(), v.code, 10000,
                       DATE '2026-01-01', v.start_no, v.end_no, v.end_no, 1, '', true
                FROM "no_series" ns
                JOIN (
                    VALUES
                        ('CUST', 'C-10001', 'C-99999'),
                        ('VEND', 'V-10001', 'V-99999'),
                        ('ITEM', 'ITM-10001', 'ITM-99999'),
                        ('SO', 'SO-2026-00001', 'SO-2026-99999'),
                        ('SI_POST', 'INV-2026-00001', 'INV-2026-99999'),
                        ('PO', 'PO-2026-00001', 'PO-2026-99999'),
                        ('PI_POST', 'PINV-2026-00001', 'PINV-2026-99999'),
                        ('GL_JNL', 'GL-2026-00001', 'GL-2026-99999')
                ) AS v(code, start_no, end_no) ON ns."code" = v.code
                WHERE NOT EXISTS (SELECT 1 FROM "no_series_line" l WHERE l.series_code = v.code AND l."_company_id" = ns."_company_id");
            "#;
            if let Err(e) = sqlx::query(insert_lines).execute(pool).await {
                tracing::warn!("Seeding number series lines: {e}");
            }
        }

        // Drop stale auto-generated flowfield delete-guard triggers so ON DELETE CASCADE works cleanly.
        for tbl in ["user", "user_group", "security_policy", "role"] {
            let drop_trg = format!("DROP TRIGGER IF EXISTS \"trg_guard_delete_{tbl}\" ON \"{tbl}\";");
            if let Err(e) = sqlx::query(&drop_trg).execute(pool).await {
                tracing::debug!(error = %e, table = tbl, "optional delete-guard trigger drop skipped");
            }
        }

        // Purge designer-only template pages if present in live _bos_meta_objects catalog.
        if let Err(e) = sqlx::query(
            r#"DELETE FROM "_bos_meta_objects" WHERE object_type = 'page' AND object_name IN ('EnterpriseSettingsCenter', 'AuditComplianceTimeline', 'SplitMasterDetailWorklist')"#,
        )
        .execute(pool)
        .await
        {
            tracing::debug!(error = %e, "optional stale page purge skipped");
        }

        // Ensure Setup singletons have their PRIMARY record seeded.
        if let Err(e) = sqlx::query(r#"ALTER TABLE IF EXISTS "no_series_setup" ALTER COLUMN "_company_id" DROP NOT NULL"#)
            .execute(pool)
            .await
        {
            tracing::debug!(error = %e, "optional no_series_setup alter skipped");
        }
        if let Err(e) = sqlx::query(r#"ALTER TABLE IF EXISTS "dimension_setup" ALTER COLUMN "_company_id" DROP NOT NULL"#)
            .execute(pool)
            .await
        {
            tracing::debug!(error = %e, "optional dimension_setup alter skipped");
        }
        let seed_ns_setup = r#"
            INSERT INTO "no_series_setup" ("_id", "_tenant_id", "primary_key_code", "_created_at", "_updated_at")
            SELECT gen_random_uuid(), t."tenant_id", 'PRIMARY', NOW(), NOW()
            FROM (
                SELECT "tenant_id" FROM "_bos_tenants" WHERE "is_active" = true
                ORDER BY CASE WHEN UPPER(TRIM(code)) = 'DEFAULT' THEN 0 ELSE 1 END, created_at DESC
                LIMIT 1
            ) t
            WHERE NOT EXISTS (SELECT 1 FROM "no_series_setup" WHERE "primary_key_code" = 'PRIMARY');
        "#;
        if let Err(e) = sqlx::query(seed_ns_setup).execute(pool).await {
            tracing::debug!(error = %e, "optional no_series_setup seed skipped");
        }
        let align_ns_setup = r#"
            UPDATE "no_series_setup"
            SET "_tenant_id" = t."tenant_id", "_updated_at" = NOW()
            FROM (
                SELECT "tenant_id" FROM "_bos_tenants" WHERE "is_active" = true
                ORDER BY CASE WHEN UPPER(TRIM(code)) = 'DEFAULT' THEN 0 ELSE 1 END, created_at DESC
                LIMIT 1
            ) t
            WHERE "no_series_setup"."primary_key_code" = 'PRIMARY'
              AND "no_series_setup"."_tenant_id" = '00000000-0000-0000-0000-000000000000'::uuid;
        "#;
        if let Err(e) = sqlx::query(align_ns_setup).execute(pool).await {
            tracing::debug!(error = %e, "optional no_series_setup align skipped");
        }

        let seed_dim_setup = r#"
            INSERT INTO "dimension_setup" ("_id", "_tenant_id", "primary_key_code", "_created_at", "_updated_at")
            SELECT gen_random_uuid(), t."tenant_id", 'PRIMARY', NOW(), NOW()
            FROM (
                SELECT "tenant_id" FROM "_bos_tenants" WHERE "is_active" = true
                ORDER BY CASE WHEN UPPER(TRIM(code)) = 'DEFAULT' THEN 0 ELSE 1 END, created_at DESC
                LIMIT 1
            ) t
            WHERE NOT EXISTS (SELECT 1 FROM "dimension_setup" WHERE "primary_key_code" = 'PRIMARY');
        "#;
        if let Err(e) = sqlx::query(seed_dim_setup).execute(pool).await {
            tracing::debug!(error = %e, "optional dimension_setup seed skipped");
        }
        let align_dim_setup = r#"
            UPDATE "dimension_setup"
            SET "_tenant_id" = t."tenant_id", "_updated_at" = NOW()
            FROM (
                SELECT "tenant_id" FROM "_bos_tenants" WHERE "is_active" = true
                ORDER BY CASE WHEN UPPER(TRIM(code)) = 'DEFAULT' THEN 0 ELSE 1 END, created_at DESC
                LIMIT 1
            ) t
            WHERE "dimension_setup"."primary_key_code" = 'PRIMARY'
              AND "dimension_setup"."_tenant_id" = '00000000-0000-0000-0000-000000000000'::uuid;
        "#;
        if let Err(e) = sqlx::query(align_dim_setup).execute(pool).await {
            tracing::debug!(error = %e, "optional dimension_setup align skipped");
        }

        Ok(())
    }

    /// Upsert `"email_account"` PRIMARY during first-run provision and wire EmailSetup + scenarios.
    /// Preference: request fields → node [`EmailSection`] → inactive placeholder when incomplete.
    pub async fn provision_primary_email_account(
        pool: &PgPool,
        tenant_id: uuid::Uuid,
        req: &crate::runtime_types::FirstRunProvisionRequest,
        node_email: &crate::node_config::EmailSection,
        is_prod: bool,
    ) -> Result<serde_json::Value, RuntimeError> {
        Self::seed_email_defaults(pool, tenant_id).await;

        let has_account: bool =
            sqlx::query_scalar(r#"SELECT to_regclass('public."email_account"') IS NOT NULL"#)
                .fetch_one(pool)
                .await
                .unwrap_or(false);
        if !has_account {
            return Ok(serde_json::json!({
                "accountId": "PRIMARY",
                "active": false,
                "deliverable": false,
                "reason": "email_account table not installed"
            }));
        }

        let opt = |v: &Option<String>| {
            v.as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
        };

        let configure_later = req.email_configure_later;
        let mut connector = opt(&req.email_connector)
            .unwrap_or_else(|| node_email.connector.clone())
            .to_ascii_lowercase();
        if connector.is_empty() {
            connector = "smtp".to_string();
        }
        if is_prod && connector == "dev_mailbox" {
            connector = "smtp".to_string();
        }

        let from_name = opt(&req.email_from_name)
            .unwrap_or_else(|| node_email.from_name.clone());
        let from_email = opt(&req.email_from_address)
            .unwrap_or_else(|| node_email.from_email.clone());
        let reply_to = opt(&req.email_reply_to).or_else(|| node_email.reply_to.clone());
        let smtp_host = opt(&req.email_smtp_host).or_else(|| node_email.smtp_host.clone());
        let smtp_port = req.email_smtp_port.unwrap_or(node_email.smtp_port).max(1);
        let tls_mode = opt(&req.email_smtp_tls_mode)
            .unwrap_or_else(|| node_email.smtp_tls_mode.clone());
        let smtp_user = opt(&req.email_smtp_username).or_else(|| node_email.smtp_username.clone());
        let smtp_pass =
            opt(&req.email_smtp_password).or_else(|| node_email.smtp_password.clone());
        let api_endpoint =
            opt(&req.email_api_endpoint).or_else(|| node_email.api_endpoint.clone());
        let api_key = opt(&req.email_api_key).or_else(|| node_email.api_key.clone());
        let public_base = opt(&req.email_public_base_url)
            .or_else(|| node_email.public_base_url.clone());

        let connector_type = match connector.as_str() {
            "smtp" => "SMTP",
            "resend" => "Resend",
            "sendgrid" => "SendGrid",
            "brevo" => "Brevo",
            "postmark" => "Postmark",
            "dev_mailbox" | "devmailbox" => "DevMailbox",
            other => {
                return Err(RuntimeError::Execution(format!(
                    "Unknown email connector '{other}'. Allowed: smtp, resend, sendgrid, brevo, postmark, dev_mailbox."
                )));
            }
        };
        let tls_sql = match tls_mode.to_ascii_lowercase().as_str() {
            "none" | "off" => "None",
            "tls" | "implicit" | "implicittls" | "ssl" => "ImplicitTls",
            _ => "StartTls",
        };

        let has_smtp = smtp_host.as_ref().is_some_and(|h| !h.is_empty());
        let has_api = api_key.as_ref().is_some_and(|k| !k.is_empty());
        let deliverable = !configure_later
            && match connector_type {
                "SMTP" => has_smtp,
                "DevMailbox" => !is_prod && cfg!(feature = "dev-mailbox"),
                _ => has_api,
            };
        let is_active = deliverable && node_email.enabled;

        let upsert = r#"
            INSERT INTO "email_account" (
                "_id", "_tenant_id", "account_id", "name", "connector_type",
                "sender_name", "sender_email", "reply_to_email",
                "smtp_host", "smtp_port", "tls_mode", "smtp_username", "smtp_password",
                "api_endpoint", "api_key", "timeout_seconds", "allow_invalid_certs",
                "is_default", "is_active", "_created_at", "_updated_at"
            )
            VALUES (
                gen_random_uuid(), $1, 'PRIMARY', 'Primary Outbound Account', $2,
                $3, $4, $5,
                $6, $7, $8, $9, $10,
                $11, $12, $13, false,
                true, $14, NOW(), NOW()
            )
            ON CONFLICT ("account_id") DO UPDATE SET
                "connector_type" = EXCLUDED."connector_type",
                "sender_name" = EXCLUDED."sender_name",
                "sender_email" = EXCLUDED."sender_email",
                "reply_to_email" = EXCLUDED."reply_to_email",
                "smtp_host" = EXCLUDED."smtp_host",
                "smtp_port" = EXCLUDED."smtp_port",
                "tls_mode" = EXCLUDED."tls_mode",
                "smtp_username" = EXCLUDED."smtp_username",
                "smtp_password" = COALESCE(EXCLUDED."smtp_password", "email_account"."smtp_password"),
                "api_endpoint" = EXCLUDED."api_endpoint",
                "api_key" = COALESCE(EXCLUDED."api_key", "email_account"."api_key"),
                "timeout_seconds" = EXCLUDED."timeout_seconds",
                "is_default" = true,
                "is_active" = EXCLUDED."is_active",
                "_tenant_id" = EXCLUDED."_tenant_id",
                "_updated_at" = NOW();
        "#;
        sqlx::query(upsert)
            .bind(tenant_id)
            .bind(connector_type)
            .bind(&from_name)
            .bind(&from_email)
            .bind(reply_to.as_deref())
            .bind(smtp_host.as_deref())
            .bind(smtp_port as i32)
            .bind(tls_sql)
            .bind(smtp_user.as_deref())
            .bind(smtp_pass.as_deref())
            .bind(api_endpoint.as_deref())
            .bind(api_key.as_deref())
            .bind(node_email.timeout_seconds.clamp(3, 120) as i32)
            .bind(is_active)
            .execute(pool)
            .await
            .map_err(|e| {
                RuntimeError::Execution(format!("Failed to upsert email_account PRIMARY: {e}"))
            })?;

        if let Err(e) = sqlx::query(
            r#"
            UPDATE "email_setup"
            SET "default_account_id" = 'PRIMARY',
                "default_from_name" = $1,
                "is_enabled" = $2,
                "public_base_url" = COALESCE($3, "public_base_url"),
                "_tenant_id" = COALESCE(NULLIF("_tenant_id", '00000000-0000-0000-0000-000000000000'::uuid), $4),
                "_updated_at" = NOW()
            WHERE "primary_key_code" = 'PRIMARY';
            "#,
        )
        .bind(&from_name)
        .bind(is_active)
        .bind(public_base.as_deref())
        .bind(tenant_id)
        .execute(pool)
        .await
        {
            return Err(RuntimeError::Execution(format!(
                "email_setup PRIMARY update after provision failed: {e}"
            )));
        }

        let scenario_account = if is_active { "PRIMARY" } else { "" };
        if let Err(e) = sqlx::query(
            r#"
            UPDATE "email_scenario_assignment"
            SET "account_id" = $1, "_updated_at" = NOW()
            WHERE UPPER("scenario") IN (
                'PASSWORDRESET', 'USERINVITE', 'MFAOTP', 'MAGICLINK', 'SECURITYALERT'
            );
            "#,
        )
        .bind(scenario_account)
        .execute(pool)
        .await
        {
            return Err(RuntimeError::Execution(format!(
                "email_scenario_assignment account wire failed: {e}"
            )));
        }

        Ok(serde_json::json!({
            "accountId": "PRIMARY",
            "active": is_active,
            "deliverable": deliverable,
            "connector": connector_type,
            "configureLater": configure_later,
            "fromEmail": from_email,
        }))
    }

    /// Idempotently seed default EmailSetup ('PRIMARY'), built-in auth templates, and scenario assignments.
    /// Run one seed statement with `tenant_id` as the session tenant. Row security is forced, so a
    /// role that cannot bypass it may only write rows of the tenant it has published.
    pub(crate) async fn execute_as_tenant(
        pool: &PgPool,
        tenant_id: uuid::Uuid,
        query: sqlx::query::Query<'_, sqlx::Postgres, sqlx::postgres::PgArguments>,
    ) -> Result<(), sqlx::Error> {
        let mut tx = pool.begin().await?;
        sqlx::query("SELECT set_config('bos.current_tenant_id', $1, true)")
            .bind(tenant_id.to_string())
            .execute(&mut *tx)
            .await?;
        query.execute(&mut *tx).await?;
        tx.commit().await
    }

    pub async fn seed_email_defaults(pool: &PgPool, tenant_id: uuid::Uuid) {
        let has_setup: bool =
            sqlx::query_scalar(r#"SELECT to_regclass('public."email_setup"') IS NOT NULL"#)
                .fetch_one(pool)
                .await
                .unwrap_or(false);
        if !has_setup {
            return;
        }

        let insert_setup = r#"
            INSERT INTO "email_setup" (
                "_id", "_tenant_id", "primary_key_code", "is_enabled", "default_from_name",
                "max_retries", "retry_base_delay_seconds", "rate_limit_per_minute",
                "max_attachment_bytes", "retain_sent_days", "_created_at", "_updated_at"
            )
            SELECT
                gen_random_uuid(), $1, 'PRIMARY', true, 'BOS Enterprise',
                5, 15, 120,
                10485760, 90, NOW(), NOW()
            WHERE NOT EXISTS (SELECT 1 FROM "email_setup" WHERE "primary_key_code" = 'PRIMARY');
        "#;
        if let Err(e) = Self::execute_as_tenant(pool, tenant_id, sqlx::query(insert_setup).bind(tenant_id)).await {
            tracing::debug!(error = %e, "optional email_setup seed skipped");
        }
        if !tenant_id.is_nil() {
            let align_setup = r#"
                UPDATE "email_setup"
                SET "_tenant_id" = $1, "_updated_at" = NOW()
                WHERE "primary_key_code" = 'PRIMARY'
                  AND "_tenant_id" = '00000000-0000-0000-0000-000000000000'::uuid;
            "#;
            if let Err(e) = Self::execute_as_tenant(pool, tenant_id, sqlx::query(align_setup).bind(tenant_id)).await {
                tracing::debug!(error = %e, "optional email_setup tenant align skipped");
            }
        }

        let has_tpl: bool =
            sqlx::query_scalar(r#"SELECT to_regclass('public."email_template"') IS NOT NULL"#)
                .fetch_one(pool)
                .await
                .unwrap_or(false);
        if has_tpl {
            for tpl in crate::email_client::builtin_email_templates() {
                let insert_tpl = r#"
                    INSERT INTO "email_template" (
                        "_id", "_tenant_id", "code", "name", "scenario",
                        "subject_template", "html_body", "text_body", "available_placeholders",
                        "is_system", "is_active", "_created_at", "_updated_at"
                    )
                    SELECT
                        gen_random_uuid(), $1, $2, $3, $4,
                        $5, $6, $7, $8,
                        true, true, NOW(), NOW()
                    WHERE NOT EXISTS (SELECT 1 FROM "email_template" WHERE UPPER("code") = UPPER($2));
                "#;
                if let Err(e) = Self::execute_as_tenant(pool, tenant_id, sqlx::query(insert_tpl)
                    .bind(tenant_id)
                    .bind(tpl.code)
                    .bind(tpl.name)
                    .bind(tpl.scenario)
                    .bind(tpl.subject_template)
                    .bind(tpl.html_body)
                    .bind(tpl.text_body)
                    .bind(tpl.available_placeholders)).await
                {
                    tracing::debug!(error = %e, code = tpl.code, "optional email_template seed skipped");
                }
            }
            if !tenant_id.is_nil() {
                let align_tpl = r#"
                    UPDATE "email_template"
                    SET "_tenant_id" = $1, "_updated_at" = NOW()
                    WHERE "_tenant_id" = '00000000-0000-0000-0000-000000000000'::uuid;
                "#;
                if let Err(e) = Self::execute_as_tenant(pool, tenant_id, sqlx::query(align_tpl).bind(tenant_id)).await {
                    tracing::debug!(error = %e, "optional email_template tenant align skipped");
                }
            }
        }

        let has_scen: bool = sqlx::query_scalar(
            r#"SELECT to_regclass('public."email_scenario_assignment"') IS NOT NULL"#,
        )
        .fetch_one(pool)
        .await
        .unwrap_or(false);
        if has_scen {
            let scenarios = [
                ("PasswordReset", "AUTH_PASSWORD_RESET", "Self-service & admin password reset links"),
                ("UserInvite", "AUTH_USER_INVITE", "New user onboarding & account claim links"),
                ("MfaOtp", "AUTH_MFA_OTP", "Email one-time MFA verification codes"),
                ("MagicLink", "AUTH_MAGIC_LINK", "Passwordless sign-in verification codes"),
                ("SecurityAlert", "AUTH_PASSWORD_CHANGED", "Security alerts for credential changes"),
            ];
            for (sc, tpl_code, desc) in scenarios {
                let insert_sc = r#"
                    INSERT INTO "email_scenario_assignment" (
                        "_id", "_tenant_id", "scenario", "account_id", "template_code",
                        "is_active", "description", "_created_at", "_updated_at"
                    )
                    SELECT
                        gen_random_uuid(), $1, $2, '', $3,
                        true, $4, NOW(), NOW()
                    WHERE NOT EXISTS (
                        SELECT 1 FROM "email_scenario_assignment" WHERE UPPER("scenario") = UPPER($2)
                    );
                "#;
                if let Err(e) = Self::execute_as_tenant(pool, tenant_id, sqlx::query(insert_sc)
                    .bind(tenant_id)
                    .bind(sc)
                    .bind(tpl_code)
                    .bind(desc)).await
                {
                    tracing::debug!(error = %e, scenario = sc, "optional email_scenario_assignment seed skipped");
                }
            }
            if !tenant_id.is_nil() {
                let align_sc = r#"
                    UPDATE "email_scenario_assignment"
                    SET "_tenant_id" = $1, "_updated_at" = NOW()
                    WHERE "_tenant_id" = '00000000-0000-0000-0000-000000000000'::uuid;
                "#;
                if let Err(e) = Self::execute_as_tenant(pool, tenant_id, sqlx::query(align_sc).bind(tenant_id)).await {
                    tracing::debug!(error = %e, "optional email_scenario_assignment tenant align skipped");
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::SignedPackagePolicy;
    use bosc_codegen_db::PostgresGenerator;
    use bosc_ir::{PackageBundleIR, PackageManifestIR, StorageStrategyIR};
    use ed25519_dalek::Signer;

    fn bundle(checksum: &str, signature: Option<&str>) -> PackageBundleIR {
        PackageBundleIR {
            manifest: PackageManifestIR {
                package_id: "bos.proof".to_string(),
                name: "Proof".to_string(),
                version: "1.0.0".to_string(),
                publisher: "BOS".to_string(),
                dependencies: Vec::new(),
                optional_features: Vec::new(),
            },
            objects: Vec::new(),
            page_artifacts: std::collections::BTreeMap::new(),
            wasm_artifacts: std::collections::BTreeMap::new(),
            checksum: checksum.to_string(),
            signature: signature.map(str::to_string),
            public_key: None,
        }
    }

    #[test]
    fn reseal_unsigned_bundle_rewrites_legacy_checksum() {
        let mut stale = bundle("c5186229d9cf21f5f7af8974f7feade10d45f712be9d8c15578b6cf8e3da9a18", None);
        super::PackageManager::reseal_unsigned_bundle_checksum(&mut stale)
            .expect("unsigned legacy checksum must reseal");
        let expected = super::PackageManager::sha256_checksum_with_wasm(
            &stale.manifest,
            &stale.objects,
            &stale.wasm_artifacts,
        );
        assert_eq!(stale.checksum, expected);
    }

    #[test]
    fn reseal_signed_bundle_refuses_checksum_mismatch() {
        let mut signed = bundle(
            "c5186229d9cf21f5f7af8974f7feade10d45f712be9d8c15578b6cf8e3da9a18",
            Some("deadbeef"),
        );
        signed.public_key = Some("00".repeat(32));
        let err = super::PackageManager::reseal_unsigned_bundle_checksum(&mut signed)
            .expect_err("signed mismatch must stay hard-fail");
        assert!(err.to_string().contains("checksum mismatch"));
    }

    #[test]
    fn require_signed_packages_checks_the_checksum_signature() {
        let open = SignedPackagePolicy::default();
        assert!(open.enforce(&bundle("abc", None)).is_ok());

        let secret = [9u8; 32];
        let key = ed25519_dalek::SigningKey::from_bytes(&secret);
        let public_key = bosc_ir::bytes_to_hex(key.verifying_key().as_bytes());
        let locked = SignedPackagePolicy {
            require_signed: true,
            public_key_hex: public_key,
        };
        assert!(locked.enforce(&bundle("abc", None)).is_err());
        let signature = bosc_ir::bytes_to_hex(&key.sign(b"abc").to_bytes());
        assert!(locked.enforce(&bundle("abc", Some(&signature))).is_ok());
        assert!(locked.enforce(&bundle("abd", Some(&signature))).is_err());
    }

    #[tokio::test]
    async fn test_core_package_ddl_flowfield_references_are_aliased_to_t() {
        let bundle_opt = crate::db_manager::DatabaseManager::load_base_package_bundle("bos.core").await;
        if let Some(bundle) = bundle_opt {
            let tables: Vec<bosc_ir::TableIR> = bundle
                .objects
                .iter()
                .filter(|obj| {
                    obj.get("object_type")
                        .and_then(|v| v.as_str())
                        .map(|s| s.eq_ignore_ascii_case("table"))
                        .unwrap_or(false)
                })
                .filter_map(|obj| {
                    let def = obj.get("definition").unwrap_or(obj);
                    serde_json::from_value::<bosc_ir::TableIR>(def.clone()).ok()
                })
                .collect();

            assert!(!tables.is_empty(), "bos.core should contain tables");
            let generator = PostgresGenerator::with_strategy(StorageStrategyIR::SharedRLS);
            let ddl = generator.generate_tables(&tables);

            // FlowField views MUST use t."username" and NOT "user"."username"
            assert!(ddl.contains("CREATE OR REPLACE VIEW \"user_view\""));
            assert!(ddl.contains("t.\"username\""));
            assert!(!ddl.contains("\"user\".\"username\""), "unaliased 'user'.'username' causes postgres error");

            assert!(ddl.contains("CREATE OR REPLACE VIEW \"role_view\""));
            assert!(ddl.contains("t.\"code\""));
            assert!(!ddl.contains("\"role\".\"code\""), "unaliased 'role'.'code' causes postgres error");
        }
    }

    #[tokio::test]
    async fn test_core_package_has_platform_roles_seed_and_no_random_admin() {
        let hash = crate::hash_password_bcrypt("TestSecret_2026!");
        assert!(crate::verify_password("TestSecret_2026!", &hash));
        assert!(!crate::verify_password("WrongPassword", &hash));

        let bundle_opt = crate::db_manager::DatabaseManager::load_base_package_bundle("bos.core").await;
        let bundle = bundle_opt.expect("bos.core bundle should load");
        let cu_opt = bundle.objects.iter().find(|obj| {
            obj.get("object_type").and_then(|v| v.as_str()).map(|s| s.eq_ignore_ascii_case("codeunit")).unwrap_or(false)
                && obj.get("name").and_then(|v| v.as_str()) == Some("AuthManager")
        });
        assert!(cu_opt.is_some(), "AuthManager codeunit must exist");
        let cu_str = serde_json::to_string(cu_opt.unwrap()).unwrap();
        assert!(
            cu_str.contains("SeedPlatformRoles"),
            "AuthManager should define SeedPlatformRoles (roles only, no admin password)"
        );
        assert!(
            !cu_str.contains("SeedSuperAdmin"),
            "AuthManager must not define SeedSuperAdmin (random admin password seed removed)"
        );
        assert!(
            !cu_str.contains("admin@system.local"),
            "AuthManager must not seed a default admin@system.local user"
        );
    }

    #[tokio::test]
    async fn test_core_package_has_login_page_and_auth_configuration() {
        let bundle_opt = crate::db_manager::DatabaseManager::load_base_package_bundle("bos.core").await;
        let bundle = bundle_opt.expect("bos.core bundle should load");

        // Verify table AuthConfiguration
        let has_auth_config_table = bundle.objects.iter().any(|obj| {
            obj.get("object_type").and_then(|v| v.as_str()).map(|s| s.eq_ignore_ascii_case("table")).unwrap_or(false)
                && obj.get("name").and_then(|v| v.as_str()) == Some("AuthConfiguration")
        });
        assert!(has_auth_config_table, "AuthConfiguration table must exist in bos.core bundle");

        // Verify core pages exist
        let expected_pages = vec![
            "UserList",
            "UserCard",
            "RoleList",
            "RoleCard",
            "UserRoleList",
            "SessionList",
            "UserSecuritySettingList",
            "SecurityAuditLogList",
            "LoginPage",
            "AuthConfigurationCard",
            "CoreSetupCard",
            "TenantList",
            "TenantCard",
        ];
        for page_name in expected_pages {
            let exists = bundle.objects.iter().any(|obj| {
                obj.get("object_type").and_then(|v| v.as_str()).map(|s| s.eq_ignore_ascii_case("page")).unwrap_or(false)
                    && obj.get("name").and_then(|v| v.as_str()) == Some(page_name)
            });
            assert!(exists, "Page {} must exist in bos.core bundle", page_name);
        }

        // Verify procedures in AuthManager
        let cu_opt = bundle.objects.iter().find(|obj| {
            obj.get("object_type").and_then(|v| v.as_str()).map(|s| s.eq_ignore_ascii_case("codeunit")).unwrap_or(false)
                && obj.get("name").and_then(|v| v.as_str()) == Some("AuthManager")
        });
        let cu_str = serde_json::to_string(cu_opt.unwrap()).unwrap();
        assert!(cu_str.contains("GetLoginConfiguration"), "AuthManager must have GetLoginConfiguration procedure");
        assert!(cu_str.contains("UpdateLoginConfiguration"), "AuthManager must have UpdateLoginConfiguration procedure");
    }

    #[tokio::test]
    async fn test_core_package_bundle_loads_and_verifies() {
        let bundle_opt = crate::db_manager::DatabaseManager::load_base_package_bundle("bos.core").await;
        let bundle = bundle_opt.expect("bos.core bundle should load from .bospkg");
        assert_eq!(bundle.manifest.package_id, "bos.core");

        // Verify key tables
        let expected_tables = ["Tenant", "Company", "User", "Role", "UserSession", "CoreSetup", "AuthSetup", "ApiKey"];
        for tbl in expected_tables {
            let exists = bundle.objects.iter().any(|obj| {
                obj.get("object_type").and_then(|v| v.as_str()).map(|s| s.eq_ignore_ascii_case("table")).unwrap_or(false)
                    && obj.get("name").and_then(|v| v.as_str()) == Some(tbl)
            });
            assert!(exists, "Table {} must exist in bos.core bundle", tbl);
        }

        // Verify key codeunits
        let expected_cu = ["CoreManager", "UserManager", "AuthManager", "IntegrationManager"];
        for cu in expected_cu {
            let exists = bundle.objects.iter().any(|obj| {
                obj.get("object_type").and_then(|v| v.as_str()).map(|s| s.eq_ignore_ascii_case("codeunit")).unwrap_or(false)
                    && obj.get("name").and_then(|v| v.as_str()) == Some(cu)
            });
            assert!(exists, "Codeunit {} must exist in bos.core bundle", cu);
        }

        // Verify procedures in AuthManager
        let cu_opt = bundle.objects.iter().find(|obj| {
            obj.get("object_type").and_then(|v| v.as_str()).map(|s| s.eq_ignore_ascii_case("codeunit")).unwrap_or(false)
                && obj.get("name").and_then(|v| v.as_str()) == Some("AuthManager")
        });
        assert!(cu_opt.is_some(), "AuthManager must exist in bos.core");
        let cu_str = serde_json::to_string(cu_opt.unwrap()).unwrap();
        assert!(!cu_str.contains("EmergencyDeveloperOverride"), "AuthManager must not expose EmergencyDeveloperOverride");
        assert!(!cu_str.contains("AuthenticateGoogle"), "AuthManager must not expose unverified AuthenticateGoogle");
        assert!(cu_str.contains("VerifyMfaChallenge"), "AuthManager must have VerifyMfaChallenge");
        assert!(cu_str.contains("MintVerifiedSession"), "AuthManager must have MintVerifiedSession");
        assert!(cu_str.contains("CompleteOidcLogin"), "AuthManager must have CompleteOidcLogin");
        assert!(cu_str.contains("GenerateTotpSecret"), "AuthManager must have GenerateTotpSecret");
        assert!(cu_str.contains("VerifyTotp"), "AuthManager must have VerifyTotp");
    }

    #[test]
    fn signed_policy_defaults_are_permissive() {
        let policy = SignedPackagePolicy::default();
        assert!(!policy.require_signed);
        assert!(policy.public_key_hex.is_empty());
    }

    #[test]
    fn build_bundle_with_wasm_includes_and_detects_wasm_bytes_in_checksum() {
        let manifest = super::PackageManifestIR {
            package_id: "bos.wasm.test".to_string(),
            name: "WASM Test".to_string(),
            version: "1.0.0".to_string(),
            publisher: "BOS".to_string(),
            dependencies: Vec::new(),
            optional_features: Vec::new(),
        };
        let empty = super::PackageManager::build_bundle(manifest.clone(), Vec::new()).unwrap();
        let empty_via_wasm = super::PackageManager::build_bundle_with_wasm(
            manifest.clone(),
            Vec::new(),
            std::collections::BTreeMap::new(),
        )
        .unwrap();
        assert_eq!(empty.checksum, empty_via_wasm.checksum);

        let mut wasm = std::collections::BTreeMap::new();
        wasm.insert("calc".to_string(), vec![0x00, 0x61, 0x73, 0x6d, 0x01, 0x00, 0x00, 0x00]);
        let mut with_wasm =
            super::PackageManager::build_bundle_with_wasm(manifest.clone(), Vec::new(), wasm).unwrap();
        assert_ne!(with_wasm.checksum, empty.checksum);

        let signing_key = ed25519_dalek::SigningKey::from_bytes(&[7u8; 32]);
        with_wasm.sign(&signing_key);
        assert!(with_wasm.verify_signature().is_ok());

        let expected = super::PackageManager::sha256_checksum_with_wasm(
            &with_wasm.manifest,
            &with_wasm.objects,
            &with_wasm.wasm_artifacts,
        );
        assert_eq!(with_wasm.checksum, expected);

        with_wasm.wasm_artifacts.get_mut("calc").unwrap()[0] ^= 0xff;
        let after_tamper = super::PackageManager::sha256_checksum_with_wasm(
            &with_wasm.manifest,
            &with_wasm.objects,
            &with_wasm.wasm_artifacts,
        );
        assert_ne!(with_wasm.checksum, after_tamper);
    }
}
