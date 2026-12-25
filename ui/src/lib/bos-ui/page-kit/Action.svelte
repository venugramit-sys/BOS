<script>
  /**
   * Action.svelte
   * Inline action button control in page layouts.
   * Renders an interactive button wired directly to PageController triggers, codeunits, or page navigation.
   */
  import { Button } from "$lib/bos-ui/button/index.js";
  import Icon from "./Icon.svelte";
  import { nodeAttrs, isShown, isHidden, boxStyle, boxClass } from "./node.js";

  let { p, c, visible = undefined } = $props();

  const shown = $derived(isShown(p, c, visible));
  const busy = $derived(p.busyAction === c.name);
  const disabled = $derived((!p.design && !p.actionEnabled(c)) || c.properties?.disabled === "true" || c.properties?.enabled === "false");
  const primary = $derived(c.properties?.primary === "true" || c.properties?.variant === "primary");
  const ink = $derived(c.properties?.variant === "ink");
  const variant = $derived(ink ? "primary" : (c.properties?.variant ?? (primary ? "primary" : "secondary")));
  const icon = $derived(c.icon || c.style?.icon || c.properties?.icon);
  const caption = $derived(c.caption || c.name);
  const fullWidth = $derived(c.properties?.fullWidth === "true");
  const iconEnd = $derived(c.properties?.iconPosition === "end");

  async function handleClick(e) {
    if (p.design) return;
    e.stopPropagation();
    const bound = p.boundActions ?? [];
    const named = bound.find((a) => String(a.name).toLowerCase() === String(c.name).toLowerCase()) ?? c;
    await p.runAction(named, bound);
  }
</script>

{#if shown}
  <div
    class={boxClass(p, c, "bos-cell bos-action-wrap" + (fullWidth ? " is-full" : ""))}
    style={boxStyle(c, { xs: 12 })}
    {...nodeAttrs(p, c, isHidden(p, c, visible))}
  >
    <Button
      {variant}
      {disabled}
      loading={busy}
      onclick={handleClick}
      aria-label={caption}
      class={(fullWidth ? "w-full sm:w-full " : "w-full sm:w-auto ") + (ink ? "bg-slate-900 text-white border-slate-900 hover:bg-slate-800 dark:bg-slate-100 dark:text-slate-900 dark:border-slate-100 dark:hover:bg-white" : "")}
    >
      {#if icon && !busy && !iconEnd}
        <Icon name={icon} class="mr-1.5 size-4" />
      {/if}
      <span>{caption}</span>
      {#if icon && !busy && iconEnd}
        <Icon name={icon} class="ml-1.5 size-4" />
      {/if}
    </Button>
  </div>
{/if}
