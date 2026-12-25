/**
 * Helper to build deeply-nested hierarchical action and report menu trees.
 * Supports:
 * 1. Arbitrary-depth action groups (group.parent hierarchy)
 * 2. Arbitrary-depth action children (action.items / action.children)
 * 3. Area-based sections (Page Processing, Navigation & Links, New Related, Custom Reports)
 * 4. Dynamic enabling/disabling, icons, shortcuts, and run callbacks
 * 5. Built-in section groups (e.g. Operations, Exports)
 */

/**
 * @typedef {Object} MenuItemNode
 * @property {string} [id]
 * @property {string} [name]
 * @property {string} caption
 * @property {any} [icon]
 * @property {string} [shortcut]
 * @property {string} [tooltip]
 * @property {boolean} [disabled]
 * @property {"item" | "header" | "separator"} [type]
 * @property {() => void} [run]
 * @property {MenuItemNode[]} [items]
 */

/**
 * Transforms raw child action items into structured MenuItemNode tree.
 * Recursively descends to arbitrary depth.
 */
export function transformActionChildren(rawItems, runAction, isEnabled, targetOf) {
  if (!Array.isArray(rawItems) || rawItems.length === 0) return undefined;

  return rawItems.map((raw) => {
    if (raw === "-" || raw?.type === "separator") {
      return { type: "separator" };
    }
    if (raw?.type === "header" || raw?.type === "caption" || raw?.type === "heading") {
      return { type: "header", caption: raw.caption || raw.label || raw.heading || "" };
    }

    const target = targetOf ? targetOf(raw) : raw;
    const enabled = isEnabled ? isEnabled(target) : !raw.disabled;
    const hasChildren = (Array.isArray(raw.items) && raw.items.length > 0) ||
                        (Array.isArray(raw.children) && raw.children.length > 0);
    const childList = raw.items || raw.children;

    return {
      id: raw.id || raw.name || raw.caption,
      name: raw.name,
      caption: raw.caption || raw.label || raw.name || "Action",
      icon: raw.icon || target?.icon,
      shortcut: raw.shortcut,
      tooltip: raw.tooltip,
      disabled: !enabled,
      run: () => {
        if (typeof raw.run === "function") {
          raw.run();
        } else if (typeof raw.action === "function") {
          raw.action();
        } else if (runAction) {
          runAction(raw);
        }
      },
      items: hasChildren ? transformActionChildren(childList, runAction, isEnabled, targetOf) : undefined
    };
  });
}

/**
 * Builds a complete hierarchical menu tree for Page Actions or Reports.
 *
 * @param {Object} options
 * @param {any[]} [options.actions] - Raw action list
 * @param {Array<{ heading: string, actions: any[] }>} [options.areaSections] - Actions grouped by area (e.g. Processing, Navigation, Creation)
 * @param {any[]} [options.actionGroups] - Action group definitions from meta.action_groups
 * @param {any[]} [options.builtInSections] - Standard operations/exports sections
 * @param {(action: any) => void} options.runAction - Action runner callback
 * @param {(action: any) => boolean} [options.isEnabled] - Action enabled check
 * @param {(action: any) => any} [options.targetOf] - Action target resolver
 * @returns {MenuItemNode[]} Structured menu items ready for recursive rendering
 */
export function buildActionMenuTree({
  actions = [],
  areaSections = [],
  actionGroups = [],
  builtInSections = [],
  runAction,
  isEnabled = () => true,
  targetOf = (a) => a
}) {
  const result = [];

  // Combine actions from areaSections if provided
  const combinedActionSources = [...areaSections];
  if (actions.length > 0) {
    combinedActionSources.push({ heading: "", actions });
  }

  // 1. Build a registry of all action groups
  /** @type {Map<string, { id: string, name: string, caption: string, icon: any, parent: string|null, area: string|null, childGroups: any[], childActions: any[] }>} */
  const groupRegistry = new Map();

  for (const g of actionGroups || []) {
    if (g.visible === false) continue;
    groupRegistry.set(g.name.toLowerCase(), {
      id: g.name,
      name: g.name,
      caption: g.caption || g.name,
      icon: g.icon,
      parent: g.parent ? g.parent.toLowerCase() : null,
      area: g.area || null,
      childGroups: [],
      childActions: []
    });
  }

  // Helper to convert a raw action into a node
  function createActionNode(raw) {
    const target = targetOf(raw);
    const enabled = isEnabled(target);
    const hasChildren = (Array.isArray(raw.items) && raw.items.length > 0) ||
                        (Array.isArray(raw.children) && raw.children.length > 0);
    const childList = raw.items || raw.children;

    return {
      id: raw.name,
      name: raw.name,
      caption: raw.caption || raw.name,
      icon: raw.icon || target?.icon,
      shortcut: raw.shortcut,
      tooltip: raw.tooltip,
      disabled: !enabled,
      run: () => runAction(raw),
      items: hasChildren ? transformActionChildren(childList, runAction, isEnabled, targetOf) : undefined
    };
  }

  // Process grouped actions by area
  const areaUnassignedMap = new Map();

  for (const source of combinedActionSources) {
    const heading = source.heading || "";
    if (!areaUnassignedMap.has(heading)) {
      areaUnassignedMap.set(heading, []);
    }
    const unassignedList = areaUnassignedMap.get(heading);

    for (const raw of source.actions || []) {
      const actionNode = createActionNode(raw);

      if (raw.group) {
        const gKey = raw.group.toLowerCase();
        let grp = groupRegistry.get(gKey);
        if (!grp) {
          // Auto-create implicit group
          grp = {
            id: raw.group,
            name: raw.group,
            caption: raw.group,
            icon: null,
            parent: null,
            area: raw.area || null,
            childGroups: [],
            childActions: []
          };
          groupRegistry.set(gKey, grp);
        }
        grp.childActions.push(actionNode);
      } else {
        unassignedList.push(actionNode);
      }
    }
  }

  // 2. Connect parent and child groups
  const rootGroups = [];
  for (const grp of groupRegistry.values()) {
    if (grp.parent && groupRegistry.has(grp.parent)) {
      groupRegistry.get(grp.parent).childGroups.push(grp);
    } else {
      rootGroups.push(grp);
    }
  }

  /**
   * Recursively convert an action group into a MenuItemNode submenu.
   */
  function convertGroupToSubmenu(grp) {
    const subItems = [];

    // Child actions first
    for (const a of grp.childActions) {
      subItems.push(a);
    }

    // Nested child groups (arbitrary depth)
    for (const childGrp of grp.childGroups) {
      subItems.push(convertGroupToSubmenu(childGrp));
    }

    return {
      id: grp.id,
      name: grp.name,
      caption: grp.caption,
      icon: grp.icon,
      items: subItems
    };
  }

  // 3. Render unassigned actions grouped by their area heading
  for (const [heading, list] of areaUnassignedMap.entries()) {
    if (list.length === 0) continue;

    if (result.length > 0) {
      result.push({ type: "separator" });
    }
    if (heading) {
      result.push({ type: "header", caption: heading });
    }
    result.push(...list);
  }

  // 4. Render root groups
  for (const rootGrp of rootGroups) {
    const hasItems = rootGrp.childActions.length > 0 || rootGrp.childGroups.length > 0;
    if (!hasItems) continue;

    if (result.length > 0) {
      result.push({ type: "separator" });
    }

    // If root group has child groups, render root group as a submenu to cleanly encapsulate hierarchy
    if (rootGrp.childGroups.length > 0) {
      result.push(convertGroupToSubmenu(rootGrp));
    } else {
      // Flat section with header
      result.push({ type: "header", caption: rootGrp.caption });
      result.push(...rootGrp.childActions);
    }
  }

  // 5. Append built-in sections (e.g. Operations, Exports)
  for (const section of builtInSections || []) {
    if (!section.items || section.items.length === 0) continue;

    if (result.length > 0) {
      result.push({ type: "separator" });
    }

    if (section.heading) {
      result.push({ type: "header", caption: section.heading });
    }

    for (const item of section.items) {
      const hasChildren = (Array.isArray(item.items) && item.items.length > 0) ||
                          (Array.isArray(item.children) && item.children.length > 0);
      const childList = item.items || item.children;

      result.push({
        id: item.id || item.caption,
        name: item.name,
        caption: item.caption,
        icon: item.icon,
        shortcut: item.shortcut,
        tooltip: item.tooltip,
        disabled: Boolean(item.disabled),
        run: item.run,
        items: hasChildren ? transformActionChildren(childList, runAction, isEnabled, targetOf) : undefined
      });
    }
  }

  return result;
}
