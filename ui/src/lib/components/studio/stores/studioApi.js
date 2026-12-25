/**
 * Real Live BOS Studio API Client (Zero Mocks)
 * All operations map 1:1 to production Axum endpoints.
 */

/**
 * Error carrying the HTTP status so callers can react to 409 (conflict / blocked migration)
 * and 428 (record version required).
 * @param {Response} res
 * @param {any} data
 * @param {string} fallback
 * @returns {Error & { status: number, body: any }}
 */
function apiError(res, data, fallback) {
  const err = /** @type {Error & { status: number, body: any }} */ (new Error(data?.message || fallback));
  err.status = res.status;
  err.body = data;
  return err;
}

// Auth rides on the HttpOnly `bos_session` cookie; script never sees or sends the token.
export function getAuthHeaders(custom = {}) {
  return { ...custom };
}

const _metaObjectCache = new Map();
const CACHE_TTL_MS = 30_000;

export const StudioApi = {
  getAuthHeaders(custom = {}) {
    return getAuthHeaders(custom);
  },
  /**
   * Clears in-memory meta-object cache (called on schema sync or migrations).
   */
  clearMetaObjectCache(name = null) {
    if (name) {
      _metaObjectCache.delete(name.toLowerCase());
    } else {
      _metaObjectCache.clear();
    }
  },
  /**
   * Fetches the registered meta-objects catalog.
   */
  async listMetaObjects(type = null) {
    const url = type ? `/api/meta/objects?type=${encodeURIComponent(type)}` : '/api/meta/objects';
    const res = await fetch(url, { headers: getAuthHeaders() });
    if (!res.ok) throw new Error(`Failed to fetch catalog: ${res.statusText}`);
    return await res.json();
  },

  /**
   * Fetches the registered packages/modules catalog.
   */
  async listPackages() {
    const res = await fetch('/api/meta/packages', { headers: getAuthHeaders() });
    if (!res.ok) throw new Error(`Failed to fetch packages: ${res.statusText}`);
    return await res.json();
  },

  /**
   * Registers a new package / module in PostgreSQL _bos_meta_packages.
   */
  async registerPackage(pkg) {
    const res = await fetch('/api/meta/packages', {
      method: 'POST',
      headers: getAuthHeaders({ 'Content-Type': 'application/json' }),
      body: JSON.stringify(pkg),
    });
    const data = await res.json();
    if (!res.ok) throw new Error(data.message || 'Failed to register package');
    return data;
  },

  /**
   * Exports an installed module as PackageBundleIR JSON (manifest + objects).
   */
  async exportPackage(packageId) {
    if (!packageId) throw new Error('Package id is required');
    const res = await fetch(`/api/packages/${encodeURIComponent(packageId)}/export`, {
      headers: getAuthHeaders(),
    });
    const data = await res.json().catch(() => ({}));
    if (!res.ok) throw apiError(res, data, `Failed to export package '${packageId}'`);
    return data;
  },

  /**
   * Installs a PackageBundleIR into the active (or named) database.
   */
  async installPackage(bundle, { allowDestructive = false, database = null, dryRun = false } = {}) {
    if (!bundle?.manifest?.package_id) {
      throw new Error('Invalid package bundle: missing manifest.package_id');
    }
    const params = new URLSearchParams();
    if (allowDestructive) params.set('allow_destructive', 'true');
    if (dryRun) params.set('dry_run', 'true');
    if (database) params.set('db', database);
    const qs = params.toString();
    const res = await fetch(`/api/packages/install${qs ? `?${qs}` : ''}`, {
      method: 'POST',
      headers: getAuthHeaders({ 'Content-Type': 'application/json' }),
      body: JSON.stringify(bundle),
    });
    const data = await res.json().catch(() => ({}));
    if (!res.ok) throw apiError(res, data, data.message || 'Package install failed');
    return data;
  },

  /** Patch-bump semver (1.0.0 → 1.0.1). */
  bumpPatchVersion(version) {
    const parts = String(version || '0.0.0')
      .split('.')
      .map((n) => parseInt(n, 10) || 0);
    while (parts.length < 3) parts.push(0);
    parts[2] += 1;
    return parts.join('.');
  },

  /**
   * Studio Ship update (Milestone 7c): Apply buffers → export catalog bundle →
   * patch-bump version → install dry-run → install. Distinct from Apply-to-node.
   */
  async shipPackageUpdate(scripts, packageName = 'bos.app', { allowDestructive = false } = {}) {
    const pkg = packageName || 'bos.app';
    const apply = await this.applyScripts(scripts, pkg, { allowDestructive });
    let bundle;
    try {
      bundle = await this.exportPackage(pkg);
    } catch (err) {
      const message = err?.message || String(err);
      throw new Error(`Ship update: export after apply failed for '${pkg}': ${message}`);
    }
    const fromVersion = bundle?.manifest?.version || '0.0.0';
    const toVersion = this.bumpPatchVersion(fromVersion);
    bundle.manifest = { ...bundle.manifest, version: toVersion };
    const preview = await this.installPackage(bundle, { allowDestructive, dryRun: true });
    if (preview?.status === 'preview_blocked') {
      const err = new Error(preview.message || 'Ship update preview blocked');
      err.preview = preview;
      throw err;
    }
    const installed = await this.installPackage(bundle, { allowDestructive, dryRun: false });
    return {
      applied: apply,
      from_version: fromVersion,
      to_version: toVersion,
      preview,
      installed,
      message: `Shipped ${pkg} ${fromVersion} → ${toVersion}`,
    };
  },

  /**
   * Downloads an exported package bundle as a JSON file in the browser.
   */
  downloadPackageBundle(bundle, filename) {
    const id = bundle?.manifest?.package_id || 'module';
    const ver = bundle?.manifest?.version || '0.0.0';
    const name = filename || `${id}-v${ver}.bos-module.json`;
    const blob = new Blob([JSON.stringify(bundle, null, 2)], { type: 'application/json' });
    const url = URL.createObjectURL(blob);
    const a = document.createElement('a');
    a.href = url;
    a.download = name;
    document.body.appendChild(a);
    a.click();
    a.remove();
    URL.revokeObjectURL(url);
    return name;
  },

  /**
   * Registers a new meta-object in PostgreSQL _bos_meta_objects.
   */
  async registerMetaObject(obj) {
    const res = await fetch('/api/meta/objects', {
      method: 'POST',
      headers: getAuthHeaders({ 'Content-Type': 'application/json' }),
      body: JSON.stringify(obj),
    });
    const data = await res.json();
    if (!res.ok) throw new Error(data.message || 'Failed to register meta-object');
    return data;
  },

  /**
   * Assigns or clears a feature on an existing meta-object.
   */
  async assignObjectFeature(name, feature) {
    const res = await fetch(`/api/meta/objects/${encodeURIComponent(name)}/feature`, {
      method: 'POST',
      headers: getAuthHeaders({ 'Content-Type': 'application/json' }),
      body: JSON.stringify({ feature: feature || null }),
    });
    const data = await res.json().catch(() => ({}));
    if (!res.ok) throw new Error(data.message || 'Failed to assign feature');
    return data;
  },

  /**
   * Canonical object kinds, table types, and page types from the compiler.
   * Callers must surface a failure. There is no local fallback list.
   */
  async listKinds() {
    const res = await fetch('/api/meta/kinds', { headers: getAuthHeaders() });
    const data = await res.json().catch(() => ({}));
    if (!res.ok) throw new Error(data.message || 'Could not load object kinds');
    if (!Array.isArray(data.kinds) || !data.kinds.length) {
      throw new Error('Object kind catalog was empty');
    }
    return data;
  },

  /**
   * Fetches details of a specific meta-object with in-memory TTL caching.
   */
  async getMetaObject(name) {
    if (!name) throw new Error("Meta-object name is required");
    const key = name.toLowerCase();
    const cached = _metaObjectCache.get(key);
    if (cached && Date.now() - cached.timestamp < CACHE_TTL_MS) {
      return cached.data;
    }

    const res = await fetch(`/api/meta/objects/${encodeURIComponent(name)}`, { headers: getAuthHeaders() });
    if (!res.ok) throw new Error(`Meta-object '${name}' not found`);
    const data = await res.json();
    _metaObjectCache.set(key, { data, timestamp: Date.now() });
    return data;
  },

  /**
   * Safely parses JSON responses while preserving plain-text 4xx/5xx error bodies.
   */
  async parseResponsePayload(res) {
    const raw = await res.text();
    try {
      return raw ? JSON.parse(raw) : {};
    } catch {
      return {
        success: false,
        status: "error",
        message: raw || `HTTP ${res.status} ${res.statusText || ""}`.trim(),
      };
    }
  },

  /**
   * Compiles a BOS-Script without applying it to the database.
   */
  async compileScript(script, packageName = 'bos.app') {
    const pkg = packageName || 'bos.app';
    const res = await fetch('/api/script/compile', {
      method: 'POST',
      headers: getAuthHeaders({ 'Content-Type': 'application/json' }),
      body: JSON.stringify({ script: String(script || ''), package_name: pkg, apply: false }),
    });
    const data = await this.parseResponsePayload(res);
    if (!res.ok) throw new Error(data.message || data.error || 'Script compilation failed');
    return data;
  },

  /**
   * Compiles and atomically applies migrations to PostgreSQL.
   */
  async applyScript(script, packageName = 'bos.app', { allowDestructive = false } = {}) {
    const pkg = packageName || 'bos.app';
    const res = await fetch('/api/script/apply', {
      method: 'POST',
      headers: getAuthHeaders({ 'Content-Type': 'application/json' }),
      body: JSON.stringify({ script: String(script || ''), package_name: pkg, apply: true, allow_destructive: allowDestructive }),
    });
    const data = await this.parseResponsePayload(res);
    if (!res.ok) throw apiError(res, data, 'Failed to apply schema changes to PostgreSQL');
    return data;
  },

  /**
   * Studio Apply to node: live source apply (not a signed .bospkg ship).
   * Multi-file via `scripts[]` joined server-side.
   */
  async applyScripts(scripts, packageName = 'bos.app', { allowDestructive = false } = {}) {
    const pkg = packageName || 'bos.app';
    const list = (Array.isArray(scripts) ? scripts : [scripts])
      .map((s) => String(s || '').trim())
      .filter(Boolean);
    if (!list.length) throw new Error('No package sources to apply');
    const res = await fetch('/api/script/apply', {
      method: 'POST',
      headers: getAuthHeaders({ 'Content-Type': 'application/json' }),
      body: JSON.stringify({
        script: list[0],
        scripts: list.slice(1),
        package_name: pkg,
        apply: true,
        allow_destructive: allowDestructive,
      }),
    });
    const data = await this.parseResponsePayload(res);
    if (!res.ok) throw apiError(res, data, 'Failed to apply package sources to node');
    return data;
  },

  /**
   * Architecture republish: export catalog → /api/packages/install (artifact path).
   */
  async republishPackage(packageId, { allowDestructive = false, dryRun = false } = {}) {
    if (!packageId) throw new Error('Package id is required');
    const bundle = await this.exportPackage(packageId);
    return this.installPackage(bundle, { allowDestructive, dryRun });
  },

  /**
   * Fetches physical table schema for Datasheet / Table Designer.
   */
  async getEntitySchema(table) {
    const res = await fetch(`/api/entities/${encodeURIComponent(table)}/schema`, { headers: getAuthHeaders() });
    if (!res.ok) throw new Error(`Failed to load schema for '${table}'`);
    return await res.json();
  },

  /**
   * Fetches table field schema for Monaco IntelliSense (via meta-objects catalog or entity schema).
   */
  async getTableSchema(table) {
    try {
      const meta = await this.getMetaObject(table);
      if (meta && Array.isArray(meta.fields) && meta.fields.length > 0) {
        return {
          fields: meta.fields.map((f) => ({
            name: f.field_name || f.name || f.column_name,
            caption: f.caption || '',
            data_type: f.field_type || f.data_type || f.sql_type || 'any',
            is_primary_key: Boolean(f.is_primary_key),
            is_flow_field: Boolean(f.is_flowfield || f.is_flow_field),
          })),
        };
      }
      if (meta?.definition?.columns && Array.isArray(meta.definition.columns) && meta.definition.columns.length > 0) {
        return {
          fields: meta.definition.columns.map((c) => ({
            name: c.name || c.sql_name,
            caption: c.caption || '',
            data_type: c.data_type || c.sql_type || 'any',
            is_primary_key: Boolean(c.is_primary_key),
            is_flow_field: false,
          })),
        };
      }
    } catch {
      // Fall back to entity schema
    }
    return await this.getEntitySchema(table);
  },

  /**
   * Fetches live table records for the Access Datasheet grid.
   */
  async getEntities(table, { limit = 50, offset = 0, filter = null, sort = null } = {}) {
    const params = new URLSearchParams();
    params.set('limit', limit.toString());
    params.set('offset', offset.toString());
    if (filter) params.set('filter', filter);
    if (sort) params.set('sort', sort);

    const res = await fetch(`/api/entities/${encodeURIComponent(table)}?${params.toString()}`, { headers: getAuthHeaders() });
    if (!res.ok) throw new Error(`Failed to fetch records for '${table}'`);
    const totalCount = res.headers.get('x-total-count');
    const data = await res.json();

    return {
      records: Array.isArray(data) ? data : data.records || [],
      total: totalCount ? parseInt(totalCount, 10) : (Array.isArray(data) ? data.length : 0),
    };
  },

  /**
   * Inserts a record in the Datasheet grid.
   */
  async createEntity(table, payload) {
    const res = await fetch(`/api/entities/${encodeURIComponent(table)}`, {
      method: 'POST',
      headers: getAuthHeaders({ 'Content-Type': 'application/json' }),
      body: JSON.stringify(payload),
    });
    const data = await res.json();
    if (!res.ok) throw new Error(data.message || 'Insert failed');
    return data;
  },

  /**
   * Updates an existing record in the Datasheet grid.
   */
  async updateEntity(table, id, payload) {
    const res = await fetch(`/api/entities/${encodeURIComponent(table)}/${encodeURIComponent(id)}`, {
      method: 'PATCH',
      headers: getAuthHeaders({ 'Content-Type': 'application/json' }),
      body: JSON.stringify(payload),
    });
    const data = await res.json();
    if (!res.ok) throw apiError(res, data, 'Update failed');
    return data;
  },

  /**
   * Deletes a record from the Datasheet grid.
   */
  async deleteEntity(table, id) {
    const res = await fetch(`/api/entities/${encodeURIComponent(table)}/${encodeURIComponent(id)}`, {
      method: 'DELETE',
      headers: getAuthHeaders(),
    });
    if (!res.ok) {
      const data = await res.json().catch(() => ({}));
      throw new Error(data.message || 'Delete failed');
    }
    return true;
  },

  /**
   * Executes a registered QBE query against live PostgreSQL tables.
   */
  async runQuery(name, limit = 100) {
    const res = await fetch('/api/queries/run', {
      method: 'POST',
      headers: getAuthHeaders({ 'Content-Type': 'application/json' }),
      body: JSON.stringify({ query_name: name, limit }),
    });
    const data = await res.json();
    if (!res.ok) throw new Error(data.message || data.error || 'Query execution failed');
    return data;
  },

  /**
   * Executes a codeunit procedure inside the QuickJS sandbox.
   */
  async runCodeunit(name, method, params = {}) {
    const res = await fetch(`/api/codeunits/${encodeURIComponent(name)}/run`, {
      method: 'POST',
      headers: getAuthHeaders({ 'Content-Type': 'application/json' }),
      body: JSON.stringify({ method, params }),
    });
    const data = await res.json();
    if (!res.ok) throw new Error(data.message || 'Procedure execution failed');
    return data;
  },

  async deleteMetaObject(name, { allowDestructive = false, dryRun = false, packageName = "" } = {}) {
    const params = new URLSearchParams();
    if (allowDestructive) params.set("allow_destructive", "true");
    if (dryRun) params.set("dry_run", "true");
    if (packageName) params.set("package", packageName);
    const res = await fetch(`/api/meta/objects/${encodeURIComponent(name)}?${params}`, {
      method: "DELETE",
      headers: getAuthHeaders(),
    });
    const data = await res.json().catch(() => ({}));
    if (!res.ok && res.status !== 409) throw apiError(res, data, "Delete failed");
    return data;
  },

  async runObject(type, name, definition = {}) {
    const headers = getAuthHeaders({ "Content-Type": "application/json" });
    const enc = encodeURIComponent(name);
    const send = async (url, body) => {
      const res = await fetch(url, {
        method: body === undefined ? "GET" : "POST",
        headers,
        body: body === undefined ? undefined : JSON.stringify(body),
      });
      const data = await res.json().catch(() => ({}));
      if (!res.ok) throw apiError(res, data, "Run failed");
      return data;
    };
    switch (type) {
      case "page":
        window.location.hash = `#/${name}`;
        return { opened: name };
      case "codeunit":
        return send(`/api/codeunits/${enc}/run`, {
          method: definition.method || "execute",
          params: definition.params || {},
        });
      case "query":
        return send(`/api/queries/${enc}/run`, {});
      case "view":
        return send(`/api/views/${enc}`);
      case "report":
        return send(`/api/v1/reports/${enc}/execute`, {});
      case "job":
        return send("/api/jobs/enqueue", {
          job_type: "scheduled",
          codeunit_name: definition.codeunit,
          method_name: definition.procedure,
          payload: {},
        });
      case "wasmplugin":
        return send(`/api/wasm/${enc}/execute`, {
          export: Array.isArray(definition.exports) ? definition.exports[0] : "run",
          params: [],
        });
      default:
        return send(`/api/meta/objects/${enc}`);
    }
  },
};
