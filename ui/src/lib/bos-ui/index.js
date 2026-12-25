/**
 * BOS UI Component Library
 *
 * Enterprise-grade UI components extending shadcn-svelte primitives.
 * All components are Svelte 5 (runes), zero-mock, production-ready.
 *
 * Usage:
 *   import { Menubar, MenuHelpers } from "$lib/bos-ui/menu";
 *   import { Input } from "$lib/bos-ui/input";
 *   import { Combobox } from "$lib/bos-ui/combobox";
 *   import { DatePicker } from "$lib/bos-ui/date-picker";
 *   import { Button, Dialog, DataGrid, DataTable, CommandPalette } from "$lib/bos-ui";
 *   import { AppShell, shell, PageHost, pageManifest, QueryDesigner } from "$lib/bos-ui";
 *
 * Note: page-kit layout primitives (Field/Tabs/Label/…) and shell StatusBar are NOT
 * re-exported here — they clash with bos-ui control names. Import them from
 * `$lib/bos-ui/page-kit` or `$lib/bos-ui/shell` directly.
 */

export * from "./menu/index.js";
export * from "./input/index.js";
export * from "./combobox/index.js";
export * from "./date-picker/index.js";
export * from "./theme/index.js";
export * from "./button/index.js";
export * from "./badge/index.js";
export * from "./checkbox/index.js";
export * from "./switch/index.js";
export * from "./select/index.js";
export * from "./textarea/index.js";
export * from "./field/index.js";
export * from "./tabs/index.js";
export * from "./dialog/index.js";
export * from "./alert-dialog/index.js";
export * from "./banner/index.js";
export * from "./toast/index.js";
export * from "./tooltip/index.js";
export * from "./kbd/index.js";
export * from "./spinner/index.js";
export * from "./empty-state/index.js";
export * from "./toolbar/index.js";
export * from "./status-bar/index.js";
export * from "./context-menu/index.js";
export * from "./command-palette/index.js";
export * from "./split-pane/index.js";
export * from "./tree/index.js";
export * from "./data-grid/index.js";
export * from "./data-table/index.js";
export * from "./datasheet/index.js";
export { Worksheet, columnsFromIr } from "./worksheet/index.js";
export * from "./search-input/index.js";
export * from "./filter-pills/index.js";
export * from "./property-row/index.js";
export * from "./split-button/index.js";
export * from "./condition-builder/index.js";
export * from "./icon-picker/index.js";
export * from "./date-time-picker/index.js";
export * from "./time-picker/index.js";
export * from "./color-picker/index.js";
export * from "./file-upload/index.js";
export * from "./fast-tab/index.js";
export * from "./link/index.js";
export * from "./record-navigator/index.js";

// App shell (workspace chrome) — StatusBar exported as ShellStatusBar to avoid clash
export {
  AppShell,
  TopNavBar,
  TopCommandBar,
  SidebarNav,
  NavSwitcher,
  NavMain,
  NavSecondary,
  NavUser,
  WorkspaceTabs,
  FactBoxDrawer,
  MobileBottomNav,
  StatusBar as ShellStatusBar,
  EnvironmentDialog,
  DatabaseManagerDialog,
  UserProfilePage,
  SignIn,
  InitialSetupWizard,
  PageSurface,
  shell
} from "./shell/index.js";

// Page-kit host / manifest (layout comps stay under $lib/bos-ui/page-kit)
export { default as PageHost } from "./page-kit/PageHost.svelte";
export {
  pageManifest,
  loadPageComponent,
  loadPreview,
  prefetchPage,
  prefetchAllPages,
  createPage,
  PageController,
  fx
} from "./page-kit/index.js";

