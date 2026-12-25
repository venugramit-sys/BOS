<script>
  import { onDestroy, onMount } from "svelte";
  import PageHost from "$lib/bos-ui/page-kit/PageHost.svelte";
  import { pageManifest } from "$lib/bos-ui/page-kit/loader.svelte.js";
  import { performPasskeyAssertion } from "$lib/bos-ui/page-kit/auth-controls/webauthn.js";
  import OtpCodeInput from "$lib/bos-ui/page-kit/auth-controls/OtpCodeInput.svelte";
  import { discoverAccount } from "$lib/bos-ui/page-kit/auth-controls/hrd.svelte.js";
  import { Button, Input, Checkbox } from "$lib/bos-ui/index.js";
  import { cn } from "$lib/utils.js";
  import { shell } from "./shellStore.svelte.js";
  import { themeStore } from "$lib/bos-ui/theme/index.js";
  import { notify } from "$lib/components/notifications/index.js";
  import { Banner } from "$lib/bos-ui/banner/index.js";
  import {
    ShieldAlert,
    Layers,
    ArrowRight,
    Loader2,
    RotateCcw,
    Fingerprint,
    Smartphone,
    ShieldCheck,
    KeyRound,
    Globe,
    Building2
  } from "lucide-svelte";

  let { initialClaimToken = "" } = $props();

  let claimToken = $state(initialClaimToken || "");
  let claimVerify = $state(null);
  let claimError = $state("");
  let claimLoading = $state(false);
  let claimPassword = $state("");
  let claimPasswordConfirm = $state("");
  let claimSubmitting = $state(false);
  let claimDpdpConsent = $state(false);

  let nodeInfo = $state(null);
  let authConfig = $state(null);
  let initialIdentifier = $state("");
  let pageHostError = $state(null);
  let fallbackIdentifier = $state("");
  let fallbackPassword = $state("");
  let fallbackRememberMe = $state(false);
  let fallbackBusy = $state(false);
  let fallbackError = $state("");
  let fallbackDiscovery = $state(null);
  let pageHostKey = $state(0);

  // 2-Phase MFA State
  let isMfaStep = $state(false);
  let mfaTicket = $state("");
  let mfaCode = $state("");
  let mfaUsername = $state("");
  let mfaMethod = $state("TOTP");
  let mfaMethods = $state(["TOTP"]);
  let trustDevice = $state(false);
  let resendCooldown = $state(0);
  let resendBusy = $state(false);
  let resendTimer = null;

  let minPasswordLength = $derived(Math.max(8, Number(authConfig?.minPasswordLength) || 12));
  let trustedDeviceDays = $derived(Math.max(1, Number(authConfig?.trustedDeviceDays) || 30));

  // Forced Password Change Step
  let isPasswordChangeStep = $state(false);
  let pendingLoginData = $state(null);
  let currentTempPassword = $state("");
  let newPassword = $state("");
  let confirmNewPassword = $state("");
  let pwdChangeBusy = $state(false);
  let pwdChangeError = $state("");

  // Multi-Company Picker Step
  let isCompanyStep = $state(false);
  let pendingCompanies = $state([]);
  let selectedCompanyCode = $state("");

  let passkeyBusy = $state(false);
  let passkeySupported = $state(typeof window !== "undefined" && Boolean(window.PublicKeyCredential));
  let conditionalAbort = null;

  let requestedPageName = $derived(authConfig?.activeLoginPage || "LoginPage");
  let loginEntry = $derived(
    pageManifest.entry(requestedPageName) || pageManifest.entry("LoginPage")
  );
  let activeLoginPageName = $derived(loginEntry?.name || "LoginPage");
  let loginPageType = $derived(loginEntry?.page_type || "StandardDialog");
  let isNavigatePage = $derived(String(loginPageType).toLowerCase() === "navigatepage");
  let surfaceEl = $state(null);
  let hasSplit = $state(false);

  let isDarkMode = $derived(
    typeof document !== "undefined" && document.documentElement.classList.contains("dark")
  );
  let effectiveLogoUrl = $derived(
    isDarkMode
      ? (authConfig?.companyLogoDarkUrl || authConfig?.companyLogoUrl || "")
      : (authConfig?.companyLogoUrl || "")
  );

  $effect(() => {
    if (surfaceEl) {
      const checkLayout = () => {
        const pageEl = surfaceEl.querySelector(".bos-page");
        const hasSplitElement = Boolean(
          surfaceEl.querySelector(
            ".bos-split, [data-bos-split], .bos-grid, [class*='grid-cols-'], [class*='bos-theme-'], .is-wide-dialog"
          )
        );
        const hasMultipleCards = Boolean(
          surfaceEl.querySelectorAll("[data-bos-card], .bos-card").length > 1
        );
        const hasCustomWideStyle = Boolean(
          pageEl?.style?.maxWidth && pageEl.style.maxWidth !== "40rem" && pageEl.style.maxWidth !== "640px"
        );
        hasSplit = hasSplitElement || hasMultipleCards || hasCustomWideStyle;
      };
      checkLayout();
      const obs = new MutationObserver(checkLayout);
      obs.observe(surfaceEl, { childList: true, subtree: true, attributes: true, attributeFilter: ["style", "class"] });
      return () => obs.disconnect();
    }
  });

  function onExternalAuthComplete(e) {
    if (e?.detail?.authenticated) {
      completeAuthenticatedLogin(e.detail);
    }
  }

  onDestroy(() => {
    conditionalAbort?.abort();
    if (resendTimer) clearInterval(resendTimer);
    if (typeof window !== "undefined") {
      window.removeEventListener("bos:auth-complete", onExternalAuthComplete);
    }
  });

  $effect(() => {
    if (!pageHostError) {
      fallbackDiscovery = null;
      return;
    }
    const ident = fallbackIdentifier.trim();
    if (ident.length < 3) {
      fallbackDiscovery = null;
      return;
    }
    const ac = new AbortController();
    const timer = setTimeout(async () => {
      try {
        const res = await discoverAccount(ident, { signal: ac.signal });
        if (!ac.signal.aborted) fallbackDiscovery = res;
      } catch {}
    }, 350);
    return () => {
      clearTimeout(timer);
      ac.abort();
    };
  });

  let isWide = $derived(isNavigatePage || hasSplit);

  onMount(async () => {
    if (typeof window !== "undefined") {
      window.addEventListener("bos:auth-complete", onExternalAuthComplete);
    }
    try {
      await Promise.all([
        pageManifest.start().then(() => pageManifest.refresh()),
        fetch("/api/auth/config")
          .then((r) => (r.ok ? r.json() : null))
          .then((cfg) => { if (cfg) authConfig = cfg; })
          .catch(() => {}),
        fetch("/api/node/info")
          .then((r) => (r.ok ? r.json() : null))
          .then((info) => { if (info) nodeInfo = info; })
          .catch(() => {})
      ]);
    } catch {}

    if (typeof window !== "undefined") {
      try {
        const saved = localStorage.getItem("bos_remember_username");
        if (saved) {
          initialIdentifier = saved;
          fallbackIdentifier = saved;
        }
      } catch {}
    }

    if (claimToken) {
      await verifyClaimLink(claimToken);
    } else if (
      typeof window !== "undefined" &&
      window.PublicKeyCredential &&
      typeof window.PublicKeyCredential.isConditionalMediationAvailable === "function"
    ) {
      try {
        const avail = await window.PublicKeyCredential.isConditionalMediationAvailable();
        if (avail) {
          conditionalAbort = new AbortController();
          performPasskeyAssertion({
            mediation: "conditional",
            signal: conditionalAbort.signal
          })
            .then((data) => {
              if (data?.authenticated) completeAuthenticatedLogin(data);
            })
            .catch(() => {});
        }
      } catch {}
    }
  });

  async function verifyClaimLink(tok) {
    claimLoading = true;
    claimError = "";
    try {
      const res = await fetch("/api/auth/claim/verify", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ token: tok })
      });
      const data = await res.json().catch(() => ({}));
      if (!res.ok || !data?.valid) {
        claimError = data?.message || data?.error || "Activation or reset link is invalid or expired.";
        claimVerify = null;
      } else {
        claimVerify = data;
      }
    } catch (err) {
      claimError = err?.message || "Failed to validate activation link.";
    } finally {
      claimLoading = false;
    }
  }

  async function handleClaimSubmit(e) {
    e?.preventDefault();
    claimError = "";
    if (claimPassword.length < minPasswordLength) {
      claimError = `Password must be at least ${minPasswordLength} characters.`;
      return;
    }
    if (claimPassword !== claimPasswordConfirm) {
      claimError = "Passwords do not match.";
      return;
    }
    if (!claimDpdpConsent) {
      claimError =
        "Please confirm you have read the privacy notice (purpose, rights, withdrawal) before activating your account.";
      return;
    }
    claimSubmitting = true;
    try {
      const res = await fetch("/api/auth/claim/consume", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({
          token: claimToken,
          new_password: claimPassword,
          dpdp_consent: true,
          dpdp_notice_version: "2023-act-v1"
        })
      });
      const data = await res.json().catch(() => ({}));
      if (!res.ok) {
        claimError = data?.message || data?.error || "Failed to activate account.";
        return;
      }
      claimToken = "";
      if (data?.authenticated) {
        completeAuthenticatedLogin(data);
      } else {
        if (claimVerify?.username) {
          initialIdentifier = claimVerify.username;
          fallbackIdentifier = claimVerify.username;
        }
        notify.success("Password set! Please sign in.", { title: "Account Ready" });
      }
    } catch (err) {
      claimError = err?.message || "Unexpected error activating account.";
    } finally {
      claimSubmitting = false;
    }
  }

  function completeAuthenticatedLogin(data, knownTempPwd = "") {
    conditionalAbort?.abort();
    const normalized = {
      user: {
        id: data.user?.id || data.username,
        userId: data.user?.userId || data.userId,
        username: data.user?.username || data.username,
        name: data.user?.name || data.fullName || data.username || "User",
        email: data.user?.email || data.email || "",
        roles: data.user?.roles || data.roles || [],
        authorizedCompanies: data.user?.authorizedCompanies || data.authorizedCompanies || []
      },
      companies: data.companies || data.authorizedCompanies || [],
      authorizedCompanies: data.authorizedCompanies || data.user?.authorizedCompanies || [],
      activeCompany: data.activeCompany || data.defaultCompany,
      expiresAt: data.expiresAt,
      mustChangePassword: Boolean(data.mustChangePassword)
    };

    if (normalized.mustChangePassword) {
      pendingLoginData = normalized;
      currentTempPassword = knownTempPwd;
      isPasswordChangeStep = true;
      return;
    }

    const comps = Array.isArray(normalized.authorizedCompanies) ? normalized.authorizedCompanies : [];
    if (comps.length > 1 && !normalized.activeCompany) {
      pendingLoginData = normalized;
      pendingCompanies = comps;
      selectedCompanyCode = comps[0]?.code || "";
      isCompanyStep = true;
      return;
    }

    shell.signIn(normalized);
    notify.success(`Welcome to BOS, ${normalized.user.name}!`, { title: "Signed In" });
    if (nodeInfo?.activeDatabase) shell.activeDatabase = nodeInfo.activeDatabase;
    shell.refreshSystem();
    pageManifest.refresh();
  }

  function enterMfaStep(payload, fallbackUser = "") {
    isMfaStep = true;
    mfaTicket = payload.mfaTicket || "";
    mfaUsername = payload.username || fallbackUser;
    const methods = Array.isArray(payload.availableMethods) && payload.availableMethods.length > 0
      ? payload.availableMethods
      : [payload.preferredMethod || "TOTP"];
    mfaMethods = methods;
    mfaMethod = payload.preferredMethod || methods[0] || "TOTP";
    mfaCode = "";
    fallbackError = "";
    resendCooldown = 0;
  }

  function startResendCooldown(secs = 30) {
    if (resendTimer) clearInterval(resendTimer);
    resendCooldown = Math.max(1, Number(secs) || 30);
    resendTimer = setInterval(() => {
      if (resendCooldown <= 1) {
        resendCooldown = 0;
        clearInterval(resendTimer);
        resendTimer = null;
      } else {
        resendCooldown -= 1;
      }
    }, 1000);
  }

  async function handleResendMfa() {
    if (!mfaTicket || resendBusy || resendCooldown > 0) return;
    resendBusy = true;
    fallbackError = "";
    try {
      const resp = await fetch("/api/auth/mfa/resend", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ mfaTicket })
      });
      const data = await resp.json().catch(() => ({}));
      if (resp.ok && data.resent && data.emailDelivery === "queued") {
        startResendCooldown(data.cooldownSeconds || 30);
        notify.success(data.message || "Verification code queued for delivery.", { title: "Code Queued" });
      } else {
        if (data.cooldownSeconds) startResendCooldown(data.cooldownSeconds);
        fallbackError = data.message || data.error || "Unable to resend verification code.";
        notify.error(fallbackError, { title: "Resend Failed" });
      }
    } catch {
      fallbackError = "Connection error while resending verification code.";
    } finally {
      resendBusy = false;
    }
  }

  async function handleActionComplete(actionName, res, p) {
    const act = (actionName || "").toLowerCase();
    const auth = res?.return_value || res;

    if (auth?.mfaRequired) {
      enterMfaStep(auth, p?.vars?.identifier || p?.vars?.username || "");
      return;
    }

    if (auth?.authenticated && (auth?.user || auth?.username)) {
      const ident = String(p?.vars?.identifier || p?.vars?.username || "").trim();
      if (p?.vars?.rememberMe && ident) {
        try { localStorage.setItem("bos_remember_username", ident); } catch {}
      } else {
        try { localStorage.removeItem("bos_remember_username"); } catch {}
      }
      completeAuthenticatedLogin(auth, p?.vars?.password || "");
      return;
    }

    // Password Sign In must use /api/auth/login (resolves tenant from username).
    // In-page AuthManager.Authenticate runs under default_tenant(); with multiple tenants
    // (create-db leftover + first-run DEFAULT) that can miss the admin user → false "Invalid password".
    if (act === "signin" || act === "login" || act === "getstarted") {
      const reason = auth?.reason || "";
      if (auth?.authenticated === false && reason === "SSO_REQUIRED" && auth.ssoProviderId) {
        if (p) p.info = auth.message || `Redirecting to ${auth.ssoProviderName || "SSO"}...`;
        return;
      }
      const ident = String(p?.vars?.identifier || p?.vars?.username || p?.vars?.email || "").trim();
      const pwd = p?.vars?.password || "";
      const wantRemember = Boolean(p?.vars?.rememberMe);
      if (!ident || !pwd) return;
      try {
        const resp = await fetch("/api/auth/login", {
          method: "POST",
          headers: { "Content-Type": "application/json" },
          body: JSON.stringify({ username: ident, password: pwd, remember_me: wantRemember })
        });
        const data = await resp.json().catch(() => ({}));
        if (data.mfaRequired) {
          enterMfaStep(data, ident);
          return;
        }
        if (resp.ok && data.authenticated) {
          if (wantRemember) {
            try { localStorage.setItem("bos_remember_username", ident); } catch {}
          } else {
            try { localStorage.removeItem("bos_remember_username"); } catch {}
          }
          completeAuthenticatedLogin(data, pwd);
          return;
        }
        const errMsg = data.error || data.message || auth?.message || "Invalid User ID or password.";
        if (p) p.error = errMsg;
        notify.error(errMsg, { page: p, target: "banner" });
      } catch {
        const errMsg = "Unable to connect to authentication service.";
        if (p) p.error = errMsg;
        notify.error(errMsg, { page: p, target: "banner" });
      }
      return;
    }

    if (auth && auth.authenticated === false) {
      const reason = auth.reason || "";
      if (reason === "SSO_REQUIRED" && auth.ssoProviderId) {
        if (p) p.info = auth.message || `Redirecting to ${auth.ssoProviderName || "SSO"}...`;
      }
      const errMsg = auth.message || (
        reason === "NO_ROLES_ASSIGNED"
          ? "Access Denied: No security roles have been assigned to your account. Please contact your system administrator."
          : reason === "NO_COMPANY_ASSIGNED"
            ? "Access Denied: No company access has been assigned to your account. Please contact your system administrator."
            : reason === "ACCOUNT_PENDING_VERIFICATION"
              ? "Account is pending verification. Please contact your administrator."
              : reason === "ACCOUNT_INACTIVE"
                ? "Account is inactive or disabled."
                : reason === "ACCOUNT_LOCKED"
                  ? "Account is temporarily locked. Please try again later."
                  : "Invalid Work Email / User ID or password."
      );
      if (p) p.error = errMsg;
      notify.error(errMsg, { page: p, target: "banner" });
      return;
    }

    if (act === "forgotpassword") {
      const rv = res?.return_value || res || {};
      const delivery = rv.emailDelivery || rv.email_delivery;
      if (
        delivery === "unavailable" ||
        delivery === "failed" ||
        delivery === "skipped_no_address" ||
        rv.requested === false ||
        rv.success === false
      ) {
        const errMsg =
          rv.message || res?.notifications?.[0]?.message || "Password reset email is unavailable. Configure Email Setup.";
        if (p) {
          p.error = errMsg;
          p.errorTitle = "Password Reset Unavailable";
          p.info = "";
          p.infoTitle = "";
        }
        notify.error(errMsg, { title: "Password Reset Unavailable" });
        return;
      }
      const msg =
        rv.message ||
        res?.message ||
        res?.notifications?.[0]?.message ||
        (delivery === "queued"
          ? "Password reset instructions have been queued for delivery."
          : "If an account exists, password reset instructions have been sent.");
      if (p) {
        p.info = msg;
        p.infoTitle = "Password Reset";
        p.error = "";
        p.errorTitle = "";
      }
    } else if (act === "signinwithpasskey") {
      await handlePasskeySignIn(p);
    }
  }

  async function handleActionError(actionName, err, p) {
    const act = (actionName || "").toLowerCase();
    if (act === "signinwithpasskey") {
      if (p) p.error = "";
      await handlePasskeySignIn(p);
      return;
    }
    const errMsg = err?.message || err?.error || String(err || "Authentication failed.");
    if (p) p.error = errMsg;
    notify.error(errMsg, { page: p, target: "banner" });
  }

  async function handlePasskeySignIn(p) {
    if (typeof window === "undefined" || !window.PublicKeyCredential) {
      notify.error("Passkeys are not supported by this browser.");
      return;
    }
    const targetUsername = p?.vars?.identifier || p?.vars?.username || fallbackIdentifier || initialIdentifier || "";
    passkeyBusy = true;
    try {
      const data = await performPasskeyAssertion({ username: targetUsername });
      if (data.authenticated) {
        completeAuthenticatedLogin(data);
      }
    } catch (e) {
      if (e.name !== "NotAllowedError" && e.name !== "AbortError") {
        notify.error(e.message || "Passkey sign-in failed. Please use your password.");
      }
    } finally {
      passkeyBusy = false;
    }
  }

  async function handleMfaSubmit(e) {
    e?.preventDefault?.();
    const cleanCode = mfaCode.trim();
    if (!cleanCode) {
      fallbackError = "Please enter your verification code.";
      return;
    }
    fallbackBusy = true;
    fallbackError = "";
    try {
      const resp = await fetch("/api/auth/mfa/verify", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({
          mfaTicket,
          code: cleanCode,
          method: mfaMethod,
          trustDevice
        })
      });
      const data = await resp.json().catch(() => ({}));
      if (resp.ok && data.authenticated) {
        isMfaStep = false;
        mfaTicket = "";
        completeAuthenticatedLogin(data);
      } else {
        fallbackError = data.error || data.message || "Invalid or expired verification code.";
      }
    } catch {
      fallbackError = "Connection error while verifying MFA code.";
    } finally {
      fallbackBusy = false;
    }
  }

  async function handleForcedPasswordChange(e) {
    e?.preventDefault();
    pwdChangeError = "";
    if (newPassword.length < minPasswordLength) {
      pwdChangeError = `New password must be at least ${minPasswordLength} characters.`;
      return;
    }
    if (newPassword !== confirmNewPassword) {
      pwdChangeError = "Passwords do not match.";
      return;
    }
    pwdChangeBusy = true;
    try {
      const headers = { "Content-Type": "application/json" };
      const res = await fetch("/api/auth/change-password", {
        method: "POST",
        headers,
        body: JSON.stringify({
          current_password: currentTempPassword || undefined,
          new_password: newPassword
        })
      });
      const data = await res.json().catch(() => ({}));
      if (!res.ok) {
        pwdChangeError = data.error || data.message || "Failed to update password.";
        return;
      }
      isPasswordChangeStep = false;
      const doneData = { ...pendingLoginData, mustChangePassword: false };
      pendingLoginData = null;
      completeAuthenticatedLogin(doneData);
    } catch {
      pwdChangeError = "Network error updating password.";
    } finally {
      pwdChangeBusy = false;
    }
  }

  function finishCompanySelection(e) {
    e?.preventDefault();
    if (!pendingLoginData) return;
    const chosen = {
      ...pendingLoginData,
      activeCompany: selectedCompanyCode || pendingCompanies[0]?.code
    };
    isCompanyStep = false;
    pendingLoginData = null;
    completeAuthenticatedLogin(chosen);
  }

  async function handleFallbackForgotPassword() {
    if (!fallbackIdentifier.trim()) {
      fallbackError = "Please enter your Work Email or User ID to request a password reset.";
      notify.info("Enter your Work Email or User ID first.", { title: "Account Required" });
      return;
    }
    fallbackError = "";
    try {
      const resp = await fetch("/api/auth/forgot-password", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ identifier: fallbackIdentifier.trim() })
      });
      const data = await resp.json().catch(() => ({}));
      const delivery = data?.emailDelivery || data?.email_delivery;
      if (
        !resp.ok ||
        delivery === "unavailable" ||
        delivery === "failed" ||
        delivery === "skipped_no_address" ||
        data?.success === false
      ) {
        const errMsg =
          data?.message || data?.error || "Password reset email could not be sent. Configure Email Setup.";
        fallbackError = errMsg;
        notify.error(errMsg, { title: "Password Reset Unavailable" });
        return;
      }
      const msg =
        data?.message ||
        (delivery === "queued"
          ? "Password reset instructions have been queued for delivery."
          : `If an account exists for '${fallbackIdentifier.trim()}', password reset instructions have been sent.`);
      notify.success(msg, { title: "Password Reset" });
    } catch (err) {
      const errMsg = err?.message || "Unable to reach the password reset service.";
      fallbackError = errMsg;
      notify.error(errMsg, { title: "Password Reset Failed" });
    }
  }

  async function handleFallbackSubmit(e) {
    e?.preventDefault();
    if (!fallbackIdentifier.trim()) {
      fallbackError = "Please enter your Work Email or User ID.";
      return;
    }
    if (!fallbackPassword) {
      fallbackError = "Please enter your password.";
      return;
    }
    fallbackError = "";
    fallbackBusy = true;
    try {
      const resp = await fetch("/api/auth/login", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({
          username: fallbackIdentifier.trim(),
          password: fallbackPassword,
          remember_me: fallbackRememberMe
        }),
        signal: AbortSignal.timeout(10000)
      });
      const data = await resp.json().catch(() => ({}));
      if (data.mfaRequired) {
        enterMfaStep(data, fallbackIdentifier.trim());
        return;
      }
      if (!resp.ok) {
        fallbackError = data.message || data.error || "Invalid credentials.";
        return;
      }
      if (fallbackRememberMe) {
        try { localStorage.setItem("bos_remember_username", fallbackIdentifier.trim()); } catch {}
      } else {
        try { localStorage.removeItem("bos_remember_username"); } catch {}
      }
      completeAuthenticatedLogin(data, fallbackPassword);
    } catch (err) {
      fallbackError = err instanceof Error ? err.message : "Connection failed.";
    } finally {
      fallbackBusy = false;
    }
  }

  function retryPageHost() {
    pageHostError = null;
    pageHostKey += 1;
  }
</script>

<div
  class="min-h-screen flex flex-col justify-between p-4 sm:p-6 bg-slate-50 dark:bg-slate-950 text-slate-900 dark:text-slate-100"
  style={`--bos-color-primary: ${authConfig?.primaryColor || "#4f46e5"}`}
>
  <div class="w-full max-w-5xl mx-auto flex items-center justify-between pt-1">
    <div class="flex items-center gap-2.5">
      {#if effectiveLogoUrl}
        <img src={effectiveLogoUrl} alt={authConfig?.applicationTitle || "BOS"} class="h-7 w-auto object-contain" />
      {:else}
        <span
          class="inline-flex size-7 items-center justify-center rounded-lg text-white font-bold text-xs shadow-xs"
          style={`background-color: ${authConfig?.primaryColor || "#4f46e5"}`}
        >
          BOS
        </span>
      {/if}
      <span class="text-xs font-semibold tracking-tight text-slate-800 dark:text-slate-200">
        {authConfig?.applicationTitle || "BOS Enterprise Platform"}
      </span>
    </div>
    {#if nodeInfo?.environment}
      <span class="text-[11px] px-2 py-0.5 rounded-full bg-slate-200/70 dark:bg-slate-800 text-slate-600 dark:text-slate-400 font-mono">
        {nodeInfo.environment}
      </span>
    {/if}
  </div>

  <main class={cn(
    "bos-signin-main flex-1 flex flex-col justify-center items-center w-full mx-auto my-auto py-4 transition-all duration-300",
    isWide ? "max-w-4xl lg:max-w-5xl" : "max-w-md sm:max-w-xl"
  )}>
    <div
      bind:this={surfaceEl}
      class={cn(
        "bos-signin-surface w-full bg-white dark:bg-slate-900 rounded-[28px] sm:rounded-[32px] shadow-2xl border border-slate-200/90 dark:border-slate-800/90 ring-1 ring-slate-900/5 dark:ring-white/10 transition-all duration-300",
        isWide ? "p-4 sm:p-6 md:p-8" : "p-5 sm:p-6"
      )}
    >
      {#if claimToken}
        <div class="space-y-4">
          <div class="space-y-1 text-center">
            <div class="inline-flex p-3 rounded-full bg-indigo-50 dark:bg-indigo-950/60 text-indigo-600 dark:text-indigo-400 mx-auto mb-1">
              <KeyRound class="size-6" />
            </div>
            <h1 class="text-xl font-bold tracking-tight text-slate-900 dark:text-slate-100">Activate Your Account</h1>
            <p class="text-xs text-slate-500 dark:text-slate-400">
              {#if claimLoading}
                Verifying single-use activation link...
              {:else if claimVerify}
                Set your password for <strong class="font-mono">{claimVerify.username}</strong>.
              {:else}
                Account activation or password reset link.
              {/if}
            </p>
          </div>
          {#if claimError}
            <Banner tone="danger" dismissible onDismiss={() => (claimError = "")}><span>{claimError}</span></Banner>
          {/if}
          {#if claimVerify}
            <form onsubmit={handleClaimSubmit} class="space-y-3">
              <div class="space-y-1">
                <label for="claim-pwd" class="text-xs font-medium text-slate-700 dark:text-slate-300">
                  New Password (min {minPasswordLength} chars)
                </label>
                <Input
                  id="claim-pwd"
                  type="password"
                  required
                  minlength={minPasswordLength}
                  autocomplete="new-password"
                  bind:value={claimPassword}
                  placeholder={`At least ${minPasswordLength} characters`}
                  helperText={claimPassword ? `${claimPassword.length} / ${minPasswordLength} characters` : ""}
                  status={claimPassword.length > 0 && claimPassword.length < minPasswordLength ? "warning" : "default"}
                />
              </div>
              <div class="space-y-1">
                <label for="claim-pwd-confirm" class="text-xs font-medium text-slate-700 dark:text-slate-300">Confirm Password</label>
                <Input
                  id="claim-pwd-confirm"
                  type="password"
                  required
                  minlength={minPasswordLength}
                  autocomplete="new-password"
                  bind:value={claimPasswordConfirm}
                  placeholder="Re-enter new password"
                  errorMessage={claimPasswordConfirm && claimPassword !== claimPasswordConfirm ? "Passwords do not match" : ""}
                />
              </div>
              <div class="rounded-xl border border-slate-200 dark:border-slate-800 bg-slate-50 dark:bg-slate-950/50 p-3 space-y-2">
                <p class="text-[11px] leading-snug text-slate-600 dark:text-slate-400">
                  Privacy notice (DPDP Act 2023): we process your name, email, and login identifiers to create your workspace account,
                  enforce security, and send transactional mail. You may withdraw consent via your administrator; you may complain to the Data Protection Board of India.
                  Notice version <span class="font-mono">2023-act-v1</span>.
                </p>
                <Checkbox
                  bind:checked={claimDpdpConsent}
                  required
                  class="items-start"
                  label="I have read this notice and give affirmative consent to process my personal data for account activation."
                />
              </div>
              <Button type="submit" variant="primary" size="md" loading={claimSubmitting} class="w-full">
                {claimSubmitting ? "Activating..." : "Set Password & Sign In"}
              </Button>
            </form>
          {/if}
          <Button
            variant="ghost"
            size="sm"
            class="w-full"
            onclick={() => { claimToken = ""; claimVerify = null; claimError = ""; }}
          >
            Back to Sign In
          </Button>
        </div>
      {:else if isPasswordChangeStep}
        <div class="space-y-4">
          <div class="space-y-1 text-center">
            <div class="inline-flex p-3 rounded-full bg-amber-50 dark:bg-amber-950/50 text-amber-600 dark:text-amber-400 mx-auto mb-1">
              <KeyRound class="size-6" />
            </div>
            <h1 class="text-xl font-bold tracking-tight">Password Update Required</h1>
            <p class="text-xs text-slate-500 dark:text-slate-400">Choose a new password before opening your workspace.</p>
          </div>
          {#if pwdChangeError}
            <Banner tone="danger" dismissible onDismiss={() => (pwdChangeError = "")}><span>{pwdChangeError}</span></Banner>
          {/if}
          <form onsubmit={handleForcedPasswordChange} class="space-y-3">
            <div class="space-y-1">
              <label for="force-new-pwd" class="text-xs font-medium">New Password (min {minPasswordLength} chars)</label>
              <Input
                id="force-new-pwd"
                type="password"
                required
                minlength={minPasswordLength}
                autocomplete="new-password"
                bind:value={newPassword}
                placeholder={`At least ${minPasswordLength} characters`}
                helperText={newPassword ? `${newPassword.length} / ${minPasswordLength} characters` : ""}
                status={newPassword.length > 0 && newPassword.length < minPasswordLength ? "warning" : "default"}
              />
            </div>
            <div class="space-y-1">
              <label for="force-confirm-pwd" class="text-xs font-medium">Confirm New Password</label>
              <Input
                id="force-confirm-pwd"
                type="password"
                required
                minlength={minPasswordLength}
                autocomplete="new-password"
                bind:value={confirmNewPassword}
                placeholder="Re-enter new password"
                errorMessage={confirmNewPassword && newPassword !== confirmNewPassword ? "Passwords do not match" : ""}
              />
            </div>
            <Button type="submit" variant="primary" size="md" loading={pwdChangeBusy} class="w-full">
              {pwdChangeBusy ? "Updating Password..." : "Update Password & Continue"}
            </Button>
          </form>
        </div>
      {:else if isCompanyStep}
        <form onsubmit={finishCompanySelection} class="space-y-4">
          <div class="space-y-1 text-center">
            <div class="inline-flex p-3 rounded-full bg-indigo-50 dark:bg-indigo-950/60 text-indigo-600 dark:text-indigo-400 mx-auto mb-1">
              <Building2 class="size-6" />
            </div>
            <h1 class="text-xl font-bold tracking-tight">Select Workspace Company</h1>
            <p class="text-xs text-slate-500 dark:text-slate-400">Your account has access to multiple legal entities.</p>
          </div>
          <div class="space-y-2">
            {#each pendingCompanies as comp}
              <label class="flex items-center justify-between p-3 rounded-xl border border-slate-200 dark:border-slate-800 hover:bg-slate-50 dark:hover:bg-slate-800/60 cursor-pointer">
                <span class="flex items-center gap-2.5 text-xs font-medium">
                  <input type="radio" name="company" value={comp.code} bind:group={selectedCompanyCode} />
                  <span>{comp.name || comp.code}</span>
                </span>
                <span class="font-mono text-[11px] text-slate-400">{comp.code}</span>
              </label>
            {/each}
          </div>
          <Button type="submit" variant="primary" size="md" class="w-full">
            Enter Workspace
          </Button>
        </form>
      {:else if isMfaStep}
        <div class="space-y-4">
          <div class="space-y-1 text-center">
            <div class="inline-flex p-3 rounded-full bg-indigo-50 dark:bg-indigo-950/60 text-indigo-600 dark:text-indigo-400 mx-auto mb-1">
              <Smartphone class="size-6" />
            </div>
            <h1 class="text-xl font-bold tracking-tight text-slate-900 dark:text-slate-100">Two-Factor Verification</h1>
            <p class="text-xs text-slate-500 dark:text-slate-400">
              {#if mfaMethod === "RecoveryCode"}
                Enter one of your single-use 10-character recovery codes.
              {:else if mfaMethod === "EmailOTP"}
                Enter the 6-digit verification code dispatched to your registered email.
              {:else}
                Enter the 6-digit code from your Authenticator app for <strong>{mfaUsername}</strong>.
              {/if}
            </p>
          </div>

          {#if mfaMethods.length > 1}
            <div class="flex items-center justify-center gap-1.5 flex-wrap">
              {#each mfaMethods as method}
                <button
                  type="button"
                  onclick={() => { mfaMethod = method; mfaCode = ""; fallbackError = ""; }}
                  class={cn(
                    "px-2.5 py-1 rounded-full text-[11px] font-medium border transition-colors cursor-pointer",
                    mfaMethod === method
                      ? "bg-indigo-600 text-white border-indigo-600"
                      : "border-slate-200 dark:border-slate-700 text-slate-600 dark:text-slate-300 hover:bg-slate-50 dark:hover:bg-slate-800"
                  )}
                >
                  {method === "RecoveryCode" ? "Recovery Code" : method === "EmailOTP" ? "Email OTP" : "Authenticator"}
                </button>
              {/each}
            </div>
          {/if}

          {#if fallbackError}
            <Banner tone="danger" dismissible onDismiss={() => (fallbackError = "")}><span>{fallbackError}</span></Banner>
          {/if}

          <form onsubmit={handleMfaSubmit} class="space-y-4 pt-1">
            {#if mfaMethod === "RecoveryCode"}
              <div class="space-y-1">
                <label for="totp-code" class="text-xs font-medium text-slate-700 dark:text-slate-300">
                  Recovery Code (XXXXX-XXXXX)
                </label>
                <Input
                  id="totp-code"
                  type="text"
                  maxlength={16}
                  autocomplete="one-time-code"
                  bind:value={mfaCode}
                  disabled={fallbackBusy}
                  placeholder="AAAAA-BBBBB"
                  required
                  class="text-center tracking-[0.2em] font-mono"
                />
              </div>
            {:else}
              <div class="space-y-2">
                <OtpCodeInput
                  caption="6-Digit Security Code"
                  bind:value={mfaCode}
                  disabled={fallbackBusy}
                  onComplete={() => handleMfaSubmit()}
                />
                {#if mfaMethod === "EmailOTP"}
                  <div class="flex justify-center pt-0.5">
                    <button
                      type="button"
                      onclick={handleResendMfa}
                      disabled={resendBusy || resendCooldown > 0}
                      class="text-[11px] font-medium text-indigo-600 dark:text-indigo-400 hover:underline disabled:opacity-50 cursor-pointer"
                    >
                      {#if resendBusy}
                        Sending code...
                      {:else if resendCooldown > 0}
                        Resend email code in {resendCooldown}s
                      {:else}
                        Resend email verification code
                      {/if}
                    </button>
                  </div>
                {/if}
              </div>
            {/if}

            <Checkbox
              bind:checked={trustDevice}
              label={`Trust this device for ${trustedDeviceDays} days`}
            />

            <Button type="submit" variant="primary" size="md" loading={fallbackBusy} disabled={!mfaCode.trim()} class="w-full" icon={ShieldCheck}>
              {fallbackBusy ? "Verifying Security Code..." : "Verify & Sign In"}
            </Button>

            <Button
              variant="ghost"
              size="sm"
              class="w-full"
              onclick={() => { isMfaStep = false; mfaTicket = ""; mfaCode = ""; fallbackError = ""; }}
            >
              Cancel and Return to Sign In
            </Button>
          </form>
        </div>
      {:else if pageHostError}
        <div class="space-y-4">
          <div class="space-y-1">
            <h1 class="text-xl font-bold tracking-tight text-slate-900 dark:text-slate-100 flex items-center gap-2">
              <Layers class="size-5 text-indigo-600 dark:text-indigo-400" />
              <span>Sign In</span>
            </h1>
            <p class="text-xs text-slate-500 dark:text-slate-400">
              {authConfig?.welcomeMessage || "Enter your enterprise credentials to access your workspace."}
            </p>
          </div>

          <div class="p-2.5 rounded-lg bg-slate-100 dark:bg-slate-800/60 border border-slate-200 dark:border-slate-700/60 flex items-center justify-between text-[11px] text-slate-500 dark:text-slate-400">
            <span class="truncate max-w-[240px]">Direct sign-in mode active</span>
            <button type="button" onclick={retryPageHost} class="inline-flex items-center gap-1 text-indigo-600 dark:text-indigo-400 hover:underline font-medium cursor-pointer">
              <RotateCcw class="size-3" />
              <span>Retry Page</span>
            </button>
          </div>

          {#if fallbackError}
            <Banner tone="danger" dismissible onDismiss={() => (fallbackError = "")}><span>{fallbackError}</span></Banner>
          {/if}

          <form onsubmit={handleFallbackSubmit} class="space-y-3.5 pt-1">
            <div class="space-y-1">
              <label for="fb-user" class="text-xs font-medium text-slate-700 dark:text-slate-300">Work Email or User ID</label>
              <Input
                id="fb-user"
                type="text"
                autocomplete="username webauthn"
                bind:value={fallbackIdentifier}
                oninput={() => (fallbackError = "")}
                disabled={fallbackBusy}
                placeholder="name@company.com or username"
                required
              />
            </div>

            {#if fallbackDiscovery?.ssoEnforced && fallbackDiscovery?.ssoProvider}
              <div class="p-3 rounded-xl bg-indigo-50/70 dark:bg-indigo-950/40 border border-indigo-200 dark:border-indigo-800 space-y-2.5">
                <div class="flex items-start gap-2 text-xs text-indigo-900 dark:text-indigo-200">
                  <ShieldCheck class="size-4 text-indigo-600 dark:text-indigo-400 shrink-0 mt-0.5" />
                  <span>Your organization requires signing in with <strong>{fallbackDiscovery.ssoProvider.name}</strong>.</span>
                </div>
                <a
                  href={`/api/auth/oidc/${encodeURIComponent(fallbackDiscovery.ssoProvider.providerId)}/authorize?login_hint=${encodeURIComponent(fallbackIdentifier.trim())}`}
                  class="w-full h-10 px-4 rounded-lg bg-[var(--bos-color-primary,#4f46e5)] hover:brightness-95 text-white text-xs font-semibold flex items-center justify-center gap-2"
                >
                  <Globe class="size-4" />
                  <span>Continue with {fallbackDiscovery.ssoProvider.name}</span>
                  <ArrowRight class="size-4" />
                </a>
                <button
                  type="button"
                  onclick={() => { fallbackIdentifier = ""; fallbackDiscovery = null; }}
                  class="w-full text-center text-[11px] text-slate-600 dark:text-slate-400 hover:underline cursor-pointer"
                >
                  Use a different email
                </button>
              </div>
            {:else}
              <div class="space-y-1">
                <label for="fb-pwd" class="text-xs font-medium text-slate-700 dark:text-slate-300">Password</label>
                <Input
                  id="fb-pwd"
                  type="password"
                  autocomplete="current-password"
                  bind:value={fallbackPassword}
                  oninput={() => (fallbackError = "")}
                  disabled={fallbackBusy}
                  placeholder="••••••••"
                  required
                />
              </div>

              <div class="flex items-center justify-between pt-0.5">
                {#if authConfig?.allowRememberMe !== false}
                  <Checkbox bind:checked={fallbackRememberMe} label="Keep me signed in" />
                {:else}
                  <span></span>
                {/if}

                <Button variant="ghost" size="sm" onclick={handleFallbackForgotPassword}>
                  Forgot password?
                </Button>
              </div>

              <Button type="submit" variant="primary" size="md" loading={fallbackBusy} class="w-full mt-2">
                <span>{fallbackBusy ? "Verifying Credentials..." : "Sign In"}</span>
                {#if !fallbackBusy}
                  <ArrowRight class="size-4 ml-1.5" />
                {/if}
              </Button>
            {/if}
          </form>

          {#if passkeySupported && authConfig?.passkeyEnabled !== false && !fallbackDiscovery?.ssoEnforced}
            <div class="mt-4 pt-4 border-t border-slate-100 dark:border-slate-800 space-y-2">
              <button
                type="button"
                onclick={() => handlePasskeySignIn()}
                disabled={passkeyBusy}
                class={cn(
                  "w-full h-10 rounded-lg border font-medium text-xs flex items-center justify-center gap-2 cursor-pointer transition-colors shadow-2xs disabled:opacity-50",
                  fallbackDiscovery?.recommendedMethod === "passkey"
                    ? "border-indigo-500 bg-indigo-50/60 dark:bg-indigo-950/40 text-indigo-900 dark:text-indigo-100"
                    : "border-slate-200 dark:border-slate-700 hover:bg-slate-50 dark:hover:bg-slate-800 text-slate-700 dark:text-slate-300"
                )}
              >
                {#if passkeyBusy}
                  <Loader2 class="size-4 animate-spin text-indigo-600" />
                  <span>Waiting for Passkey...</span>
                {:else}
                  <Fingerprint class="size-4 text-indigo-600 dark:text-indigo-400" />
                  <span>Sign In with Passkey / Biometrics</span>
                  {#if fallbackDiscovery?.recommendedMethod === "passkey"}
                    <span class="px-1.5 py-0.5 rounded bg-indigo-600 text-white text-[10px] font-semibold">Recommended</span>
                  {/if}
                {/if}
              </button>
            </div>
          {/if}

          {#if !fallbackDiscovery?.ssoEnforced && Array.isArray(authConfig?.oidcProviders) && authConfig.oidcProviders.length > 0}
            <div class="space-y-2 pt-2">
              {#each authConfig.oidcProviders as prov}
                {@const isRec = fallbackDiscovery?.ssoProvider?.providerId === (prov.providerId || prov.id)}
                <a
                  href={`/api/auth/oidc/${encodeURIComponent(prov.providerId || prov.id)}/authorize`}
                  class={cn(
                    "w-full h-10 px-4 rounded-lg border font-medium text-xs flex items-center justify-center gap-2",
                    isRec
                      ? "border-indigo-500 bg-indigo-50/60 dark:bg-indigo-950/40 text-indigo-900 dark:text-indigo-100"
                      : "border-slate-200 dark:border-slate-700 hover:bg-slate-50 dark:hover:bg-slate-800 text-slate-700 dark:text-slate-300"
                  )}
                >
                  <Globe class="size-4 text-indigo-600 dark:text-indigo-400" />
                  <span>Continue with {prov.name}</span>
                  {#if isRec}
                    <span class="ml-auto px-1.5 py-0.5 rounded bg-indigo-600 text-white text-[10px] font-semibold">Recommended</span>
                  {/if}
                </a>
              {/each}
            </div>
          {/if}
        </div>
      {:else}
        {#key `${activeLoginPageName}:${pageHostKey}`}
          <PageHost
            page={activeLoginPageName}
            params={{
              mode: "view",
              unbound: true,
              variables: {
                identifier: initialIdentifier,
                username: initialIdentifier,
                rememberMe: false
              }
            }}
            onHostError={(err) => (pageHostError = err)}
            onActionComplete={handleActionComplete}
            onActionError={handleActionError}
          />
        {/key}
      {/if}
    </div>
  </main>

  <footer class="w-full max-w-2xl mx-auto pt-4 flex flex-col items-center justify-center gap-2 text-center">
    {#if authConfig?.customDisclaimer}
      <p class="text-[11px] text-slate-500 dark:text-slate-400 max-w-lg">{authConfig.customDisclaimer}</p>
    {/if}

    <div class="text-[11px] text-slate-400 flex items-center flex-wrap justify-center gap-2.5">
      <span>{authConfig?.applicationTitle || "BOS Enterprise"}</span>
      {#if authConfig?.termsOfServiceUrl}
        <span>•</span>
        <a href={authConfig.termsOfServiceUrl} target="_blank" rel="noopener noreferrer" class="hover:underline">Terms</a>
      {/if}
      {#if authConfig?.privacyPolicyUrl}
        <span>•</span>
        <a href={authConfig.privacyPolicyUrl} target="_blank" rel="noopener noreferrer" class="hover:underline">Privacy</a>
      {/if}
      {#if authConfig?.supportEmail}
        <span>•</span>
        <a href={`mailto:${authConfig.supportEmail}`} class="hover:underline">{authConfig.supportEmail}</a>
      {/if}
      {#if nodeInfo?.maintenanceMode}
        <span>•</span>
        <span class="inline-flex items-center gap-1 text-amber-600 dark:text-amber-400 font-medium">
          <ShieldAlert class="size-3.5" />
          <span>Maintenance Mode • CLI break-glass only</span>
        </span>
      {/if}
    </div>
  </footer>
</div>
