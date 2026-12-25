<script module>
  // Lookup results are shared by every editor of the same relation for a short time, so a list with
  // 50 rows asks the server once per search instead of once per row.
  const LOOKUP_TTL_MS = 30_000;
  const lookupCache = new Map();

  export function cachedLookup(key, load) {
    const hit = lookupCache.get(key);
    if (hit && Date.now() - hit.at < LOOKUP_TTL_MS) return hit.promise;
    const promise = load();
    lookupCache.set(key, { at: Date.now(), promise });
    promise.catch(() => lookupCache.delete(key));
    if (lookupCache.size > 200) lookupCache.delete(lookupCache.keys().next().value);
    return promise;
  }
</script>

<script>
  /**
   * Value editor / viewer of one field control, dispatched on the resolved `field.control`.
   * Used by `Field` (card layouts) and by `Repeater` cells (`row` set, `compact`).
   */
  import { Input } from "$lib/bos-ui/input/index.js";
  import { Select } from "$lib/bos-ui/select/index.js";
  import { Switch } from "$lib/bos-ui/switch/index.js";
  import { Checkbox } from "$lib/bos-ui/checkbox/index.js";
  import { Textarea } from "$lib/bos-ui/textarea/index.js";
  import { DatePicker } from "$lib/bos-ui/date-picker/index.js";
  import { DateTimePicker } from "$lib/bos-ui/date-time-picker/index.js";
  import { TimePicker } from "$lib/bos-ui/time-picker/index.js";
  import { ColorPicker } from "$lib/bos-ui/color-picker/index.js";
  import { ImageUpload } from "$lib/bos-ui/file-upload/index.js";
  import { DrillDownLink } from "$lib/bos-ui/link/index.js";
  import { Combobox } from "$lib/bos-ui/combobox/index.js";
  import { themeStore } from "$lib/bos-ui/theme/index.js";
  import { listRecords } from "./api.js";
  import { formatValue, toLocalDateTimeInput, fromLocalDateTimeInput } from "./format.js";
  import { evalDrillDownFilters, numberFieldValue } from "./record-model.js";
  import { resolveEmphasis } from "./style.js";
  import { User, Lock, Mail, Phone, Globe } from "lucide-svelte";
  import Icon from "./Icon.svelte";

  let { p, c, row = null, compact = false, readonly = false, id = "", label = "", describedBy = "" } = $props();

  const f = $derived(c.field);
  const value = $derived(p.valueOf(f, row));
  const editable = $derived(!readonly && p.editable(c, row));
  const isDesignControl = $derived(p.design && f && f.editable !== false && !readonly);
  const error = $derived(row ? "" : (p.fieldErrors[f.key] ?? p.fieldErrors[f.source] ?? p.fieldErrors[c.name] ?? ""));
  const emphasis = $derived(resolveEmphasis(c.style, p.styleResult(c, row)));
  const text = $derived(formatValue(f, value));
  const inputClass = "bos-native-input";

  const customIcon = $derived(c.style?.icon || c.properties?.icon || null);

  // Value at focus time: a blur only validates when the user changed something.
  let focusValue;
  function onFocusIn() {
    focusValue = p.valueOf(f, row);
  }
  function onFocusOut() {
    const now = p.valueOf(f, row);
    if (String(now ?? "") !== String(focusValue ?? "")) p.validate(c, row);
  }

  const write = (v) => p.setValue(c, v, row);
  const commit = (v) => p.commit(c, v, row);

  const selectOptions = $derived([
    ...(f.required ? [] : [{ value: "", label: " " }]),
    ...(f.options ?? []).map((o) => ({ value: o.value, label: o.caption }))
  ]);

  // ----- lookup (TableRelation) -----
  const lk = $derived(f.lookup);
  const lookupLabelKey = $derived(lk?.display_fields?.find((k) => k !== lk.sql_field) ?? lk?.sql_field);
  const lookupColumns = $derived((lk?.display_fields ?? []).map((k, i) => ({ key: k, label: k.replace(/_/g, " "), primary: i === 0, mono: i === 0 })));

  let lookupAbort = null;
  $effect(() => () => lookupAbort?.abort());

  function fetchLookup(query) {
    const q = String(query ?? "").trim();
    lookupAbort?.abort();
    const ac = new AbortController();
    lookupAbort = ac;
    return cachedLookup(
      `${lk.sql_table}|${lk.sql_field}|${lookupLabelKey}|${q.toLowerCase()}`,
      () => searchLookup(q, ac.signal),
    ).catch((err) => {
      if (err?.name === "AbortError" || ac.signal.aborted) return [];
      throw err;
    });
  }

  async function searchLookup(q, signal) {
    if (!q) return (await listRecords(lk.sql_table, { limit: 25, sort: `${lk.sql_field}:asc`, signal }))?.records ?? [];
    // NAV lookups match the code or the description: query both and merge.
    const keys = [...new Set([lk.sql_field, lookupLabelKey])];
    const results = await Promise.all(
      keys.map((k) =>
        listRecords(lk.sql_table, { limit: 25, filter: { [k]: q }, signal }).catch((err) => {
          if (err?.name === "AbortError" || signal?.aborted) throw err;
          return null;
        }),
      ),
    );
    const seen = new Set();
    const out = [];
    for (const r of results) {
      for (const rec of r?.records ?? []) {
        if (seen.has(rec[lk.sql_field])) continue;
        seen.add(rec[lk.sql_field]);
        out.push(rec);
      }
    }
    return out;
  }

  // ----- json -----
  let jsonText = $state("");
  let jsonError = $state("");
  $effect(() => {
    if (f.control !== "json") return;
    const v = value;
    jsonText = v === null || v === undefined ? "" : typeof v === "string" ? v : JSON.stringify(v, null, 2);
  });
  function commitJson() {
    if (!jsonText.trim()) {
      jsonError = "";
      commit(null);
      return;
    }
    try {
      const parsed = JSON.parse(jsonText);
      jsonError = "";
      commit(parsed);
    } catch (e) {
      jsonError = `Invalid JSON: ${e.message}`;
    }
  }

  // ----- image -----
  const MAX_IMAGE_BYTES = 2 * 1024 * 1024;
  let imageError = $state("");
  function safeImage(src) {
    const s = String(src ?? "");
    return /^(https?:\/\/|\/|data:image\/(png|jpe?g|gif|webp|svg\+xml);base64,)/i.test(s) ? s : "";
  }
  function pickImage(event) {
    const file = event.currentTarget.files?.[0];
    if (!file) return;
    if (!file.type.startsWith("image/")) {
      imageError = "Choose an image file";
      return;
    }
    if (file.size > MAX_IMAGE_BYTES) {
      imageError = "Images are limited to 2 MB";
      return;
    }
    const reader = new FileReader();
    reader.onload = () => {
      imageError = "";
      commit(String(reader.result));
    };
    reader.readAsDataURL(file);
  }

  function linkHref() {
    const s = String(value ?? "");
    if (!s) return "";
    if (f.control === "email") return `mailto:${s}`;
    if (f.control === "phone") return `tel:${s.replace(/[^\d+]/g, "")}`;
    if (f.control === "url") return /^https?:\/\//i.test(s) ? s : "";
    return "";
  }

  function drillDown() {
    if (f.drill_down?.page) {
      const rec = row || p.current || p.rec;
      const filters = evalDrillDownFilters(f.drill_down.filter_dsl, rec, p.meta?.primary_key);
      p.ctx.openPage?.(f.drill_down.page, { mode: "view", filters });
    }
  }
</script>

{#if !editable && !isDesignControl}
  {#if f.control === "image" && safeImage(value)}
    <ImageUpload value={safeImage(value)} {label} {compact} readonly disabled />
  {:else if f.control === "checkbox" || f.control === "switch"}
    <Checkbox checked={value === true || value === "true"} disabled />
  {:else if f.drill_down?.page && !p.design}
    <DrillDownLink {emphasis} onclick={drillDown} {id} text={text || "0"} />
  {:else if linkHref()}
    <DrillDownLink {emphasis} href={linkHref()} target={f.control === "url" ? "_blank" : undefined} {id} text={text} />
  {:else if f.control === "masked" || f.control === "password" || f.key === "password_hash" || f.key === "password" || f.source === "passwordHash" || f.key === "client_secret" || f.source === "clientSecret" || f.key === "secret"}
    <span class={["bos-value", compact ? "bos-value-compact" : "bos-value-box", emphasis].join(" ")} {id}>{value ? "••••••••" : (compact ? "" : " ")}</span>
  {:else}
    <span class={["bos-value", compact ? "bos-value-compact" : "bos-value-box", f.control === "number" ? "bos-num" : "", emphasis].join(" ")} {id}>{text || (compact ? "" : " ")}</span>
  {/if}
{:else}
  {@const isSecretField = f.control === "masked" || f.control === "password" || f.key === "password_hash" || f.key === "password" || f.source === "passwordHash" || f.key === "client_secret" || f.source === "clientSecret" || f.key === "secret"}
  <div class={"min-w-0 " + emphasis} data-bos-field={f.key || c.name} data-bos-password={isSecretField ? "true" : undefined} onfocusin={onFocusIn} onfocusout={onFocusOut}>
    {#if f.control === "textArea"}
      <Textarea {id} name={f.key || c.name} bind:value={() => value ?? "", (v) => write(v)} rows={compact ? 1 : 3} maxlength={f.max_length} required={f.required} error={error} placeholder={f.placeholder ?? (isDesignControl ? (f.caption || c.caption || label || "") : "")} readonly={isDesignControl} aria-describedby={describedBy || undefined} />
    {:else if f.control === "number"}
      <Input {id} name={f.key || c.name} type="number" bind:value={() => value ?? "", (v) => write(numberFieldValue(f, v))} decimals={f.decimals?.[1] ?? 2} evalMath errorMessage={error} required={f.required} placeholder={f.placeholder ?? (isDesignControl ? (f.caption || c.caption || label || "") : "")} size={compact ? "sm" : null} readonly={isDesignControl} {...(describedBy ? { "aria-describedby": describedBy } : {})} />
    {:else if f.control === "checkbox"}
      <Checkbox {id} checked={value === true || value === "true"} onCheckedChange={(v) => commit(Boolean(v))} disabled={isDesignControl} aria-describedby={describedBy || undefined} />
    {:else if f.control === "switch"}
      <Switch {id} checked={value === true || value === "true"} onCheckedChange={(v) => commit(Boolean(v))} disabled={isDesignControl} aria-describedby={describedBy || undefined} />
    {:else if f.control === "date"}
      <DatePicker value={value ?? ""} workDate={themeStore.workDate} errorMessage={error} required={f.required} density={compact ? "sm" : null} onChange={(v) => commit(v || null)} />
    {:else if f.control === "dateTime"}
      <DateTimePicker {id} name={f.key || c.name} value={value ?? ""} required={f.required} errorMessage={error} density={compact ? "sm" : null} onChange={(v) => commit(v || null)} />
    {:else if f.control === "time"}
      <TimePicker {id} name={f.key || c.name} value={value ?? ""} required={f.required} errorMessage={error} density={compact ? "sm" : null} onChange={(v) => commit(v || null)} />
    {:else if f.control === "select"}
      <Select {id} name={f.key || c.name} value={value ?? ""} options={selectOptions} error={error} required={f.required} searchable={selectOptions.length > 8} aria-describedby={describedBy || undefined} onValueChange={(v) => commit(v === "" ? null : v)} />
    {:else if f.control === "lookup" && lk}
      <Combobox name={f.key || c.name} value={value ?? null} valueKey={lk.sql_field} labelKey={lookupLabelKey} columns={lookupColumns} fetchItems={fetchLookup} errorMessage={error} required={f.required} density={compact ? "sm" : null} showFactBox={!compact} onSelect={(item) => commit(item?.[lk.sql_field] ?? null)} onClear={() => commit(null)} />
    {:else if f.control === "color"}

        <ColorPicker {id} name={f.key || c.name} value={value ?? "#000000"} density={compact ? "sm" : null} onChange={(v) => commit(v)} />


    {:else if f.control === "json"}
      <div onfocusout={commitJson}>
        <Textarea {id} bind:value={jsonText} mono rows={compact ? 1 : 6} error={jsonError || error} aria-describedby={describedBy || undefined} />
      </div>

    {:else if f.control === "image"}
      <ImageUpload {id} value={value ?? ""} compact={compact} onChange={(v) => commit(v || null)} />










    {:else}
      {#snippet inputPrefix()}
        {#if customIcon}
          <Icon
            name={customIcon}
            class="shrink-0"
            size={c.style?.iconSize}
            color={c.style?.iconColor}
            background={c.style?.iconBackground}
            radius={c.style?.iconRadius}
          />

        {/if}
      {/snippet}
      <Input
        {id}
        name={f.key || c.name}
        type={f.control === "email" ? "email" : f.control === "phone" ? "tel" : f.control === "url" ? "url" : (f.control === "masked" || f.control === "password" || f.key === "password_hash" || f.key === "password" || f.source === "passwordHash" || f.key === "client_secret" || f.source === "clientSecret" || f.key === "secret") ? "password" : "text"}
        autocomplete={(f.key || c.name) === "identifier" || (f.key || c.name) === "username" ? "username webauthn" : ((f.control === "masked" || f.control === "password" || (f.key || c.name) === "password") ? "current-password" : undefined)}
        prefixSnippet={customIcon ? inputPrefix : null}
        bind:value={() => value ?? "", (v) => write(v)}
        maxlength={f.max_length}
        errorMessage={error}
        required={f.required}
        placeholder={f.placeholder ?? (isDesignControl ? (f.caption || c.caption || label || "") : "")}
        readonly={isDesignControl}
        size={compact ? "sm" : null}
        {...(describedBy ? { "aria-describedby": describedBy } : {})}
      />
    {/if}
  </div>
{/if}
