import Root from "./alert-dialog.svelte";
import Trigger from "./alert-dialog-trigger.svelte";
import Portal from "./alert-dialog-portal.svelte";
import Overlay from "./alert-dialog-overlay.svelte";
import Content from "./alert-dialog-content.svelte";
import Header from "./alert-dialog-header.svelte";
import Footer from "./alert-dialog-footer.svelte";
import Title from "./alert-dialog-title.svelte";
import Description from "./alert-dialog-description.svelte";
import Action from "./alert-dialog-action.svelte";
import Cancel from "./alert-dialog-cancel.svelte";
import AskDialog from "./AskDialog.svelte";
import AskDialogHost from "./AskDialogHost.svelte";
import { askStore, ask } from "./askStore.svelte.js";

const AlertDialog = {
  Root,
  Trigger,
  Portal,
  Overlay,
  Content,
  Header,
  Footer,
  Title,
  Description,
  Action,
  Cancel
};

export {
  AlertDialog,
  Root,
  Trigger,
  Portal,
  Overlay,
  Content,
  Header,
  Footer,
  Title,
  Description,
  Action,
  Cancel,
  // Canonical names for shadcn-svelte compatibility
  Root as AlertDialogRoot,
  Trigger as AlertDialogTrigger,
  Portal as AlertDialogPortal,
  Overlay as AlertDialogOverlay,
  Content as AlertDialogContent,
  Header as AlertDialogHeader,
  Footer as AlertDialogFooter,
  Title as AlertDialogTitle,
  Description as AlertDialogDescription,
  Action as AlertDialogAction,
  Cancel as AlertDialogCancel,
  // Full-featured ask dialog & imperative store
  AskDialog,
  AskDialogHost,
  askStore,
  ask
};

export default AskDialog;
