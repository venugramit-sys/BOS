// @ts-check
import { toastStore } from "$lib/bos-ui/toast/toastStore.svelte.js";

/**
 * @typedef {'info' | 'success' | 'warning' | 'error'} NotificationSeverity
 * @typedef {'toast' | 'popup' | 'infield' | 'banner'} NotificationTarget
 * 
 * @typedef {Object} NotificationItem
 * @property {string} id
 * @property {NotificationSeverity} severity
 * @property {NotificationTarget} target
 * @property {string} [title]
 * @property {string} message
 * @property {string} [hint]
 * @property {string} [field]
 * @property {string} [code]
 * @property {string} [details]
 * @property {number} [duration_ms]
 * @property {string} timestamp
 * @property {boolean} [read]
 * @property {Array<any>} [actions]
 */

/** Map notification severity → bos-ui toast tone (Milestone 8 UX3 single viewport). */
function severityToTone(severity) {
  if (severity === "error") return "danger";
  if (severity === "success" || severity === "warning" || severity === "info") return severity;
  return "info";
}

/**
 * Obtains a short-lived, single-use ticket for the notifications SSE stream
 * (`POST /api/notifications/stream-ticket`), so the session token never appears in a URL.
 * Returns "" when the node predates tickets (404/405): the same-origin EventSource then
 * authenticates with the HttpOnly session cookie alone. Returns null when the stream
 * must not be opened (no session, server error, network failure).
 * @param {string} baseUrl
 * @returns {Promise<string | null>}
 */
export async function fetchStreamTicket(baseUrl = "") {
  try {
    const res = await fetch(`${baseUrl}/api/notifications/stream-ticket`, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      credentials: baseUrl ? "include" : "same-origin",
    });
    if (res.status === 404 || res.status === 405) return "";
    if (!res.ok) return null;
    const data = await res.json().catch(() => null);
    const ticket = data?.ticket ?? data?.streamTicket ?? data?.stream_ticket;
    return typeof ticket === "string" && ticket ? ticket : null;
  } catch {
    return null;
  }
}

class NotificationStore {
  /** @type {NotificationItem[]} */
  toasts = $state([]);

  /** @type {NotificationItem | null} */
  modalAlert = $state(null);

  /** @type {Record<string, string>} */
  fieldErrors = $state({});

  /** @type {NotificationItem[]} */
  history = $state([]);

  /** @type {boolean} */
  isSseConnected = $state(false);

  /** @type {EventSource | null} */
  #eventSource = null;

  /** @type {any} */
  #reconnectTimer = null;

  #sseGeneration = 0;

  /** @type {Map<string, { timer: any, remaining: number, startTime: number }>} */
  #toastTimers = new Map();

  get unreadCount() {
    return this.history.filter((n) => !n.read).length;
  }

  /**
   * Dispatches a unified notification into appropriate channels
   * @param {Partial<NotificationItem> & { message: string }} notif
   */
  dispatch(notif) {
    const item = {
      id: notif.id || `notif_${Date.now()}_${Math.random().toString(36).slice(2, 7)}`,
      severity: notif.severity || "info",
      target: notif.target || "toast",
      title: notif.title || "",
      message: notif.message,
      hint: notif.hint,
      field: notif.field,
      code: notif.code,
      details: notif.details,
      duration_ms: notif.duration_ms ?? (notif.severity === "error" ? 8000 : 5000),
      timestamp: notif.timestamp || new Date().toISOString(),
      read: false,
      actions: notif.actions || [],
    };

    // 1. Add to historical log for the Notification Drawer
    this.history = [item, ...this.history.slice(0, 99)];

    // 2. Deliver according to target
    switch (item.target) {
      case "popup":
        this.modalAlert = item;
        break;
      case "infield":
        if (item.field) {
          this.fieldErrors = {
            ...this.fieldErrors,
            [item.field]: item.message,
          };
        }
        // Also show a toast if critical
        if (item.severity === "error") {
          this.#addToast(item);
        }
        break;
      case "banner":
      case "toast":
      default:
        this.#addToast(item);
        break;
    }

    return item.id;
  }

  /**
   * @param {NotificationItem} item
   */
  #addToast(item) {
    // Milestone 8 UX3: single toast surface via bos-ui toastStore (legacy ToastContainer demoted).
    // Keep a thin mirror on `this.toasts` for any residual readers / pause helpers.
    const msg = String(item.message || "").trim();
    const now = Date.now();
    const dup = this.toasts.find((t) => {
      if (String(t.message || "").trim() !== msg) return false;
      const ts = Date.parse(t.timestamp || "") || 0;
      return now - ts < 2000;
    });
    if (dup) return;

    this.toasts = [...this.toasts, item];
    toastStore.push({
      tone: severityToTone(item.severity),
      title: item.title || item.message || "",
      description: item.title ? item.message || "" : item.hint || "",
      timeout: item.duration_ms ?? 4000,
    });

    if (item.duration_ms && item.duration_ms > 0) {
      this.#scheduleDismiss(item.id, item.duration_ms);
    }
  }

  #scheduleDismiss(id, delay) {
    const existing = this.#toastTimers.get(id);
    if (existing?.timer) clearTimeout(existing.timer);

    const timer = setTimeout(() => {
      this.#toastTimers.delete(id);
      this.dismissToast(id);
    }, delay);

    this.#toastTimers.set(id, {
      timer,
      remaining: delay,
      startTime: Date.now()
    });
  }

  pauseToast(id) {
    const entry = this.#toastTimers.get(id);
    if (!entry) return;
    if (entry.timer) clearTimeout(entry.timer);
    const elapsed = Date.now() - entry.startTime;
    entry.remaining = Math.max(0, entry.remaining - elapsed);
    entry.timer = null;
  }

  resumeToast(id) {
    const entry = this.#toastTimers.get(id);
    if (!entry || entry.timer || entry.remaining <= 0) return;
    this.#scheduleDismiss(id, entry.remaining);
  }

  /**
   * Helper to display a toast
   * @param {{ message: string, severity?: NotificationSeverity, title?: string, details?: string, code?: string, duration_ms?: number }} param0
   */
  showToast({ message, severity = "info", title = "", details = "", code = "", duration_ms }) {
    return this.dispatch({
      message,
      severity,
      title,
      details,
      code,
      target: "toast",
      duration_ms,
    });
  }

  /**
   * Helper to display a popup modal alert
   * @param {{ message: string, severity?: NotificationSeverity, title?: string, details?: string, code?: string, actions?: any[] }} param0
   */
  showPopup({ message, severity = "error", title = "Alert", details = "", code = "", actions = [] }) {
    return this.dispatch({
      message,
      severity,
      title,
      details,
      code,
      target: "popup",
      actions,
    });
  }

  closePopup() {
    this.modalAlert = null;
  }

  dismissToast(id) {
    const entry = this.#toastTimers.get(id);
    if (entry?.timer) clearTimeout(entry.timer);
    this.#toastTimers.delete(id);
    this.toasts = this.toasts.filter((t) => t.id !== id);
  }

  setFieldError(field, message) {
    this.fieldErrors = {
      ...this.fieldErrors,
      [field]: message,
    };
  }

  clearFieldError(field) {
    if (this.fieldErrors[field]) {
      const next = { ...this.fieldErrors };
      delete next[field];
      this.fieldErrors = next;
    }
  }

  clearAllFieldErrors() {
    this.fieldErrors = {};
  }

  markAllRead() {
    this.history = this.history.map((n) => ({ ...n, read: true }));
  }

  clearHistory() {
    this.history = [];
  }

  /**
   * Inspects HTTP response and payload to automatically display notifications and field errors
   * @param {Response} response
   * @param {any} data
   */
  handleApiResponse(response, data = {}) {
    let hasNotified = false;

    // 1. Parse 'x-bos-notifications' header if present
    const headerNotifs = response.headers.get("x-bos-notifications");
    if (headerNotifs) {
      try {
        const parsed = JSON.parse(headerNotifs);
        if (Array.isArray(parsed)) {
          for (const notif of parsed) {
            this.dispatch(notif);
            hasNotified = true;
          }
        }
      } catch (err) {
        console.error("[notificationStore] Failed to parse x-bos-notifications header", err);
      }
    }

    // 2. Parse response body notifications array
    if (data && Array.isArray(data.notifications)) {
      for (const notif of data.notifications) {
        this.dispatch(notif);
        hasNotified = true;
      }
    }

    // 3. Parse in-field validation errors
    if (data && data.field_errors && typeof data.field_errors === "object") {
      this.fieldErrors = {
        ...this.fieldErrors,
        ...data.field_errors,
      };
      hasNotified = true;
    }

    // 4. Fallback if request failed and no notification was surfaced
    if (!response.ok && !hasNotified) {
      const errorMsg = data?.message || data?.error || `Request failed with status ${response.status}`;
      this.dispatch({
        severity: "error",
        target: response.status >= 500 ? "popup" : "toast",
        title: response.status >= 500 ? "Server Error" : "Validation Error",
        message: errorMsg,
        code: data?.code || `HTTP_${response.status}`,
        details: typeof data === "object" ? JSON.stringify(data, null, 2) : String(data),
      });
    }

    return !hasNotified && !response.ok;
  }

  /**
   * Initializes real-time SSE notification stream
   * @param {string} [baseUrl]
   */
  async initSse(baseUrl = "") {
    if (typeof window === "undefined" || typeof EventSource === "undefined") return;
    if (window.__bos_shell && !window.__bos_shell.currentUser) return;
    if (this.#eventSource) {
      this.#eventSource.close();
      this.#eventSource = null;
    }
    const generation = ++this.#sseGeneration;

    const ticket = await fetchStreamTicket(baseUrl);
    // destroy() or a newer initSse() ran while the ticket was in flight.
    if (generation !== this.#sseGeneration) return;
    if (ticket === null) {
      if (!this.#reconnectTimer) {
        this.#reconnectTimer = setTimeout(() => {
          this.#reconnectTimer = null;
          if (generation === this.#sseGeneration) void this.initSse(baseUrl);
        }, 5000);
      }
      return;
    }
    const sseUrl = `${baseUrl}/api/notifications/stream${ticket ? `?ticket=${encodeURIComponent(ticket)}` : ""}`;

    try {
      const es = new EventSource(sseUrl, { withCredentials: Boolean(baseUrl) });
      this.#eventSource = es;

      es.onopen = () => {
        this.isSseConnected = true;
        if (this.#reconnectTimer) {
          clearTimeout(this.#reconnectTimer);
          this.#reconnectTimer = null;
        }
      };

      es.onmessage = (event) => {
        if (!event.data || event.data === "ping") return;
        try {
          const payload = JSON.parse(event.data);
          this.dispatch(payload);
        } catch (err) {
          console.error("[notificationStore] SSE parsing error:", err, event.data);
        }
      };

      es.onerror = () => {
        this.isSseConnected = false;
        es.close();
        this.#eventSource = null;

        // Auto-reconnect with backoff
        if (!this.#reconnectTimer) {
          this.#reconnectTimer = setTimeout(() => {
            this.#reconnectTimer = null;
            this.initSse(baseUrl);
          }, 5000);
        }
      };
    } catch (err) {
      console.error("[notificationStore] Unable to create EventSource:", err);
    }
  }

  destroy() {
    this.#sseGeneration += 1;
    if (this.#eventSource) {
      this.#eventSource.close();
      this.#eventSource = null;
    }
    if (this.#reconnectTimer) {
      clearTimeout(this.#reconnectTimer);
      this.#reconnectTimer = null;
    }
  }
}

export const notificationStore = new NotificationStore();
