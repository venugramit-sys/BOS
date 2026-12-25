<script>
  /**
   * NavMenuDesigner.svelte (Svelte 5 Runes)
   * Interactive Visual Navigation Menu & Role-Tailored Navigation Hierarchy Designer
   * Bi-directionally synced with BOS-Script `navmenu` AST.
   */
  import { untrack } from "svelte";
  import { extractItems, ownText } from "./navMenuParse.js";
  import {
    ListFilter,
    Folder,
    FolderKanban,
    Plus,
    Trash2,
    Code2,
    Play,
    ChevronRight,
    ChevronDown,
    ArrowUp,
    ArrowDown,
    Layers,
    Layout,
    Shield,
    Users,
    Building2,
    Key,
    Settings,
    Database,
    Zap,
    Sparkles,
    CheckCircle2,
    Search,
    ExternalLink,
    Palette,
    Terminal,
    FileCode,
    Activity,
    Sliders,
    Eye,
    Check,
    AlertCircle,
    RotateCw,
  } from "lucide-svelte";
  import { Button, Input, Badge, Banner } from "$lib/bos-ui/index.js";
  import IconPicker from "./page/IconPicker.svelte";
  import Icon from "$lib/bos-ui/page-kit/Icon.svelte";
  import { toKebab } from "$lib/bos-ui/page-kit/icons.js";
  import MonacoFunctionModal from "../code-editor/MonacoFunctionModal.svelte";
  import { studioStore } from "../stores/studioStore.svelte.js";

  let {
    menuName = "",
    sourceCode = "",
    packageName = "bos.app",
    mode = $bindable("design"),
    isDirty = $bindable(false),
    onSourceChange = null,
    onJumpToCode = null,
  } = $props();

  let caption = $state("Enterprise Navigation");
  let role = $state("SUPER");
  let groups = $state([]);
  let brokenTargets = $derived.by(() => {
    const pages = new Set((studioStore.catalog || []).filter((o) => o.object_type === "page").map((o) => o.name || o.object_name));
    const missing = [];
    const walk = (items) => {
      for (const item of items || []) {
        if (item.page && pages.size && !pages.has(item.page)) missing.push(item.page);
        walk(item.items);
      }
    };
    for (const group of groups) walk(group.items || group.groups || [group]);
    return [...new Set(missing)];
  });
  let selectedId = $state(null);
  let statusBanner = $state(null);
  let isInternalSync = false;
  let lastParsedSource = "";

  // Live badge evaluation testing state
  let isTestingBadge = $state(false);
  let badgeTestResult = $state(null);

  // Monaco Modal State
  let monacoModalOpen = $state(false);
  let monacoModalType = $state("badge"); // "badge" | "action"
  let monacoModalTitle = $state("");
  let monacoModalDesc = $state("");
  let monacoInitialCode = $state("");

  function openActionMonaco() {
    if (!selectedElement) return;
    monacoModalType = "action";
    monacoModalTitle = `Edit Action Function: ${selectedElement.caption || selectedElement.name}`;
    monacoModalDesc = "Write full valid BOS-Script action function. If a Codeunit is referenced, it will be automatically extracted.";
    monacoInitialCode = selectedElement.actionScript || "";
    monacoModalOpen = true;
  }

  function openBadgeMonaco() {
    if (!selectedElement) return;
    monacoModalType = "badge";
    monacoModalTitle = `Edit Dynamic Badge Function: ${selectedElement.caption || selectedElement.name}`;
    monacoModalDesc = "Write full valid BOS-Script function returning an integer. If a Codeunit is referenced, it will be automatically extracted.";
    monacoInitialCode = selectedElement.badgeScript || "";
    monacoModalOpen = true;
  }

  function handleMonacoSave({ code, codeunit, method }) {
    if (!selectedElement) return;
    if (monacoModalType === "action") {
      selectedElement.actionScript = code;
      if (codeunit) {
        selectedElement.codeunit = codeunit;
        selectedElement.method = method || "";
      }
      selectedElement.targetType = code && code.trim() ? "script" : (selectedElement.page ? "page" : "script");
    } else {
      selectedElement.badgeScript = code;
      if (codeunit) {
        selectedElement.badgeCodeunit = codeunit;
        selectedElement.badgeMethod = method || "";
      }
      selectedElement.badgeType = code && code.trim() ? "script" : "static";
    }
    groups = [...groups];
    syncToSource();
  }

  // Styling section toggle
  let isStylingExpanded = $state(false);

  // Available pages & codeunits from live studio catalog
  let availablePages = $derived(
    (studioStore.catalog || [])
      .filter((o) => o.object_type === "page")
      .map((o) => o.name || o.object_name)
      .sort()
  );

  let availableCodeunits = $derived(
    (studioStore.catalog || [])
      .filter((o) => o.object_type === "codeunit")
      .map((o) => o.name || o.object_name)
      .sort()
  );

  // Quick color swatches for icon
  const ICON_COLOR_SWATCHES = [
    { label: "Default", value: "" },
    { label: "Indigo", value: "text-indigo-500 dark:text-indigo-400" },
    { label: "Emerald", value: "text-emerald-500 dark:text-emerald-400" },
    { label: "Sky", value: "text-sky-500 dark:text-sky-400" },
    { label: "Amber", value: "text-amber-500 dark:text-amber-400" },
    { label: "Rose", value: "text-rose-500 dark:text-rose-400" },
    { label: "Purple", value: "text-purple-500 dark:text-purple-400" },
  ];

  function toPascalCase(str) {
    if (!str) return "";
    return str
      .replace(/[^a-zA-Z0-9\s_-]/g, " ")
      .split(/[\s_-]+/)
      .filter(Boolean)
      .map((w) => w.charAt(0).toUpperCase() + w.slice(1))
      .join("");
  }

  function handleCaptionInput(e) {
    if (!selectedElement) return;
    const newCaption = e.target.value;
    selectedElement.caption = newCaption;
    const autoId = toPascalCase(newCaption);
    if (autoId) {
      selectedElement.name = autoId;
    }
    groups = [...groups];
    syncToSource();
  }

  function generateId(prefix = "item", name = "") {
    if (name) return `${prefix}_${name}`;
    return `${prefix}_${Math.random().toString(36).slice(2, 8)}`;
  }

  // Parse .bos source into structured reactive tree
  function parsePropString(str, propName) {
    const re = new RegExp(propName + '\\s*[:=]\\s*"((?:\\\\.|[^"\\\\])*)"');
    const m = str.match(re);
    if (!m) return "";
    try {
      return JSON.parse('"' + m[1] + '"');
    } catch {
      return m[1].replace(/\\"/g, '"').replace(/\\n/g, '\n').replace(/\\\\/g, '\\');
    }
  }

  function parseFromSource(src) {
    if (!src || !src.trim() || isInternalSync || src === lastParsedSource) return;
    lastParsedSource = src;

    const cap = parsePropString(src, "caption");
    if (cap) caption = cap;

    const rol = parsePropString(src, "role");
    if (rol) role = rol;

    function parseItemsFromBlock(body) {
      const items = [];
      for (const block of extractItems(body)) {
        const name = block.name || "Item";
        const inner = block.inner || "";
        const own = ownText(inner);
        const itemCap = parsePropString(own, "caption") || name;
        const itemIcon = parsePropString(own, "icon");
        const itemTargetType = parsePropString(own, "targetType");
        const itemPage = parsePropString(own, "page");
        const itemCodeunit = parsePropString(own, "codeunit");
        const itemMethod = parsePropString(own, "method");
        const itemActionScript = parsePropString(own, "actionScript");
        const itemAction = parsePropString(own, "action");
        const itemShortcut = parsePropString(own, "shortcut");

        const itemBadgeType = parsePropString(own, "badgeType");
        const itemBadge = parsePropString(own, "badge");
        const itemBadgeCodeunit = parsePropString(own, "badgeCodeunit");
        const itemBadgeMethod = parsePropString(own, "badgeMethod");
        const itemBadgeScript = parsePropString(own, "badgeScript");

        const itemStyle = parsePropString(own, "style");
        const itemStyleHover = parsePropString(own, "styleHover");
        const itemStyleActive = parsePropString(own, "styleActive");
        const itemBadgeStyle = parsePropString(own, "badgeStyle");
        const itemIconColor = parsePropString(own, "iconColor");
        const itemIconSize = parsePropString(own, "iconSize");
        const itemIconEffect = parsePropString(own, "iconEffect") || "none";

        // Inferred targetType if not set
        let inferredTarget = itemTargetType;
        if (!inferredTarget) {
          if (itemActionScript) inferredTarget = "script";
          else if (itemCodeunit) inferredTarget = "codeunit";
          else inferredTarget = "page";
        }

        // Inferred badgeType if not set
        let inferredBadge = itemBadgeType;
        if (!inferredBadge) {
          if (itemBadgeScript) inferredBadge = "script";
          else if (itemBadgeCodeunit) inferredBadge = "codeunit";
          else inferredBadge = "static";
        }

        // Recursively check for nested subitems
        const subItems = parseItemsFromBlock(inner);

        items.push({
          id: generateId("item", name),
          name,
          caption: itemCap,
          icon: itemIcon,
          targetType: inferredTarget,
          page: itemPage,
          codeunit: itemCodeunit,
          method: itemMethod,
          actionScript: itemActionScript,
          action: itemAction,
          shortcut: itemShortcut,
          badgeType: inferredBadge,
          badge: itemBadge,
          badgeCodeunit: itemBadgeCodeunit,
          badgeMethod: itemBadgeMethod,
          badgeScript: itemBadgeScript,
          style: itemStyle,
          styleHover: itemStyleHover,
          styleActive: itemStyleActive,
          badgeStyle: itemBadgeStyle,
          iconColor: itemIconColor,
          iconSize: itemIconSize,
          iconEffect: itemIconEffect,
          items: subItems,
          isExpanded: true,
        });
      }
      return items;
    }

    const parsedGroups = [];
    const menuBodyStart = src.indexOf("{");
    const menuBodyEnd = src.lastIndexOf("}");
    if (menuBodyStart !== -1 && menuBodyEnd > menuBodyStart) {
      const menuBody = src.substring(menuBodyStart + 1, menuBodyEnd);

      let depth = 0;
      let blockStart = -1;
      let blockKind = "";
      let blockName = "";

      for (let i = 0; i < menuBody.length; i++) {
        const ch = menuBody[i];
        if (ch === "{") {
          if (depth === 0) {
            const prefix = menuBody.slice(Math.max(0, i - 100), i).trim();
            const km = prefix.match(/(group|item)\s*(?:\(\s*([A-Za-z0-9_]+)\s*\)|\s+([A-Za-z0-9_]+))$/);
            if (km) {
              blockKind = km[1];
              blockName = km[2] || km[3] || "Section";
              blockStart = i + 1;
            }
          }
          depth++;
        } else if (ch === "}") {
          depth--;
          if (depth === 0 && blockStart !== -1) {
            const body = menuBody.substring(blockStart, i);
            const own = ownText(body);
            const grpCap = own.match(/caption\s*[:=]\s*"([^"]*)"/)?.[1] || blockName;
            const grpIcon = own.match(/icon\s*[:=]\s*"([^"]*)"/)?.[1] || "";
            const grpPage = own.match(/page\s*[:=]\s*"([^"]*)"/)?.[1] || "";
            const grpAction = own.match(/action\s*[:=]\s*"([^"]*)"/)?.[1] || "";
            const grpItems = parseItemsFromBlock(body);

            parsedGroups.push({
              id: generateId("group", blockName),
              name: blockName,
              caption: grpCap,
              icon: grpIcon,
              targetType: "page",
              page: grpPage,
              action: grpAction,
              items: grpItems,
              isExpanded: true,
            });

            blockStart = -1;
          }
        }
      }
    }

    if (parsedGroups.length > 0) {
      groups = parsedGroups;
      if (!selectedId || !findElementById(groups, selectedId)) {
        selectedId = groups[0]?.items?.[0]?.id || groups[0]?.id || null;
      }
    } else {
      groups = [
        {
          id: generateId("group"),
          name: "MainSection",
          caption: "General",
          icon: "Folder",
          items: [
            {
              id: generateId("item"),
              name: "OverviewItem",
              caption: "Overview",
              icon: "Layout",
              targetType: "page",
              page: "",
              codeunit: "",
              method: "",
              actionScript: "",
              action: "",
              shortcut: "",
              badgeType: "static",
              badge: "",
              badgeCodeunit: "",
              badgeMethod: "",
              badgeScript: "",
              style: "",
              styleHover: "",
              styleActive: "",
              badgeStyle: "",
              iconColor: "",
              iconSize: "",
              iconEffect: "none",
              items: [],
              isExpanded: true,
            },
          ],
          isExpanded: true,
        },
      ];
      selectedId = groups[0].id;
    }
  }

  $effect(() => {
    const src = sourceCode;
    if (src && src !== lastParsedSource) {
      untrack(() => {
        parseFromSource(src);
      });
    }
  });

  // Serialize back to clean .bos source
  function syncToSource() {
    isInternalSync = true;
    const name = menuName || "NavigationMenu";
    const lines = [
      `navmenu ${name} {`,
      `    caption = "${caption.replace(/"/g, '\\"')}";`,
      `    role = "${role.replace(/"/g, '\\"')}";`,
      ``,
    ];

    function serializeItem(item, indent) {
      const pad = "    ".repeat(indent);
      const inner = "    ".repeat(indent + 1);
      const hasChildren = item.items && item.items.length > 0;
      const isLeafAction = item.page || item.action || item.codeunit || item.actionScript;
      const kw = indent === 1 && hasChildren && !isLeafAction ? "group" : "item";

      lines.push(`${pad}${kw}(${item.name || "Item"}) {`);
      if (item.caption) {
        lines.push(`${inner}caption = "${item.caption.replace(/"/g, '\\"')}";`);
      }
      if (item.icon) {
        lines.push(`${inner}icon = "${item.icon}";`);
      }

      // Action Target
      if (item.targetType && item.targetType !== "page") {
        lines.push(`${inner}targetType = "${item.targetType}";`);
      }
      if (item.targetType === "page" || !item.targetType) {
        if (item.page) lines.push(`${inner}page = "${item.page}";`);
      } else if (item.targetType === "codeunit") {
        if (item.codeunit) lines.push(`${inner}codeunit = "${item.codeunit}";`);
        if (item.method) lines.push(`${inner}method = "${item.method}";`);
      } else if (item.targetType === "script") {
        if (item.actionScript) lines.push(`${inner}actionScript = ${JSON.stringify(item.actionScript)};`);
      }

      if (item.action) {
        lines.push(`${inner}action = "${item.action}";`);
      }
      if (item.shortcut) {
        lines.push(`${inner}shortcut = "${item.shortcut}";`);
      }

      // Dynamic Badge / Counter
      if (item.badgeType && item.badgeType !== "static") {
        lines.push(`${inner}badgeType = "${item.badgeType}";`);
      }
      if (item.badgeType === "static" || !item.badgeType) {
        if (item.badge) lines.push(`${inner}badge = ${JSON.stringify(item.badge)};`);
      } else if (item.badgeType === "codeunit") {
        if (item.badgeCodeunit) lines.push(`${inner}badgeCodeunit = "${item.badgeCodeunit}";`);
        if (item.badgeMethod) lines.push(`${inner}badgeMethod = "${item.badgeMethod}";`);
      } else if (item.badgeType === "script") {
        if (item.badgeScript) lines.push(`${inner}badgeScript = ${JSON.stringify(item.badgeScript)};`);
      }

      // Custom Styling
      if (item.style) lines.push(`${inner}style = ${JSON.stringify(item.style)};`);
      if (item.styleHover) lines.push(`${inner}styleHover = ${JSON.stringify(item.styleHover)};`);
      if (item.styleActive) lines.push(`${inner}styleActive = ${JSON.stringify(item.styleActive)};`);
      if (item.badgeStyle) lines.push(`${inner}badgeStyle = ${JSON.stringify(item.badgeStyle)};`);
      if (item.iconColor) lines.push(`${inner}iconColor = "${item.iconColor}";`);
      if (item.iconSize) lines.push(`${inner}iconSize = "${item.iconSize}";`);
      if (item.iconEffect && item.iconEffect !== "none") lines.push(`${inner}iconEffect = "${item.iconEffect}";`);

      if (hasChildren) {
        for (const child of item.items) {
          serializeItem(child, indent + 1);
        }
      }

      lines.push(`${pad}}`);
    }

    for (const grp of groups) {
      serializeItem(grp, 1);
      lines.push(``);
    }

    lines.push(`}`);
    const generated = lines.join("\n");
    lastParsedSource = generated;
    isDirty = true;

    if (onSourceChange) {
      onSourceChange(generated);
    }

    setTimeout(() => {
      isInternalSync = false;
    }, 50);

    return generated;
  }

  // Find item by ID anywhere in hierarchy
  function findElementById(list, id) {
    for (const item of list) {
      if (item.id === id) return item;
      if (item.items?.length) {
        const found = findElementById(item.items, id);
        if (found) return found;
      }
    }
    return null;
  }

  // Find parent container of item
  function findParentList(list, id) {
    for (let i = 0; i < list.length; i++) {
      if (list[i].id === id) return { parentList: list, index: i };
      if (list[i].items?.length) {
        const res = findParentList(list[i].items, id);
        if (res) return res;
      }
    }
    return null;
  }

  let selectedElement = $derived(findElementById(groups, selectedId));

  function addGroup() {
    const name = `Group${groups.length + 1}`;
    const newGroup = {
      id: generateId("group", name),
      name,
      caption: `Section ${groups.length + 1}`,
      icon: "Folder",
      targetType: "page",
      items: [],
      isExpanded: true,
    };
    groups = [...groups, newGroup];
    selectedId = newGroup.id;
    syncToSource();
  }

  function addItem(targetGroup) {
    const target = targetGroup || groups[0];
    if (!target) return;
    const name = `MenuItem${(target.items?.length || 0) + 1}`;
    const newItem = {
      id: generateId("item", name),
      name,
      caption: `New Item`,
      icon: "Layout",
      targetType: "page",
      page: "",
      codeunit: "",
      method: "",
      actionScript: "",
      action: "",
      shortcut: "",
      badgeType: "static",
      badge: "",
      badgeCodeunit: "",
      badgeMethod: "",
      badgeScript: "",
      style: "",
      styleHover: "",
      styleActive: "",
      badgeStyle: "",
      iconColor: "",
      iconSize: "",
      iconEffect: "none",
      items: [],
      isExpanded: true,
    };
    target.items = [...(target.items || []), newItem];
    target.isExpanded = true;
    groups = [...groups];
    selectedId = newItem.id;
    syncToSource();
  }

  function addSubItem(targetItem) {
    if (!targetItem) return;
    const name = `SubItem${(targetItem.items?.length || 0) + 1}`;
    const newSub = {
      id: generateId("subitem", name),
      name,
      caption: `New Sub-Item`,
      icon: "FileText",
      targetType: "page",
      page: "",
      codeunit: "",
      method: "",
      actionScript: "",
      action: "",
      shortcut: "",
      badgeType: "static",
      badge: "",
      badgeCodeunit: "",
      badgeMethod: "",
      badgeScript: "",
      style: "",
      styleHover: "",
      styleActive: "",
      badgeStyle: "",
      iconColor: "",
      iconSize: "",
      iconEffect: "none",
      items: [],
      isExpanded: true,
    };
    targetItem.items = [...(targetItem.items || []), newSub];
    targetItem.isExpanded = true;
    groups = [...groups];
    selectedId = newSub.id;
    syncToSource();
  }

  function deleteElement(id) {
    const res = findParentList(groups, id);
    if (!res) return;
    res.parentList.splice(res.index, 1);
    groups = [...groups];
    if (selectedId === id) {
      selectedId = groups[0]?.id || null;
    }
    syncToSource();
  }

  function moveElement(id, direction) {
    const res = findParentList(groups, id);
    if (!res) return;
    const { parentList, index } = res;
    const newIndex = index + direction;
    if (newIndex < 0 || newIndex >= parentList.length) return;
    const temp = parentList[index];
    parentList[index] = parentList[newIndex];
    parentList[newIndex] = temp;
    groups = [...groups];
    syncToSource();
  }

  function getAuthHeaders() {
    return { "Content-Type": "application/json" };
  }

  // Live test dynamic badge calculation
  async function testBadgeCounter() {
    if (!selectedElement) return;
    isTestingBadge = true;
    badgeTestResult = null;
    try {
      const res = await fetch("/api/navmenu/eval-badge", {
        method: "POST",
        headers: getAuthHeaders(),
        body: JSON.stringify({
          badge_type: selectedElement.badgeScript ? "script" : (selectedElement.badgeCodeunit ? "codeunit" : "script"),
          codeunit: selectedElement.badgeCodeunit,
          method: selectedElement.badgeMethod,
          script: selectedElement.badgeScript,
        }),
      });
      const data = await res.json();
      if (data.success && typeof data.count === "number") {
        badgeTestResult = {
          success: true,
          count: data.count,
          message: `Valid integer returned: ${data.count}`,
        };
      } else {
        badgeTestResult = {
          success: false,
          message: data.error || "Execution failed or did not return an integer.",
        };
      }
    } catch (err) {
      badgeTestResult = {
        success: false,
        message: err.message || "Failed to contact BOS runtime engine.",
      };
    } finally {
      isTestingBadge = false;
    }
  }

</script>

<div class="h-full flex flex-col bg-slate-50 dark:bg-slate-950 text-slate-800 dark:text-slate-100 overflow-hidden font-sans border border-slate-200 dark:border-slate-800 rounded-xl">
  {#if brokenTargets.length}
    <div class="px-3 py-1 text-xs text-rose-700 bg-rose-50 border-b border-rose-200">
      Broken targets: {brokenTargets.join(", ")}
    </div>
  {/if}
  {#if mode === "preview"}
    <div class="px-3 py-2 text-xs border-b border-slate-200 dark:border-slate-800">
      <div class="font-semibold mb-1">Shell preview · {role}</div>
      {#each groups as group}
        <div class="font-medium">{group.caption || group.name}</div>
        {#each group.items || [] as item}
          <div class="pl-3">{item.caption || item.name}{item.page ? ` → ${item.page}` : ""}</div>
          {#each item.items || [] as child}
            <div class="pl-6">{child.caption || child.name}{child.page ? ` → ${child.page}` : ""}</div>
          {/each}
        {/each}
      {/each}
    </div>
  {/if}
  <!-- Top Command Header -->
  <header class="px-4 py-2.5 bg-white dark:bg-slate-900 border-b border-slate-200 dark:border-slate-800 flex flex-wrap items-center justify-between gap-x-4 gap-y-2 shrink-0 shadow-sm">
    <div class="flex items-center gap-3 min-w-0">
      <div class="w-8 h-8 rounded-lg bg-emerald-50 dark:bg-emerald-950/80 border border-emerald-200 dark:border-emerald-800 flex items-center justify-center text-emerald-600 dark:text-emerald-400 shrink-0">
        <ListFilter class="w-4 h-4" />
      </div>
      <div class="min-w-0">
        <div class="flex items-center gap-2">
          <h2 class="text-sm font-bold text-slate-900 dark:text-white truncate">{menuName || "NavMenu"}</h2>
          <Badge variant="outline" class="text-[10px] uppercase font-mono px-1.5 py-0 bg-emerald-50 text-emerald-700 dark:bg-emerald-950 dark:text-emerald-300 border-emerald-300">
            NavMenu
          </Badge>
        </div>
        <p class="text-[11px] text-slate-500 dark:text-slate-400 truncate">{packageName}</p>
      </div>
    </div>

    <!-- Global Menu Settings (Caption & Role) -->
    <div class="hidden xl:flex items-center gap-2.5">
      <div class="flex items-center gap-1.5">
        <span class="text-xs text-slate-500 font-medium">Caption:</span>
        <input
          type="text"
          bind:value={caption}
          oninput={syncToSource}
          class="h-7 px-2 text-xs rounded-md bg-slate-100 dark:bg-slate-800 border border-slate-200 dark:border-slate-700 text-slate-800 dark:text-slate-200 focus:outline-none focus:ring-1 focus:ring-sky-500 w-44"
          placeholder="Menu Title"
        />
      </div>
      <div class="flex items-center gap-1.5">
        <span class="text-xs text-slate-500 font-medium">Role:</span>
        <input
          type="text"
          bind:value={role}
          oninput={syncToSource}
          class="h-7 px-2 text-xs font-mono rounded-md bg-slate-100 dark:bg-slate-800 border border-slate-200 dark:border-slate-700 text-slate-800 dark:text-slate-200 focus:outline-none focus:ring-1 focus:ring-sky-500 w-24"
          placeholder="SUPER"
        />
      </div>
    </div>

    <div class="flex items-center gap-2 shrink-0"></div>
  </header>

  <!-- Banner feedback -->
  {#if statusBanner}
    <div class="px-4 pt-3 shrink-0">
      <Banner
        tone={statusBanner.tone}
        title={statusBanner.title}
        message={statusBanner.message}
        dismissible
        onDismiss={() => (statusBanner = null)}
      />
    </div>
  {/if}

  <!-- Main Split Canvas -->
  <div class="flex-1 flex min-h-0 overflow-hidden p-3 gap-3">
    <!-- Left: Navigation Tree -->
    <div class="w-1/2 min-w-[18rem] flex flex-col bg-white dark:bg-slate-900 border border-slate-200 dark:border-slate-800 rounded-xl overflow-hidden shadow-sm">
      <div class="px-3.5 py-2.5 bg-slate-50/80 dark:bg-slate-800/50 border-b border-slate-200 dark:border-slate-800 flex items-center justify-between shrink-0">
        <div class="flex items-center gap-2">
          <FolderKanban class="w-4 h-4 text-slate-500" />
          <span class="text-xs font-semibold text-slate-700 dark:text-slate-300">Hierarchy & Sections</span>
          <span class="text-[10px] font-mono px-1.5 py-0.5 rounded-full bg-slate-200 dark:bg-slate-700 text-slate-600 dark:text-slate-400">
            {groups.length} groups
          </span>
        </div>
        <div class="flex items-center gap-1.5">
          <Button size="xs" variant="secondary" icon={Plus} onclick={addGroup}>
            Add Group
          </Button>
        </div>
      </div>

      <!-- Tree Items List -->
      <div class="flex-1 overflow-y-auto p-2 space-y-2">
        {#each groups as grp, gIdx (grp.id)}
          <div class="border border-slate-200 dark:border-slate-800 rounded-lg overflow-hidden bg-white dark:bg-slate-900/60 transition-colors">
            <!-- Group Header Item -->
            <div
              data-nav-group-row
              data-group-name={grp.name}
              role="button"
              tabindex="0"
              onclick={() => (selectedId = grp.id)}
              onkeydown={(e) => e.key === "Enter" && (selectedId = grp.id)}
              class="group px-3 py-2 flex items-center justify-between gap-2 cursor-pointer transition-colors {selectedId === grp.id ? 'bg-sky-50 dark:bg-sky-950/60 border-l-4 border-l-sky-500' : 'hover:bg-slate-50 dark:hover:bg-slate-800/40'}"
            >
              <div class="flex items-center gap-2 min-w-0 flex-1">
                <button
                  type="button"
                  class="p-0.5 text-slate-400 hover:text-slate-600 dark:hover:text-slate-200 shrink-0"
                  onclick={(e) => {
                    e.stopPropagation();
                    grp.isExpanded = !grp.isExpanded;
                  }}
                >
                  {#if grp.isExpanded}
                    <ChevronDown class="w-3.5 h-3.5" />
                  {:else}
                    <ChevronRight class="w-3.5 h-3.5" />
                  {/if}
                </button>
                <Folder class="w-4 h-4 text-emerald-500 shrink-0" />
                <span class="text-xs font-bold text-slate-800 dark:text-slate-200 truncate">{grp.caption || grp.name}</span>
                <span class="text-[10px] font-mono text-slate-400 uppercase hidden xl:inline shrink-0">({grp.name})</span>
              </div>

              <!-- Item Controls -->
              <div class="{selectedId === grp.id ? 'flex' : 'hidden group-hover:flex group-focus-within:flex'} items-center gap-0.5 shrink-0" role="group" aria-label="Group actions">
                <button
                  type="button"
                  title="Move Up"
                  disabled={gIdx === 0}
                  class="p-1 rounded text-slate-400 hover:text-slate-700 dark:hover:text-slate-200 disabled:opacity-30"
                  onclick={(e) => {
                    e.stopPropagation();
                    moveElement(grp.id, -1);
                  }}
                >
                  <ArrowUp class="w-3 h-3" />
                </button>
                <button
                  type="button"
                  title="Move Down"
                  disabled={gIdx === groups.length - 1}
                  class="p-1 rounded text-slate-400 hover:text-slate-700 dark:hover:text-slate-200 disabled:opacity-30"
                  onclick={(e) => {
                    e.stopPropagation();
                    moveElement(grp.id, 1);
                  }}
                >
                  <ArrowDown class="w-3 h-3" />
                </button>
                <button
                  type="button"
                  title="Add Item"
                  class="p-1 rounded text-sky-600 hover:bg-sky-50 dark:hover:bg-sky-950"
                  onclick={(e) => {
                    e.stopPropagation();
                    addItem(grp);
                  }}
                >
                  <Plus class="w-3 h-3" />
                </button>
                <button
                  type="button"
                  title="Delete Group"
                  class="p-1 rounded text-rose-500 hover:bg-rose-50 dark:hover:bg-rose-950"
                  onclick={(e) => {
                    e.stopPropagation();
                    deleteElement(grp.id);
                  }}
                >
                  <Trash2 class="w-3 h-3" />
                </button>
              </div>
            </div>

            <!-- Group Children Items -->
            {#if grp.isExpanded && grp.items}
              <div class="border-t border-slate-100 dark:border-slate-800/80 bg-slate-50/40 dark:bg-slate-950/40 p-1.5 space-y-1">
                {#if grp.items.length === 0}
                  <div class="py-2 text-center text-[11px] text-slate-400 italic">
                    No items in this group. Click + to add one.
                  </div>
                {/if}
                {#each grp.items as item, iIdx (item.id)}
                  <div class="rounded-md border border-slate-200/80 dark:border-slate-800 bg-white dark:bg-slate-900 transition-colors">
                    <div
                      data-nav-item-row
                      data-item-name={item.name}
                      role="button"
                      tabindex="0"
                      onclick={() => (selectedId = item.id)}
                      onkeydown={(e) => e.key === "Enter" && (selectedId = item.id)}
                      class="group px-2.5 py-1.5 flex items-center justify-between gap-2 cursor-pointer {selectedId === item.id ? 'bg-sky-50 dark:bg-sky-950/70 border-l-2 border-l-sky-500' : 'hover:bg-slate-50 dark:hover:bg-slate-800/50'}"
                    >
                      <div class="flex items-center gap-2 min-w-0 flex-1">
                        {#if item.items && item.items.length > 0}
                          <button
                            type="button"
                            class="p-0.5 text-slate-400 shrink-0"
                            onclick={(e) => {
                              e.stopPropagation();
                              item.isExpanded = !item.isExpanded;
                            }}
                          >
                            {#if item.isExpanded}
                              <ChevronDown class="w-3 h-3" />
                            {:else}
                              <ChevronRight class="w-3 h-3" />
                            {/if}
                          </button>
                        {:else}
                          <div class="w-4 shrink-0"></div>
                        {/if}
                        <Layout class="w-3.5 h-3.5 text-sky-500 shrink-0" />
                        <span class="text-xs font-medium text-slate-800 dark:text-slate-200 truncate">{item.caption || item.name}</span>
                        
                        {#if item.targetType === "codeunit"}
                          <Badge variant="outline" class="text-[9px] font-mono px-1 py-0 max-w-[6.5rem] truncate shrink-0 bg-purple-50 text-purple-700 dark:bg-purple-950 dark:text-purple-300 border-purple-200">
                            CU:{item.codeunit || "Codeunit"}
                          </Badge>
                        {:else if item.targetType === "script"}
                          <Badge variant="outline" class="text-[9px] font-mono px-1 py-0 max-w-[6.5rem] truncate shrink-0 bg-amber-50 text-amber-700 dark:bg-amber-950 dark:text-amber-300 border-amber-200">
                            BOS-Script
                          </Badge>
                        {:else if item.page}
                          <Badge variant="outline" class="text-[9px] font-mono px-1 py-0 max-w-[6.5rem] truncate shrink-0 bg-sky-50 text-sky-700 dark:bg-sky-950 dark:text-sky-300">
                            {item.page}
                          </Badge>
                        {/if}

                        {#if item.badge || item.badgeMethod || item.badgeScript}
                          <span class="text-[9px] font-bold px-1 py-0.2 shrink-0 rounded bg-slate-100 dark:bg-slate-800 text-slate-600 dark:text-slate-400 font-mono">
                            {item.badgeType === "codeunit" ? `CU#${item.badgeMethod}` : item.badgeType === "script" ? "JS#" : item.badge}
                          </span>
                        {/if}
                      </div>

                      <div class="{selectedId === item.id ? 'flex' : 'hidden group-hover:flex group-focus-within:flex'} items-center gap-0.5 shrink-0" role="group" aria-label="Item actions">
                        <button
                          type="button"
                          title="Move Up"
                          disabled={iIdx === 0}
                          class="p-1 rounded text-slate-400 hover:text-slate-700 dark:hover:text-slate-200 disabled:opacity-30"
                          onclick={(e) => {
                            e.stopPropagation();
                            moveElement(item.id, -1);
                          }}
                        >
                          <ArrowUp class="w-3 h-3" />
                        </button>
                        <button
                          type="button"
                          title="Move Down"
                          disabled={iIdx === grp.items.length - 1}
                          class="p-1 rounded text-slate-400 hover:text-slate-700 dark:hover:text-slate-200 disabled:opacity-30"
                          onclick={(e) => {
                            e.stopPropagation();
                            moveElement(item.id, 1);
                          }}
                        >
                          <ArrowDown class="w-3 h-3" />
                        </button>
                        <button
                          type="button"
                          title="Add Sub-Item"
                          class="p-1 rounded text-sky-600 hover:bg-sky-50 dark:hover:bg-sky-950"
                          onclick={(e) => {
                            e.stopPropagation();
                            addSubItem(item);
                          }}
                        >
                          <Plus class="w-3 h-3" />
                        </button>
                        <button
                          type="button"
                          title="Delete Item"
                          class="p-1 rounded text-rose-500 hover:bg-rose-50 dark:hover:bg-rose-950"
                          onclick={(e) => {
                            e.stopPropagation();
                            deleteElement(item.id);
                          }}
                        >
                          <Trash2 class="w-3 h-3" />
                        </button>
                      </div>
                    </div>

                    <!-- Level 3: Nested Sub-items -->
                    {#if item.isExpanded && item.items && item.items.length > 0}
                      <div class="pl-6 pr-2 py-1 space-y-1 bg-slate-50/50 dark:bg-slate-950/60 border-t border-slate-100 dark:border-slate-800">
                        {#each item.items as sub (sub.id)}
                          <div
                            role="button"
                            tabindex="0"
                            onclick={() => (selectedId = sub.id)}
                            onkeydown={(e) => e.key === "Enter" && (selectedId = sub.id)}
                            class="px-2 py-1 rounded flex items-center justify-between text-xs cursor-pointer {selectedId === sub.id ? 'bg-sky-100 dark:bg-sky-950 text-sky-900 dark:text-sky-200 font-semibold' : 'hover:bg-slate-100 dark:hover:bg-slate-800 text-slate-700 dark:text-slate-300'}"
                          >
                            <span class="truncate">{sub.caption || sub.name}</span>
                            <div class="flex items-center gap-1.5">
                              {#if sub.page}
                                <span class="text-[10px] font-mono text-slate-400">{sub.page}</span>
                              {/if}
                              <button
                                type="button"
                                title="Delete"
                                class="p-0.5 text-rose-400 hover:text-rose-600"
                                onclick={(e) => {
                                  e.stopPropagation();
                                  deleteElement(sub.id);
                                }}
                              >
                                <Trash2 class="w-2.5 h-2.5" />
                              </button>
                            </div>
                          </div>
                        {/each}
                      </div>
                    {/if}
                  </div>
                {/each}
              </div>
            {/if}
          </div>
        {/each}
      </div>
    </div>

    <!-- Right: Property Inspector -->
    <div class="flex-1 min-w-0 flex flex-col bg-white dark:bg-slate-900 border border-slate-200 dark:border-slate-800 rounded-xl overflow-hidden shadow-sm">
      <div class="px-4 py-2.5 bg-slate-50/80 dark:bg-slate-800/50 border-b border-slate-200 dark:border-slate-800 flex items-center justify-between shrink-0">
        <div class="flex items-center gap-2">
          <Settings class="w-4 h-4 text-slate-500" />
          <span class="text-xs font-semibold text-slate-700 dark:text-slate-300">Property Sheet</span>
        </div>
        {#if selectedElement}
          <Badge variant="outline" class="text-[10px] font-mono uppercase bg-slate-100 text-slate-600 dark:bg-slate-800 dark:text-slate-400">
            {selectedElement.items?.length ? "Container" : "Leaf Item"}
          </Badge>
        {/if}
      </div>

      <div class="flex-1 overflow-y-auto p-4 space-y-4">
        {#if selectedElement}
          <!-- 1. Display Caption (Top) -->
          <div>
            <label class="block text-xs font-semibold text-slate-700 dark:text-slate-300 mb-1" for="nav-caption">
              Display Caption
            </label>
            <input
              id="nav-caption"
              type="text"
              value={selectedElement.caption || ""}
              oninput={handleCaptionInput}
              placeholder="e.g. User & Access Management"
              class="w-full h-8 px-2.5 text-xs rounded-md bg-slate-50 dark:bg-slate-800 border border-slate-200 dark:border-slate-700 text-slate-800 dark:text-slate-200 focus:outline-none focus:ring-1 focus:ring-sky-500 font-medium"
            />
          </div>

          <!-- 2. Identifier / Name (Auto-populated from caption) -->
          <div>
            <div class="flex items-center justify-between mb-1">
              <label class="text-xs font-semibold text-slate-700 dark:text-slate-300" for="nav-name">
                Identifier (PascalCase)
              </label>
              <span class="text-[10px] text-slate-400 font-mono">auto-populated</span>
            </div>
            <input
              id="nav-name"
              type="text"
              bind:value={selectedElement.name}
              oninput={syncToSource}
              placeholder="e.g. UserAccessManagement"
              class="w-full h-8 px-2.5 text-xs font-mono rounded-md bg-slate-50 dark:bg-slate-800 border border-slate-200 dark:border-slate-700 text-slate-800 dark:text-slate-200 focus:outline-none focus:ring-1 focus:ring-sky-500"
            />
          </div>

          <!-- 3. Vector Icon Selector -->
          <div>
            <label class="block text-xs font-semibold text-slate-700 dark:text-slate-300 mb-1" for="nav-icon">
              Lucide Vector Icon
            </label>
            <IconPicker
              value={selectedElement.icon}
              placeholder="Select vector icon..."
              onChange={(newIcon) => {
                selectedElement.icon = newIcon || "";
                syncToSource();
              }}
            />
          </div>

          <!-- 4. Click Action / Navigation Target -->
          <div class="border border-slate-200 dark:border-slate-800 rounded-lg p-3 bg-slate-50/50 dark:bg-slate-900/50 space-y-3">
            <div class="flex items-center justify-between">
              <span class="text-xs font-semibold text-slate-700 dark:text-slate-300 flex items-center gap-1.5">
                <Zap class="w-3.5 h-3.5 text-amber-500" />
                Click Behavior
              </span>
              <button
                type="button"
                onclick={openActionMonaco}
                class="px-2.5 py-1 text-xs rounded-md bg-amber-500 hover:bg-amber-400 text-white font-medium flex items-center gap-1.5 shadow-2xs transition-colors cursor-pointer"
              >
                <Code2 class="w-3.5 h-3.5" />
                <span>BOS-Script Action (Monaco Editor)</span>
              </button>
            </div>

            <!-- Target Page selector -->
            <div class="space-y-1.5">
              <label class="block text-[11px] font-medium text-slate-600 dark:text-slate-400" for="nav-page">
                Target Page (Catalog · {availablePages.length})
              </label>
              <input
                id="nav-page"
                type="text"
                list="nav-catalog-pages"
                bind:value={selectedElement.page}
                oninput={syncToSource}
                placeholder="Search or enter page (e.g. UserList)"
                class="w-full h-8 px-2.5 text-xs font-mono rounded-md bg-white dark:bg-slate-800 border border-slate-200 dark:border-slate-700 text-slate-800 dark:text-slate-200 focus:outline-none focus:ring-1 focus:ring-sky-500"
              />
              <datalist id="nav-catalog-pages">
                {#each availablePages as p (p)}
                  <option value={p}></option>
                {/each}
              </datalist>
            </div>

            <!-- Active Custom Action Summary -->
            {#if selectedElement.actionScript || selectedElement.codeunit}
              <div class="p-2 rounded-md bg-amber-50/70 dark:bg-amber-950/40 border border-amber-200 dark:border-amber-800/60 flex items-center justify-between text-xs">
                <div class="flex items-center gap-2 min-w-0">
                  <FileCode class="w-4 h-4 text-amber-600 shrink-0" />
                  <div class="min-w-0">
                    <p class="font-medium text-amber-900 dark:text-amber-200 truncate">
                      {selectedElement.codeunit ? `Codeunit: ${selectedElement.codeunit}${selectedElement.method ? '.' + selectedElement.method + '()' : ''}` : 'BOS-Script onAction()'}
                    </p>
                    <p class="text-[10px] text-amber-700/80 dark:text-amber-400/80 truncate font-mono">
                      {selectedElement.actionScript ? selectedElement.actionScript.split('\n')[0].slice(0, 45) + '...' : 'Configured'}
                    </p>
                  </div>
                </div>
                <div class="flex items-center gap-1 shrink-0">
                  <button
                    type="button"
                    onclick={openActionMonaco}
                    class="px-2 py-0.5 text-[11px] rounded bg-white dark:bg-slate-800 border border-amber-300 dark:border-amber-700 text-amber-800 dark:text-amber-300 hover:bg-amber-100"
                  >
                    Edit
                  </button>
                  <button
                    type="button"
                    onclick={() => {
                      selectedElement.actionScript = "";
                      selectedElement.codeunit = "";
                      selectedElement.method = "";
                      selectedElement.targetType = selectedElement.page ? "page" : "";
                      syncToSource();
                    }}
                    class="p-1 rounded text-rose-500 hover:bg-rose-50 dark:hover:bg-rose-950"
                    title="Remove Action Script"
                  >
                    <Trash2 class="w-3 h-3" />
                  </button>
                </div>
              </div>
            {/if}
          </div>

          <!-- 5. Dynamic Badge / Counter -->
          <div class="border border-slate-200 dark:border-slate-800 rounded-lg p-3 bg-slate-50/50 dark:bg-slate-900/50 space-y-3">
            <div class="flex items-center justify-between">
              <span class="text-xs font-semibold text-slate-700 dark:text-slate-300 flex items-center gap-1.5">
                <Sliders class="w-3.5 h-3.5 text-sky-500" />
                Badge / Counter
              </span>
              <button
                type="button"
                onclick={openBadgeMonaco}
                class="px-2.5 py-1 text-xs rounded-md bg-sky-600 hover:bg-sky-500 text-white font-medium flex items-center gap-1.5 shadow-2xs transition-colors cursor-pointer"
              >
                <Code2 class="w-3.5 h-3.5" />
                <span>Dynamic Badge Function (Monaco Editor)</span>
              </button>
            </div>

            <!-- Static badge input -->
            <div>
              <label class="block text-[11px] font-medium text-slate-600 dark:text-slate-400 mb-1" for="nav-badge-static">
                Static Text / Count
              </label>
              <input
                id="nav-badge-static"
                type="text"
                bind:value={selectedElement.badge}
                oninput={() => {
                  if (selectedElement.badge && !selectedElement.badgeScript && !selectedElement.badgeCodeunit) {
                    selectedElement.badgeType = "static";
                  }
                  syncToSource();
                }}
                placeholder="e.g. 12, NEW, BETA"
                class="w-full h-8 px-2.5 text-xs font-mono rounded-md bg-white dark:bg-slate-800 border border-slate-200 dark:border-slate-700 text-slate-800 dark:text-slate-200 focus:outline-none focus:ring-1 focus:ring-sky-500"
              />
            </div>

            <!-- Active Dynamic Badge Function Summary -->
            {#if selectedElement.badgeScript || selectedElement.badgeCodeunit}
              <div class="p-2 rounded-md bg-sky-50/70 dark:bg-sky-950/40 border border-sky-200 dark:border-sky-800/60 flex items-center justify-between text-xs">
                <div class="flex items-center gap-2 min-w-0">
                  <FileCode class="w-4 h-4 text-sky-600 shrink-0" />
                  <div class="min-w-0">
                    <p class="font-medium text-sky-900 dark:text-sky-200 truncate">
                      {selectedElement.badgeCodeunit ? `Codeunit: ${selectedElement.badgeCodeunit}.${selectedElement.badgeMethod || 'getBadgeCount'}()` : 'fn: getBadgeCount() (Dynamic)'}
                    </p>
                    <p class="text-[10px] text-sky-700/80 dark:text-sky-400/80 truncate font-mono">
                      {selectedElement.badgeScript ? selectedElement.badgeScript.split('\n')[0].slice(0, 45) + '...' : 'Configured'}
                    </p>
                  </div>
                </div>

                <div class="flex items-center gap-1.5 shrink-0">
                  <button
                    type="button"
                    onclick={testBadgeCounter}
                    disabled={isTestingBadge}
                    class="px-2 py-0.5 text-[11px] rounded bg-white dark:bg-slate-800 border border-sky-300 dark:border-sky-700 text-sky-700 dark:text-sky-300 hover:bg-sky-100 flex items-center gap-1"
                  >
                    {#if isTestingBadge}
                      <RotateCw class="w-3 h-3 animate-spin" />
                    {:else}
                      <Play class="w-3 h-3" />
                    {/if}
                    Test Live
                  </button>
                  <button
                    type="button"
                    onclick={openBadgeMonaco}
                    class="px-2 py-0.5 text-[11px] rounded bg-white dark:bg-slate-800 border border-sky-300 dark:border-sky-700 text-sky-700 dark:text-sky-300 hover:bg-sky-100"
                  >
                    Edit
                  </button>
                  <button
                    type="button"
                    onclick={() => {
                      selectedElement.badgeScript = "";
                      selectedElement.badgeCodeunit = "";
                      selectedElement.badgeMethod = "";
                      selectedElement.badgeType = selectedElement.badge ? "static" : "";
                      badgeTestResult = null;
                      syncToSource();
                    }}
                    class="p-1 rounded text-rose-500 hover:bg-rose-50 dark:hover:bg-rose-950"
                    title="Remove Dynamic Badge"
                  >
                    <Trash2 class="w-3 h-3" />
                  </button>
                </div>
              </div>
            {/if}

            <!-- Test result feedback -->
            {#if badgeTestResult}
              <div class={"px-2.5 py-1.5 rounded-md text-xs flex items-center gap-2 " +
                (badgeTestResult.success ? "bg-emerald-50 dark:bg-emerald-950/80 text-emerald-800 dark:text-emerald-200 border border-emerald-200" : "bg-rose-50 dark:bg-rose-950/80 text-rose-800 dark:text-rose-200 border border-rose-200")}>
                {#if badgeTestResult.success}
                  <CheckCircle2 class="w-3.5 h-3.5 text-emerald-600 shrink-0" />
                {:else}
                  <AlertCircle class="w-3.5 h-3.5 text-rose-600 shrink-0" />
                {/if}
                <span class="truncate">{badgeTestResult.message}</span>
              </div>
            {/if}
          </div>

          <!-- 6. Custom Styling & Visual Effects Accordion -->
          <div class="border border-slate-200 dark:border-slate-800 rounded-lg overflow-hidden bg-slate-50/50 dark:bg-slate-900/50">
            <button
              type="button"
              onclick={() => (isStylingExpanded = !isStylingExpanded)}
              class="w-full px-3 py-2 flex items-center justify-between text-xs font-semibold text-slate-700 dark:text-slate-300 hover:bg-slate-100/60 dark:hover:bg-slate-800/60 transition-colors"
            >
              <div class="flex items-center gap-1.5">
                <Palette class="w-3.5 h-3.5 text-indigo-500" />
                <span>Custom Styling & Visual Effects</span>
              </div>
              <ChevronRight class={"w-3.5 h-3.5 text-slate-400 transition-transform " + (isStylingExpanded ? "rotate-90" : "")} />
            </button>

            {#if isStylingExpanded}
              <div class="p-3 border-t border-slate-200 dark:border-slate-800 space-y-3 bg-white dark:bg-slate-900">
                <!-- Default CSS Style -->
                <div>
                  <label class="block text-[11px] font-medium text-slate-600 dark:text-slate-400 mb-1" for="nav-style">
                    Default Style (CSS / Tailwind)
                  </label>
                  <input
                    id="nav-style"
                    type="text"
                    bind:value={selectedElement.style}
                    oninput={syncToSource}
                    placeholder="e.g. font-medium text-slate-700"
                    class="w-full h-8 px-2.5 text-xs font-mono rounded-md bg-slate-50 dark:bg-slate-800 border border-slate-200 dark:border-slate-700 text-slate-800 dark:text-slate-200 focus:outline-none focus:ring-1 focus:ring-indigo-500"
                  />
                </div>

                <!-- Hover CSS Style -->
                <div>
                  <label class="block text-[11px] font-medium text-slate-600 dark:text-slate-400 mb-1" for="nav-style-hover">
                    Hover Style (On Hover)
                  </label>
                  <input
                    id="nav-style-hover"
                    type="text"
                    bind:value={selectedElement.styleHover}
                    oninput={syncToSource}
                    placeholder="e.g. bg-indigo-50 text-indigo-700 hover:font-bold"
                    class="w-full h-8 px-2.5 text-xs font-mono rounded-md bg-slate-50 dark:bg-slate-800 border border-slate-200 dark:border-slate-700 text-slate-800 dark:text-slate-200 focus:outline-none focus:ring-1 focus:ring-indigo-500"
                  />
                </div>

                <!-- Active CSS Style -->
                <div>
                  <label class="block text-[11px] font-medium text-slate-600 dark:text-slate-400 mb-1" for="nav-style-active">
                    Active Style (When Selected)
                  </label>
                  <input
                    id="nav-style-active"
                    type="text"
                    bind:value={selectedElement.styleActive}
                    oninput={syncToSource}
                    placeholder="e.g. bg-primary text-primary-foreground font-semibold"
                    class="w-full h-8 px-2.5 text-xs font-mono rounded-md bg-slate-50 dark:bg-slate-800 border border-slate-200 dark:border-slate-700 text-slate-800 dark:text-slate-200 focus:outline-none focus:ring-1 focus:ring-indigo-500"
                  />
                </div>

                <!-- Badge Style -->
                <div>
                  <label class="block text-[11px] font-medium text-slate-600 dark:text-slate-400 mb-1" for="nav-badge-style">
                    Badge Style (Pill / Color / Pulse)
                  </label>
                  <input
                    id="nav-badge-style"
                    type="text"
                    bind:value={selectedElement.badgeStyle}
                    oninput={syncToSource}
                    placeholder="e.g. bg-rose-500 text-white font-bold animate-pulse rounded-full px-2"
                    class="w-full h-8 px-2.5 text-xs font-mono rounded-md bg-slate-50 dark:bg-slate-800 border border-slate-200 dark:border-slate-700 text-slate-800 dark:text-slate-200 focus:outline-none focus:ring-1 focus:ring-indigo-500"
                  />
                </div>

                <!-- Icon Styling: Color, Size & Effects -->
                <div class="pt-1 border-t border-slate-100 dark:border-slate-800 space-y-2">
                  <span class="text-[11px] font-semibold text-slate-700 dark:text-slate-300">Icon Customization</span>
                  
                  <!-- Color Swatches & Input -->
                  <div>
                    <label class="block text-[10px] uppercase font-mono text-slate-400 mb-1" for="nav-icon-color">
                      Icon Color
                    </label>
                    <div class="flex flex-wrap gap-1 mb-1.5">
                      {#each ICON_COLOR_SWATCHES as swatch}
                        <button
                          type="button"
                          onclick={() => {
                            selectedElement.iconColor = swatch.value;
                            syncToSource();
                          }}
                          class={"px-2 py-0.5 text-[10px] rounded border transition-colors " +
                            (selectedElement.iconColor === swatch.value
                              ? "bg-indigo-50 dark:bg-indigo-950 border-indigo-400 text-indigo-700 font-bold"
                              : "bg-slate-100 dark:bg-slate-800 border-slate-200 dark:border-slate-700 text-slate-600 dark:text-slate-400")}
                        >
                          {swatch.label}
                        </button>
                      {/each}
                    </div>
                    <input
                      id="nav-icon-color"
                      type="text"
                      bind:value={selectedElement.iconColor}
                      oninput={syncToSource}
                      placeholder="e.g. text-indigo-500 or #6366f1"
                      class="w-full h-7 px-2 text-xs font-mono rounded-md bg-slate-50 dark:bg-slate-800 border border-slate-200 dark:border-slate-700 text-slate-800 dark:text-slate-200"
                    />
                  </div>

                  <!-- Size & Effect Grid -->
                  <div class="grid grid-cols-2 gap-2">
                    <div>
                      <label class="block text-[10px] uppercase font-mono text-slate-400 mb-1" for="nav-icon-size">
                        Icon Size
                      </label>
                      <select
                        id="nav-icon-size"
                        bind:value={selectedElement.iconSize}
                        onchange={syncToSource}
                        class="w-full h-7 px-2 text-xs rounded-md bg-slate-50 dark:bg-slate-800 border border-slate-200 dark:border-slate-700 text-slate-700 dark:text-slate-300"
                      >
                        <option value="">Default (16px)</option>
                        <option value="14">Small (14px)</option>
                        <option value="18">Medium (18px)</option>
                        <option value="20">Large (20px)</option>
                        <option value="24">Extra Large (24px)</option>
                      </select>
                    </div>

                    <div>
                      <label class="block text-[10px] uppercase font-mono text-slate-400 mb-1" for="nav-icon-effect">
                        Visual Effect
                      </label>
                      <select
                        id="nav-icon-effect"
                        bind:value={selectedElement.iconEffect}
                        onchange={syncToSource}
                        class="w-full h-7 px-2 text-xs rounded-md bg-slate-50 dark:bg-slate-800 border border-slate-200 dark:border-slate-700 text-slate-700 dark:text-slate-300"
                      >
                        <option value="none">None</option>
                        <option value="pulse">Pulse (animate-pulse)</option>
                        <option value="spin">Spin (animate-spin)</option>
                        <option value="bounce">Bounce (animate-bounce)</option>
                      </select>
                    </div>
                  </div>
                </div>
              </div>
            {/if}
          </div>

          <!-- 7. Shortcut Key & Optional Fallback Action -->
          <div class="grid grid-cols-2 gap-3 pt-1">
            <div>
              <label class="block text-xs font-medium text-slate-600 dark:text-slate-400 mb-1" for="nav-shortcut">
                Shortcut Key
              </label>
              <input
                id="nav-shortcut"
                type="text"
                bind:value={selectedElement.shortcut}
                oninput={syncToSource}
                placeholder="e.g. Ctrl+K"
                class="w-full h-8 px-2 text-xs font-mono rounded-md bg-slate-50 dark:bg-slate-800 border border-slate-200 dark:border-slate-700 text-slate-800 dark:text-slate-200"
              />
            </div>
            <div>
              <label class="block text-xs font-medium text-slate-600 dark:text-slate-400 mb-1" for="nav-action">
                Fallback Action
              </label>
              <input
                id="nav-action"
                type="text"
                bind:value={selectedElement.action}
                oninput={syncToSource}
                placeholder="e.g. databases, logout"
                class="w-full h-8 px-2 text-xs font-mono rounded-md bg-slate-50 dark:bg-slate-800 border border-slate-200 dark:border-slate-700 text-slate-800 dark:text-slate-200"
              />
            </div>
          </div>
        {:else}
          <div class="h-full flex flex-col items-center justify-center text-slate-400 p-6 text-center">
            <ListFilter class="w-8 h-8 mb-2 opacity-50" />
            <p class="text-xs font-medium">Select an item or group from the left to inspect and configure properties.</p>
          </div>
        {/if}
      </div>
    </div>
  </div>

  <!-- Monaco Function Editor Modal -->
  {#if monacoModalOpen}
    <MonacoFunctionModal
      bind:open={monacoModalOpen}
      title={monacoModalTitle}
      description={monacoModalDesc}
      functionType={monacoModalType}
      initialCode={monacoInitialCode}
      onSave={handleMonacoSave}
    />
  {/if}
</div>