// @ts-check
import { notificationStore } from "./notificationStore.svelte.js";

/**
 * Enterprise Centralized Error & Notification Service
 * (Conforms to Microsoft Dynamics NAV / Business Central & SAP Notification Architecture)
 * 
 * Provides compact, human-friendly error messages without filler text.
 */

const KNOWN_CODES = {
  INVALID_CREDENTIALS: "Invalid User ID or password.",
  ACCOUNT_LOCKED: "Account is temporarily locked.",
  ACCOUNT_INACTIVE: "Account is disabled.",
  ACCOUNT_PENDING_VERIFICATION: "Account is pending verification. Please contact your administrator.",
  ACCOUNT_SUSPENDED: "Account has been suspended. Please contact your administrator.",
  USER_NOT_FOUND: "User not found.",
  PASSWORD_MISMATCH: "Incorrect password.",
  INVALID_KEY_FORMAT: "Invalid API key format.",
  KEY_NOT_FOUND: "API key not found.",
  KEY_EXPIRED: "API key has expired.",
  OCC_CONFLICT: "Record was modified elsewhere. Please reload.",
  RECORD_NOT_FOUND: "Record not found.",
  UNAUTHORIZED: "Session expired. Please sign in again.",
  FORBIDDEN: "Permission denied."
};

/**
 * Normalizes any error into a compact, human-friendly message without fillers.
 * @param {any} err
 * @returns {{ message: string, code?: string, details?: string, field?: string }}
 */
export function normalizeError(err) {
  if (!err) {
    return { message: "An unexpected error occurred." };
  }

  let raw = "";
  let code = undefined;
  let details = undefined;
  let reason = undefined;

  if (typeof err === "string") {
    raw = err;
  } else if (typeof err === "object" && err !== null) {
    raw = err.error || err.message || err.reason || err.statusText || "";
    reason = err.reason;
    code = err.code || (err.status ? String(err.status) : undefined);
    details = err.details || err.stack || undefined;

    if (!raw && typeof err.toString === "function" && err.toString() !== "[object Object]") {
      raw = err.toString();
    }
  } else {
    raw = String(err);
  }

  raw = (raw || "Operation failed.").trim();

  // Extract clean message from QuickJS / engine exception wrappers:
  let cleanMessage = raw;
  if (raw.includes("(Error): ")) {
    const parts = raw.split("(Error): ");
    const after = parts[1] || "";
    cleanMessage = after.split("[stack:")[0].trim();
    if (!details) details = raw;
  } else if (raw.startsWith("Error: ")) {
    cleanMessage = raw.replace(/^Error:\s*/, "").trim();
    if (!details) details = raw;
  }

  // 1. Direct known code match
  const lookupKey = (reason || code || cleanMessage).trim().toUpperCase();
  if (KNOWN_CODES[lookupKey]) {
    return {
      message: KNOWN_CODES[lookupKey],
      code: lookupKey,
      details,
      field: lookupKey === "INVALID_CREDENTIALS" ? "password" : undefined
    };
  }

  // 2. Pattern matching for common enterprise scenarios
  const lower = cleanMessage.toLowerCase();

  if (
    lower.includes("invalid_credentials") ||
    lower.includes("invalid user id or password") ||
    lower.includes("password mismatch")
  ) {
    return {
      message: "Invalid User ID or password.",
      code: "INVALID_CREDENTIALS",
      details,
      field: "password"
    };
  }

  if (lower.includes("account_locked") || lower.includes("account is locked")) {
    return {
      message: "Account is temporarily locked.",
      code: "ACCOUNT_LOCKED",
      details
    };
  }

  if (lower.includes("account_inactive") || lower.includes("account status is inactive")) {
    return {
      message: "Account is disabled.",
      code: "ACCOUNT_INACTIVE",
      details
    };
  }

  if (lower.includes("missing credentials") || lower.includes("username and password are required")) {
    return {
      message: "User ID and password are required.",
      code: "MISSING_CREDENTIALS",
      details
    };
  }

  if (
    lower.includes("failed to fetch") ||
    lower.includes("networkerror") ||
    lower.includes("econnrefused") ||
    lower.includes("unable to connect")
  ) {
    return {
      message: "Unable to connect to server.",
      code: "NETWORK_ERROR",
      details
    };
  }

  if (lower.includes("occ_conflict") || lower.includes("version mismatch")) {
    return {
      message: "Record was modified elsewhere. Please reload.",
      code: "OCC_CONFLICT",
      details
    };
  }

  if (lower.includes("unique constraint") || lower.includes("duplicate key")) {
    return {
      message: "Record already exists.",
      code: "DUPLICATE_KEY",
      details
    };
  }

  if (lower.includes("foreign key") || lower.includes("referential integrity")) {
    return {
      message: "Cannot modify or remove dependent record.",
      code: "FOREIGN_KEY_VIOLATION",
      details
    };
  }

  // 3. Screaming snake case fallback (e.g. RECORD_LOCKED -> Record locked.)
  if (/^[A-Z0-9_]{3,}$/.test(cleanMessage)) {
    const formatted = cleanMessage
      .split("_")
      .map((w, idx) => (idx === 0 ? w.charAt(0).toUpperCase() + w.slice(1).toLowerCase() : w.toLowerCase()))
      .join(" ");
    return {
      message: `${formatted}.`,
      code: cleanMessage,
      details
    };
  }

  return {
    message: cleanMessage,
    code,
    details
  };
}

export const notify = {
  /**
   * Reports an error compactly through page banners, in-field indicators, or toasts.
   * @param {any} err - Error object, string, or backend response
   * @param {{
   *   title?: string,
   *   target?: 'toast' | 'popup' | 'infield' | 'banner',
   *   field?: string,
   *   page?: any,
   *   duration_ms?: number
   * }} [options]
   */
  error(err, options = {}) {
    const norm = normalizeError(err);

    // SINGLE-CHANNEL POLICY:
    if (options.page) {
      const pageName = (options.page.meta?.name || "").toLowerCase();
      const pageCaption = (options.page.meta?.caption || "").toLowerCase();
      const isLogin =
        options.target === "banner" ||
        pageName.includes("login") ||
        pageName.includes("signin") ||
        pageCaption.includes("sign in") ||
        pageCaption.includes("welcome") ||
        pageCaption.includes("log in") ||
        pageCaption.includes("create an account");

      if (isLogin || options.target === "banner") {
        // Concise, compact on-screen error banner
        options.page.fieldErrors = {};
        options.page.error = norm.message;
        options.page.errorTitle = options.title || "";
        options.page.errorHint = "";
        return { channel: "banner", message: norm.message };
      }

      let errorField = options.field || norm.field;

      if (!errorField) {
        const lower = norm.message.toLowerCase();
        if (lower.includes("user id") || lower.includes("username")) {
          errorField = "username";
        } else if (lower.includes("password")) {
          errorField = "password";
        } else if (lower.includes("email")) {
          errorField = "email";
        }
      }

      if (errorField && options.target !== "banner") {
        // CHANNEL 1: In-field display ONLY.
        options.page.fieldErrors = {
          ...options.page.fieldErrors,
          [errorField]: norm.message
        };
        options.page.error = "";
        options.page.errorTitle = "";
        options.page.errorHint = "";
        return { channel: "infield", field: errorField, message: norm.message };
      }

      // CHANNEL 2: Top banner display ONLY.
      options.page.fieldErrors = {};
      options.page.error = norm.message;
      options.page.errorTitle = options.title || "";
      options.page.errorHint = "";
      return { channel: "banner", message: norm.message };
    }

    // CHANNEL 3: Toast display ONLY
    return notificationStore.dispatch({
      severity: "error",
      target: options.target || "toast",
      title: options.title || "",
      message: norm.message,
      code: norm.code,
      details: norm.details,
      duration_ms: options.duration_ms ?? 5000
    });
  },

  /**
   * Shows a success toast
   * @param {string} message
   * @param {{ title?: string, duration_ms?: number }} [options]
   */
  success(message, options = {}) {
    return notificationStore.dispatch({
      severity: "success",
      target: "toast",
      title: options.title || "",
      message,
      duration_ms: options.duration_ms ?? 3000
    });
  },

  /**
   * Shows a warning toast
   * @param {string} message
   * @param {{ title?: string, duration_ms?: number }} [options]
   */
  warning(message, options = {}) {
    if (options.page) {
      options.page.warning = message;
      options.page.warningTitle = options.title || "";
      return { channel: "banner", message };
    }
    return notificationStore.dispatch({
      severity: "warning",
      target: options.target || "toast",
      title: options.title || "",
      message,
      duration_ms: options.duration_ms ?? 4000
    });
  },

  /**
   * Shows an informative toast
   * @param {string} message
   * @param {{ title?: string, duration_ms?: number }} [options]
   */
  info(message, options = {}) {
    return notificationStore.dispatch({
      severity: "info",
      target: "toast",
      title: options.title || "",
      message,
      duration_ms: options.duration_ms ?? 3000
    });
  },

  /**
   * Pops up a modal error dialog
   * @param {any} err
   * @param {{ title?: string, actions?: Array<{ label: string, onClick: () => void, variant?: string }> }} [options]
   */
  modal(err, options = {}) {
    const norm = normalizeError(err);
    return notificationStore.dispatch({
      severity: "error",
      target: "popup",
      title: options.title || "Error",
      message: norm.message,
      code: norm.code,
      details: norm.details,
      actions: options.actions || []
    });
  },

  /**
   * Dismisses all active toasts and closes the modal alert
   */
  clear() {
    notificationStore.toasts = [];
    notificationStore.modalAlert = null;
  }
};
