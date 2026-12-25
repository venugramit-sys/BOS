use crate::*;
use sqlx::Row;
use std::sync::Arc;

impl BosEngine {
    pub async fn provision_system(
        &self,
        storage_strategy: Option<&str>,
    ) -> Result<SystemProvisionStatus, RuntimeError> {
        let pool = self.get_owner_pool().await;

        MetaManager::provision_system_kernel(&pool, storage_strategy).await
    }

    /// Check system provisioning status of active database

    pub async fn get_system_status(&self) -> Result<SystemProvisionStatus, RuntimeError> {
        let pool = self.pool().await;

        MetaManager::get_system_status(&pool).await
    }

    /// Invalidate in-memory meta cache across cluster via PostgreSQL LISTEN / NOTIFY

    pub async fn invalidate_meta_cache(&self, object_name: &str) {
        self.meta_cache.invalidate(&object_name.to_lowercase());

        let pool = self.pool().await;

        if let Err(e) = sqlx::query("SELECT pg_notify('bos_meta_channel', $1);")
            .bind(object_name)
            .execute(&pool)
            .await
        {
            tracing::warn!("Failed to notify bos_meta_channel: {}", e);
        }
    }

    /// Register a meta-object (table, statemachine, codeunit, enum) and create database objects

    pub async fn register_meta_object(
        &self,
        req: RegisterMetaObjectRequest,
    ) -> Result<MetaObjectSummary, RuntimeError> {
        let name = req.name.clone();

        let pool = self.pool().await;

        let res = MetaManager::register_meta_object(&pool, req).await?;

        self.invalidate_meta_cache(&name).await;

        self.republish_pages().await;

        Ok(res)
    }

    /// List all registered meta-objects with optional type filter

    pub async fn list_meta_objects(
        &self,
        object_type: Option<&str>,
    ) -> Result<Vec<MetaObjectSummary>, RuntimeError> {
        let pool = self.pool().await;

        MetaManager::list_meta_objects(&pool, object_type).await
    }

    /// Inspect details of a specific meta-object with high-speed DashMap read caching

    pub async fn get_meta_object(
        &self,
        name: &str,
    ) -> Result<Option<MetaObjectDetails>, RuntimeError> {
        let key = name.to_lowercase();

        if let Some(entry) = self.meta_cache.get(&key) {
            return Ok(Some(entry.clone()));
        }

        let pool = self.pool().await;

        let res = MetaManager::get_meta_object(&pool, name).await?;

        if let Some(ref details) = res {
            self.meta_cache.insert(key, details.clone());
        }

        Ok(res)
    }

    /// Assign or remove a feature tag on a meta-object
    pub async fn assign_meta_object_feature(
        &self,
        name: &str,
        feature: Option<&str>,
    ) -> Result<(), RuntimeError> {
        let pool = self.pool().await;
        MetaManager::assign_meta_object_feature(&pool, name, feature).await?;
        self.invalidate_meta_cache(name).await;
        Ok(())
    }

    /// Resolve a page definition with all matching pageextensions and source table metadata
    pub async fn resolve_page(&self, page_name: &str) -> Result<Option<bosc_ir::ResolvedPageIR>, RuntimeError> {
        let pool = self.pool().await;

        // 1. Fetch base page
        let page_row = sqlx::query(
            r#"SELECT definition FROM "_bos_meta_objects" 
               WHERE LOWER(object_name) = LOWER($1) AND object_type = 'page' 
               ORDER BY updated_at DESC LIMIT 1"#
        )
        .bind(page_name)
        .fetch_optional(&pool)
        .await?;

        let page_def = match page_row {
            Some(row) => {
                let def: serde_json::Value = row.try_get("definition").map_err(|e| RuntimeError::Internal(e.to_string()))?;
                serde_json::from_value::<bosc_ir::PageIR>(def)
                    .map_err(|e| RuntimeError::Internal(format!("Failed to parse PageIR for {}: {}", page_name, e)))?
            }
            None => return Ok(None),
        };

        // 2. Fetch all matching page extensions targeting this page
        let ext_rows = sqlx::query(
            r#"SELECT definition FROM "_bos_meta_objects" 
               WHERE object_type = 'pageextension' AND LOWER(definition->>'target_page') = LOWER($1)
               ORDER BY created_at ASC"#
        )
        .bind(page_name)
        .fetch_all(&pool)
        .await?;

        let mut extensions = Vec::new();
        for row in ext_rows {
            if let Ok(def) = row.try_get::<serde_json::Value, _>("definition") {
                if let Ok(ext_ir) = serde_json::from_value::<bosc_ir::PageExtensionIR>(def) {
                    extensions.push(ext_ir);
                }
            }
        }

        // 3. Merge base page with extensions using bosc-analyzer merger
        let merged_page = bosc_analyzer::merge_page_with_extensions(&page_def, &extensions);

        // 4. Resolve field metadata from source_table if available
        let mut resolved_fields = std::collections::BTreeMap::new();
        let mut state_machine = None;
        let mut initial_state = None;
        let mut transitions = Vec::new();

        if let Some(ref tbl_name) = merged_page.source_table {
            if let Ok(Some(tbl_details)) = self.get_meta_object(tbl_name).await {
                if let Ok(tbl_ir) = serde_json::from_value::<bosc_ir::TableIR>(tbl_details.definition) {
                    for col in &tbl_ir.columns {
                        let (rel_tbl, rel_col) = match col.foreign_key {
                            Some(ref fk) => (Some(fk.target_table.clone()), Some(fk.target_column.clone())),
                            None => (None, None),
                        };
                        resolved_fields.insert(
                            col.name.clone(),
                            bosc_ir::ResolvedFieldMetaIR {
                                name: col.name.clone(),
                                caption: Some(col.caption.clone()),
                                data_type: col.data_type.clone().unwrap_or_else(|| col.sql_type.clone()),
                                not_null: !col.is_nullable,
                                is_primary_key: tbl_ir.primary_key.contains(&col.name),
                                default_value: col.default_val.clone(),
                                relation_table: rel_tbl,
                                relation_field: rel_col,
                                is_flow_field: false,
                                flow_field_expr: None,
                                editable: true,
                                visible: true,
                            },
                        );
                    }
                    for ff in &tbl_ir.flow_fields {
                        resolved_fields.insert(
                            ff.name.clone(),
                            bosc_ir::ResolvedFieldMetaIR {
                                name: ff.name.clone(),
                                caption: Some(ff.name.clone()),
                                data_type: "Decimal(18,2)".to_string(),
                                not_null: false,
                                is_primary_key: false,
                                default_value: None,
                                relation_table: None,
                                relation_field: None,
                                is_flow_field: true,
                                flow_field_expr: Some(ff.sql_subquery.clone()),
                                editable: false,
                                visible: true,
                            },
                        );
                    }
                }
            }

            // Also check for state machine attached to this table
            let sm_row = sqlx::query(
                r#"SELECT definition FROM "_bos_meta_objects" 
                   WHERE object_type = 'statemachine' AND LOWER(definition->>'target_table') IN (LOWER($1), LOWER($2))
                   ORDER BY updated_at DESC LIMIT 1"#
            )
            .bind(tbl_name)
            .bind(to_snake_case(tbl_name))
            .fetch_optional(&pool)
            .await?;

            if let Some(row) = sm_row {
                if let Ok(def) = row.try_get::<serde_json::Value, _>("definition") {
                    if let Ok(sm_ir) = serde_json::from_value::<bosc_ir::StateMachineIR>(def) {
                        state_machine = Some(sm_ir.name);
                        initial_state = Some(sm_ir.initial_state);
                        transitions = sm_ir.transitions;
                    }
                }
            }
        }

        Ok(Some(bosc_ir::ResolvedPageIR {
            page: merged_page,
            resolved_fields,
            state_machine,
            initial_state,
            transitions,
        }))
    }

    /// Resolve a report definition with all matching reportextensions and catalog tables.
    pub async fn resolve_report(&self, report_name: &str) -> Result<Option<bosc_ir::CompiledReportIR>, RuntimeError> {
        let pool = self.pool().await;

        // 1. Fetch base report
        let report_row = sqlx::query(
            r#"SELECT definition FROM "_bos_meta_objects" 
               WHERE LOWER(object_name) = LOWER($1) AND object_type = 'report' 
               ORDER BY updated_at DESC LIMIT 1"#
        )
        .bind(report_name)
        .fetch_optional(&pool)
        .await?;

        let report_def = match report_row {
            Some(row) => {
                let def: serde_json::Value = row.try_get("definition").map_err(|e| RuntimeError::Internal(e.to_string()))?;
                serde_json::from_value::<bosc_ir::ReportIR>(def)
                    .map_err(|e| RuntimeError::Internal(format!("Failed to parse ReportIR for {}: {}", report_name, e)))?
            }
            None => return Ok(None),
        };

        // 2. Fetch all matching report extensions targeting this report
        let ext_rows = sqlx::query(
            r#"SELECT definition FROM "_bos_meta_objects" 
               WHERE object_type = 'reportextension' AND LOWER(definition->>'target_report') = LOWER($1)
               ORDER BY created_at ASC"#
        )
        .bind(report_name)
        .fetch_all(&pool)
        .await?;

        let mut extensions = Vec::new();
        for row in ext_rows {
            if let Ok(def) = row.try_get::<serde_json::Value, _>("definition") {
                if let Ok(ext_ir) = serde_json::from_value::<bosc_ir::ReportExtensionIR>(def) {
                    extensions.push(ext_ir);
                }
            }
        }

        // 3. Build ModelIR containing catalog tables (preferring in-memory meta_cache)
        let mut model = bosc_ir::ModelIR::default();
        for (_key, entry) in self.meta_cache.iter() {
            if entry.object_type.eq_ignore_ascii_case("table") {
                if let Ok(tbl_ir) = serde_json::from_value::<bosc_ir::TableIR>(entry.definition.clone()) {
                    model.tables.push(tbl_ir);
                }
            }
        }
        if model.tables.is_empty() {
            let tbl_rows = sqlx::query(
                r#"SELECT definition FROM "_bos_meta_objects" WHERE object_type = 'table'"#
            )
            .fetch_all(&pool)
            .await?;

            for row in tbl_rows {
                if let Ok(def) = row.try_get::<serde_json::Value, _>("definition") {
                    if let Ok(tbl_ir) = serde_json::from_value::<bosc_ir::TableIR>(def) {
                        model.tables.push(tbl_ir);
                    }
                }
            }
        }

        // 4. Resolve and auto-synthesize layout & request page
        let catalog = bosc_analyzer::page_resolver::ModelCatalog::new(vec![&model]);
        let resolver = bosc_analyzer::report_resolver::ReportResolver::new(&catalog, "bos.app");
        let outcome = resolver.resolve_and_compile(&report_def, &extensions);

        Ok(Some(outcome.compiled_report))
    }

    // ----------------------------------------------------
    // COMPILED PAGES (Svelte 5 page artifacts)
    // ----------------------------------------------------

    /// The running page service, once [`Self::start_page_service`] has been called.
    pub fn page_service(&self) -> Option<Arc<page_artifacts::PageService>> {
        self.pages.load_full()
    }

    /// Starts the Svelte page compiler, resolves every page of the catalog once (no recompilation of
    /// unchanged pages: artifacts are content-addressed), warms missing artifacts in the background and
    /// subscribes to page changes published by other nodes.
    pub async fn start_page_service(
        &self,
        cfg: page_artifacts::PageServiceConfig,
    ) -> Result<Arc<page_artifacts::PageService>, RuntimeError> {
        let service = page_artifacts::PageService::start(cfg).await;
        self.pages.store(Some(service.clone()));

        let pool = self.pool().await;
        let url = self.active_url().await;
        let report = service
            .refresh(&pool, &url)
            .await
            .map_err(|e| RuntimeError::Internal(format!("page catalog load failed: {e}")))?;
        tracing::info!(target: "bos::pages", pages = report.pages, db = %report.db_key, "page catalog resolved");

        let warm = service.clone();
        tokio::spawn(async move {
            let failures = warm.warm().await;
            let removed = warm.cleanup();
            tracing::info!(target: "bos::pages", compiled = warm.compile_count(), failures = failures.len(), removed, "page artifacts warmed");
        });

        Ok(service)
    }

    /// Re-resolves pages after a catalog change and tells the other nodes.
    pub async fn republish_pages(&self) -> Option<page_artifacts::RefreshReport> {
        let report = self.refresh_pages().await?;
        if !report.changed.is_empty() || !report.removed.is_empty() {
            if let Some(service) = self.page_service() {
                let pool = self.pool().await;
                let payload = format!("{}|{}", report.db_key, service.instance());
                if let Err(e) = sqlx::query("SELECT pg_notify('bos_pages_channel', $1)").bind(payload).execute(&pool).await {
                    tracing::warn!(target: "bos::pages", "could not notify other nodes about page changes: {e}");
                }
            }
        }
        Some(report)
    }

    pub(crate) async fn refresh_pages(&self) -> Option<page_artifacts::RefreshReport> {
        let service = self.page_service()?;
        let pool = self.pool().await;
        let url = self.active_url().await;
        match service.refresh(&pool, &url).await {
            Ok(report) => {
                if !report.changed.is_empty() {
                    tracing::info!(target: "bos::pages", changed = ?report.changed, "pages changed");
                    let warm = service.clone();
                    tokio::spawn(async move {
                        warm.warm().await;
                    });
                }
                Some(report)
            }
            Err(e) => {
                tracing::error!(target: "bos::pages", "page refresh failed: {e}");
                None
            }
        }
    }

    /// Single consolidated LISTEN loop for metadata, page, notification, and session-revoke channels.
    /// Uses the owner pool when present so a transaction-mode pooler does not drop LISTEN.
    pub(crate) async fn listen_for_runtime_events(&self) {
        loop {
            let explicit_listen_url = self.db_state.load().listen_url.clone();
            let listener_res = match explicit_listen_url.as_deref() {
                Some(url) => sqlx::postgres::PgListener::connect(url).await,
                None => {
                    let pool = self.get_owner_pool().await;
                    sqlx::postgres::PgListener::connect_with(&pool).await
                }
            };
            match listener_res {
                Ok(mut listener) => {
                    let mut subscribed = true;
                    for channel in [
                        "bos_meta_channel",
                        "bos_pages_channel",
                        "bos_notifications",
                        "bos_session_channel",
                    ] {
                        if let Err(e) = listener.listen(channel).await {
                            tracing::warn!(target: "bos::pages", "LISTEN {channel} failed: {e}");
                            subscribed = false;
                            break;
                        }
                    }
                    if !subscribed {
                        drop(listener);
                        tokio::time::sleep(std::time::Duration::from_secs(2)).await;
                        continue;
                    }

                    // Reconcile any notifications missed while disconnected.
                    self.meta_cache.invalidate_all();
                    self.permission_sets_cache.store(None);
                    self.storage_strategy_cache.store(None);
                    self.invalidate_security_and_lookup_caches().await;
                    crate::execution_engine::invalidate_execution_caches().await;

                    loop {
                        match listener.recv().await {
                            Ok(n) => {
                                if n.channel() == "bos_session_channel" {
                                    let token = n.payload();
                                    if !token.is_empty() {
                                        self.invalidate_session_cache(token);
                                    }
                                    continue;
                                }
                                if n.channel() == "bos_notifications" {
                                    if let Ok(notif) = serde_json::from_str::<crate::Notification>(n.payload()) {
                                        self.notification_hub.broadcast_local(notif).await;
                                    }
                                    continue;
                                }
                                let payload = n.payload();
                                if n.channel() == "bos_meta_channel" {
                                    if payload == "*" || payload.is_empty() {
                                        self.meta_cache.invalidate_all();
                                    } else {
                                        self.meta_cache.invalidate(&payload.to_lowercase());
                                    }
                                    self.permission_sets_cache.store(None);
                                    self.storage_strategy_cache.store(None);
                                    self.invalidate_security_and_lookup_caches().await;
                                    crate::execution_engine::invalidate_execution_caches().await;
                                    if self.page_service().is_some() {
                                        tracing::info!(target: "bos::pages", "Dynamic package/page update detected. Hot-reloading page catalog...");
                                        self.refresh_pages().await;
                                    }
                                    continue;
                                }
                                let Some(service) = self.page_service() else { continue };
                                if payload.contains("external") || payload.starts_with('*') {
                                    tracing::info!(target: "bos::pages", "Dynamic package/page update detected. Hot-reloading page catalog...");
                                    self.meta_cache.invalidate_all();
                                    self.refresh_pages().await;
                                    continue;
                                }
                                let Some((db, instance)) = payload.split_once('|') else { continue };
                                let own = instance == service.instance().to_string();
                                if !own && (service.db_key().as_deref() == Some(db) || db == "*") {
                                    self.refresh_pages().await;
                                }
                            }
                            Err(e) => {
                                tracing::warn!(target: "bos::pages", "runtime event listener disconnected: {e}");
                                break;
                            }
                        }
                    }
                }
                Err(e) => tracing::warn!(target: "bos::pages", "runtime event listener: {e}"),
            }
            tokio::time::sleep(std::time::Duration::from_secs(2)).await;
        }
    }

    /// Runs a server-side page trigger, action script or control trigger in one transaction.
    pub async fn run_page_trigger(
        &self,
        page: &str,
        reference: &str,
        record: serde_json::Value,
        variables: serde_json::Value,
        ui_answers: std::collections::HashMap<String, bool>,
        ctx: &SessionContext,
    ) -> Result<PageTriggerResult, RuntimeError> {
        let service = self
            .page_service()
            .ok_or_else(|| RuntimeError::Internal("page service is not running".to_string()))?;
        let entry = service
            .page(page)
            .ok_or_else(|| RuntimeError::NotFound("Page".to_string(), page.to_string()))?;
        let script = page_artifacts::find_page_script(&entry, reference)
            .map_err(|_| RuntimeError::NotFound(format!("page '{page}'"), reference.to_string()))?;
        let is_public_page = crate::capability::is_public_page_name(page);
        let table_name = script.table.trim();
        let public_without_table = is_public_page
            && (table_name.is_empty() || table_name.eq_ignore_ascii_case(page));
        if !public_without_table && !is_public_page {
            let target = if table_name.is_empty() { page } else { table_name };
            match self.check_permission(ctx, target, "Execute").await? {
                true => {}
                false => {
                    return Err(RuntimeError::SecurityError(format!(
                        "Missing Execute permission on {target}"
                    )));
                }
            }
        }
        let wrapped = page_artifacts::wrap_page_script(&entry.name, reference, &variables, &script.script);

        let mut scope = self.begin_scope(ctx).await?;
        scope.ui_answers = ui_answers.clone();
        let data = if record.is_object() { record } else { serde_json::json!({}) };
        let outcome = QuickJsEngine::run_script(
            &scope,
            ScriptCall {
                table_name: script.table.clone(),
                trigger_name: reference.to_string(),
                script: wrapped,
                bytecode: None,
                data,
                x_rec: None,
                limits: quickjs_engine::ExecutionLimits::with_fuel(None),
                ui_answers,
            },
        )
        .await;
        let run = scope.db.finish(outcome).await?;

        let mut record = run.data;
        let take = |rec: &mut serde_json::Value, key: &str| rec.as_object_mut().and_then(|o| o.remove(key));
        let messages = take(&mut record, "_system_messages").unwrap_or_else(|| serde_json::json!([]));
        let directives = take(&mut record, "_ui_directives").unwrap_or_else(|| serde_json::json!([]));
        let variables = take(&mut record, "_page_variables").unwrap_or(variables);
        Ok(PageTriggerResult {
            record,
            variables,
            messages,
            directives,
            return_value: run.return_value,
            logs: run.logs,
            fuel_used: run.fuel_used,
            notifications: run.notifications,
        })
    }

    /// List installed packages from catalog (_bos_meta_packages)

    pub async fn list_packages(&self) -> Result<Vec<meta_manager::PackageSummary>, RuntimeError> {
        let pool = self.pool().await;

        MetaManager::list_packages(&pool).await
    }

    /// Register or update a package in the catalog (_bos_meta_packages)
    pub async fn register_package(
        &self,
        req: meta_manager::RegisterPackageRequest,
    ) -> Result<meta_manager::PackageSummary, RuntimeError> {
        let pool = self.pool().await;

        MetaManager::register_package(&pool, req).await
    }

    /// Install a .bospkg package bundle. Pass `dry_run` to preview SchemaSync + onUpgrade intent.
    pub async fn install_package(
        &self,
        bundle: bosc_ir::PackageBundleIR,
        allow_destructive: bool,
    ) -> Result<package_manager::PackageInstallResult, RuntimeError> {
        self.install_package_ex(bundle, allow_destructive, false)
            .await
    }

    /// Install or preview a `.bospkg` (Milestone 7c publish-updates).
    pub async fn install_package_ex(
        &self,
        bundle: bosc_ir::PackageBundleIR,
        allow_destructive: bool,
        dry_run: bool,
    ) -> Result<package_manager::PackageInstallResult, RuntimeError> {
        let pool = self.get_owner_pool().await;

        let strat_str = self.get_storage_strategy().await;
        let strat = Some(strat_str);

        let package_id = bundle.manifest.package_id.clone();
        let to_version = bundle.manifest.version.clone();
        let checksum = bundle.checksum.clone();
        let signer = bundle.public_key.clone();
        let prior_version: Option<String> = sqlx::query_scalar(
            r#"SELECT "version" FROM "_bos_meta_packages" WHERE package_id = $1"#,
        )
        .bind(&package_id)
        .fetch_optional(&pool)
        .await
        .unwrap_or(None);
        let upgrade_target = find_on_upgrade_codeunit(&bundle);

        self.meta_cache.invalidate_all();

        if !dry_run {
            if let Err(e) = sqlx::query("SELECT pg_notify('bos_meta_channel', '*');")
                .execute(&pool)
                .await
            {
                tracing::warn!("Failed to notify bos_meta_channel: {}", e);
            }
            if let Err(e) = sqlx::query("SELECT pg_notify('bos_pages_channel', '*|external');")
                .execute(&pool)
                .await
            {
                tracing::warn!("Failed to notify bos_pages_channel: {}", e);
            }
        }

        let result = package_manager::PackageManager::install_package(
            &pool,
            bundle,
            strat.as_deref(),
            allow_destructive,
            dry_run,
        )
        .await;

        if dry_run {
            return result;
        }

        if let Ok(ref res) = result {
            self.invalidate_security_and_lookup_caches().await;
            crate::execution_engine::invalidate_execution_caches().await;
            self.republish_pages().await;

            // Milestone 7b/7c: run onUpgrade once when version changes (never on first install).
            if let (Some(from), Some(cu_name)) = (prior_version.as_ref(), upgrade_target.as_ref()) {
                if from != &to_version {
                    let ctx = crate::SessionContext {
                        tenant_id: uuid::Uuid::nil(),
                        company_id: uuid::Uuid::nil(),
                        user_id: uuid::Uuid::nil(),
                        roles: vec!["SYSTEM".to_string()],
                    };
                    let params = serde_json::json!({
                        "fromVersion": from,
                        "toVersion": to_version,
                    });
                    tracing::info!(
                        package_id = %package_id,
                        from = %from,
                        to = %to_version,
                        codeunit = %cu_name,
                        "Invoking onUpgrade after package install"
                    );
                    let upgrade_outcome = self
                        .execute_procedure(cu_name, "onUpgrade", params, &ctx)
                        .await;
                    let upgrade_ok = match &upgrade_outcome {
                        Ok(r) => r.success,
                        Err(_) => false,
                    };
                    if !upgrade_ok {
                        let _ = sqlx::query(
                            r#"UPDATE "_bos_meta_packages" SET "status" = 'upgrade_failed' WHERE package_id = $1"#,
                        )
                        .bind(&package_id)
                        .execute(&pool)
                        .await;
                        let detail = match upgrade_outcome {
                            Ok(_) => format!(
                                "PKG_UPGRADE: package '{package_id}' onUpgrade returned failure ({from} → {to_version}) on '{cu_name}'"
                            ),
                            Err(e) => format!(
                                "PKG_UPGRADE: package '{package_id}' installed but onUpgrade failed ({from} → {to_version}) on '{cu_name}': {e}"
                            ),
                        };
                        let _ = self
                            .record_publish_audit(
                                &package_id,
                                prior_version.as_deref(),
                                &to_version,
                                &checksum,
                                signer.as_deref(),
                                res.publish_id.as_deref(),
                                "failure",
                                Some(&detail),
                            )
                            .await;
                        return Err(RuntimeError::Internal(detail));
                    }
                }
            }

            let _ = self
                .record_publish_audit(
                    &package_id,
                    prior_version.as_deref(),
                    &to_version,
                    &checksum,
                    signer.as_deref(),
                    res.publish_id.as_deref(),
                    "success",
                    None,
                )
                .await;
        }

        result
    }

    async fn record_publish_audit(
        &self,
        package_id: &str,
        from_version: Option<&str>,
        to_version: &str,
        checksum: &str,
        signer: Option<&str>,
        publish_id: Option<&str>,
        outcome: &str,
        reason: Option<&str>,
    ) {
        let input = crate::AuditEventInput {
            tenant_id: None,
            company_id: None,
            r#type: "package.publish".to_string(),
            outcome: outcome.to_string(),
            reason: reason.map(|s| s.to_string()),
            actor: serde_json::json!({ "kind": "system", "roles": ["SYSTEM"] }),
            target: serde_json::json!({
                "package_id": package_id,
                "from_version": from_version,
                "to_version": to_version,
            }),
            details: serde_json::json!({
                "sha256": checksum,
                "signer": signer,
                "publish_id": publish_id,
            }),
            request: serde_json::json!({ "publish_id": publish_id }),
            profile: Some("publish".to_string()),
        };
        if let Err(e) = self
            .audit_manager
            .append_event(&self.get_owner_pool().await, input)
            .await
        {
            tracing::warn!(error = %e, "Failed to append package.publish audit event");
        }
    }

    /// Bring the database in line with a package's declared tables (see [`schema_sync`]).

    pub async fn sync_schema(
        &self,

        request: &SchemaSyncRequest,

        options: &SchemaSyncOptions,
    ) -> Result<SchemaSyncReport, RuntimeError> {
        let pool = self.pool().await;

        let report = SchemaSync::sync(&pool, request, options).await?;

        if report.applied {
            let strat = bosc_ir::StorageStrategyIR::from_str_loose(&self.get_storage_strategy().await);
            let generator = bosc_codegen_db::PostgresGenerator::with_strategy(strat);
            self.prepared_statements
                .register_tables(&generator, &request.tables);
            self.meta_cache.invalidate_all();
            self.invalidate_security_and_lookup_caches().await;
            crate::execution_engine::invalidate_execution_caches().await;
            self.republish_pages().await;
        }

        Ok(report)
    }

    /// Export an installed package into a .bospkg bundle

    pub async fn export_package(
        &self,
        package_id: &str,
    ) -> Result<bosc_ir::PackageBundleIR, RuntimeError> {
        let pool = self.pool().await;

        package_manager::PackageManager::export_package(&pool, package_id).await
    }
}

/// Prefer `*Upgrade` codeunit with `onUpgrade`; else any codeunit that defines the procedure.
fn find_on_upgrade_codeunit(bundle: &bosc_ir::PackageBundleIR) -> Option<String> {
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
