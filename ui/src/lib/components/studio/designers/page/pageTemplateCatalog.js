/**
 * BOS Ready-Made Page Template & Archetype Catalog
 *
 * Provides a structured collection of enterprise login templates,
 * modern role centers, assisted wizards, master-detail worklists,
 * documents, and standard CRUD page archetypes.
 *
 * Built-ins live in PAGE_TEMPLATES. User imports/overrides merge via listPageTemplates().
 */

import { loadUserTemplates } from './userPageTemplates.js';


import { PAGE_CATEGORIES, PAGE_TEMPLATES } from './pageTemplatesData.js';
export { PAGE_CATEGORIES, PAGE_TEMPLATES };

/**
 * Built-in + user templates. User entries with the same id override built-ins.
 */
export function listPageTemplates() {
  const byId = new Map(
    PAGE_TEMPLATES.map((t) => [t.id, { ...t, userOwned: false }])
  );
  for (const u of loadUserTemplates()) {
    byId.set(u.id, { ...u, userOwned: true });
  }
  return [...byId.values()];
}

export function matchesPageType(templateType, targetType, template = null) {
  const normTarget = String(targetType || "").trim().toLowerCase();
  if (!normTarget) return true;
  if (Array.isArray(templateType)) {
    return templateType.some((tp) => matchesPageType(tp, targetType, template));
  }
  const normT = String(templateType || "").trim().toLowerCase();
  if (normT === normTarget) return true;
  if (normTarget === "dialog" && (normT === "standarddialog" || normT === "confirmationdialog")) return true;
  if (template?.supportedPageTypes?.some((st) => String(st).toLowerCase() === normTarget)) return true;
  return false;
}

/**
 * Identifies template objects and login experience templates.
 * Templates must only be available under Page Designer and never in the Object Designer catalog.
 */
export function isTemplateObject(obj) {
  if (!obj) return false;
  if (obj.isTemplate === true) return true;
  const name = String(obj.name || obj.object_name || "").toLowerCase();
  const subType = String(obj.sub_type || "").toLowerCase();
  const feat = String(obj.feature || obj.definition?.feature || "").toLowerCase();

  const caption = String(obj.caption || "").toLowerCase();

  if (subType === "template" || subType === "pagetemplate") return true;
  if (name === "logintemplates") return true;
  if (feat === "logintemplates" || feat.includes("loginexperience") || feat.includes("login experience")) return true;
  if (name.includes("loginexperience") || caption.includes("login experience")) return true;

  const knownTemplates = [
    "gradienthublogin",
    "vibrantgradienthublogin",
    "classboxmintpurplesplit",
    "workspace3ddashboardsplit",
    "thinkeravatarsplit",
    "pastelclaymascotlogin",
    "animecompanionclaylogin",
    "splitherologin",
    "glassmorphismlogin",
    "multitenantdomainlogin",
    "mfaotpstepuplogin",
    "kioskpinlockscreen",
    "passkeywebauthnlogin",
    "finngerfintechlogin",
    "minimalistsaascardlogin",
    "zerotrustgatewaylogin",
    "developerconsoledarklogin",
    "creativestudiosplitlogin",
    "publicsectordigitalidgateway",
    "untitleduisplitmockuplogin",
    "payoneerfintechcalmlogin",
    "smartidentifierhrdlogin",
    "documentcheckouttemplate",
    "executivedashboardtemplate",
    "kanbanpipelinetemplate",
    "setupwizardtemplate",
    "splitmasterdetailworklist"
  ];
  return knownTemplates.includes(name);
}

export function getTemplatesForPageType(pageType) {
  const all = listPageTemplates();
  if (!pageType) return all;
  return all.filter((t) => matchesPageType(t.pageType, pageType, t));
}

export function getTemplateById(id) {
  return listPageTemplates().find((t) => t.id === id) || null;
}

export function generatePageSource(template, targetPageName, targetPageType = null) {
  if (!template || !template.source) return '';
  const pageName = targetPageName && targetPageName.trim() ? targetPageName.trim() : (template.defaultPageName || 'NewPage');
  let src = template.source.replace(/^page\s+\w+\s*\{/m, `page ${pageName} {`);
  if (targetPageType) {
    src = src.replace(/pageType\s*=\s*\w+;/i, `pageType = ${targetPageType};`);
  }
  return src;
}

function propString(block, name) {
  const re = new RegExp(`${name}\\s*=\\s*"([^"]*)"`, 'i');
  const m = block.match(re);
  return m ? m[1] : null;
}

function propBool(block, name) {
  const re = new RegExp(`${name}\\s*=\\s*(true|false)\\b`, 'i');
  const m = block.match(re);
  if (!m) return null;
  return m[1].toLowerCase() === 'true';
}

/** Unquoted assignment value (expressions like showWhen = page.authMode == "Magic"). */
function propExpr(block, name) {
  const re = new RegExp(`${name}\\s*=\\s*([^;\\n]+)`, 'i');
  const m = block.match(re);
  return m ? m[1].trim() : null;
}

function stripComments(src) {
  return String(src || '')
    .replace(/\/\/[^\n]*/g, '')
    .replace(/\/\*[\s\S]*?\*\//g, '');
}

function firstBraceBlock(src, startIdx) {
  const open = src.indexOf('{', startIdx);
  if (open < 0) return null;
  let depth = 0;
  for (let i = open; i < src.length; i++) {
    const ch = src[i];
    if (ch === '{') depth += 1;
    else if (ch === '}') {
      depth -= 1;
      if (depth === 0) return src.slice(open + 1, i);
    }
  }
  return null;
}

function collectNamedBlocks(body, kind) {
  const out = [];
  const re = new RegExp(`\\b${kind}\\s*\\(([^)]+)\\)`, 'gi');
  let m;
  while ((m = re.exec(body))) {
    const name = m[1].trim();
    const block = firstBraceBlock(body, m.index + m[0].length) || '';
    out.push({ kind, name, block, caption: propString(block, 'caption') || name });
  }
  return out;
}

/**
 * Structure preview derived from template BOS source.
 * The picker Visual Preview uses this so Apply cannot diverge from what the user inspected.
 */
export function extractTemplatePreview(source) {
  const src = stripComments(source);
  const pageType = (src.match(/pageType\s*=\s*(\w+)/i) || [])[1] || 'Card';
  const caption = propString(src, 'caption') || 'Page';
  const instructionalText = propString(src, 'instructionalText');
  const showHeader = propBool(src, 'showHeader');
  const showFooter = propBool(src, 'showFooter');

  const layoutMatch = src.match(/\blayout\s*\{/i);
  const actionsMatch = src.match(/\bactions\s*\{/i);
  const layoutBody = layoutMatch ? firstBraceBlock(src, layoutMatch.index + layoutMatch[0].length - 1) || '' : '';
  const actionsBody = actionsMatch ? firstBraceBlock(src, actionsMatch.index + actionsMatch[0].length - 1) || '' : '';

  const cards = collectNamedBlocks(layoutBody, 'card').map((c) => ({
    name: c.name,
    caption: c.caption,
    instructionalText: propString(c.block, 'instructionalText'),
    fields: collectNamedBlocks(c.block, 'field').map((f) => ({
      name: f.name,
      caption: f.caption,
      showCaption: propBool(f.block, 'showCaption') !== false,
      placeholder: propString(f.block, 'placeholder')
    }))
  }));

  const repeaters = collectNamedBlocks(layoutBody, 'repeater').map((r) => ({
    name: r.name,
    caption: r.caption || r.name,
    columns: collectNamedBlocks(r.block, 'field').map((f) => ({
      name: f.name,
      caption: propString(f.block, 'caption') || f.name,
    }))
  }));

  const groups = collectNamedBlocks(layoutBody, 'group').map((g) => ({
    name: g.name,
    caption: propString(g.block, 'caption') || g.name,
    instructionalText: propString(g.block, 'instructionalText'),
    fields: collectNamedBlocks(g.block, 'field').map((f) => ({
      name: f.name,
      caption: propString(f.block, 'caption') || f.name,
      required: propBool(f.block, 'required') === true,
      placeholder: propString(f.block, 'placeholder')
    }))
  }));

  const headlines = collectNamedBlocks(layoutBody, 'headline').map((h) => ({
    name: h.name,
    caption: propString(h.block, 'caption') || h.name,
    instructionalText: propString(h.block, 'instructionalText')
  }));

  // Body nodes in source order so the picker matches Apply top-to-bottom.
  const bodyNodes = [];
  const nodeRe = /\b(label|field|action|card|flex|repeater|group|headline|usercontrol)\s*\(([^)]+)\)/gi;
  let nm;
  const seenFlex = new Set();
  while ((nm = nodeRe.exec(layoutBody))) {
    const kind = nm[1].toLowerCase();
    const name = nm[2].trim();
    const block = firstBraceBlock(layoutBody, nm.index + nm[0].length) || '';
    if (kind === 'flex') {
      // Only emit a provider row when nested layout actions live directly in this flex.
      if (seenFlex.has(name.toLowerCase())) continue;
      seenFlex.add(name.toLowerCase());
      const nestedActions = collectNamedBlocks(block, 'action').map((a) => ({
        name: a.name,
        caption: a.caption,
        icon: propString(a.block, 'icon'),
        variant: propString(a.block, 'variant') || 'secondary',
        fullWidth: propBool(a.block, 'fullWidth') === true,
        iconPosition: propString(a.block, 'iconPosition')
      }));
      // Only leaf action rows (ModeTabs / Providers). Skip wrappers that also hold labels or nested flex.
      const hasNestedFlex = /\bflex\s*\(/i.test(block);
      const hasLabel = /\blabel\s*\(/i.test(block);
      if (nestedActions.length >= 2 && !/column/i.test(name) && !hasNestedFlex && !hasLabel) {
        bodyNodes.push({ type: 'actionRow', actions: nestedActions });
      }
      continue;
    }
    if (kind === 'label') {
      bodyNodes.push({
        type: 'label',
        name,
        caption: propString(block, 'caption') || name,
        icon: propString(block, 'icon')
      });
      continue;
    }
    if (kind === 'headline') {
      const head = headlines.find((h) => h.name === name);
      if (head) bodyNodes.push({ type: 'headline', ...head });
      continue;
    }
    if (kind === 'repeater') {
      const rep = repeaters.find((r) => r.name === name);
      if (rep) bodyNodes.push({ type: 'repeater', ...rep });
      continue;
    }
    if (kind === 'group') {
      const grp = groups.find((g) => g.name === name);
      if (grp) bodyNodes.push({ type: 'group', ...grp });
      continue;
    }
    if (kind === 'field') {
      // Skip fields already listed under a card, group, or repeater block.
      const insideCard = cards.some((c) => c.fields.some((f) => f.name === name));
      const insideGroup = groups.some((g) => g.fields.some((f) => f.name === name));
      const insideRepeater = repeaters.some((r) => r.columns.some((c) => c.name === name));
      if (insideCard || insideGroup || insideRepeater) continue;
      // Default apply-preview mode is Password; hide Magic-only fields so preview matches the thumbnail.
      const when = propExpr(block, 'showWhen') || '';
      if (/Magic/i.test(when) && !/Password/i.test(when)) continue;
      bodyNodes.push({
        type: 'field',
        name,
        caption: propString(block, 'caption') || name,
        showCaption: propBool(block, 'showCaption') !== false,
        placeholder: propString(block, 'placeholder')
      });
      continue;
    }
    if (kind === 'action') {
      // Nested flex actions are rendered as actionRow; skip duplicates.
      if (bodyNodes.some((n) => n.type === 'actionRow' && n.actions.some((a) => a.name === name))) continue;
      const when = propExpr(block, 'showWhen') || '';
      if (/Magic/i.test(when) && !/Password/i.test(when)) continue;
      bodyNodes.push({
        type: 'action',
        name,
        caption: propString(block, 'caption') || name,
        icon: propString(block, 'icon'),
        variant: propString(block, 'variant') || 'secondary',
        fullWidth: propBool(block, 'fullWidth') === true,
        iconPosition: propString(block, 'iconPosition')
      });
      continue;
    }
    if (kind === 'usercontrol') {
      bodyNodes.push({
        type: 'label',
        name,
        caption: propString(block, 'caption') || name,
        icon: 'KeyRound'
      });
      continue;
    }
    if (kind === 'card') {
      const card = cards.find((c) => c.name === name);
      if (card) bodyNodes.push({ type: 'card', ...card });
    }
  }

  const hasSplit = /\bsplit\s*\(/i.test(layoutBody);
  const splitRatio = propString(layoutBody, 'ratio') || '5:7';
  const splitLeft = cards[0] || null;
  const splitRight = cards[1] || null;
  const topFields = collectNamedBlocks(layoutBody, 'field').map((f) => ({
    name: f.name,
    caption: f.caption,
    placeholder: propString(f.block, 'placeholder')
  }));

  const pageActions = collectNamedBlocks(actionsBody, 'action').map((a) => {
    const inFooter = propBool(a.block, 'inFooterBar');
    return {
      name: a.name,
      caption: a.caption,
      icon: propString(a.block, 'icon'),
      primary: propBool(a.block, 'primary') === true,
      inFooterBar: inFooter === null ? true : inFooter
    };
  });

  const isGradientHub =
    /GradientHub/i.test(src) ||
    /personal hub for clarity/i.test(src) ||
    /vibrant-gradient-hub/i.test(src);

  const isClassBoxSplit =
    /ClassBox/i.test(src) ||
    /classbox-form/i.test(src) ||
    /classbox-brand-purple/i.test(src);

  const isWorkspaceBlueSplit =
    /WorkspaceSplit/i.test(src) ||
    /workspace-blue-hero/i.test(src) ||
    /workspace-form/i.test(src);

  const isThinkerAvatarSplit =
    /ThinkerAvatar/i.test(src) ||
    /thinker-avatar-hero/i.test(src) ||
    /thinker-form/i.test(src);

  const isPastelClayMascot =
    /PastelClay/i.test(src) ||
    /pastel-clay-card/i.test(src);

  const isAnimeClayCompanion =
    /AnimeClay/i.test(src) ||
    /anime-clay-card/i.test(src);

  return {
    pageType,
    caption,
    instructionalText,
    showHeader: showHeader !== false,
    showFooter: showFooter !== false,
    hasSplit,
    splitRatio,
    splitLeft,
    splitRight,
    isGradientHub,
    isClassBoxSplit,
    isWorkspaceBlueSplit,
    isThinkerAvatarSplit,
    isPastelClayMascot,
    isAnimeClayCompanion,
    heroSubtitle: "You can easily",
    heroTitle: "Get access your personal hub for clarity and productivity",
    bodyNodes,
    fields: topFields,
    cards,
    repeaters,
    groups,
    headlines,
    footerActions: showFooter === false ? [] : pageActions.filter((a) => a.inFooterBar),
    hideDialogChrome: showFooter === false && showHeader === false
  };
}
