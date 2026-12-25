<script>
  import { shell } from "./shellStore.svelte.js";
  import { prefetchPage } from "$lib/bos-ui/page-kit/loader.svelte.js";
  import {
    LayoutDashboard,
    Database,
    Users,
    UserCheck,
    ShieldCheck,
    Shield,
    Activity,
    FileText,
    Sliders,
    Settings,
    Settings2,
    Table,
    Building2,
    Building,
    ArrowRightLeft,
    Layers,
    Compass,
    SquareTerminal,
    Terminal,
    Bot,
    Cpu,
    BookOpen,
    Book,
    Code2,
    Key,
    Lock,
    Globe,
    Coins,
    Sparkles,
    Folder,
    FolderKanban,
    Workflow,
    Boxes,
    FileCode,
    Plus,
    ChevronRight,
    ChevronDown,
    ChevronsUpDown,
    MoreHorizontal,
    ExternalLink,
    Zap,
    History,
    Star,
    Hash,
    Calendar,
    CreditCard,
    BarChart3,
    PieChart,
    HelpCircle,
    LifeBuoy,
    Send,
    Frame,
    Map as MapIcon,
    Briefcase,
    Plane,
    Home,
    Search,
    Wrench
  } from "lucide-svelte";
  import { cn } from "$lib/utils.js";
  import { notify } from "$lib/components/notifications/index.js";
  import { pageManifest } from "$lib/bos-ui/page-kit/index.js";
  import { canAccessPage, canAccessMenu, isSuperUser, isAdminUser, getUserRoles } from "$lib/services/routeGuard.js";

  let { collapsed = false, onNavigate = undefined, menus = undefined } = $props();

  function getAuthHeaders() {
    return { "Content-Type": "application/json" };
  }

  // Comprehensive icon dictionary matching shadcn-svelte & enterprise ERP suites
  const ICON_MAP = {
    layoutdashboard: LayoutDashboard,
    dashboard: LayoutDashboard,
    squareterminal: SquareTerminal,
    terminal: Terminal,
    playground: SquareTerminal,
    models: Bot,
    bot: Bot,
    cpu: Cpu,
    bookopen: BookOpen,
    book: Book,
    documentation: BookOpen,
    docs: BookOpen,
    settings2: Settings2,
    settings: Settings,
    sliders: Sliders,
    users: Users,
    usercheck: UserCheck,
    shieldcheck: ShieldCheck,
    shield: Shield,
    security: ShieldCheck,
    activity: Activity,
    filetext: FileText,
    table: Table,
    building2: Building2,
    building: Building,
    company: Building2,
    companies: Building2,
    arrowrightleft: ArrowRightLeft,
    layers: Layers,
    compass: Compass,
    key: Key,
    lock: Lock,
    globe: Globe,
    coins: Coins,
    currency: Coins,
    database: Database,
    sparkles: Sparkles,
    folder: Folder,
    folderkanban: FolderKanban,
    workflow: Workflow,
    boxes: Boxes,
    filecode: FileCode,
    code2: Code2,
    code: Code2,
    history: History,
    star: Star,
    zap: Zap,
    hash: Hash,
    calendar: Calendar,
    creditcard: CreditCard,
    barchart3: BarChart3,
    piechart: PieChart,
    helpcircle: HelpCircle,
    lifebuoy: LifeBuoy,
    send: Send,
    frame: Frame,
    map: MapIcon,
    travel: MapIcon,
    briefcase: Briefcase,
    plane: Plane,
    home: Home,
    search: Search,
    wrench: Wrench
  };

  function getIcon(icon) {
    if (!icon) return null;
    if (typeof icon === "function" || (typeof icon === "object" && icon !== null && "$$render" in icon)) {
      return icon;
    }
    const s = String(icon).trim();
    if (s.startsWith("#")) return Hash;
    const key = s.toLowerCase().replace(/[^a-z0-9]/g, "");
    return ICON_MAP[key] || Folder;
  }

  // 1. Resolve registered menu meta-objects from active system
  let menuMetaObjects = $derived(
    shell.metaObjects.filter((o) => o.object_type === "navmenu" || o.object_type === "menu")
  );

  // 2. Select Role-Tailored Real Database Menu
  let activeMenu = $derived.by(() => {
    const isSuper = isSuperUser(shell.currentUser);
    const isAdmin = isAdminUser(shell.currentUser);
    const userRoles = getUserRoles(shell.currentUser);

    // 0. Pre-resolved role menu from single-payload login/session bundle (0ms instant render)
    if (shell.activeMenu) {
      const def = shell.activeMenu.definition || shell.activeMenu;
      const menuName = (def?.name || shell.activeMenu.name || "").toLowerCase();
      // Security guard: Ensure unprivileged users never retain cached admin menus
      if (canAccessMenu(menuName, shell.currentUser) && def?.items?.length) {
        return def;
      }
    }

    // B. Prioritize SuperAdminMenu ONLY for Super users
    if (isSuper) {
      const superMatch = menuMetaObjects.find((m) => {
        const name = (m.definition?.name || m.name || m.object_name || "").toLowerCase();
        return name === "superadminmenu" || name.includes("superadmin");
      });
      if (superMatch?.definition?.items?.length) return superMatch.definition;
      if (superMatch?.items?.length) return superMatch;
    }

    // C. Prioritize SystemAdminMenu for Admin users (not SUPER)
    if (isAdmin) {
      const adminMatch = menuMetaObjects.find((m) => {
        const name = (m.definition?.name || m.name || m.object_name || "").toLowerCase();
        return name === "systemadminmenu" || name.includes("systemadmin") || name.includes("adminmenu");
      });
      if (adminMatch?.definition?.items?.length) return adminMatch.definition;
      if (adminMatch?.items?.length) return adminMatch;
    }

    // D. Match user's active role against real registered menus
    for (const r of userRoles) {
      const match = menuMetaObjects.find((m) => {
        const def = m.definition || m;
        return String(def.role || "").toUpperCase() === r;
      });
      if (match?.definition?.items?.length) return match.definition;
      if (match?.items?.length) return match;
    }

    // E. Fallback: Search for general/business menus ONLY (STRICTLY EXCLUDE ADMIN MENUS)
    for (const m of menuMetaObjects) {
      const name = (m.definition?.name || m.name || m.object_name || "").toLowerCase();
      const role = String(m.definition?.role || m.role || "").toUpperCase();
      if (role === "SUPER" || role === "ADMIN" || name.includes("admin")) {
        continue; // NEVER leak admin menus to unprivileged users!
      }
      if (m.definition?.items?.length) return m.definition;
      if (m.items?.length) return m;
    }

    // F. Explicit navmenu prop fallback (ignore top menubar definitions containing separator items)
    if (menus && Array.isArray(menus) && menus.length > 0) {
      const navProp = menus.find((m) => m && m.id !== "file" && m.id !== "view" && m.id !== "help");
      if (navProp) return navProp;
    }
    if (menus && typeof menus === "object" && !Array.isArray(menus)) {
      return menus;
    }

    return null;
  });

  // 3. Multi-Level Tree Normalizer (Supports parent/parentId, nested children, arbitrary depth)
  let normalizedGroups = $derived.by(() => {
    if (!activeMenu) return [];

    const rawList = Array.isArray(activeMenu)
      ? activeMenu
      : Array.isArray(activeMenu.items)
        ? activeMenu.items
        : [];

    if (rawList.length === 0) return [];

    function normalizeItem(raw, depth = 0) {
      const id = String(raw.id || raw.name || raw.key || raw.page || raw.caption || raw.label || `nav-${depth}`);
      const label = String(raw.label || raw.caption || raw.text || raw.title || raw.name || raw.page || "Menu Item");
      const icon = raw.icon || raw.iconName || raw.properties?.icon || null;
      const targetType = raw.targetType || raw.target_type || (raw.actionScript || raw.action_script ? "script" : (raw.codeunit ? "codeunit" : "page"));
      const page = raw.page || raw.properties?.page || null;
      const codeunit = raw.codeunit || raw.properties?.codeunit || null;
      const method = raw.method || raw.properties?.method || null;
      const actionScript = raw.actionScript || raw.action_script || raw.properties?.actionScript || raw.properties?.action_script || null;
      const action = raw.action || raw.properties?.action || null;
      const url = raw.url || raw.href || raw.properties?.url || null;
      const parent = raw.parent || raw.parentId || raw.parent_id || null;

      const badgeType = raw.badgeType || raw.badge_type || (raw.badgeScript || raw.badge_script ? "script" : (raw.badgeCodeunit || raw.badge_codeunit ? "codeunit" : "static"));
      const badge = raw.badge || raw.badge_field || raw.properties?.badge || null;
      const badgeCodeunit = raw.badgeCodeunit || raw.badge_codeunit || raw.properties?.badgeCodeunit || raw.properties?.badge_codeunit || null;
      const badgeMethod = raw.badgeMethod || raw.badge_method || raw.properties?.badgeMethod || raw.properties?.badge_method || null;
      const badgeScript = raw.badgeScript || raw.badge_script || raw.properties?.badgeScript || raw.properties?.badge_script || null;

      const style = raw.style || raw.properties?.style || "";
      const styleHover = raw.styleHover || raw.style_hover || raw.properties?.styleHover || raw.properties?.style_hover || "";
      const styleActive = raw.styleActive || raw.style_active || raw.properties?.styleActive || raw.properties?.style_active || "";
      const badgeStyle = raw.badgeStyle || raw.badge_style || raw.properties?.badgeStyle || raw.properties?.badge_style || "";
      const iconColor = raw.iconColor || raw.icon_color || raw.properties?.iconColor || raw.properties?.icon_color || "";
      const iconSize = raw.iconSize || raw.icon_size || raw.properties?.iconSize || raw.properties?.icon_size || "";
      const iconEffect = raw.iconEffect || raw.icon_effect || raw.properties?.iconEffect || raw.properties?.icon_effect || "none";

      const disabled = Boolean(raw.disabled || raw.properties?.disabled);
      const shortcut = raw.shortcut || raw.properties?.shortcut || null;

      const rawChildren = raw.items || raw.children || [];
      const children = Array.isArray(rawChildren)
        ? rawChildren
            .filter((c) => c && c.type !== "separator")
            .map((c) => normalizeItem(c, depth + 1))
        : [];

      return {
        id,
        name: raw.name || id,
        label,
        icon,
        targetType,
        page,
        codeunit,
        method,
        actionScript,
        action,
        url,
        parent,
        badgeType,
        badge,
        badgeCodeunit,
        badgeMethod,
        badgeScript,
        style,
        styleHover,
        styleActive,
        badgeStyle,
        iconColor,
        iconSize,
        iconEffect,
        disabled,
        shortcut,
        items: children,
        depth
      };
    }

    function linkParentReferences(items) {
      const itemMap = new globalThis.Map();
      const roots = [];

      function indexItem(it) {
        itemMap.set(it.id, it);
        itemMap.set(it.name, it);
        for (const child of it.items) indexItem(child);
      }
      for (const it of items) indexItem(it);

      for (const it of items) {
        if (it.parent && itemMap.has(it.parent) && it.parent !== it.id && it.parent !== it.name) {
          const p = itemMap.get(it.parent);
          if (!p.items.some((c) => c.id === it.id)) {
            p.items.push(it);
          }
        } else {
          roots.push(it);
        }
      }

      return roots;
    }

    const groups = [];

    for (const entry of rawList) {
      if (!entry || entry.type === "separator") continue;
      const isGroup = (entry.kind === "group" || !entry.page) && Array.isArray(entry.items) && entry.items.length > 0;

      if (isGroup) {
        // Exclude user profile menu items from main sidebar list (they render in NavUser popover)
        const gName = String(entry.name || entry.id || "").toLowerCase();
        if (gName === "usermenu" || entry.target_type === "usermenu" || entry.target === "usermenu") {
          continue;
        }
        const groupLabel = String(entry.label || entry.caption || entry.name || "Navigation");
        const groupItems = (entry.items || [])
          .filter((it) => it && it.type !== "separator")
          .map((it) => normalizeItem(it, 0));
        const linkedItems = linkParentReferences(groupItems);

        groups.push({
          id: entry.name || entry.id || groupLabel,
          label: groupLabel,
          items: linkedItems
        });
      } else {
        const normalized = normalizeItem(entry, 0);
        let defaultGroup = groups.find((g) => g.id === "default");
        if (!defaultGroup) {
          defaultGroup = { id: "default", label: "", items: [] };
          groups.push(defaultGroup);
        }
        defaultGroup.items.push(normalized);
      }
    }

    for (const g of groups) {
      g.items = linkParentReferences(g.items);
    }

    // Security Gate: Filter out any items or child items the user is not entitled to see
    function filterItem(it) {
      if (!it) return false;
      if (it.page && !canAccessPage(it.page, shell.currentUser).allowed) {
        return false;
      }
      const act = typeof it.action === "string" ? it.action : (typeof it.action === "object" ? String(it.action?.name || it.action?.code || "") : "");
      if (act && (act === "/studio" || act.toLowerCase().includes("studio")) && !isSuper) {
        return false;
      }
      if (Array.isArray(it.items) && it.items.length > 0) {
        it.items = it.items.filter(filterItem);
      }
      return true;
    }

    const filteredGroups = [];
    for (const g of groups) {
      const allowedItems = g.items.filter(filterItem);
      if (allowedItems.length > 0) {
        filteredGroups.push({ ...g, items: allowedItems });
      }
    }

    return filteredGroups;
  });

  // 4. Expand / collapse state with LocalStorage persistence
  let openSubmenus = $state(loadInitialOpenState());

  function loadInitialOpenState() {
    if (typeof window !== "undefined") {
      try {
        const saved = localStorage.getItem("bos_sidebar_open_submenus");
        if (saved) return JSON.parse(saved);
      } catch {}
    }
    return {
      SecurityAndAccess: true,
      PlatformOperations: true,
      DevelopmentGroup: true,
      DevToolsItem: true,
      Playground: true
    };
  }

  function toggleSubmenu(id) {
    openSubmenus[id] = !openSubmenus[id];
    if (typeof window !== "undefined") {
      try {
        localStorage.setItem("bos_sidebar_open_submenus", JSON.stringify(openSubmenus));
      } catch {}
    }
  }

  // 5. Auto-expand ancestor parents of active tab
  $effect(() => {
    const activePage = shell.activeTabId;
    if (!activePage) return;

    function checkAndExpand(item) {
      if (item.page === activePage) return true;
      let hasChildActive = false;
      for (const child of item.items || []) {
        if (checkAndExpand(child)) hasChildActive = true;
      }
      if (hasChildActive) {
        openSubmenus[item.id] = true;
        openSubmenus[item.name] = true;
      }
      return hasChildActive;
    }

    for (const g of normalizedGroups) {
      for (const it of g.items) {
        checkAndExpand(it);
      }
    }
  });

  // Dynamic badge counter store
  let dynamicBadges = $state({});

  async function loadDynamicBadge(item) {
    if (item.badgeType === "codeunit" || item.badgeType === "script" || item.badgeCodeunit || item.badgeScript) {
      try {
        const res = await fetch("/api/navmenu/eval-badge", {
          method: "POST",
          headers: getAuthHeaders(),
          body: JSON.stringify({
            menu: activeMenu?.name || activeMenu?.object_name || "",
            item_id: item.id
          })
        });
        const data = await res.json();
        if (data.success && typeof data.count === "number") {
          dynamicBadges[item.id] = data.count;
        }
      } catch (err) {
        console.warn("Failed to evaluate dynamic badge for", item.id, err);
      }
    }
    if (item.items && item.items.length > 0) {
      for (const child of item.items) {
        loadDynamicBadge(child);
      }
    }
  }

  $effect(() => {
    if (normalizedGroups && normalizedGroups.length > 0) {
      for (const g of normalizedGroups) {
        for (const it of g.items) {
          loadDynamicBadge(it);
        }
      }
    }
  });

  function isItemActive(item) {
    const target = item.page || item.id || item.name;
    if (shell.activeTabId && shell.activeTabId === target) return true;
    if (!shell.activeTabId && (target === "RoleCenter" || target === "Overview")) return true;
    return false;
  }

  async function handleItemClick(item) {
    if (item.disabled) return;

    if (item.url) {
      window.open(item.url, "_blank");
      onNavigate?.(item);
      return;
    }

    // 1. Codeunit Execution Action
    if (item.targetType === "codeunit" || (item.codeunit && !item.page)) {
      try {
        const res = await fetch("/api/navmenu/execute", {
          method: "POST",
          headers: getAuthHeaders(),
          body: JSON.stringify({
            menu: activeMenu?.name || activeMenu?.object_name || "",
            item_id: item.id,
            params: {}
          })
        });
        const data = await res.json();
        if (data.notifications && Array.isArray(data.notifications) && data.notifications.length > 0) {
          for (const notif of data.notifications) {
            const msg = notif.message || notif.text;
            if (msg) {
              const sev = notif.severity ? String(notif.severity).toLowerCase() : "success";
              const title = notif.title || (sev === "error" ? "Execution Error" : "Codeunit Executed");
              if (sev === "error") notify.error(msg, { title });
              else if (sev === "warning") notify.warning(msg, { title });
              else if (sev === "info") notify.info(msg, { title });
              else notify.success(msg, { title });
            }
          }
        } else if (data.messages && Array.isArray(data.messages) && data.messages.length > 0) {
          for (const m of data.messages) {
            const msg = m.message || m.text;
            if (msg) {
              const sev = (m.type || m.severity || "info").toLowerCase();
              if (sev === "error") notify.error(msg, { title: m.title || "Execution Error" });
              else if (sev === "warning") notify.warning(msg, { title: m.title || "Warning" });
              else if (sev === "info") notify.info(msg, { title: m.title || "Information" });
              else notify.success(msg, { title: m.title || "Codeunit Executed" });
            }
          }
        } else if (data.success || res.ok) {
          notify.success(`Executed ${item.codeunit}.${item.method || 'run'} successfully.`, {
            title: "Codeunit Executed"
          });
        } else {
          notify.error(data.error || data.message || "Failed to execute codeunit", {
            title: "Execution Error"
          });
        }
      } catch (err) {
        notify.error(err.message || "Network error executing codeunit", {
          title: "Execution Error"
        });
      }
      if (item.page) {
        const pageEntry = pageManifest.entry(item.page);
        shell.openTab({
          id: item.page,
          title: pageEntry?.caption || item.label,
          pageType: pageEntry?.page_type,
          type: "page",
          page: item.page
        });
      }
      onNavigate?.(item);
      return;
    }

    // 2. Custom BOS-Script Execution Action
    if (item.targetType === "script" || (item.actionScript && !item.page)) {
      try {
        const res = await fetch("/api/navmenu/execute", {
          method: "POST",
          headers: getAuthHeaders(),
          body: JSON.stringify({
            menu: activeMenu?.name || activeMenu?.object_name || "",
            item_id: item.id,
            params: {}
          })
        });
        const data = await res.json();
        if (data.notifications && Array.isArray(data.notifications) && data.notifications.length > 0) {
          for (const notif of data.notifications) {
            const msg = notif.message || notif.text;
            if (msg) {
              const sev = notif.severity ? String(notif.severity).toLowerCase() : "success";
              const title = notif.title || (sev === "error" ? "Execution Error" : "BOS-Script Executed");
              if (sev === "error") notify.error(msg, { title });
              else if (sev === "warning") notify.warning(msg, { title });
              else if (sev === "info") notify.info(msg, { title });
              else notify.success(msg, { title });
            }
          }
        } else if (data.messages && Array.isArray(data.messages) && data.messages.length > 0) {
          for (const m of data.messages) {
            const msg = m.message || m.text;
            if (msg) {
              const sev = (m.type || m.severity || "info").toLowerCase();
              if (sev === "error") notify.error(msg, { title: m.title || "Execution Error" });
              else if (sev === "warning") notify.warning(msg, { title: m.title || "Warning" });
              else if (sev === "info") notify.info(msg, { title: m.title || "Information" });
              else notify.success(msg, { title: m.title || "BOS-Script Executed" });
            }
          }
        } else if (data.success || res.ok) {
          notify.success(data.message || "Navigation script executed successfully.", {
            title: "BOS-Script Executed"
          });
        } else {
          notify.error(data.error || data.message || "Failed to execute script", {
            title: "Script Error"
          });
        }
      } catch (err) {
        notify.error(err.message || "Network error executing script", {
          title: "Script Error"
        });
      }
      if (item.page) {
        const pageEntry = pageManifest.entry(item.page);
        shell.openTab({
          id: item.page,
          title: pageEntry?.caption || item.label,
          pageType: pageEntry?.page_type,
          type: "page",
          page: item.page
        });
      }
      onNavigate?.(item);
      return;
    }

    // 3. System Navigation fallbacks
    if (item.action === "databases" || item.page === "databases") {
      shell.openDbManager();
      onNavigate?.(item);
      return;
    }

    if (item.action === "dev-studio" || item.page === "dev-studio") {
      shell.navigate("/studio");
      onNavigate?.(item);
      return;
    }

    if (item.action && typeof item.action === "function") {
      item.action(item);
      onNavigate?.(item);
      return;
    }

    if (item.page === "RoleCenter" || item.id === "RoleCenter") {
      shell.activeTabId = "";
      onNavigate?.(item);
      return;
    }

    // 4. Page Navigation
    if (item.page) {
      const pageEntry = pageManifest.entry(item.page);
      shell.openTab({
        id: item.page,
        title: pageEntry?.caption || item.label,
        pageType: pageEntry?.page_type,
        type: "page"
      });
      onNavigate?.(item);
    }
  }
</script>

<!-- SHADCN-SVELTE SIDEBAR-07 MULTI-LEVEL NESTED NAVIGATION -->
<div class="flex-1 overflow-y-auto px-2 py-2 space-y-4 select-none">
  {#each normalizedGroups as group (group.id)}
    <div class="space-y-1">
      {#if !collapsed && group.label}
        <!-- SidebarGroupLabel (matching "Platform", "Projects", etc.) -->
        <div class="px-2 py-1 text-xs font-semibold text-slate-500/90 dark:text-slate-400 tracking-tight uppercase">
          {group.label}
        </div>
      {/if}

      <!-- SidebarMenu Items Container -->
      <div class="space-y-0.5">
        {#each group.items as item (item.id)}
          {@render renderMenuItem(item, 0)}
        {/each}
      </div>
    </div>
  {/each}
</div>

<!-- Recursive Multi-Level Menu Item Snippet (Arbitrary Depth L1 -> L2 -> L3...) -->
{#snippet renderMenuItem(item, depth)}
  {@const hasChildren = Array.isArray(item.items) && item.items.length > 0}
  {@const isActive = isItemActive(item)}
  {@const isOpen = Boolean(openSubmenus[item.id] ?? openSubmenus[item.name])}
  {@const IconCmp = getIcon(item.icon)}

  <!-- Custom icon size & effect classes -->
  {@const effectClass = item.iconEffect === "pulse" ? "animate-pulse" : item.iconEffect === "spin" ? "animate-spin" : item.iconEffect === "bounce" ? "animate-bounce" : ""}
  {@const sizeClass = item.iconSize ? (item.iconSize.startsWith("size-") ? item.iconSize : `size-[${item.iconSize}px]`) : (depth === 0 ? "size-4" : "size-3.5")}
  {@const iconStyleClass = cn(sizeClass, effectClass, item.iconColor || (isActive ? "text-slate-900 dark:text-slate-100" : "text-slate-400 dark:text-slate-500 group-hover:text-slate-700 dark:group-hover:text-slate-200"))}

  <!-- Dynamic badge counter / static badge value -->
  {@const displayBadge = dynamicBadges[item.id] !== undefined ? dynamicBadges[item.id] : item.badge}
  {@const badgeClass = cn(
    "px-1.5 py-0.5 rounded text-[10px] font-semibold transition-colors",
    item.badgeStyle || "bg-slate-200/80 dark:bg-slate-800 text-slate-600 dark:text-slate-300"
  )}

  <!-- Custom styles: default, hover, active -->
  {@const customItemClass = cn(
    item.style,
    item.styleHover && "hover:" + item.styleHover,
    isActive && item.styleActive
  )}

  {#if hasChildren}
    <!-- Collapsible Parent Item (e.g. Playground, User & Access Management) -->
    <div class="relative group/parent">
      <button
        type="button"
        onclick={() => toggleSubmenu(item.id)}
        class={cn(
          "w-full flex items-center gap-2.5 px-2 py-2 rounded-lg text-sm font-medium transition-colors text-left cursor-pointer group select-none",
          isOpen
            ? "text-slate-900 dark:text-slate-100 font-medium hover:bg-slate-200/50 dark:hover:bg-slate-800/60"
            : "text-slate-600 dark:text-slate-400 hover:text-slate-900 dark:hover:text-slate-100 hover:bg-slate-200/50 dark:hover:bg-slate-800/50",
          collapsed && "justify-center px-0 py-2",
          customItemClass
        )}
        title={collapsed ? item.label : undefined}
        aria-expanded={isOpen}
      >
        {#if IconCmp}
          <IconCmp class={cn(iconStyleClass, "shrink-0 transition-colors")} />
        {/if}

        {#if !collapsed}
          <span class="truncate flex-1 text-left">
            {item.label}
          </span>

          {#if displayBadge !== null && displayBadge !== undefined && displayBadge !== ""}
            <span class={cn(badgeClass, "mr-1")}>
              {displayBadge}
            </span>
          {/if}

          <!-- Rotating Chevron -->
          <ChevronRight
            class={cn(
              "size-4 text-slate-400 transition-transform duration-200 shrink-0",
              isOpen && "rotate-90"
            )}
          />
        {/if}
      </button>

      <!-- Nested Submenu Container with Tree Line (sidebar-07 SidebarMenuSub) -->
      {#if isOpen && !collapsed}
        <div class="border-l border-slate-200 dark:border-slate-800 ml-4 pl-2.5 my-0.5 space-y-0.5">
          {#each item.items as child (child.id)}
            {@render renderMenuItem(child, depth + 1)}
          {/each}
        </div>
      {/if}
    </div>
  {:else}
    <!-- Leaf Item (Direct Action / Page Navigation) -->
    <button
      type="button"
      onclick={() => handleItemClick(item)}
      onpointerenter={() => item.page && prefetchPage(item.page)}
      onfocus={() => item.page && prefetchPage(item.page)}
      class={cn(
        "w-full flex items-center gap-2 px-2 py-1.5 rounded-md text-xs font-medium transition-colors text-left cursor-pointer select-none group",
        isActive
          ? (item.styleActive || "bg-slate-200/80 dark:bg-slate-800/80 text-slate-900 dark:text-slate-100 font-semibold shadow-2xs")
          : "text-slate-600 dark:text-slate-400 hover:text-slate-900 dark:hover:text-slate-100 hover:bg-slate-200/50 dark:hover:bg-slate-800/50",
        collapsed && "justify-center px-0 py-2",
        customItemClass
      )}
      title={collapsed ? item.label : undefined}
    >
      {#if IconCmp && (depth === 0 || item.icon)}
        <IconCmp class={cn(iconStyleClass, "shrink-0 transition-colors")} />
      {/if}

      {#if !collapsed}
        <span class="truncate flex-1 text-left">
          {item.label}
        </span>

        {#if item.shortcut}
          <span class="text-[10px] text-slate-400 dark:text-slate-500 font-mono">
            {item.shortcut}
          </span>
        {/if}

        {#if displayBadge !== null && displayBadge !== undefined && displayBadge !== ""}
          <span class={badgeClass}>
            {displayBadge}
          </span>
        {/if}
      {/if}
    </button>
  {/if}
{/snippet}
