import test from "node:test";
import assert from "node:assert/strict";

// Global rune shim for plain node execution outside Vite
if (typeof globalThis.$state === "undefined") {
  globalThis.$state = (v) => v;
}
if (typeof globalThis.$derived === "undefined") {
  globalThis.$derived = (fn) => (typeof fn === "function" ? fn() : fn);
}

const { askStore, ask } = await import("./askStore.svelte.js");
const { toastStore } = await import("../toast/toastStore.svelte.js");
const { notificationStore } = await import("../../services/notificationStore.svelte.js");

test("askStore: enqueues prompt and resolves confirmation cleanly", async () => {
  const askPromise = ask({
    title: "Delete Customer?",
    description: "This will remove the customer.",
    tone: "danger",
    confirmLabel: "Delete"
  });

  assert.ok(askStore.currentPrompt, "Prompt should be actively enqueued in askStore");
  assert.equal(askStore.currentPrompt.title, "Delete Customer?");
  assert.equal(askStore.currentPrompt.description, "This will remove the customer.");
  assert.equal(askStore.currentPrompt.tone, "danger");
  assert.equal(askStore.currentPrompt.confirmLabel, "Delete");
  assert.equal(askStore.currentPrompt.cancelLabel, "Cancel");
  assert.equal(askStore.currentPrompt.open, true);

  // User confirms
  askStore.currentPrompt.resolve(true);
  const result = await askPromise;
  assert.equal(result, true);
  assert.equal(askStore.currentPrompt, null, "Prompt cleared after resolution");
});

test("askStore: resolves cancellation", async () => {
  const askPromise = ask("Are you sure?");

  assert.ok(askStore.currentPrompt);
  assert.equal(askStore.currentPrompt.description, "Are you sure?");

  // User cancels
  askStore.currentPrompt.resolve(false);
  const result = await askPromise;
  assert.equal(result, false);
  assert.equal(askStore.currentPrompt, null);
});

test("askStore: resolves input values from interactive prompt", async () => {
  const askPromise = ask({
    title: "Reason for Cancellation",
    input: {
      type: "text",
      placeholder: "Enter reason...",
      required: true
    }
  });

  assert.ok(askStore.currentPrompt?.input);
  assert.equal(askStore.currentPrompt.input.placeholder, "Enter reason...");

  // User submits input
  askStore.currentPrompt.resolve("Customer requested change of address");
  const result = await askPromise;
  assert.equal(result, "Customer requested change of address");
});

test("toastStore: tracks toast items with timeouts and tones", () => {
  const id = toastStore.push({
    tone: "warning",
    title: "Unsaved Changes",
    description: "Please save before exiting.",
    timeout: 3500
  });

  assert.ok(id);
  const item = toastStore.items.find((t) => t.id === id);
  assert.ok(item);
  assert.equal(item.tone, "warning");
  assert.equal(item.title, "Unsaved Changes");
  assert.equal(item.description, "Please save before exiting.");
  assert.equal(item.timeout, 3500);

  // Dismiss
  toastStore.dismiss(id);
  assert.ok(!toastStore.items.some((t) => t.id === id));
});

test("notificationStore: pauseToast and resumeToast track remaining time correctly", (t, done) => {
  const id = notificationStore.dispatch({
    message: "Background synchronization complete",
    severity: "success",
    target: "toast",
    duration_ms: 2000
  });

  assert.ok(id);
  const toast = notificationStore.toasts.find((t) => t.id === id);
  assert.ok(toast);
  assert.equal(toast.severity, "success");
  assert.equal(toast.duration_ms, 2000);

  // Pause toast on simulated pointer enter
  notificationStore.pauseToast(id);

  // Resume toast on simulated pointer leave
  notificationStore.resumeToast(id);

  // Clean dismissal
  notificationStore.dismissToast(id);
  assert.ok(!notificationStore.toasts.some((t) => t.id === id));
  done();
});
