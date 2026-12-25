<script>
  /**
   * RelationshipsViewer.svelte (Svelte 5 Runes)
   * Microsoft Access-Style Relationships Window (Database Topology)
   * 100% Real PostgreSQL Schema Graph querying live meta-objects & foreign keys.
   * Uses real DOM bounding rect measurement for pixel-perfect field-to-field connection lines.
   */
  import { onMount, tick } from "svelte";
  import { Database, Key, Link as LinkIcon, RefreshCw, RotateCcw, Move, Info } from "lucide-svelte";
  import { Dialog, Button, Input, Banner, Spinner, EmptyState } from "$lib/bos-ui/index.js";
  import { StudioApi } from "../stores/studioApi.js";
  import { studioStore } from "../stores/studioStore.svelte.js";

  let { isOpen = $bindable(false) } = $props();

  let tables = $state([]);
  let relations = $state([]);
  let links = $state([]);
  let isLoading = $state(false);
  let errorMsg = $state(null);
  let activeFilter = $state("");
  let connectedOnly = $state(false);
  let hoveredLink = $state(null);

  let containerEl = $state(null);
  let contentWidth = $state(1200);
  let contentHeight = $state(800);

  // Table drag state (Access-style movable cards)
  let draggingTable = $state(null);
  let dragStartPos = null;

  function norm(str) {
    if (!str) return "";
    return String(str).toLowerCase().replace(/[^a-z0-9]/g, "");
  }

  function matchNorm(a, b) {
    if (!a || !b) return false;
    if (a === b) return true;
    if (a + "s" === b || b + "s" === a) return true;
    if (a + "es" === b || b + "es" === a) return true;
    if (a.endsWith("y") && a.slice(0, -1) + "ies" === b) return true;
    if (b.endsWith("y") && b.slice(0, -1) + "ies" === a) return true;
    return false;
  }

  $effect(() => {
    if (isOpen) {
      loadGraph();
    }
  });

  async function loadGraph() {
    isLoading = true;
    errorMsg = null;
    try {
      const tableSummaries = await StudioApi.listMetaObjects("table");
      if (!Array.isArray(tableSummaries) || tableSummaries.length === 0) {
        tables = [];
        relations = [];
        links = [];
        return;
      }

      const seenTableKeys = new Set();
      const uniqueSummaries = tableSummaries.filter((ts) => {
        const key = norm(ts?.object_name || ts?.name || "");
        if (!key || seenTableKeys.has(key)) return false;
        seenTableKeys.add(key);
        return true;
      });

      const detailsPromises = uniqueSummaries.map(async (ts, idx) => {
        try {
          const details = await StudioApi.getMetaObject(ts.object_name);
          return { summary: ts, details, idx };
        } catch {
          try {
            const schema = await StudioApi.getEntitySchema(ts.object_name);
            return {
              summary: ts,
              details: {
                fields: (schema.columns || []).map((c) => ({
                  field_name: c.name,
                  field_type: c.data_type,
                  is_primary_key: c.is_primary_key,
                })),
                relations: [],
              },
              idx,
            };
          } catch {
            return null;
          }
        }
      });

      const results = await Promise.all(detailsPromises);

      const loadedTables = [];
      const seenLoadedTables = new Set();
      const loadedRelations = [];
      const seenRels = new Set();

      for (const res of results) {
        if (!res) continue;
        const name = res.summary.object_name;
        const tblKey = norm(name);
        if (!tblKey || seenLoadedTables.has(tblKey)) continue;
        seenLoadedTables.add(tblKey);
        const fields = (res.details.fields || []).map((f) => ({
          name: f.field_name || f.name,
          pk: !!f.is_primary_key,
          type: f.field_type || f.data_type || "Text",
          fk: null,
        }));

        if (Array.isArray(res.details.relations)) {
          for (const rel of res.details.relations) {
            const fromT = rel.from_table || name;
            const toT = rel.to_table;
            const fromC = rel.from_column;
            const toC = rel.to_column;
            const relKey = `${norm(fromT)}.${norm(fromC)}->${norm(toT)}.${norm(toC)}`;

            if (!seenRels.has(relKey)) {
              seenRels.add(relKey);
              loadedRelations.push({
                ...rel,
                from_table: fromT,
                to_table: toT,
                from_column: fromC,
                to_column: toC,
              });
            }

            const fld = fields.find((f) => matchNorm(norm(f.name), norm(fromC)));
            if (fld) {
              fld.fk = `${toT}.${toC}`;
            }
          }
        }

        loadedTables.push({
          name,
          sqlTableName: res.details?.sql_table_name || res.details?.definition?.sql_table_name || name,
          fields,
          offsetX: 0,
          offsetY: 0,
        });
      }

      // Infer implicit BOS semantic foreign keys where explicit DDL FK constraints were omitted
      const tableByNorm = new Map(loadedTables.map((t) => [norm(t.name), t]));
      const semanticAliases = [
        { suffixes: ["basecurrencycode", "defaultcurrencycode", "currencycode"], target: "currency", col: "code" },
        { suffixes: ["countrycode", "countryregioncode"], target: "countryregion", col: "code" },
        { suffixes: ["vendorno", "buyfromvendorno", "paytovendorno"], target: "vendor", col: "no" },
        { suffixes: ["customerno", "selltocustomerno", "billtocustomerno"], target: "customer", col: "no" },
        { suffixes: ["seriescode", "noseriescode"], target: "noseries", col: "code" },
        { suffixes: ["dimensioncode"], target: "dimension", col: "code" },
        { suffixes: ["rolecode", "roleid"], target: "role", col: "code" },
        { suffixes: ["userid", "username"], target: "user", col: "userName" },
        { suffixes: ["companycode"], target: "company", col: "code" },
        { suffixes: ["tenantcode"], target: "tenant", col: "code" },
      ];

      for (const tbl of loadedTables) {
        const tblNorm = norm(tbl.name);
        // Header/Line pairing (e.g., SalesInvoiceLine.documentNo -> SalesInvoiceHeader.no)
        if (tblNorm.endsWith("line")) {
          const headerNorm = `${tblNorm.slice(0, -4)}header`;
          const headerTbl = tableByNorm.get(headerNorm);
          const docField = tbl.fields.find((f) => matchNorm(norm(f.name), "documentno") || matchNorm(norm(f.name), "headerid"));
          if (headerTbl && docField) {
            const pkCol = headerTbl.fields.find((f) => f.pk)?.name || headerTbl.fields[0]?.name || "no";
            const relKey = `${tblNorm}.${norm(docField.name)}->${norm(headerTbl.name)}.${norm(pkCol)}`;
            if (!seenRels.has(relKey)) {
              seenRels.add(relKey);
              loadedRelations.push({
                from_table: tbl.name,
                from_column: docField.name,
                to_table: headerTbl.name,
                to_column: pkCol,
                cardinality: "ManyToOne",
              });
            }
            if (!docField.fk) docField.fk = `${headerTbl.name}.${pkCol}`;
          }
        }

        for (const fld of tbl.fields) {
          if (fld.pk || fld.fk) continue;
          const fldNorm = norm(fld.name);

          let targetTbl = null;
          let targetCol = null;

          for (const alias of semanticAliases) {
            if (alias.suffixes.includes(fldNorm)) {
              const cand = tableByNorm.get(alias.target);
              if (cand && norm(cand.name) !== tblNorm) {
                targetTbl = cand;
                targetCol = cand.fields.find((f) => matchNorm(norm(f.name), alias.col))?.name || cand.fields.find((f) => f.pk)?.name;
                break;
              }
            }
          }

          if (!targetTbl) {
            const suffixMatch = fld.name?.match(/^([A-Za-z0-9_]+?)(Code|No|Id|_code|_no|_id)$/);
            if (suffixMatch) {
              const prefixNorm = norm(suffixMatch[1]);
              const cand = tableByNorm.get(prefixNorm);
              if (cand && norm(cand.name) !== tblNorm) {
                const pkField = cand.fields.find((f) => f.pk) || cand.fields[0];
                if (pkField) {
                  targetTbl = cand;
                  targetCol = pkField.name;
                }
              }
            }
          }

          if (targetTbl && targetCol) {
            const relKey = `${tblNorm}.${fldNorm}->${norm(targetTbl.name)}.${norm(targetCol)}`;
            if (!seenRels.has(relKey)) {
              seenRels.add(relKey);
              loadedRelations.push({
                from_table: tbl.name,
                from_column: fld.name,
                to_table: targetTbl.name,
                to_column: targetCol,
                cardinality: "ManyToOne",
              });
            }
            fld.fk = `${targetTbl.name}.${targetCol}`;
          }
        }
      }

      // Cluster connected tables adjacent to one another at the top of the diagram
      const adj = new Map();
      for (const t of loadedTables) adj.set(norm(t.name), new Set());
      for (const r of loadedRelations) {
        const a = norm(r.from_table);
        const b = norm(r.to_table);
        if (adj.has(a) && adj.has(b) && a !== b) {
          adj.get(a).add(b);
          adj.get(b).add(a);
        }
      }
      const orderedTables = [];
      const visited = new Set();
      const connectedSeeds = loadedTables
        .filter((t) => (adj.get(norm(t.name))?.size || 0) > 0)
        .sort((a, b) => (adj.get(norm(b.name))?.size || 0) - (adj.get(norm(a.name))?.size || 0));
      for (const seed of connectedSeeds) {
        const seedKey = norm(seed.name);
        if (visited.has(seedKey)) continue;
        const queue = [seedKey];
        visited.add(seedKey);
        while (queue.length > 0) {
          const curr = queue.shift();
          const tObj = tableByNorm.get(curr);
          if (tObj) orderedTables.push(tObj);
          for (const nb of adj.get(curr) || []) {
            if (!visited.has(nb)) {
              visited.add(nb);
              queue.push(nb);
            }
          }
        }
      }
      for (const t of loadedTables) {
        if (!visited.has(norm(t.name))) orderedTables.push(t);
      }

      tables = orderedTables;
      relations = loadedRelations;

      await tick();
      updateLinks();
      setTimeout(updateLinks, 60);
      setTimeout(updateLinks, 220);
    } catch (err) {
      errorMsg = err.message || "Failed to load database relationships";
    } finally {
      isLoading = false;
    }
  }

  function updateLinks() {
    if (!containerEl) return;
    const cRect = containerEl.getBoundingClientRect();
    const scrollLeft = containerEl.scrollLeft;
    const scrollTop = containerEl.scrollTop;

    contentWidth = Math.max(containerEl.scrollWidth, cRect.width);
    contentHeight = Math.max(containerEl.scrollHeight, cRect.height);

    const newLinks = [];
    const seenLinkKeys = new Set();
    const allPorts = containerEl.querySelectorAll("[data-port-norm]");
    const allTables = containerEl.querySelectorAll("[data-table-norm]");

    for (const rel of relations) {
      const fromTblNorm = norm(rel.from_table);
      const toTblNorm = norm(rel.to_table);
      const fromColNorm = norm(rel.from_column);
      const toColNorm = norm(rel.to_column);

      let fromEl = null;
      let toEl = null;

      // Find exact port elements
      for (const p of allPorts) {
        const attr = p.getAttribute("data-port-norm") || "";
        const colonIdx = attr.indexOf(":");
        if (colonIdx === -1) continue;
        const t = attr.slice(0, colonIdx);
        const c = attr.slice(colonIdx + 1);

        if (!fromEl && matchNorm(t, fromTblNorm) && matchNorm(c, fromColNorm)) {
          fromEl = p;
        }
        if (!toEl && matchNorm(t, toTblNorm) && matchNorm(c, toColNorm)) {
          toEl = p;
        }
        if (fromEl && toEl) break;
      }

      // Fallback to table card if field is not rendered (e.g. filtered)
      let fromTblEl = fromEl?.closest("[data-table-norm]");
      let toTblEl = toEl?.closest("[data-table-norm]");

      if (!fromTblEl) {
        for (const t of allTables) {
          if (matchNorm(t.getAttribute("data-table-norm"), fromTblNorm)) {
            fromTblEl = t;
            break;
          }
        }
      }

      if (!toTblEl) {
        for (const t of allTables) {
          if (matchNorm(t.getAttribute("data-table-norm"), toTblNorm)) {
            toTblEl = t;
            break;
          }
        }
      }

      if (!fromTblEl || !toTblEl || fromTblEl === toTblEl) continue;

      const tRect1 = fromTblEl.getBoundingClientRect();
      const tRect2 = toTblEl.getBoundingClientRect();

      // Relative horizontal positioning
      const isFromLeft = tRect1.left + tRect1.width / 2 < tRect2.left + tRect2.width / 2;

      const r1 = fromEl ? fromEl.getBoundingClientRect() : tRect1;
      const r2 = toEl ? toEl.getBoundingClientRect() : tRect2;

      // Exact pixel anchor points relative to container
      const x1 = (isFromLeft ? tRect1.right : tRect1.left) - cRect.left + scrollLeft;
      const y1 = (fromEl ? r1.top + r1.height / 2 : tRect1.top + 34) - cRect.top + scrollTop;

      const x2 = (isFromLeft ? tRect2.left : tRect2.right) - cRect.left + scrollLeft;
      const y2 = (toEl ? r2.top + r2.height / 2 : tRect2.top + 34) - cRect.top + scrollTop;

      const dx = Math.max(36, Math.abs(x2 - x1) * 0.45);
      const c1x = isFromLeft ? x1 + dx : x1 - dx;
      const c2x = isFromLeft ? x2 - dx : x2 + dx;

      const key = `${rel.from_table}.${rel.from_column}->${rel.to_table}.${rel.to_column}`;
      if (seenLinkKeys.has(key)) continue;
      seenLinkKeys.add(key);

      newLinks.push({
        key,
        rel,
        d: `M ${x1} ${y1} C ${c1x} ${y1}, ${c2x} ${y2}, ${x2} ${y2}`,
        x1,
        y1,
        x2,
        y2,
        midX: (x1 + x2) / 2,
        midY: (y1 + y2) / 2,
        fromTable: rel.from_table,
        fromCol: rel.from_column,
        toTable: rel.to_table,
        toCol: rel.to_column,
        cardinality: rel.cardinality || "1:N",
      });
    }

    links = newLinks;
  }

  $effect(() => {
    if (!containerEl) return;
    const ro = new ResizeObserver(() => {
      requestAnimationFrame(updateLinks);
    });
    ro.observe(containerEl);
    containerEl.addEventListener("scroll", updateLinks, { passive: true });
    return () => {
      ro.disconnect();
      containerEl?.removeEventListener("scroll", updateLinks);
    };
  });

  $effect(() => {
    activeFilter;
    connectedOnly;
    tick().then(() => {
      updateLinks();
      setTimeout(updateLinks, 60);
    });
  });

  function onTableHeaderPointerDown(e, table) {
    if (e.button !== 0) return;
    e.preventDefault();
    e.stopPropagation();
    draggingTable = table;
    dragStartPos = {
      x: e.clientX,
      y: e.clientY,
      origX: table.offsetX || 0,
      origY: table.offsetY || 0,
    };
    window.addEventListener("pointermove", onTablePointerMove);
    window.addEventListener("pointerup", onTablePointerUp);
  }

  function onTablePointerMove(e) {
    if (!draggingTable || !dragStartPos) return;
    const dx = e.clientX - dragStartPos.x;
    const dy = e.clientY - dragStartPos.y;
    draggingTable.offsetX = dragStartPos.origX + dx;
    draggingTable.offsetY = dragStartPos.origY + dy;
    requestAnimationFrame(updateLinks);
  }

  function onTablePointerUp() {
    draggingTable = null;
    dragStartPos = null;
    window.removeEventListener("pointermove", onTablePointerMove);
    window.removeEventListener("pointerup", onTablePointerUp);
    updateLinks();
  }

  function resetLayout() {
    for (const t of tables) {
      t.offsetX = 0;
      t.offsetY = 0;
    }
    tick().then(updateLinks);
  }

  let connectedTableNorms = $derived.by(() => {
    const set = new Set();
    for (const rel of relations) {
      set.add(norm(rel.from_table));
      set.add(norm(rel.to_table));
    }
    return set;
  });

  let filteredTables = $derived(
    tables.filter((t) => {
      if (connectedOnly && !connectedTableNorms.has(norm(t.name))) return false;
      if (activeFilter && !t.name.toLowerCase().includes(activeFilter.toLowerCase())) return false;
      return true;
    })
  );
</script>

<Dialog
  bind:open={isOpen}
  title="Relationships"
  description="Live PostgreSQL schema graph"
  size="xl"
  class="max-w-6xl h-[85vh]"
>
  {#snippet children()}
    <div class="flex flex-wrap items-center justify-between gap-2 mb-3">
      <div class="text-xs text-slate-500 dark:text-slate-400 flex items-center gap-1.5">
        <Info class="size-3.5 text-indigo-500" />
        <span>Drag any table card by its header to organize your topology.</span>
      </div>
      <div class="flex flex-wrap items-center gap-2">
        <Button
          variant={connectedOnly ? "primary" : "secondary"}
          size="sm"
          icon={LinkIcon}
          onclick={() => (connectedOnly = !connectedOnly)}
          title="Show only tables that participate in foreign-key relationships"
        >
          Connected Only
        </Button>
        <Input class="w-56" type="search" size="sm" bind:value={activeFilter} placeholder="Filter tables..." />
        <Button variant="secondary" size="sm" icon={RotateCcw} onclick={resetLayout} title="Reset table layout">
          Reset
        </Button>
        <Button variant="secondary" size="sm" icon={RefreshCw} loading={isLoading} onclick={loadGraph}>
          Refresh
        </Button>
      </div>
    </div>

    <!-- Main Canvas Area with Dynamic Scroll and Sub-Pixel Connectors -->
    <div
      bind:this={containerEl}
      class="relative min-h-[32rem] max-h-[calc(85vh-12rem)] bg-slate-100/70 dark:bg-slate-950 rounded-xl border border-slate-200 dark:border-slate-800 overflow-auto p-8 select-none"
    >
      {#if isLoading && tables.length === 0}
        <div class="h-full flex flex-col items-center justify-center text-xs text-slate-400 space-y-2 py-20">
          <Spinner />
          <p>Querying live tables and foreign keys...</p>
        </div>
      {:else if errorMsg}
        <Banner tone="danger" title="Schema graph failed">{errorMsg}</Banner>
      {:else if tables.length === 0}
        <EmptyState title="No registered tables" description="Create tables with foreign keys, or install a package, to see the topology." />
      {:else}
        <!-- SVG Dynamic Relationship Join Lines -->
        <svg
          class="absolute inset-0 pointer-events-none z-20"
          style:width="{contentWidth}px"
          style:height="{contentHeight}px"
        >
          <defs>
            <filter id="rel-glow" x="-20%" y="-20%" width="140%" height="140%">
              <feDropShadow dx="0" dy="1" stdDeviation="2" flood-color="#6366F1" flood-opacity="0.45" />
            </filter>
          </defs>

          {#each links as item, idx (`${item.key}#${idx}`)}
            {@const isHovered = hoveredLink === item.key}
            <!-- Transparent wide path for responsive mouse hit-testing -->
            <path
              d={item.d}
              fill="none"
              stroke="transparent"
              stroke-width="16"
              class="pointer-events-auto cursor-pointer"
              onmouseenter={() => (hoveredLink = item.key)}
              onmouseleave={() => (hoveredLink = null)}
            />

            <!-- Visible relationship Bezier curve -->
            <path
              d={item.d}
              fill="none"
              stroke={isHovered ? "#4F46E5" : "#6366F1"}
              stroke-width={isHovered ? "3" : "2"}
              opacity={isHovered ? "1" : "0.75"}
              filter={isHovered ? "url(#rel-glow)" : undefined}
              class="pointer-events-none transition-all duration-150"
            />

            <!-- Origin port anchor dot (Foreign Key field) -->
            <circle
              cx={item.x1}
              cy={item.y1}
              r={isHovered ? "4.5" : "3.5"}
              fill={isHovered ? "#4F46E5" : "#6366F1"}
              stroke="white"
              stroke-width="1.5"
              class="pointer-events-none transition-all"
            />

            <!-- Destination port anchor dot (Primary Key field) -->
            <circle
              cx={item.x2}
              cy={item.y2}
              r={isHovered ? "4.5" : "3.5"}
              fill={isHovered ? "#10B981" : "#6366F1"}
              stroke="white"
              stroke-width="1.5"
              class="pointer-events-none transition-all"
            />

            <!-- Tooltip pill indicator on hover -->
            {#if isHovered}
              <g transform="translate({item.midX}, {item.midY - 10})" class="pointer-events-none">
                <rect
                  x="-75"
                  y="-11"
                  width="150"
                  height="22"
                  rx="11"
                  fill="#0F172A"
                  stroke="#6366F1"
                  stroke-width="1"
                />
                <text
                  x="0"
                  y="4"
                  text-anchor="middle"
                  class="fill-white text-[10px] font-mono font-medium"
                >
                  {item.fromTable}.{item.fromCol} → {item.toTable}.{item.toCol}
                </text>
              </g>
            {/if}
          {/each}
        </svg>

        <!-- Table Nodes Grid -->
        <div class="relative z-10 flex flex-wrap gap-8 items-start pb-16">
          {#each filteredTables as table, idx (`${table.name}#${idx}`)}
            <div
              data-table="{table.name}"
              data-table-norm="{norm(table.name)}"
              style:transform="translate({table.offsetX || 0}px, {table.offsetY || 0}px)"
              class="w-60 bg-white dark:bg-slate-900 rounded-xl border border-slate-300 dark:border-slate-700 shadow-md overflow-hidden shrink-0 transition-shadow hover:shadow-lg"
            >
              <!-- Node Header (Draggable) -->
              <div
                class="px-3 py-2 bg-slate-100 dark:bg-slate-800 border-b border-slate-200 dark:border-slate-700 flex items-center justify-between cursor-grab active:cursor-grabbing select-none hover:bg-slate-200/70 dark:hover:bg-slate-700/60 transition-colors"
                onpointerdown={(e) => onTableHeaderPointerDown(e, table)}
                title="Click and drag to reposition table"
              >
                <div class="flex items-center gap-1.5 min-w-0">
                  <Database class="size-3.5 text-indigo-500 shrink-0" />
                  <span class="text-xs font-bold text-slate-800 dark:text-slate-200 truncate">
                    {table.name}
                  </span>
                </div>
                <div class="flex items-center gap-1 shrink-0">
                  <span class="text-[10px] text-slate-400 font-mono">
                    {table.fields.length}
                  </span>
                  <Move class="size-3 text-slate-400" />
                </div>
              </div>

              <!-- Node Fields List -->
              <div class="divide-y divide-slate-100 dark:divide-slate-800/60 text-[11px] font-mono">
                {#each table.fields as field}
                  {@const portNorm = `${norm(table.name)}:${norm(field.name)}`}
                  {@const isFieldHighlighted = hoveredLink && (
                    hoveredLink.toLowerCase().includes(portNorm.toLowerCase())
                  )}
                  <div
                    data-port="{table.name}:{field.name}"
                    data-port-norm="{portNorm}"
                    class={"px-3 py-1.5 flex items-center justify-between relative transition-colors " +
                      (isFieldHighlighted
                        ? "bg-indigo-50/90 dark:bg-indigo-950/60 text-indigo-700 dark:text-indigo-300 font-semibold"
                        : "hover:bg-slate-50 dark:hover:bg-slate-800/40 text-slate-700 dark:text-slate-300")}
                  >
                    <span class="flex items-center gap-1.5 min-w-0">
                      {#if field.pk}
                        <Key class="size-3 text-amber-500 shrink-0 fill-current" title="Primary Key" />
                      {:else if field.fk}
                        <LinkIcon class="size-3 text-sky-500 shrink-0" title={`Foreign Key -> ${field.fk}`} />
                      {/if}
                      <span class="truncate {field.pk ? 'font-bold' : ''}">{field.name}</span>
                    </span>
                    <span class="text-[10px] text-slate-400 font-sans shrink-0 ml-2">{field.type}</span>
                  </div>
                {/each}
              </div>
            </div>
          {/each}
        </div>
      {/if}
    </div>
  {/snippet}
  {#snippet footer()}
    <span class="mr-auto text-[11px] text-slate-400">
      {tables.length} tables · {relations.length} relationships
    </span>
    <Button variant="ghost" onclick={() => (isOpen = false)}>Close</Button>
  {/snippet}
</Dialog>
