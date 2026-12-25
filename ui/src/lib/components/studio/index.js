import StudioWorkspace from "./StudioWorkspace.svelte";
import NavigationPane from "./NavigationPane.svelte";
import NewObjectModal from "./NewObjectModal.svelte";
import TableDesigner from "./designers/TableDesigner.svelte";
import PageDesigner from "./designers/PageDesigner.svelte";
import ReportDesigner from "./designers/ReportDesigner.svelte";
import RelationshipsViewer from "./designers/RelationshipsViewer.svelte";
import MonacoCodeStudio from "./code-editor/MonacoCodeStudio.svelte";
import { QueryDesigner } from "$lib/bos-ui/designers/index.js";
import { studioStore } from "./stores/studioStore.svelte.js";
import { StudioApi } from "./stores/studioApi.js";

export {
  StudioWorkspace,
  NavigationPane,
  NewObjectModal,
  TableDesigner,
  QueryDesigner,
  PageDesigner,
  ReportDesigner,
  RelationshipsViewer,
  MonacoCodeStudio,
  studioStore,
  StudioApi,
};

export default StudioWorkspace;
