/**
 * BOS App Shell Reactive State (Svelte 5 Runes)
 * 100% Real, Zero-Dummy / Zero-Mock Architecture
 */
import { canAccessPage, canAccessMenu, isSuperUser, isAdminUser, getUserRoles, canAccessDevStudio } from "$lib/services/routeGuard.js";
import { notificationStore } from "$lib/services/notificationStore.svelte.js";
function sessionUser(user) {
  const roles = Array.isArray(user?.roles) ? user.roles : user?.role ? [user.role] : [];
  return {
    id: user?.id || user?.username,
    name: user?.name || user?.username || "",
    email: user?.email || "",
    designation: roles.join(", "),
    role: roles.includes("SUPER")
      ? "SUPER"
      : roles.includes("Admin") || roles.includes("Global Admin")
        ? "Global Admin"
        : roles[0] || "",
    roles,
    authorizedCompanies: Array.isArray(user?.authorizedCompanies)
      ? user.authorizedCompanies
      : Array.isArray(user?.authorized_companies)
        ? user.authorized_companies
        : [],
    mfaEnabled: Boolean(user?.mfa_enabled ?? user?.two_factor_enabled ?? false),
    authMethod: user?.auth_method || "Session Cookie",
    department: user?.department || "",
    status: "online",
    username: user?.username || "",
    isEmergency: Boolean(user?.is_emergency || user?.isEmergency),
  };
}

// The HttpOnly `bos_session` cookie is the only session credential. Responses from older
// servers may still carry the raw token; it must never reach memory caches or Web Storage.
const SECRET_SESSION_KEYS = ["token", "sessionToken", "session_token", "accessToken", "access_token"];

export function stripSessionSecrets(data) {
  if (!data || typeof data !== "object") return data;
  const clean = { ...data };
  for (const key of SECRET_SESSION_KEYS) delete clean[key];
  if (clean.session && typeof clean.session === "object") {
    clean.session = stripSessionSecrets(clean.session);
  }
  return clean;
}

function readCachedSession() {
  try {
    return JSON.parse(sessionStorage.getItem("bos_session") || "null");
  } catch {
    return null;
  }
}

function writeCachedSession(data) {
  try {
    sessionStorage.setItem("bos_session", JSON.stringify(stripSessionSecrets(data)));
  } catch {}
}

export function purgeStoredTokens() {
  try {
    localStorage.removeItem("bos_auth_token");
    localStorage.removeItem("bos_session");
    localStorage.removeItem("bos_token");
    sessionStorage.removeItem("bos_auth_token");
    sessionStorage.removeItem("bos_token");
    const cached = readCachedSession();
    if (cached && SECRET_SESSION_KEYS.some((k) => k in cached)) writeCachedSession(cached);
  } catch {}
}

class ShellState {
  // Appearance & Themes ('light' | 'dark' | 'system')
  theme = $state("light");

  // Automatic Silent Session Fresh State (Zero UI interruption)
  lastUserActivity = Date.now();
  lastRefreshTime = Date.now();
  #activityListenersAttached = false;
  #heartbeatInterval = null;
  #refreshPromise = null;
  #restorePromise = null;

  isEmergencySession = $state(
    (() => {
      if (typeof window === "undefined") return false;
      try {
        const cached = JSON.parse(sessionStorage.getItem("bos_session") || "null");
        return Boolean(cached?.emergency_fallback || cached?.maintenance_mode || cached?.user?.is_emergency);
      } catch {
        return false;
      }
    })()
  );

  maintenanceMode = $state(
    (() => {
      if (typeof window === "undefined") return false;
      try {
        const cached = JSON.parse(sessionStorage.getItem("bos_session") || "null");
        return Boolean(cached?.maintenance_mode);
      } catch {
        return false;
      }
    })()
  );

  emergencyWarning = $state(
    (() => {
      if (typeof window === "undefined") return "";
      try {
        const cached = JSON.parse(sessionStorage.getItem("bos_session") || "null");
        return cached?.warning || cached?.auth_error || "";
      } catch {
        return "";
      }
    })()
  );

  mustChangePassword = $state(
    (() => {
      if (typeof window === "undefined") return false;
      try {
        const cached = JSON.parse(sessionStorage.getItem("bos_session") || "null");
        return Boolean(cached?.mustChangePassword);
      } catch {
        return false;
      }
    })()
  );

  currentUser = $state(
    (() => {
      if (typeof window === "undefined") return null;
      try {
        const cached = JSON.parse(sessionStorage.getItem("bos_session") || "null");
        if (cached?.user?.id) return sessionUser(cached.user);
      } catch {
        return null;
      }
      return null;
    })()
  );

  // Navigation & Layout
  isSidebarCollapsed = $state(false);
  isMobileDrawerOpen = $state(false);
  isFactBoxOpen = $state(false); // Collapsed by default when empty
  isNotificationsOpen = $state(false);
  isSearchOpen = $state(false);

  // Live Backend & Runtime State (Populated via real API calls)
  isOnline = $state(false);
  latencyMs = $state(0);
  engineVersion = $state("");
  runtimeStatus = $state("Connecting...");
  activeDatabase = $state("");
  activeStorageStrategy = $state("");
  databaseSize = $state("");

  // Live Company & Tenant (Hydrated from session for 0ms render)
  companies = $state(this.loadInitialCompanies());
  activeCompany = $state(this.loadInitialActiveCompany());
  tenants = $state([]);
  activeTenant = $state(null);

  // Available Databases & Environment Selector Dialog (Developer Profile)
  availableDatabases = $state([]);
  isEnvironmentDialogOpen = $state(false);
  isDbManagerOpen = $state(false);

  // Active Role-Tailored Navigation Menu (Hydrated from login/session bundle)
  activeMenu = $state(this.loadInitialActiveMenu());

  // Live Registered Meta-Objects (Developer Studio profile)
  metaObjects = $state(this.loadInitialMetaObjects());

  loadInitialCompanies() {
    if (typeof window !== "undefined") {
      try {
        const session = JSON.parse(sessionStorage.getItem("bos_session") || "null");
        if (Array.isArray(session?.companies) && session.companies.length > 0) return session.companies;
      } catch {}
    }
    return [];
  }

  loadInitialActiveCompany() {
    if (typeof window !== "undefined") {
      try {
        const session = JSON.parse(sessionStorage.getItem("bos_session") || "null");
        if (session?.activeCompany) return session.activeCompany;
        const env = JSON.parse(localStorage.getItem("bos_environment") || "null");
        if (env?.companyName) return env.companyName;
      } catch {}
    }
    return "Main Company";
  }

  loadInitialActiveMenu() {
    if (typeof window !== "undefined") {
      try {
        const session = JSON.parse(sessionStorage.getItem("bos_session") || "null");
        if (session?.menu) return session.menu;
      } catch {}
    }
    return null;
  }

  loadInitialMetaObjects() {
    if (typeof window !== "undefined") {
      try {
        const cached = localStorage.getItem("bos_cached_meta_objects");
        if (cached) {
          const parsed = JSON.parse(cached);
          if (Array.isArray(parsed) && parsed.length > 0) return parsed;
        }
      } catch {}
    }
    return [];
  }

  // Live Notifications
  notifications = $state([]);

  // Multi-Document Workspace Tabs (Empty by default - zero dummy records)
  openTabs = $state([]);
  activeTabId = $state("");

  // Dynamic Active Page Actions & Controller Bridge
  pageRegistry = $state(new Map());

  get activePageBridge() {
    if (!this.activeTabId) return null;
    return this.pageRegistry.get(this.activeTabId) || null;
  }

  registerPage(tabId, data) {
    if (!tabId) return;
    const existing = this.pageRegistry.get(tabId);
    if (
      existing &&
      existing.controller === data?.controller &&
      existing.meta === data?.meta &&
      existing.actions === data?.actions
    ) {
      return;
    }
    const next = new Map(this.pageRegistry);
    next.set(tabId, data);
    this.pageRegistry = next;

    // Defer tab chrome updates so registration does not re-enter Svelte effects synchronously.
    const caption = data?.meta?.caption || data?.controller?.caption;
    const pageType = data?.meta?.page_type || data?.controller?.pageType;
    queueMicrotask(() => {
      const tab = this.openTabs.find((t) => t.id === tabId);
      if (!tab) return;
      const needTitleUpdate = Boolean(caption && tab.title !== caption);
      const needPageTypeUpdate = Boolean(pageType && tab.pageType !== pageType);
      if (!needTitleUpdate && !needPageTypeUpdate) return;
      this.openTabs = this.openTabs.map((t) => {
        if (t.id !== tabId) return t;
        return {
          ...t,
          ...(needTitleUpdate ? { title: caption } : {}),
          ...(needPageTypeUpdate ? { pageType } : {})
        };
      });
    });
  }

  unregisterPage(tabId) {
    if (!tabId || !this.pageRegistry.has(tabId)) return;
    const next = new Map(this.pageRegistry);
    next.delete(tabId);
    this.pageRegistry = next;
  }

  // Derived active tab
  get activeTab() {
    return this.openTabs.find((t) => t.id === this.activeTabId) || null;
  }

  // Active company display name: always resolves to real human-friendly company name
  get companyDisplayName() {
    if (!this.activeCompany) return "Main Company";
    const found = this.companies?.find(
      (c) => c.code === this.activeCompany || c.name === this.activeCompany
    );
    if (found?.name) {
      return this.formatCompanyName(found.name);
    }
    return this.formatCompanyName(this.activeCompany);
  }

  formatCompanyName(raw) {
    if (!raw) return "Main Company";
    let cleaned = String(raw).trim().replace(/^Company\s+/i, "");
    if (/^[A-Z0-9_]+$/.test(cleaned) && (cleaned.includes("_") || cleaned === cleaned.toUpperCase())) {
      return cleaned
        .split("_")
        .map((w) => w.charAt(0).toUpperCase() + w.slice(1).toLowerCase())
        .join(" ");
    }
    return cleaned;
  }

  // Developer Studio Entitlement Evaluator
  // Strictly restricted to Super Administrators (SUPER).
  get canAccessDevStudio() {
    return canAccessDevStudio(this.currentUser);
  }

  #permCache = new Map();
  #lastSystemRefreshAt = 0;

  async checkPermission(entity, action = "read") {
    if (!this.currentUser) return false;
    const roles = (this.currentUser.roles || [this.currentUser.role]).map((r) => String(r || "").toUpperCase());
    if (roles.includes("SUPER")) return true;

    const userKey = this.currentUser.id || this.currentUser.username || "*";
    const tenantKey = this.activeTenant?.tenant_id || this.activeTenant?.id || this.activeTenant?.code || "*";
    const dbKey = this.activeDatabase || "*";
    const companyKey = this.activeCompany || "*";
    const cacheKey = `${userKey}:${tenantKey}:${dbKey}:${companyKey}:${entity}:${action}`;
    if (this.#permCache.has(cacheKey)) {
      return this.#permCache.get(cacheKey);
    }

    try {
      const res = await fetch("/api/permissions/check", {
        method: "POST",
        headers: this.getAuthHeaders(),
        body: JSON.stringify({ entity, action }),
      });
      if (res.ok) {
        const data = await res.json();
        const allowed = Boolean(data.allowed);
        this.#permCache.set(cacheKey, allowed);
        return allowed;
      }
    } catch {
      // In case of error, deny
    }
    return false;
  }

  addNotification({ title, message, severity = "info", time = "Just now" }) {
    this.notifications = [
      {
        id: `notif_${Date.now()}_${Math.random().toString(36).slice(2, 7)}`,
        title,
        message,
        time,
      },
      ...this.notifications,
    ];
    notificationStore.dispatch({
      severity,
      target: "toast",
      title,
      message,
    });
  }

  clearNotifications() {
    this.notifications = [];
  }

  navigate(path) {
    if (typeof window !== "undefined" && path) {
      window.location.href = path;
    }
  }

  getAuthHeaders() {
    return {
      "Content-Type": "application/json"
    };
  }

  // Real Backend Synchronization Routine (Non-blocking, Parallel Stale-While-Revalidate)
  async refreshSystem({ force = false } = {}) {
    if (this.#refreshPromise && !force) return this.#refreshPromise;
    this.#refreshPromise = this.#doRefreshSystem().finally(() => {
      this.#refreshPromise = null;
    });
    return this.#refreshPromise;
  }

  async #doRefreshSystem() {
    const headers = this.getAuthHeaders();

    // 1. Parallel Task: Health & Runtime Diagnostics
    const healthTask = (async () => {
      try {
        const startTime = performance.now();
        const res = await fetch("/api/health");
        const endTime = performance.now();
        if (res.ok) {
          const healthData = await res.json();
          this.isOnline = healthData.database !== "down";
          this.latencyMs = Math.round(endTime - startTime);
          this.engineVersion = healthData.version || "0.1.0";
          this.runtimeStatus = this.isOnline ? `Healthy · ${this.latencyMs}ms` : "Database down";
        } else {
          this.isOnline = false;
          this.runtimeStatus = "Engine Error";
        }
      } catch {
        this.isOnline = false;
        this.runtimeStatus = "Offline · Disconnected";
        this.latencyMs = 0;
      }
    })();

    // 2. Parallel Task: Active Database
    const dbTask = (async () => {
      try {
        const res = await fetch("/api/databases/current", { headers });
        if (res.status === 401) {
          this.signOut();
          return;
        }
        if (res.ok) {
          const data = await res.json();
          this.activeDatabase = data.name || "postgres";
          this.activeStorageStrategy = data.storage_strategy || "shared_rls";
          this.databaseSize = data.size_pretty || "";
        } else if (res.status !== 401) {
          const infoRes = await fetch("/api/node/info", { headers });
          if (infoRes.ok) {
            const info = await infoRes.json();
            if (info.activeDatabase) this.activeDatabase = info.activeDatabase;
          }
        }
      } catch {}
    })();

    // 3. Parallel Task: Companies & Access Matrix
    const compTask = (async () => {
      try {
        const res = await fetch("/api/companies", { headers });
        if (res.ok) {
          const compData = await res.json();
          if (Array.isArray(compData)) {
            const authList = this.currentUser?.authorizedCompanies || [];
            const authCode = (a) => String(a.code || a.companyCode || a.companyName || a.name || "").trim();
            const matchesAuth = (c, a) => {
              const code = authCode(a);
              if (!code) return false;
              return (
                String(c.code || "").localeCompare(code, undefined, { sensitivity: "accent" }) === 0 ||
                String(c.name || "").localeCompare(code, undefined, { sensitivity: "accent" }) === 0
              );
            };
            // Always honor User Company Access when present (except platform SUPER users).
            const isSuper = this.currentUser?.roles?.some((r) => String(r).toUpperCase() === "SUPER");
            const visibleCompanies =
              isSuper
                ? compData
                : authList.length > 0
                  ? compData.filter((c) => authList.some((a) => matchesAuth(c, a)))
                  : compData;

            if (visibleCompanies.length > 0) {
              this.companies = visibleCompanies;
            } else if (authList.length > 0) {
              // Registry still missing UCA codes — expose access rows so the selector is usable.
              this.companies = authList.map((a) => {
                const code = authCode(a);
                return { code, name: code, is_active: true };
              });
            } else {
              this.companies = compData;
            }
            if (this.companies.length > 0) {
              const current = this.companies.find(
                (c) =>
                  String(c.code || "").localeCompare(String(this.activeCompany || ""), undefined, { sensitivity: "accent" }) === 0 ||
                  String(c.name || "").localeCompare(String(this.activeCompany || ""), undefined, { sensitivity: "accent" }) === 0
              );
              if (current) {
                this.activeCompany = current.name || current.code;
              } else {
                const defaultAccess = authList.find((a) => a.isDefault === true || a.is_default === true);
                const preferred = defaultAccess
                  ? this.companies.find((c) => matchesAuth(c, defaultAccess))
                  : null;
                this.activeCompany =
                  preferred?.name ||
                  preferred?.code ||
                  this.companies[0].name ||
                  this.companies[0].code;
              }
            }
          }
        }
      } catch {
        if (!this.activeCompany) this.activeCompany = "Default Company";
      }
    })();

    // 4. Parallel Task: Meta-Objects & Menu Trees (High Priority for Navigation)
    const metaTask = (async () => {
      try {
        const metaRes = await fetch("/api/meta/objects", { headers });
        if (metaRes.ok) {
          const metaData = await metaRes.json();
          const list = Array.isArray(metaData) ? metaData : [];
          const activeMenuName =
            this.activeMenu?.name ||
            (isSuperUser(this.currentUser)
              ? "SuperAdminMenu"
              : isAdminUser(this.currentUser)
                ? "SystemAdminMenu"
                : "BusinessUserMenu");
          const targetMenu = list.find((o) => (o.object_type === "navmenu" || o.object_type === "menu") && o.object_name.toLowerCase() === activeMenuName.toLowerCase());
          if (targetMenu && (!this.activeMenu || !this.activeMenu.items)) {
            try {
              const detailRes = await fetch(`/api/meta/objects/${targetMenu.object_name}`, { headers });
              if (detailRes.ok) {
                const detail = await detailRes.json();
                this.activeMenu = detail.definition || detail;
              }
            } catch {}
          }
          this.metaObjects = list;
          if (typeof window !== "undefined") {
            try {
              localStorage.setItem("bos_cached_meta_objects", JSON.stringify(list));
            } catch {}
          }
        }
      } catch {}
    })();

    // 5. Parallel Task: Databases list
    const dbsTask = (async () => {
      try {
        const res = await fetch("/api/databases", { headers });
        if (res.ok) {
          const data = await res.json();
          if (Array.isArray(data)) this.availableDatabases = data;
        }
      } catch {
        if (this.availableDatabases.length === 0 && this.activeDatabase) {
          this.availableDatabases = [{ name: this.activeDatabase, is_active: true }];
        }
      }
    })();

    // 6. Parallel Task: Tenants
    const tenantsTask = (async () => {
      try {
        const res = await fetch("/api/tenants", { headers });
        if (res.ok) {
          const data = await res.json();
          if (Array.isArray(data)) {
            this.tenants = data;
            if (data.length > 0 && !this.activeTenant) this.activeTenant = data[0];
          }
        }
      } catch {}
    })();

    // Concurrently await all tasks without blocking the UI thread
    await Promise.allSettled([healthTask, dbTask, compTask, metaTask, dbsTask, tenantsTask]);
    this.#lastSystemRefreshAt = Date.now();
    this.persistEnvironment();
  }

  // Workspace Navigation & Profile
  openUserProfile() {
    this.openTab({
      id: "user-profile",
      title: `Profile · ${this.currentUser?.name || "Account"}`,
      type: "profile"
    });
  }

  openEnvironmentDialog() {
    this.isEnvironmentDialogOpen = true;
  }

  closeEnvironmentDialog() {
    this.isEnvironmentDialogOpen = false;
  }

  openDbManager() {
    this.isDbManagerOpen = true;
  }

  closeDbManager() {
    this.isDbManagerOpen = false;
  }

  persistEnvironment() {
    if (typeof window === "undefined") return;
    try {
      const tenantId =
        this.activeTenant?.tenant_id || this.activeTenant?.id || this.activeTenant?.code || "";
      const envPayload = {
        database: this.activeDatabase || "",
        tenantId,
        companyName: this.activeCompany || "",
      };
      localStorage.setItem("bos_environment", JSON.stringify(envPayload));
      window.__bos_set_env_cache?.(envPayload);
    } catch {
      // Ignored
    }
  }

  /** Drop stale meta catalog so Ctrl+K / nav pick up newly scaffolded pages. */
  invalidateMetaCache() {
    if (typeof window !== "undefined") {
      try {
        localStorage.removeItem("bos_cached_meta_objects");
      } catch {
        // Ignored
      }
    }
    this.metaObjects = [];
  }

  async refreshMetaObjects() {
    const headers = this.getAuthHeaders();
    try {
      const metaRes = await fetch("/api/meta/objects", { headers });
      if (!metaRes.ok) return;
      const metaData = await metaRes.json();
      const list = Array.isArray(metaData) ? metaData : [];
      this.metaObjects = list;
      if (typeof window !== "undefined") {
        try {
          localStorage.setItem("bos_cached_meta_objects", JSON.stringify(list));
        } catch {
          // Ignored
        }
      }
    } catch {
      // Ignored
    }
  }

  async switchEnvironment({ database, tenantId, companyName }) {
    if (database && database !== this.activeDatabase) {
      const res = await fetch("/api/databases/switch", {
        method: "POST",
        headers: { "Content-Type": "application/json", ...this.getAuthHeaders() },
        body: JSON.stringify({ name: database })
      });
      const body = await res.json().catch(() => ({}));
      if (!res.ok) {
        throw new Error(body?.error || body?.message || `Database switch failed (${res.status})`);
      }
      this.activeDatabase = body.active_database || database;
    }
    if (companyName) {
      this.activeCompany = companyName;
    }
    if (tenantId) {
      const found = this.tenants.find(
        (t) => t.tenant_id === tenantId || t.id === tenantId || t.name === tenantId || t.code === tenantId
      );
      if (found) {
        this.activeTenant = found;
      } else {
        this.activeTenant = { id: tenantId, tenant_id: tenantId, name: tenantId, code: String(tenantId).toUpperCase() };
      }
    }
    this.#permCache.clear();
    this.persistEnvironment();
    this.isEnvironmentDialogOpen = false;
    await this.refreshSystem();
  }

  // Workspace tab actions
  openReport(name, opts = {}) {
    const id = `report:${name}:${Date.now()}`;
    this.openTab({
      id,
      title: opts.title || name,
      type: "report",
      report: name,
      params: opts,
    });
  }

  openPage(name, title = "", params = {}) {
    const auth = canAccessPage(name, this.currentUser);
    if (!auth.allowed) {
      this.addNotification({
        title: "Access Restricted",
        message: auth.reason || `You do not have permission to view ${name}.`
      });
      const id = params.recordId ? `${name}:${params.recordId}` : name;
      this.openTab({
        id,
        title: title || name,
        type: "page",
        page: name,
        params: { ...params, accessDenied: true, accessDeniedReason: auth.reason, requiredRole: auth.requiredRole }
      });
      return;
    }

    const id = params.recordId ? `${name}:${params.recordId}` : name;
    this.openTab({
      id,
      title: title || name,
      type: "page",
      page: name,
      params,
    });
  }

  openTab(tab) {
    let existing = this.openTabs.find((t) => t.id === tab.id);
    if (!existing && tab.type === "page" && tab.page) {
      const targetRecId = tab.params?.recordId ?? tab.recordId ?? null;
      existing = this.openTabs.find((t) => {
        if (t.type !== "page" || t.page !== tab.page) return false;
        const tRecId = t.params?.recordId ?? t.recordId ?? null;
        return Boolean(targetRecId && tRecId === targetRecId) || (!targetRecId && !tRecId && t.id === tab.page);
      });
    }
    if (!existing) {
      this.openTabs = [...this.openTabs, { closable: true, ...tab }];
      this.activeTabId = tab.id;
    } else {
      this.activeTabId = existing.id;
    }
  }

  closeTab(tabId) {
    this.unregisterPage(tabId);
    const filtered = this.openTabs.filter((t) => t.id !== tabId);
    if (this.activeTabId === tabId) {
      const idx = this.openTabs.findIndex((t) => t.id === tabId);
      const nextTab = filtered[Math.max(0, idx - 1)] || filtered[0];
      this.activeTabId = nextTab ? nextTab.id : "";
    }
    this.openTabs = filtered;
  }

  // Layout Toggles
  toggleSidebar() {
    this.isSidebarCollapsed = !this.isSidebarCollapsed;
  }

  toggleMobileDrawer() {
    this.isMobileDrawerOpen = !this.isMobileDrawerOpen;
  }

  toggleFactBox() {
    this.isFactBoxOpen = !this.isFactBoxOpen;
  }

  // Theme Management ('light' | 'dark' | 'system')
  initTheme() {
    if (typeof window !== "undefined") {
      const saved = localStorage.getItem("bos_theme");
      if (saved && ["light", "dark", "system"].includes(saved)) {
        this.theme = saved;
      }
      this.applyThemeClass();

      // Listen for OS theme updates if in system mode
      try {
        window.matchMedia?.("(prefers-color-scheme: dark)").addEventListener("change", () => {
          if (this.theme === "system") {
            this.applyThemeClass();
          }
        });
      } catch {
        // Ignored
      }
    }
  }

  setTheme(newTheme) {
    if (!["light", "dark", "system"].includes(newTheme)) return;
    this.theme = newTheme;
    if (typeof window !== "undefined") {
      try {
        localStorage.setItem("bos_theme", newTheme);
      } catch {
        // Ignored
      }
      this.applyThemeClass();
    }
  }

  applyThemeClass() {
    if (typeof document !== "undefined") {
      const isDark =
        this.theme === "dark" ||
        (this.theme === "system" &&
          typeof window !== "undefined" &&
          window.matchMedia?.("(prefers-color-scheme: dark)").matches);

      document.documentElement.classList.toggle("dark", Boolean(isDark));
    }
  }

  toggleTheme() {
    if (this.theme === "dark") {
      this.setTheme("light");
    } else {
      this.setTheme("dark");
    }
  }

  recordActivity() {
    this.lastUserActivity = Date.now();
  }

  initActivityTracker() {
    if (typeof window === "undefined" || this.#activityListenersAttached) return;
    this.#activityListenersAttached = true;

    // Passive, throttled interaction tracking (near-zero CPU overhead)
    let lastRecorded = 0;
    const onUserInteraction = () => {
      const now = Date.now();
      if (now - lastRecorded > 5000) {
        lastRecorded = now;
        this.lastUserActivity = now;
      }
    };

    const events = ["pointerdown", "keydown", "wheel", "touchstart"];
    events.forEach((evt) => {
      window.addEventListener(evt, onUserInteraction, { passive: true, capture: true });
    });

    // Start background silent refresh ticker: checks every 60 seconds
    if (this.#heartbeatInterval) clearInterval(this.#heartbeatInterval);
    this.#heartbeatInterval = setInterval(() => {
      this.checkAndRefreshSession();
    }, 60 * 1000);
  }

  async checkAndRefreshSession() {
    if (typeof window === "undefined" || !this.currentUser) return;

    // 1. Check if user was active recently (within the last 15 minutes)
    const IDLE_THRESHOLD_MS = 15 * 60 * 1000;
    const isActivelyWorking = (Date.now() - this.lastUserActivity) < IDLE_THRESHOLD_MS;

    // Inactive / idle users (e.g. left their desk) are not refreshed, allowing natural security expiry
    if (!isActivelyWorking) return;

    // 2. Inspect session expiration from local sessionStorage cache
    let expiresAt = null;
    try {
      const cached = JSON.parse(sessionStorage.getItem("bos_session") || "null");
      expiresAt = cached?.expiresAt;
    } catch {}

    const now = Date.now();
    let remainingMs = 60 * 60 * 1000; // default 60 min if unspecified
    if (expiresAt) {
      const expTime = new Date(expiresAt).getTime();
      if (!isNaN(expTime)) {
        remainingMs = expTime - now;
      }
    }

    // 3. Sliding renewal criteria:
    // If less than 40 minutes remain, OR if more than 15 minutes elapsed since last refresh:
    const timeSinceLastRefresh = now - this.lastRefreshTime;
    const shouldRefresh = remainingMs < (40 * 60 * 1000) || timeSinceLastRefresh > (15 * 60 * 1000);

    if (shouldRefresh) {
      await this.refreshSessionSilent();
    }
  }

  async refreshSessionSilent() {
    if (!this.currentUser) return;
    const headers = this.getAuthHeaders();
    try {
      const res = await fetch("/api/auth/session", { headers });
      if (res.ok) {
        const data = await res.json();
        if (data.authenticated && data.user) {
          this.lastRefreshTime = Date.now();
          if (Date.now() - this.#lastSystemRefreshAt > 15 * 60 * 1000) {
            void this.refreshSystem();
          }

          // Update session cache with fresh expiresAt and session state silently (no secret tokens in storage)
          if (typeof window !== "undefined") {
            writeCachedSession({ ...(readCachedSession() || {}), ...data });
          }
          // ZERO UI ACTIVITIES: No modals, no popups, no banners, no toasts, no console noise.
        } else {
          this.signOut();
        }
      } else if (res.status === 401) {
        // Only if session was explicitly revoked or expired by server
        this.signOut();
      }
    } catch {
      // Network hiccup - ignore silently, next tick will retry
    }
  }

  signIn(session) {
    if (!session?.user?.id) return;
    this.currentUser = sessionUser(session.user);
    this.mustChangePassword = Boolean(session.mustChangePassword);
    if (session.companies && Array.isArray(session.companies) && session.companies.length > 0) {
      this.companies = session.companies;
    } else if (this.currentUser?.authorizedCompanies?.length > 0) {
      this.companies = this.currentUser.authorizedCompanies.map((a) => ({
        code: a.code || a.companyCode || a.name,
        name: a.name || a.companyName || a.code || a.companyCode,
        is_active: true
      }));
    } else {
      this.companies = [];
    }
    const authList = this.currentUser?.authorizedCompanies || [];
    const isSuper = this.currentUser?.roles?.some((r) => {
      const upper = String(r).toUpperCase();
      return upper === "SUPER" || upper === "PLATFORM_SUPER";
    });
    if (!isSuper && authList.length > 0 && this.companies.length > 0) {
      const authCode = (a) => String(a.code || a.companyCode || a.companyName || a.name || "").trim().toLowerCase();
      const allowed = new Set(authList.map(authCode).filter(Boolean));
      const filtered = this.companies.filter((c) => {
        const cCode = String(c.code || "").trim().toLowerCase();
        const cName = String(c.name || "").trim().toLowerCase();
        return allowed.has(cCode) || allowed.has(cName);
      });
      if (filtered.length > 0) {
        this.companies = filtered;
      }
    }
    if (session.activeCompany) {
      this.activeCompany = session.activeCompany;
    }
    // Prefer UCA isDefault when session active company is missing from the live list.
    if (this.companies.length > 0) {
      const hit = this.companies.find(
        (c) =>
          String(c.name || "").localeCompare(String(this.activeCompany || ""), undefined, { sensitivity: "accent" }) === 0 ||
          String(c.code || "").localeCompare(String(this.activeCompany || ""), undefined, { sensitivity: "accent" }) === 0
      );
      if (!hit) {
        const authList = this.currentUser?.authorizedCompanies || [];
        const defaultAccess = authList.find((a) => a.isDefault === true || a.is_default === true);
        const authCode = (a) => String(a?.code || a?.companyCode || "").trim();
        const preferred = defaultAccess
          ? this.companies.find(
              (c) =>
                String(c.code || "").localeCompare(authCode(defaultAccess), undefined, { sensitivity: "accent" }) === 0 ||
                String(c.name || "").localeCompare(authCode(defaultAccess), undefined, { sensitivity: "accent" }) === 0
            )
          : null;
        this.activeCompany =
          preferred?.name || preferred?.code || this.companies[0].name || this.companies[0].code;
      }
    } else if (!this.activeCompany) {
      this.activeCompany = "Main Company";
    }
    if (session.menu) {
      this.activeMenu = session.menu;
    }
    this.isEmergencySession = Boolean(
      session.emergency_fallback || session.user?.is_emergency || session.maintenance_mode
    );
    this.maintenanceMode = Boolean(session.maintenance_mode);
    this.emergencyWarning = session.warning || session.auth_error || "";
    this.lastUserActivity = Date.now();
    this.lastRefreshTime = Date.now();
    if (typeof window !== "undefined") {
      // SEC-07: Never store auth tokens or session blobs in localStorage. Cookie is authority.
      purgeStoredTokens();
      localStorage.removeItem("bos_user_profile");
      writeCachedSession(session);
      this.persistEnvironment();
      this.initActivityTracker();
    }
  }

  async restoreSession() {
    if (this.#restorePromise) return this.#restorePromise;
    this.#restorePromise = this.#doRestoreSession().finally(() => {
      this.#restorePromise = null;
    });
    return this.#restorePromise;
  }

  async #doRestoreSession() {
    // The HttpOnly cookie is invisible to script, so always ask the server; a 401 here only
    // means "show sign-in" and is expected on a fresh visit.
    const hadCachedUser = Boolean(this.currentUser);
    const headers = this.getAuthHeaders();
    try {
      const res = await fetch("/api/auth/session", { headers });
      if (res.ok) {
        const data = await res.json();
        if (data.authenticated && data.user) {
          this.currentUser = sessionUser(data.user);
          this.mustChangePassword = Boolean(data.mustChangePassword);
          if (data.companies && Array.isArray(data.companies) && data.companies.length > 0) {
            this.companies = data.companies;
          }
          if (data.activeCompany) this.activeCompany = data.activeCompany;
          if (data.menu) this.activeMenu = data.menu;
          this.lastRefreshTime = Date.now();
          void this.refreshSystem();
          if (typeof window !== "undefined") {
            writeCachedSession({ ...(readCachedSession() || {}), ...data });
            this.persistEnvironment();
            this.initActivityTracker();
          }
        } else {
          this.currentUser = null;
        }
      } else if (res.status === 401 && hadCachedUser) {
        this.signOut();
      }
    } catch {}
  }

  signOut() {
    this.currentUser = null;
    this.mustChangePassword = false;
    this.isEmergencySession = false;
    this.maintenanceMode = false;
    this.emergencyWarning = "";
    this.openTabs = [];
    this.activeTabId = "";
    this.pageRegistry = new Map();
    this.#permCache.clear();
    this.#lastSystemRefreshAt = 0;
    if (this.#heartbeatInterval) {
      clearInterval(this.#heartbeatInterval);
      this.#heartbeatInterval = null;
    }
    if (typeof window !== "undefined") {
      fetch("/api/auth/logout", { method: "POST", credentials: "same-origin" }).catch(() => {});
      purgeStoredTokens();
      localStorage.removeItem("bos_user_profile");
      sessionStorage.removeItem("bos_session");
      if (typeof document !== "undefined") {
        document.getElementById("__bos_speculation_rules__")?.remove();
        document
          .querySelectorAll('link[rel="modulepreload"][href*="/page-artifacts/"]')
          .forEach((el) => el.remove());
      }
      try {
        const keysToRemove = [];
        for (let i = 0; i < sessionStorage.length; i++) {
          const key = sessionStorage.key(i);
          if (key && key.startsWith("bos_draft:")) {
            keysToRemove.push(key);
          }
        }
        for (const k of keysToRemove) {
          sessionStorage.removeItem(k);
        }
      } catch {}
    }
  }

  logout() {
    this.signOut();
  }

  // User Profile Management
  async updateUser(patch) {
    if (!this.currentUser) return;
    this.currentUser = { ...this.currentUser, ...patch };

    if (typeof window !== "undefined") {
      try {
        const cached = readCachedSession();
        if (cached?.user) {
          cached.user = { ...cached.user, ...patch };
          writeCachedSession(cached);
        }
      } catch {
        // Ignored
      }
    }

    try {
      const res = await fetch("/api/auth/profile", {
        method: "PATCH",
        headers: {
          "Content-Type": "application/json",
          ...this.getAuthHeaders(),
        },
        body: JSON.stringify(patch),
      });
      if (!res.ok) {
        const err = await res.json().catch(() => ({}));
        throw new Error(err.message || err.error || "Failed to persist profile to server");
      }
      const data = await res.json();
      if (data.user) {
        this.currentUser = sessionUser(data.user);
      }
    } catch (e) {
      console.error("Failed to persist user profile to backend:", e);
      throw e;
    }
  }
}

export const shell = new ShellState();
// Auto-initialize theme, cleanup legacy tokens, and restore session via cookie
if (typeof window !== "undefined") {
  shell.initTheme();
  purgeStoredTokens();
  if (shell.currentUser) {
    shell.initActivityTracker();
  }
  shell.restoreSession();
  window.__bos_shell = shell;
}
