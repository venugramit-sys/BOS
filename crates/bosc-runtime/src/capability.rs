//! Role-based Capability Access Control system for the BOS HTTP API (A01 / SEC-01).
//!
//! Provides a closed set of capabilities, role-to-capability mappings,
//! and the `mount(Capability, MethodRouter)` helper ensuring that no route
//! can be mounted without an explicit, verifiable authorization contract.

use axum::{
    Json,
    body::Body,
    http::{Request, StatusCode},
    middleware::Next,
    response::{IntoResponse, Response},
    routing::MethodRouter,
};
use serde::{Deserialize, Serialize};

/// Closed set of capabilities governing all BOS HTTP operations.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Capability {
    /// Publicly accessible endpoints (health, login, passkey challenges, login page assets).
    Public,
    /// Any authenticated user session (notifications, session heartbeats).
    Session,
    /// Authenticated session may hit entity CRUD/query routes. Object ACL is enforced separately
    /// via `BosEngine::check_permission` inside handlers (fail-closed for non-privileged roles).
    ExecuteEntity,
    /// Direct `POST /api/codeunits/{name}/run` of an arbitrary codeunit procedure.
    RunCodeunit,
    /// Direct invocation of loaded WASM modules.
    InvokeWasm,
    /// Studio WYSIWYG designers, page/report AST parsing, edits, and compiler previews.
    DesignPage,
    /// Package installation, metadata changes, DDL synchronization, and codeunit registration.
    InstallPackage,
    /// Core company/tenant settings and administrative overrides inside the node/tenant.
    ManageDatabase,
    /// Cross-tenant & physical PostgreSQL database governance (PLATFORM_SUPER only).
    PlatformAdmin,
    /// Enqueueing and running background jobs (job queue, scheduled reports).
    EnqueueJob,
    /// Publishing business events onto the event bus.
    PublishEvent,
    /// Listing, registering, and deleting outbound webhooks.
    ManageWebhooks,
    /// Reading and draining the event and email outboxes.
    ProcessOutbox,
    /// Registering and dispatching loopback sidecar microservices.
    RegisterSidecar,
}

impl Capability {
    pub fn as_str(&self) -> &'static str {
        match self {
            Capability::Public => "Public",
            Capability::Session => "Session",
            Capability::ExecuteEntity => "ExecuteEntity",
            Capability::RunCodeunit => "RunCodeunit",
            Capability::InvokeWasm => "InvokeWasm",
            Capability::DesignPage => "DesignPage",
            Capability::InstallPackage => "InstallPackage",
            Capability::ManageDatabase => "ManageDatabase",
            Capability::PlatformAdmin => "PlatformAdmin",
            Capability::EnqueueJob => "EnqueueJob",
            Capability::PublishEvent => "PublishEvent",
            Capability::ManageWebhooks => "ManageWebhooks",
            Capability::ProcessOutbox => "ProcessOutbox",
            Capability::RegisterSidecar => "RegisterSidecar",
        }
    }
}

/// Check if caller holds root Platform Owner privileges (`PLATFORM_SUPER`).
pub fn is_platform_admin_roles(roles: &[String]) -> bool {
    roles
        .iter()
        .any(|r| r.trim().eq_ignore_ascii_case("platform_super"))
}

/// Check if any of the provided roles qualifies as a superuser.
pub fn is_superuser_roles(roles: &[String]) -> bool {
    roles.iter().any(|r| {
        matches!(
            r.trim().to_ascii_lowercase().as_str(),
            "platform_super" | "super" | "superadmin" | "super_admin"
        )
    })
}

/// Roles with tenant-wide or platform-wide rights, by any of the names the runtime honours.
fn is_administrative_role(role: &str) -> bool {
    let role = [role.to_string()];
    is_platform_admin_roles(&role)
        || is_superuser_roles(&role)
        || crate::sql_helpers::is_privileged_role(&role)
        || role[0].trim().eq_ignore_ascii_case("system administrator")
}

/// Role to use for an `x-bos-preview-role` request, or `None` when it must be refused.
///
/// Preview may only lower rights: an administrator can preview any non-administrative role,
/// and a designer can preview only a role they already hold.
pub fn resolve_preview_role(caller: &[String], requested: &str) -> Option<String> {
    let requested = requested.trim();
    let well_formed = requested.chars().next().is_some_and(|c| c.is_ascii_alphabetic())
        && requested.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == ' ');
    if !well_formed || is_administrative_role(requested) || !has_capability(caller, Capability::DesignPage) {
        return None;
    }
    let administrator = caller.iter().any(|r| is_administrative_role(r));
    let held = caller.iter().any(|r| r.trim().eq_ignore_ascii_case(requested));
    (administrator || held).then(|| requested.to_string())
}

/// Determine whether a session with the given roles possesses the requested capability.
pub fn has_capability(roles: &[String], cap: Capability) -> bool {
    if cap == Capability::Public {
        return true;
    }

    // Unauthenticated callers hold no capabilities beyond Public.
    if roles.is_empty() {
        return false;
    }

    if is_platform_admin_roles(roles) {
        return true;
    }

    // Tenant Super Administrator possesses all tenant capabilities, except PlatformAdmin.
    if is_superuser_roles(roles) {
        return cap != Capability::PlatformAdmin;
    }

    let has_role = |target: &str| {
        roles.iter().any(|r| r.trim().eq_ignore_ascii_case(target))
    };

    // System Administrator has tenant admin capabilities except PlatformAdmin.
    if has_role("admin") || has_role("system administrator") {
        return cap != Capability::PlatformAdmin;
    }

    match cap {
        Capability::Public | Capability::Session => true,
        Capability::ExecuteEntity => true,
        Capability::PublishEvent | Capability::ManageWebhooks | Capability::ProcessOutbox => {
            has_role("integration")
        }
        Capability::RunCodeunit | Capability::InvokeWasm | Capability::EnqueueJob => false,
        Capability::DesignPage => {
            has_role("developer")
                || has_role("dev_studio")
                || has_role("pagedesigner")
                || has_role("reportdesigner")
        }
        Capability::InstallPackage => {
            has_role("developer") || has_role("dev_studio")
        }
        Capability::ManageDatabase => false,
        Capability::PlatformAdmin => false,
        Capability::RegisterSidecar => false,
    }
}

/// Axum middleware enforcing capability authorization.
pub async fn enforce_capability(
    cap: Capability,
    req: Request<Body>,
    next: Next,
) -> Response {
    if cap == Capability::Public || is_public_path(req.uri().path()) {
        return next.run(req).await;
    }

    // Only the verified session extension inserted by `auth_guard::require_session` counts;
    // identity headers are client-controllable and never grant capabilities.
    let roles: &[String] = req
        .extensions()
        .get::<crate::SessionContext>()
        .map(|ctx| ctx.roles.as_slice())
        .unwrap_or(&[]);

    if roles.is_empty() {
        return (
            StatusCode::UNAUTHORIZED,
            Json(serde_json::json!({
                "error": "Authentication required.",
                "message": "Authentication required.",
                "code": "UNAUTHENTICATED",
                "required_capability": cap.as_str()
            })),
        )
            .into_response();
    }

    if !has_capability(roles, cap) {
        return (
            StatusCode::FORBIDDEN,
            Json(serde_json::json!({
                "error": format!("Access denied: missing required capability '{}'", cap.as_str()),
                "message": format!("Access denied: missing required capability '{}'", cap.as_str()),
                "code": "FORBIDDEN",
                "required_capability": cap.as_str()
            })),
        )
            .into_response();
    }

    next.run(req).await
}

/// Router helper layering session verification and capability grant enforcement onto a MethodRouter.
pub fn mount(cap: Capability, rec: MethodRouter) -> MethodRouter {
    rec.layer(axum::middleware::from_fn(move |req, next| {
        enforce_capability(cap, req, next)
    }))
}

/// Canonical table of all API routes and their required capability.
pub static ROUTE_CAPABILITIES: &[(&str, Capability)] = &[
    // Core Server routes
    ("/api/health", Capability::Public),
    ("/api/health/live", Capability::Public),
    ("/api/health/ready", Capability::Public),
    ("/api/metrics", Capability::Session),
    ("/api/node/info", Capability::Public),
    ("/api/notifications/stream", Capability::Session),
    ("/api/notifications/stream-ticket", Capability::Session),
    ("/api/notifications", Capability::Session),
    ("/api/notifications/test", Capability::Session),
    ("/api/auth/status", Capability::Public),
    ("/api/auth/session", Capability::Public),
    ("/api/auth/heartbeat", Capability::Session),
    ("/api/auth/login", Capability::Public),
    ("/api/auth/mfa/verify", Capability::Public),
    ("/api/auth/mfa/resend", Capability::Public),
    ("/api/auth/logout", Capability::Public),
    ("/api/auth/passkey/challenge", Capability::Public),
    ("/api/auth/passkey/login", Capability::Public),
    ("/api/auth/passkey/register", Capability::Session),
    ("/api/auth/passkeys", Capability::Session),
    ("/api/auth/passkeys/{id}", Capability::Session),
    ("/api/auth/discover", Capability::Public),
    ("/api/auth/oidc/{provider_id}/authorize", Capability::Public),
    ("/api/auth/oidc/{provider_id}/callback", Capability::Public),
    ("/api/dev/mailbox", Capability::Public),
    ("/api/auth/claim/verify", Capability::Public),
    ("/api/auth/claim/consume", Capability::Public),
    ("/api/auth/forgot-password", Capability::Public),
    ("/api/auth/change-password", Capability::Session),
    ("/api/auth/config", Capability::Public),
    ("/api/setup/status", Capability::Public),
    ("/api/setup/provision", Capability::Public),
    ("/api/detect-db", Capability::Public),
    ("/api/databases", Capability::PlatformAdmin),
    ("/api/databases/current", Capability::PlatformAdmin),
    ("/api/databases/current/manage", Capability::PlatformAdmin),
    ("/api/database/current", Capability::PlatformAdmin),
    ("/api/database/current/manage", Capability::PlatformAdmin),
    ("/api/databases/{name}", Capability::PlatformAdmin),
    ("/api/databases/{name}/manage", Capability::PlatformAdmin),
    ("/api/databases/{name}/packages/install", Capability::PlatformAdmin),
    ("/api/databases/test-connection", Capability::PlatformAdmin),
    ("/api/databases/switch", Capability::PlatformAdmin),
    ("/api/databases/{name}/tenants", Capability::PlatformAdmin),
    ("/api/databases/{name}/companies", Capability::PlatformAdmin),
    ("/api/meta/provision", Capability::InstallPackage),
    ("/api/meta/system-status", Capability::Session),
    ("/api/meta/packages", Capability::InstallPackage),
    ("/api/meta/kinds", Capability::DesignPage),
    ("/api/meta/dsl-schema", Capability::Session),
    ("/api/v1/meta/dsl-schema", Capability::Session),
    ("/api/meta/objects", Capability::DesignPage),
    ("/api/meta/objects/{name}", Capability::DesignPage),
    ("/api/meta/objects/{name}/feature", Capability::DesignPage),
    ("/api/pages/{name}", Capability::ExecuteEntity),
    ("/api/v1/pages/{name}", Capability::ExecuteEntity),
    ("/api/meta/ambient.d.ts", Capability::Session),
    ("/api/v1/meta/ambient.d.ts", Capability::Session),
    ("/api/meta/table-extensions", Capability::DesignPage),
    ("/api/meta/tables/{table}/script", Capability::InstallPackage),
    ("/api/script/compile", Capability::Session),
    ("/api/script/apply", Capability::InstallPackage),
    ("/api/packages/install", Capability::InstallPackage),
    ("/api/packages/{id}/export", Capability::InstallPackage),
    ("/api/packages/{id}/uninstall", Capability::InstallPackage),
    ("/api/codeunits", Capability::InstallPackage),
    ("/api/codeunits/{name}/run", Capability::RunCodeunit),
    ("/api/navmenu/execute", Capability::ExecuteEntity),
    ("/api/navmenu/eval-badge", Capability::Session),
    ("/api/tests/run", Capability::ManageDatabase),
    ("/api/system/storage-strategies", Capability::ManageDatabase),
    ("/api/tenants", Capability::PlatformAdmin),
    ("/api/companies", Capability::Session),
    ("/api/companies/clone", Capability::ManageDatabase),
    ("/api/companies/{code}/archive", Capability::ManageDatabase),
    ("/api/companies/{code}", Capability::ManageDatabase),
    ("/api/meta/schema-drift", Capability::InstallPackage),
    ("/api/views/{name}", Capability::ExecuteEntity),
    ("/api/views/{name}/refresh", Capability::ExecuteEntity),
    ("/api/queries/{name}/run", Capability::ExecuteEntity),
    ("/api/permissions/check", Capability::Session),
    ("/api/query", Capability::ExecuteEntity),
    ("/api/v1/query/pipelined", Capability::PlatformAdmin),
    ("/api/entities/{table}/schema", Capability::ExecuteEntity),
    ("/api/entities/batch", Capability::ExecuteEntity),
    ("/api/v1/entities/batch", Capability::ExecuteEntity),
    ("/api/entities/{table}/batch", Capability::ExecuteEntity),
    ("/api/entities/{table}", Capability::ExecuteEntity),
    ("/api/entities/{table}/{id}", Capability::ExecuteEntity),
    ("/api/entities/{table}/{id}/lock", Capability::ExecuteEntity),
    ("/api/entities/{table}/lock", Capability::ExecuteEntity),
    ("/api/entities/{table}/{id}/transition", Capability::ExecuteEntity),
    ("/api/entities/{table}/{id}/state-history", Capability::ExecuteEntity),
    ("/api/entities/{table}/{id}/privileged-override", Capability::ManageDatabase),
    ("/api/jobs/enqueue", Capability::EnqueueJob),
    ("/api/jobs/process-next", Capability::EnqueueJob),
    ("/api/events/subscribers", Capability::InstallPackage),
    ("/api/events/publish", Capability::PublishEvent),
    ("/api/events/outbox", Capability::ProcessOutbox),
    ("/api/events/outbox/process", Capability::ProcessOutbox),
    ("/api/email/test", Capability::ManageDatabase),
    ("/api/email/outbox/process", Capability::ProcessOutbox),
    ("/api/webhooks", Capability::ManageWebhooks),
    ("/api/webhooks/{id}", Capability::ManageWebhooks),
    ("/api/wasm/modules", Capability::InstallPackage),
    ("/api/wasm/{module}/{func}/invoke", Capability::InvokeWasm),
    ("/api/wasm/{name}/execute", Capability::InvokeWasm),
    ("/api/v1/rules/{key}", Capability::InstallPackage),
    ("/api/v1/rules/{key}/evaluate", Capability::ExecuteEntity),
    ("/api/v1/rules/evaluate", Capability::ExecuteEntity),
    ("/api/sidecars", Capability::RegisterSidecar),
    ("/api/sidecars/{name}/call", Capability::RegisterSidecar),
    ("/api/sidecars/{name}/health", Capability::RegisterSidecar),

    // Page Routes
    ("/api/v1/pages/manifest", Capability::Public),
    ("/api/v1/pages/manifest/stream", Capability::Public),
    ("/api/v1/pages/preview", Capability::DesignPage),
    ("/api/v1/pages/{name}/artifact.svelte", Capability::ExecuteEntity),
    ("/api/v1/pages/{name}/compiled", Capability::ExecuteEntity),
    ("/api/v1/pages/{name}/parts", Capability::ExecuteEntity),
    ("/api/v1/pages/{name}/bundle", Capability::ExecuteEntity),
    ("/api/v1/pages/{name}/triggers/{trigger}", Capability::ExecuteEntity),

    // Page Designer Routes
    ("/api/v1/pages/parse", Capability::DesignPage),
    ("/api/v1/pages/edit", Capability::DesignPage),
    ("/api/v1/pages/property-schema", Capability::DesignPage),
    ("/api/v1/pages/{name}/customization", Capability::DesignPage),
    ("/api/v1/pages/{name}/customization/preview", Capability::DesignPage),
    ("/api/v1/pages/{name}/deltas", Capability::Public),

    // Object designer routes
    ("/api/v1/objects/parse", Capability::DesignPage),
    ("/api/v1/objects/edit", Capability::DesignPage),
    ("/api/v1/objects/lsp", Capability::DesignPage),
    ("/api/v1/objects/jobs", Capability::DesignPage),

    // Report Routes
    ("/api/v1/reports/{name}/definition", Capability::ExecuteEntity),
    ("/api/v1/reports/{name}/estimate", Capability::ExecuteEntity),
    ("/api/v1/reports/{name}/execute", Capability::ExecuteEntity),
    ("/api/v1/reports/{name}/schedule", Capability::EnqueueJob),
    ("/api/v1/reports/{name}/starter-template", Capability::DesignPage),
    ("/api/v1/reports/{name}/layouts/upload", Capability::DesignPage),
    ("/api/v1/reports/jobs/{id}", Capability::ExecuteEntity),
    ("/api/v1/reports/jobs/{id}/download", Capability::ExecuteEntity),

    // Report Designer Routes
    ("/api/v1/reports/parse", Capability::DesignPage),
    ("/api/v1/reports/edit", Capability::DesignPage),
    ("/api/v1/reports/property-schema", Capability::DesignPage),
];

/// Helper to check if a page name belongs to a public/anonymous page (e.g. login, password recovery, registration).
pub fn is_public_page_name(name: &str) -> bool {
    let lower = name.trim().to_ascii_lowercase();
    matches!(
        lower.as_str(),
        "loginpage"
            | "login"
            | "signin"
            | "registerpage"
            | "register"
            | "signuppage"
            | "signup"
            | "publicportal"
    )
}

/// Helper to check if an object (page, codeunit, or table) is an entry-point object
/// that does not require an assigned permission set when no user is logged in yet.
pub fn is_entry_point_object(name: &str, action: &str) -> bool {
    let lower = name.trim().to_ascii_lowercase();
    let action_lower = action.trim().to_ascii_lowercase();

    // 1. Public entry-point pages have Execute / Read permission by default
    if is_public_page_name(&lower) && matches!(action_lower.as_str(), "execute" | "read") {
        return true;
    }

    // 2. Core authentication and setup codeunits have Execute permission by default
    if action_lower == "execute" {
        if matches!(
            lower.as_str(),
            "authmanager"
                | "authsetuplogic"
                | "coresetuplogic"
                | "externalauthproviderlogic"
        ) {
            return true;
        }
    }

    // 3. Public authentication configuration and provider tables have Read / Execute by default
    if matches!(action_lower.as_str(), "read" | "execute") {
        if matches!(
            lower.as_str(),
            "auth_configuration"
                | "authconfiguration"
                | "external_auth_provider"
                | "externalauthprovider"
                | "_bos_passkeys"
                | "_bos_passkey_challenges"
                | "_bos_tenants"
                | "_bos_companies"
        ) {
            return true;
        }
    }

    false
}

/// Helper to check if a route path is registered as public.
pub fn is_public_path(path: &str) -> bool {
    // Check if this is a trigger or asset on a public page
    if let Some(rest) = path.strip_prefix("/api/v1/pages/").or_else(|| path.strip_prefix("/api/pages/")) {
        let page_name = rest.split('/').next().unwrap_or("");
        if is_public_page_name(page_name) {
            return true;
        }
    }

    ROUTE_CAPABILITIES
        .iter()
        .any(|(p, cap)| *cap == Capability::Public && (path == *p || route_matches(p, path)))
}

fn route_matches(pattern: &str, path: &str) -> bool {
    let p_segments: Vec<&str> = pattern.trim_matches('/').split('/').collect();
    let path_segments: Vec<&str> = path.trim_matches('/').split('/').collect();

    if p_segments.len() != path_segments.len() {
        return false;
    }

    for (p, s) in p_segments.iter().zip(path_segments.iter()) {
        if p.starts_with('{') && p.ends_with('}') {
            continue;
        }
        if p != s {
            return false;
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capabilities_cover_all_routes() {
        // Compare the table with the routes the source actually mounts.
        let sources = [
            include_str!("server/mod.rs"),
            include_str!("page_routes.rs"),
            include_str!("page_designer.rs"),
            include_str!("object_designer.rs"),
            include_str!("report_routes.rs"),
            include_str!("report_designer.rs"),
        ];
        let route = regex::Regex::new(r#"\.route\(\s*"(/api/[^"]*)""#).expect("route pattern");
        let mounted_route =
            regex::Regex::new(r#"\.route\(\s*"(/api/[^"]*)",\s*mount\(\s*Capability::(\w+)"#).expect("mount pattern");
        let mut mounted: std::collections::BTreeMap<String, std::collections::BTreeSet<String>> = Default::default();
        for source in sources {
            assert_eq!(
                route.find_iter(source).count(),
                mounted_route.find_iter(source).count(),
                "every /api route must be wrapped in mount(Capability::..)"
            );
            for found in mounted_route.captures_iter(source) {
                mounted.entry(found[1].to_string()).or_default().insert(found[2].to_string());
            }
        }
        for (path, caps) in &mounted {
            assert!(ROUTE_CAPABILITIES.iter().any(|(p, _)| p == path), "route {path} ({caps:?}) is missing from the table");
        }
        for (path, cap) in ROUTE_CAPABILITIES {
            let caps = mounted.get(*path).unwrap_or_else(|| panic!("{path} is in the table but not mounted"));
            assert!(caps.contains(cap.as_str()), "{path}: table says {}, router says {caps:?}", cap.as_str());
        }

        for (path, cap) in ROUTE_CAPABILITIES {
            assert!(path.starts_with("/api"), "Route path '{}' must start with /api", path);
            assert!(!path.ends_with('/'), "Route path '{}' must not have trailing slash", path);
            assert!(!cap.as_str().is_empty());
        }

        // Check role grants
        let platform_roles = vec!["PLATFORM_SUPER".to_string()];
        assert!(has_capability(&platform_roles, Capability::PlatformAdmin));
        assert!(has_capability(&platform_roles, Capability::ManageDatabase));

        let super_roles = vec!["SUPER".to_string()];
        assert!(!has_capability(&super_roles, Capability::PlatformAdmin));
        assert!(has_capability(&super_roles, Capability::ManageDatabase));
        assert!(has_capability(&super_roles, Capability::InstallPackage));
        assert!(has_capability(&super_roles, Capability::DesignPage));

        let admin_roles = vec!["Admin".to_string()];
        assert!(has_capability(&admin_roles, Capability::ManageDatabase));
        assert!(has_capability(&admin_roles, Capability::InstallPackage));

        let dev_roles = vec!["Developer".to_string()];
        assert!(!has_capability(&dev_roles, Capability::ManageDatabase));
        assert!(has_capability(&dev_roles, Capability::DesignPage));
        assert!(has_capability(&dev_roles, Capability::InstallPackage));

        let user_roles = vec!["User".to_string()];
        assert!(!has_capability(&user_roles, Capability::ManageDatabase));
        assert!(!has_capability(&user_roles, Capability::InstallPackage));
        assert!(!has_capability(&user_roles, Capability::DesignPage));
        assert!(has_capability(&user_roles, Capability::ExecuteEntity));
        assert!(has_capability(&user_roles, Capability::Session));
        assert!(has_capability(&user_roles, Capability::Public));

        let anon_roles: Vec<String> = vec![];
        assert!(has_capability(&anon_roles, Capability::Public));
        assert!(!has_capability(&anon_roles, Capability::Session));
        assert!(!has_capability(&anon_roles, Capability::ExecuteEntity));

        // Test public page recognition
        assert!(is_public_page_name("LoginPage"));
        assert!(is_public_page_name("loginpage"));
        assert!(is_public_page_name("SignIn"));
        assert!(!is_public_page_name("ForgotPasswordPage"));
        assert!(!is_public_page_name("ResetPasswordPage"));
        assert!(!is_public_page_name("CustomerCard"));
        assert!(!is_public_page_name("UserList"));

        // Test public path checks
        assert!(is_public_path("/api/v1/pages/LoginPage/triggers/SignIn"));
        assert!(is_public_path("/api/v1/pages/LoginPage/triggers/ForgotPassword"));
        assert!(is_public_path("/api/v1/pages/LoginPage/artifact.svelte"));
        assert!(is_public_path("/api/v1/pages/SignIn/triggers/Submit"));
        assert!(!is_public_path("/api/v1/pages/CustomerCard/artifact.svelte"));
        assert!(!is_public_path("/api/v1/pages/CustomerCard/compiled"));
        assert!(!is_public_path("/api/v1/pages/CustomerCard/bundle"));
        assert!(!is_public_path("/api/meta/ambient.d.ts"));
        assert!(is_public_path("/api/auth/login"));
        assert!(is_public_path("/api/auth/forgot-password"));
        assert!(is_public_path("/api/health"));
        assert!(!is_public_path("/api/email/test"));
        assert!(!is_public_path("/api/v1/pages/CustomerCard/triggers/Post"));
        assert!(!is_public_path("/api/entities/user"));
        assert!(!is_public_path("/api/metrics"));
        assert!(!is_public_path("/api/script/compile"));
    }

    #[test]
    fn preview_role_never_raises_rights() {
        let roles = |names: &[&str]| names.iter().map(|n| n.to_string()).collect::<Vec<_>>();
        let administrative = [
            "PLATFORM_SUPER", "platform_super ", "SUPER", "superadmin", "super_admin", "Admin", "administrator",
            "System Administrator", "Global Admin", "global_admin", "system", "SystemWorker",
        ];
        for caller in [roles(&["PageDesigner"]), roles(&["Developer"]), roles(&["Admin"]), roles(&["SUPER"])] {
            for target in administrative {
                assert_eq!(resolve_preview_role(&caller, target), None, "{caller:?} must not preview {target}");
            }
        }

        // Administrators can step down to any ordinary role.
        assert_eq!(resolve_preview_role(&roles(&["Admin"]), "Sales Clerk").as_deref(), Some("Sales Clerk"));
        // A designer is limited to roles they hold, so preview cannot expose another role's data.
        assert_eq!(resolve_preview_role(&roles(&["PageDesigner"]), "HR_Manager"), None);
        assert_eq!(resolve_preview_role(&roles(&["PageDesigner", "Clerk"]), "clerk").as_deref(), Some("clerk"));
        // Callers without design rights cannot use preview at all.
        assert_eq!(resolve_preview_role(&roles(&["User"]), "User"), None);
        assert_eq!(resolve_preview_role(&[], "User"), None);
        assert_eq!(resolve_preview_role(&roles(&["Admin"]), "x;y"), None);
    }

    #[test]
    fn split_capabilities_per_role() {
        let split = [
            Capability::RunCodeunit,
            Capability::InvokeWasm,
            Capability::EnqueueJob,
            Capability::PublishEvent,
            Capability::ManageWebhooks,
            Capability::ProcessOutbox,
        ];
        let user = vec!["User".to_string()];
        assert!(has_capability(&user, Capability::Session));
        assert!(has_capability(&user, Capability::ExecuteEntity));
        for cap in split {
            assert!(!has_capability(&user, cap), "ordinary role must not hold {}", cap.as_str());
        }

        for admin in ["Admin", "SUPER", "PLATFORM_SUPER", "System Administrator"] {
            let roles = vec![admin.to_string()];
            for cap in split {
                assert!(has_capability(&roles, cap), "{admin} must hold {}", cap.as_str());
            }
        }

        let integration = vec!["Integration".to_string()];
        for cap in [Capability::PublishEvent, Capability::ManageWebhooks, Capability::ProcessOutbox] {
            assert!(has_capability(&integration, cap));
        }
        for cap in [Capability::RunCodeunit, Capability::InvokeWasm, Capability::EnqueueJob, Capability::ManageDatabase] {
            assert!(!has_capability(&integration, cap));
        }

        let lookup = |path: &str| ROUTE_CAPABILITIES.iter().find(|(p, _)| *p == path).map(|(_, c)| *c);
        assert_eq!(lookup("/api/codeunits/{name}/run"), Some(Capability::RunCodeunit));
        assert_eq!(lookup("/api/wasm/{module}/{func}/invoke"), Some(Capability::InvokeWasm));
        assert_eq!(lookup("/api/v1/query/pipelined"), Some(Capability::PlatformAdmin), "raw SQL is platform-only");
        assert_eq!(lookup("/api/events/publish"), Some(Capability::PublishEvent));
        assert_eq!(lookup("/api/webhooks"), Some(Capability::ManageWebhooks));
        assert_eq!(lookup("/api/events/outbox/process"), Some(Capability::ProcessOutbox));
        assert_eq!(lookup("/api/email/outbox/process"), Some(Capability::ProcessOutbox));
        assert_eq!(lookup("/api/script/compile"), Some(Capability::Session));
    }

    #[tokio::test]
    async fn capability_middleware_ignores_client_role_headers() {
        use tower::ServiceExt;
        let app = axum::Router::new().route(
            "/api/tenants",
            mount(Capability::PlatformAdmin, axum::routing::get(|| async { "ok" })),
        );
        let req = Request::get("/api/tenants")
            .header("x-bos-roles", "PLATFORM_SUPER")
            .header(
                "x-bos-session",
                r#"{"tenant_id":"00000000-0000-0000-0000-000000000000","company_id":"00000000-0000-0000-0000-000000000000","user_id":"00000000-0000-0000-0000-000000000000","roles":["PLATFORM_SUPER"]}"#,
            )
            .body(Body::empty())
            .expect("request");
        let resp = app.oneshot(req).await.expect("response");
        assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
    }

    #[test]
    fn server_routes_use_capability_mount() {
        let src = include_str!("server/mod.rs");
        let mut rest = src;
        while let Some(idx) = rest.find(".route(") {
            let window = &rest[idx..rest.len().min(idx + 420)];
            rest = &rest[idx + 6..];
            let path_at = match window.find("\"/api") {
                Some(p) => p,
                None => continue,
            };
            let after = &window[path_at + 1..];
            let end = after.find('"').expect("path quote");
            let path = &after[..end];
            if !(path == "/api" || path.starts_with("/api/")) {
                continue;
            }
            assert!(
                window.contains("mount("),
                "route {path} must be wrapped in capability::mount"
            );
            assert!(
                ROUTE_CAPABILITIES.iter().any(|(p, _)| *p == path),
                "route {path} is missing from ROUTE_CAPABILITIES"
            );
        }
    }
}
