/**
 * Lucide icon registry for pages and the designer's icon picker.
 * Icons resolve from a single lazy-loaded curated icon-pack chunk so Vite builds
 * stay fast without thousands of per-icon split files.
 * Keeps `icons.js` pure JS so Node test suites can import it directly.
 */
const cache = new Map();
let packPromise = null;

/** Canonical alias dictionary for upstream Lucide renames and backward compatibility */
export const ALIASES = {
  home: "house",
  "alert-triangle": "triangle-alert",
  "alert-circle": "circle-alert",
  "alert-octagon": "octagon-alert",
  "help-circle": "circle-question-mark",
  sliders: "sliders-horizontal",
  filter: "funnel",
  "edit-3": "pencil",
  "edit-2": "pencil",
  edit: "pencil",
  "more-horizontal": "ellipsis",
  "more-vertical": "ellipsis-vertical",
  "bar-chart-4": "chart-bar",
  "bar-chart-3": "chart-bar",
  "bar-chart-2": "chart-bar",
  "bar-chart": "chart-bar",
  "pie-chart": "chart-pie",
  "gantt-chart": "chart-gantt",
  fingerprint: "fingerprint-pattern",
  "arrow-right-left": "arrow-left-right",
  "check-circle-2": "circle-check-big",
  "check-circle": "circle-check",
  "plus-circle": "circle-plus",
  "x-circle": "circle-x",
  "x-octagon": "octagon-x",
  "settings-2": "settings-2",
  "file-code": "file-code-2",
  "code-2": "code-xml",
  unlock: "lock-open",
  sidebar: "panel-left",
};

const CANONICAL_ICONS = [
  "activity",
  "archive",
  "arrow-down",
  "arrow-left",
  "arrow-left-right",
  "arrow-right",
  "arrow-up",
  "arrow-up-down",
  "at-sign",
  "award",
  "badge-check",
  "badge-percent",
  "ban",
  "banknote",
  "barcode",
  "bell",
  "book-open",
  "bookmark",
  "bot",
  "boxes",
  "briefcase",
  "building",
  "building-2",
  "calculator",
  "calendar",
  "calendar-days",
  "chart-bar",
  "chart-gantt",
  "chart-pie",
  "check",
  "check-check",
  "chevron-down",
  "chevron-left",
  "chevron-right",
  "chevron-up",
  "chevrons-left",
  "chevrons-right",
  "chevrons-up-down",
  "circle-alert",
  "circle-check",
  "circle-check-big",
  "circle-dot",
  "circle-minus",
  "circle-plus",
  "circle-question-mark",
  "circle-x",
  "clipboard-check",
  "clipboard-list",
  "clock",
  "cloud",
  "code",
  "code-xml",
  "coins",
  "columns-3",
  "compass",
  "copy",
  "corner-down-right",
  "cpu",
  "credit-card",
  "database",
  "dollar-sign",
  "download",
  "ellipsis",
  "ellipsis-vertical",
  "external-link",
  "eye",
  "eye-off",
  "factory",
  "file",
  "file-check",
  "file-code",
  "file-code-2",
  "file-spreadsheet",
  "file-text",
  "filter-x",
  "fingerprint-pattern",
  "flag",
  "folder",
  "folder-open",
  "funnel",
  "gift",
  "globe",
  "graduation-cap",
  "hammer",
  "hash",
  "heart",
  "history",
  "hourglass",
  "house",
  "id-card",
  "inbox",
  "info",
  "kanban",
  "key",
  "key-round",
  "key-square",
  "landmark",
  "layers",
  "layout-grid",
  "life-buoy",
  "link-2",
  "list",
  "lock",
  "lock-keyhole",
  "lock-open",
  "log-in",
  "log-out",
  "mail",
  "map-pin",
  "maximize-2",
  "menu",
  "message-square",
  "minimize-2",
  "minus",
  "monitor",
  "moon",
  "navigation",
  "octagon-alert",
  "octagon-x",
  "package",
  "package-check",
  "package-open",
  "package-plus",
  "package-x",
  "panel-left",
  "panel-right",
  "paperclip",
  "pause",
  "pencil",
  "percent",
  "phone",
  "play",
  "plus",
  "printer",
  "qr-code",
  "receipt",
  "refresh-cw",
  "rocket",
  "rotate-ccw",
  "rotate-cw",
  "save",
  "scale",
  "scan",
  "scan-barcode",
  "search",
  "send",
  "server",
  "settings",
  "settings-2",
  "shield",
  "shield-alert",
  "shield-check",
  "shield-off",
  "shopping-bag",
  "shopping-cart",
  "sliders-horizontal",
  "sliders-vertical",
  "smartphone",
  "sparkles",
  "square",
  "square-check",
  "star",
  "store",
  "sun",
  "table",
  "tag",
  "tags",
  "terminal",
  "timer",
  "trash",
  "trash-2",
  "trending-down",
  "trending-up",
  "triangle-alert",
  "truck",
  "upload",
  "user",
  "user-check",
  "user-cog",
  "user-minus",
  "user-plus",
  "user-x",
  "users",
  "wallet",
  "warehouse",
  "wifi",
  "wrench",
  "x",
  "zap",
];

const CANONICAL_SET = new Set(CANONICAL_ICONS);

/** Convert PascalCase, camelCase or snake_case string to Lucide-compliant kebab-case */
export function toKebab(str) {
  if (!str) return "";
  return String(str)
    .trim()
    .replace(/([a-z])([A-Z])/g, "$1-$2")
    .replace(/([a-zA-Z])([0-9]+)/g, "$1-$2")
    .replace(/_/g, "-")
    .toLowerCase();
}

/** Every available icon name (kebab-case, as written in `.bos`: `icon = "truck"`). */
export const ICON_NAMES = Object.freeze(
  Array.from(new Set([...CANONICAL_ICONS, ...Object.keys(ALIASES)])).sort()
);

function resolveCanonical(name) {
  if (!name) return "";
  const n = toKebab(name);
  const canonical = ALIASES[n] || n;
  return CANONICAL_SET.has(canonical) ? canonical : "";
}

export function hasIcon(name) {
  return Boolean(resolveCanonical(name));
}

function getIconPack() {
  if (!packPromise) {
    packPromise = import("./icon-pack.js").catch((err) => {
      packPromise = null;
      throw err;
    });
  }
  return packPromise;
}

/** Resolves to the icon component, or `null` for an unknown name. */
export function loadIcon(name) {
  const canonical = resolveCanonical(name);
  if (!canonical) return Promise.resolve(null);
  if (cache.has(canonical)) return cache.get(canonical);

  const p = getIconPack()
    .then((m) => m.ICON_MAP?.[canonical] ?? null)
    .catch((err) => {
      console.warn(`[Icon Registry] Failed to load icon "${name}":`, err?.message);
      cache.delete(canonical);
      return null;
    });
  cache.set(canonical, p);
  return p;
}
