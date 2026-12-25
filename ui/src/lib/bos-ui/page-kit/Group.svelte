<script>
  import { untrack } from "svelte";
  /** NAV FastTab: a collapsible section with a 12-column field grid and Promoted/Additional fields. */
  import { FastTab } from "$lib/bos-ui/fast-tab/index.js";
  import Icon from "./Icon.svelte";
  import { formatValue } from "./format.js";
  import { nodeAttrs, isShown, isHidden, group, setGroup, setSpanDefaults, spanDefaults, boxStyle, boxClass } from "./node.js";

  let { p, c, visible = undefined, children } = $props();

  const parent = group();
  const nested = Boolean(parent);
  const defaults = untrack(() => spanDefaults(p));
  if (nested) setSpanDefaults(defaults);

  const inside = $derived(p.C.filter((x) => x.path.startsWith(c.path + "/")));
  const hasAdditional = $derived(inside.some((x) => x.responsive?.importance === "Additional"));
  const promoted = $derived(inside.filter((x) => x.field && x.responsive?.importance === "Promoted"));

  const state = $state({ open: untrack(() => c.properties?.collapsed !== "true"), showMore: false });
  setGroup(state);

  const shown = $derived(isShown(p, c, visible));
  const summary = $derived(
    promoted
      .map((x) => formatValue(x.field, p.valueOf(x.field)))
      .filter(Boolean)
      .join(" · ")
  );
</script>

{#if shown}
  {#if nested || c.properties?.showCaption === "false" || c.properties?.header === "false" || !c.caption}
    <section class={boxClass(p, c, "bos-subgroup")} style={boxStyle(c)} {...nodeAttrs(p, c, isHidden(p, c, visible))}>
      {#if c.caption && c.properties?.showCaption !== "false"}<h4 class="bos-subgroup-title">{c.caption}</h4>{/if}
      <div class="bos-fields">{@render children?.()}</div>
    </section>
  {:else}
    <FastTab
      caption={c.caption ?? c.name}
      icon={c.style?.icon}
      iconSize={c.style?.iconSize}
      iconColor={c.style?.iconColor}
      iconBackground={c.style?.iconBackground}
      iconRadius={c.style?.iconRadius}
      bind:open={state.open}
      {summary}
      instructionalText={c.instructional_text}
      hasAdditional={hasAdditional && !p.design}
      bind:showMore={state.showMore}
      class={boxClass(p, c, "")}
      style={boxStyle(c)}
      {...nodeAttrs(p, c, isHidden(p, c, visible))}
    >
      <div class="bos-fields">{@render children?.()}</div>
    </FastTab>
  {/if}
{/if}
