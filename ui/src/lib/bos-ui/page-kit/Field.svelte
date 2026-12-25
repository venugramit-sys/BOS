<script>
  import { untrack } from "svelte";
  import FieldInput from "./FieldInput.svelte";
  import Icon from "./Icon.svelte";
  import FormField from "$lib/bos-ui/field/Field.svelte";
  import { themeStore } from "$lib/bos-ui/theme/index.js";
  import { nodeAttrs, isShown, isHidden, spanDefaults, group, boxStyle, boxClass } from "./node.js";

  let { p, c, visible = undefined } = $props();
  /** Compact card fields when user density is `sm` (ERP compact). */
  const densityCompact = $derived(themeStore.density === "sm");

  const defaults = untrack(() => spanDefaults(p));
  const fastTab = group();
  const id = $derived(`bos-f-${p.meta.name}-${c.i}`);

  const additional = $derived(c.responsive?.importance === "Additional");
  const shown = $derived(isShown(p, c, visible) && (p.design || !additional || !fastTab || fastTab.showMore));
  const required = $derived(c.field?.required && (p.design || p.editable(c)));
  const caption = $derived(c.caption ?? c.name);
  const labelPosition = $derived(c.properties?.labelPosition ?? "top");
  const isInlineControl = $derived(c.field?.control === "switch" || c.field?.control === "checkbox");
  const errorText = $derived(
    p.fieldErrors[c.field?.key] ??
    p.fieldErrors[c.field?.source] ??
    p.fieldErrors[c.name] ??
    ""
  );
  const controlHandlesError = $derived(
    !c.field?.control ||
    ["text", "number", "email", "phone", "url", "password", "masked", "textArea", "select", "date", "dateTime", "time", "lookup", "json"].includes(c.field.control)
  );
  const describedBy = $derived(
    !controlHandlesError && errorText
      ? `${id}-error`
      : c.instructional_text
        ? `${id}-hint`
        : ""
  );
</script>

{#if shown && c.field}
  <FormField
    label={caption}
    {required}
    {id}
    {labelPosition}
    {isInlineControl}
    instructionalText={c.instructional_text}
    error={controlHandlesError ? "" : errorText}
    class={boxClass(p, c, "bos-cell min-w-0")}
    style={boxStyle(c, defaults)}
    title={c.tooltip ?? undefined}
    data-field={c.name}
    data-key={c.field?.key}
    {...nodeAttrs(p, c, isHidden(p, c, visible))}
  >
    <FieldInput {p} {c} {id} label={caption} {describedBy} compact={densityCompact} />
  </FormField>
{/if}
