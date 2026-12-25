/**
 * Browser-local user page templates (import / export / save-as).
 * Built-in catalog stays in pageTemplateCatalog.js; user entries override same ids.
 */

export const USER_TEMPLATE_FORMAT = 'bos.page-template';
export const USER_TEMPLATE_VERSION = 1;
const STORAGE_KEY = 'bos.studio.userPageTemplates.v1';

const REQUIRED = ['id', 'title', 'category', 'pageType', 'archetype', 'description', 'source'];

function storage() {
  try {
    if (typeof localStorage === 'undefined') return null;
    return localStorage;
  } catch {
    return null;
  }
}

function slugify(value) {
  const s = String(value || '')
    .trim()
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, '-')
    .replace(/^-+|-+$/g, '');
  return s || `template-${Date.now().toString(36)}`;
}

export function validateTemplate(raw) {
  if (!raw || typeof raw !== 'object') return { ok: false, error: 'Template must be an object' };
  for (const key of REQUIRED) {
    if (!raw[key] || (typeof raw[key] === 'string' && !raw[key].trim())) {
      return { ok: false, error: `Missing required field: ${key}` };
    }
  }
  if (!Array.isArray(raw.highlights)) {
    return { ok: false, error: 'highlights must be an array' };
  }
  if (!/^page\s+\w+\s*\{/m.test(raw.source)) {
    return { ok: false, error: 'source must start with `page Name {`' };
  }
  return { ok: true };
}

export function normalizeTemplate(raw, { userOwned = true } = {}) {
  const id = slugify(raw.id || raw.title);
  const pageMatch = String(raw.source || '').match(/^page\s+(\w+)\s*\{/m);
  const defaultPageName = raw.defaultPageName || pageMatch?.[1] || 'CustomPage';
  const pageType =
    raw.pageType ||
    (String(raw.source).match(/pageType\s*=\s*(\w+)/i) || [])[1] ||
    'Card';
  const out = {
    id,
    title: String(raw.title).trim(),
    category: String(raw.category || 'entity').trim(),
    pageType: String(pageType).trim(),
    archetype: String(raw.archetype || 'Custom Template').trim(),
    badge: raw.badge ? String(raw.badge) : userOwned ? 'Custom' : undefined,
    icon: String(raw.icon || 'Sparkles'),
    description: String(raw.description || raw.title).trim(),
    highlights: Array.isArray(raw.highlights) && raw.highlights.length
      ? raw.highlights.map(String)
      : ['Imported page template'],
    defaultPageName,
    source: String(raw.source).replace(/\r\n/g, '\n').trim(),
    userOwned: true
  };
  const check = validateTemplate(out);
  if (!check.ok) throw new Error(check.error);
  return out;
}

export function templateFromPageSource(source, meta = {}) {
  const text = String(source || '').trim();
  if (!text) throw new Error('Page source is empty');
  const name = (text.match(/^page\s+(\w+)\s*\{/m) || [])[1] || meta.defaultPageName || 'CustomPage';
  const pageType = (text.match(/pageType\s*=\s*(\w+)/i) || [])[1] || meta.pageType || 'Card';
  const caption = (text.match(/caption\s*=\s*"([^"]*)"/i) || [])[1] || name;
  return normalizeTemplate({
    id: meta.id || slugify(meta.title || name),
    title: meta.title || caption,
    category: meta.category || 'entity',
    pageType,
    archetype: meta.archetype || 'Saved from Page Designer',
    description: meta.description || `User template based on ${name}`,
    highlights: meta.highlights || ['Saved from current page', `pageType ${pageType}`],
    defaultPageName: name,
    icon: meta.icon || 'Sparkles',
    source: text
  });
}

export function loadUserTemplates() {
  const store = storage();
  if (!store) return [];
  try {
    const raw = store.getItem(STORAGE_KEY);
    if (!raw) return [];
    const parsed = JSON.parse(raw);
    const list = Array.isArray(parsed) ? parsed : parsed?.templates;
    if (!Array.isArray(list)) return [];
    return list.map((t) => normalizeTemplate(t)).filter(Boolean);
  } catch {
    return [];
  }
}

export function saveUserTemplates(list) {
  const store = storage();
  if (!store) throw new Error('localStorage is not available');
  const normalized = (list || []).map((t) => normalizeTemplate(t));
  store.setItem(STORAGE_KEY, JSON.stringify(normalized));
  return normalized;
}

export function upsertUserTemplate(template) {
  const next = normalizeTemplate(template);
  const list = loadUserTemplates().filter((t) => t.id !== next.id);
  list.push(next);
  saveUserTemplates(list);
  return next;
}

export function removeUserTemplate(id) {
  const list = loadUserTemplates().filter((t) => t.id !== id);
  saveUserTemplates(list);
  return list;
}

export function buildTemplatePack(templates) {
  return {
    format: USER_TEMPLATE_FORMAT,
    version: USER_TEMPLATE_VERSION,
    exportedAt: new Date().toISOString(),
    templates: (templates || []).map((t) => {
      const { userOwned: _u, ...rest } = t;
      return rest;
    })
  };
}

export function parseTemplatePack(input) {
  const text = typeof input === 'string' ? input.trim() : '';
  if (!text) throw new Error('Empty import file');

  // Plain .bos page source → single template
  if (/^page\s+\w+\s*\{/m.test(text) && !text.trimStart().startsWith('{')) {
    return [templateFromPageSource(text)];
  }

  let data;
  try {
    data = typeof input === 'object' && input ? input : JSON.parse(text);
  } catch {
    throw new Error('Import must be a .bos page or a bos.page-template JSON pack');
  }

  if (data.format && data.format !== USER_TEMPLATE_FORMAT) {
    throw new Error(`Unsupported format: ${data.format}`);
  }

  const list = Array.isArray(data) ? data : data.templates;
  if (!Array.isArray(list) || list.length === 0) {
    // Single template object
    if (data.source && data.id) return [normalizeTemplate(data)];
    throw new Error('Pack contains no templates');
  }
  return list.map((t) => normalizeTemplate(t));
}

export function downloadTemplatePack(templates, filename) {
  const pack = buildTemplatePack(templates);
  const blob = new Blob([JSON.stringify(pack, null, 2)], { type: 'application/json' });
  const url = URL.createObjectURL(blob);
  const a = document.createElement('a');
  a.href = url;
  a.download = filename || `bos-page-templates-${pack.templates.length}.json`;
  document.body.appendChild(a);
  a.click();
  a.remove();
  URL.revokeObjectURL(url);
  return pack;
}
