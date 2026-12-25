/**
 * Studio visual designers hosted in bos-ui.
 * Domain stores (StudioApi / studioStore) remain under components/studio/stores.
 */
export { default as StateMachineDesigner } from "./StateMachineDesigner.svelte";
export { default as PermissionSetDesigner } from "./PermissionSetDesigner.svelte";
export { default as QueryDesigner } from "./QueryDesigner.svelte";
export { default as ViewDesigner } from "./ViewDesigner.svelte";
export { default as QueryJoinCanvas } from "./QueryJoinCanvas.svelte";
export { default as QueryGridMatrix } from "./QueryGridMatrix.svelte";

// Unified meta-object designers
export { default as TableDesigner } from "$lib/components/studio/designers/TableDesigner.svelte";
export { default as PageDesigner } from "$lib/components/studio/designers/PageDesigner.svelte";
export { default as NavMenuDesigner } from "$lib/components/studio/designers/NavMenuDesigner.svelte";
export { default as ReportDesigner } from "$lib/components/studio/designers/ReportDesigner.svelte";
