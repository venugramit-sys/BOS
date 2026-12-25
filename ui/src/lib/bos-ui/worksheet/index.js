/**
 * BOS UI Worksheet
 * Enterprise high-speed spreadsheet grid with Excel/Dynamics BC feature parity:
 * - Keyboard-first QuickEntry walking (Enter)
 * - F8 copy above & Ctrl+D row duplicate
 * - 2D rectangular block selection & TSV clipboard
 * - Virtualized row rendering with multi-column sticky freezes
 * - Exact decimal calculations and live aggregates
 */

export { default as Worksheet } from "./Worksheet.svelte";
export { default } from "./Worksheet.svelte";
export * from "./model.js";
