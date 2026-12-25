<script>
  import { onMount } from "svelte";
  import {
    Building2,
    ShieldCheck,
    KeyRound,
    Database,
    CheckCircle2,
    Sparkles,
    BookOpen,
    FileSpreadsheet,
    ArrowRight,
    ArrowLeft,
    Globe,
    Lock
  } from "lucide-svelte";
  import { cn } from "$lib/utils.js";
  import { Button } from "$lib/bos-ui/button/index.js";
  import { Input } from "$lib/bos-ui/input/index.js";
  import { Select } from "$lib/bos-ui/select/index.js";
  import { Checkbox } from "$lib/bos-ui/checkbox/index.js";
  import { Banner } from "$lib/bos-ui/banner/index.js";
  import { Badge } from "$lib/bos-ui/badge/index.js";
  import { StatusBar } from "$lib/bos-ui/status-bar/index.js";

  let {
    setupStatus = null,
    initialSetupToken = "",
    onComplete = () => {},
    onGoToSignIn = () => {}
  } = $props();

  let setupToken = $state(initialSetupToken || "");
  let tokenVerified = $state(Boolean(initialSetupToken) || !(setupStatus?.tokenRequired ?? false));
  let tokenError = $state("");
  let verifyingToken = $state(false);

  /** @type {1|2|3|4} */
  let step = $state(1);

  // Express company & fiscal settings (Indian MSME defaults)
  let companyName = $state("My Business");
  let companyCode = $state("MYBUS");
  let codeTouched = $state(false);
  let countryCode = $state("IN");
  let baseCurrency = $state("INR");
  let fiscalYearStartMonth = $state(4);
  let companyTemplate = $state("business_ready");

  // Superadmin credentials (explicitly chosen by user, zero hardcoded passwords)
  let adminUsername = $state("admin");
  let adminDisplayName = $state("Workspace Administrator");
  let adminEmail = $state("");
  let adminPassword = $state("");
  let adminPasswordConfirm = $state("");

  let databaseName = $state(setupStatus?.database || setupStatus?.activeDatabase || "bos_workspace");
  const databaseLocked = Boolean(setupStatus?.database || setupStatus?.activeDatabase);
  let storageStrategy = $state("shared_rls");
  let storageStrategyConfirmed = $state(false);
  let indiaResidencyConfirmed = $state(false);
  let indiaBackupChecklistConfirmed = $state(false);
  let tenantCode = $state("DEFAULT");
  let tenantName = $state("Default Organization");

  // Outbound email account (persisted to email_account PRIMARY during provision)
  const emailDefaults = setupStatus?.emailDefaults || {};
  let emailConfigureLater = $state(false);
  let emailConnector = $state(emailDefaults.connector || "smtp");
  let emailFromName = $state(emailDefaults.fromName || "BOS Enterprise");
  let emailFromAddress = $state(emailDefaults.fromEmail || "noreply@bos.local");
  let emailSmtpHost = $state(emailDefaults.smtpHost || "");
  let emailSmtpPort = $state(Number(emailDefaults.smtpPort) || 587);
  let emailSmtpTlsMode = $state(emailDefaults.smtpTlsMode || "starttls");
  let emailSmtpUsername = $state(emailDefaults.smtpUsername || "");
  let emailSmtpPassword = $state("");
  let emailApiKey = $state("");
  let emailPublicBaseUrl = $state(emailDefaults.publicBaseUrl || "");

  let submitting = $state(false);
  let errorMsg = $state("");

  const STEPS = [
    { id: 1, label: "Company" },
    { id: 2, label: "Admin" },
    { id: 3, label: "Starter kit" },
    { id: 4, label: "Confirm" }
  ];

  const STORAGE_CONSEQUENCES = {
    shared_rls:
      "One database; every row carries tenant_id with RLS. Best default for multi-tenant cloud. Changing later needs a migration project.",
    partitioned:
      "Partitioned physical layout. Confirm capacity planning before production data.",
    schema_per_company:
      "Schema per company (not tenant). Rare; confirm with architecture before sealing.",
    table_per_company:
      "Table-per-company isolation. Highest ops cost; confirm before sealing."
  };

  const CURRENCY_OPTIONS = [
    { value: "INR", label: "INR (₹) — Indian Rupee", country: "IN", fyMonth: 4 },
    { value: "USD", label: "USD ($) — US Dollar", country: "US", fyMonth: 1 },
    { value: "EUR", label: "EUR (€) — Euro", country: "EU", fyMonth: 1 },
    { value: "GBP", label: "GBP (£) — British Pound", country: "GB", fyMonth: 4 }
  ];

  const FY_OPTIONS = [
    { value: "4", label: "April – March (India FY)" },
    { value: "1", label: "January – December (Calendar)" },
    { value: "7", label: "July – June" },
    { value: "10", label: "October – September" }
  ];

  const STORAGE_OPTIONS = [
    { value: "shared_rls", label: "Shared RLS (Recommended)" },
    { value: "partitioned", label: "Partitioned" },
    { value: "schema_per_company", label: "Schema per Company" },
    { value: "table_per_company", label: "Table per Company" }
  ];

  const CONNECTOR_OPTIONS = [
    { value: "smtp", label: "SMTP" },
    { value: "resend", label: "Resend" },
    { value: "sendgrid", label: "SendGrid" },
    { value: "brevo", label: "Brevo" },
    { value: "postmark", label: "Postmark" }
  ];

  const TLS_OPTIONS = [
    { value: "starttls", label: "STARTTLS" },
    { value: "implicittls", label: "Implicit TLS" },
    { value: "none", label: "None" }
  ];

  const STARTER_KITS = [
    {
      id: "business_ready",
      title: "Business-Ready",
      badge: "Recommended",
      badgeTone: "info",
      desc: "Standard Chart of Accounts, GST/VAT tax groups, payment terms, and numbering series — zero fake transactions.",
      icon: Sparkles
    },
    {
      id: "demo",
      title: "Practice Demo",
      badge: "Sandbox",
      badgeTone: "neutral",
      desc: "Business-Ready setup plus sample customers, vendors, and starter catalog items to explore right away.",
      icon: BookOpen
    },
    {
      id: "blank",
      title: "Blank",
      badge: "Minimal",
      badgeTone: "neutral",
      desc: "Only base currency and core permissions. Ideal for custom ERP imports or scripted migrations.",
      icon: FileSpreadsheet
    }
  ];

  let fyMonthValue = $derived(String(fiscalYearStartMonth));
  let statusLeading = $derived([
    { id: "fy", label: `${baseCurrency} · FY month ${fiscalYearStartMonth}`, tone: "neutral" }
  ]);

  function deriveCodeFromName(name) {
    const cleaned = String(name || "")
      .toUpperCase()
      .replace(/[^A-Z0-9]+/g, "");
    return (cleaned || "COMP").slice(0, 12);
  }

  $effect(() => {
    if (!codeTouched) {
      companyCode = deriveCodeFromName(companyName);
    }
  });

  $effect(() => {
    if (setupStatus?.database) {
      databaseName = setupStatus.database;
    } else if (setupStatus?.activeDatabase) {
      databaseName = setupStatus.activeDatabase;
    }
    if (setupStatus && setupStatus.tokenRequired === false) {
      tokenVerified = true;
    }
  });

  onMount(async () => {
    if (initialSetupToken && setupStatus?.tokenRequired) {
      await verifySetupToken(initialSetupToken, true);
    }
  });

  function handleCurrencyChange(newCurrency) {
    baseCurrency = newCurrency;
    const match = CURRENCY_OPTIONS.find((c) => c.value === newCurrency);
    if (match) {
      countryCode = match.country;
      fiscalYearStartMonth = match.fyMonth;
    }
  }

  async function verifySetupToken(tokenOverride = null, silent = false) {
    const token = String(tokenOverride ?? setupToken).trim();
    if (!token) {
      tokenError = "Paste the setup token from your BOS server terminal, or run `bosc setup-token`.";
      return;
    }
    verifyingToken = true;
    tokenError = "";
    try {
      const res = await fetch("/api/setup/status", {
        headers: { "x-bos-setup-token": token }
      });
      const data = await res.json().catch(() => ({}));
      if (!res.ok) {
        tokenVerified = false;
        tokenError = data?.message || data?.error || "Setup token is invalid or expired.";
        return;
      }
      if (data?.initialized && !data?.needsSetup) {
        onGoToSignIn();
        return;
      }
      if (data?.tokenRequired && !data?.tokenValid) {
        tokenVerified = false;
        if (!silent) {
          tokenError = "Invalid setup token. Check your terminal banner or run `bosc setup-token`.";
        }
        return;
      }
      setupToken = token;
      tokenVerified = true;
      if (data?.database) databaseName = data.database;
    } catch (err) {
      tokenError = err?.message || "Unable to verify setup token.";
    } finally {
      verifyingToken = false;
    }
  }

  function validateStep(n) {
    errorMsg = "";
    if (n === 1) {
      if (!companyName.trim() || !companyCode.trim()) {
        errorMsg = "Company name and short code are required.";
        return false;
      }
      return true;
    }
    if (n === 2) {
      const trimmedAdmin = adminUsername.trim();
      if (!trimmedAdmin || trimmedAdmin.length < 2) {
        errorMsg = "Admin username must be at least 2 characters.";
        return false;
      }
      if (!adminPassword || adminPassword.length < 10) {
        errorMsg = "Administrator password must be at least 10 characters.";
        return false;
      }
      if (adminPassword !== adminPasswordConfirm) {
        errorMsg = "Passwords do not match.";
        return false;
      }
      return true;
    }
    if (n === 3) {
      if (!["business_ready", "demo", "blank"].includes(companyTemplate)) {
        errorMsg = "Choose a starter kit.";
        return false;
      }
      return true;
    }
    if (n === 4) {
      if (!storageStrategyConfirmed) {
        errorMsg = "Confirm the storage/isolation strategy consequences before continuing.";
        return false;
      }
      if (countryCode === "IN" && (!indiaResidencyConfirmed || !indiaBackupChecklistConfirmed)) {
        errorMsg =
          "For India workspaces, confirm data residency and that an India-located backup job will be configured before inviting users.";
        return false;
      }
      return true;
    }
    return true;
  }

  function goNext() {
    if (!validateStep(step)) return;
    if (step < 4) step = /** @type {1|2|3|4} */ (step + 1);
  }

  function goBack() {
    errorMsg = "";
    if (step > 1) step = /** @type {1|2|3|4} */ (step - 1);
  }

  async function handleSubmit(e) {
    e.preventDefault();
    if (!validateStep(4)) return;

    const trimmedCompany = companyName.trim();
    const trimmedCode = companyCode.trim().toUpperCase();
    const trimmedAdmin = adminUsername.trim();
    const trimmedPassword = adminPassword;

    submitting = true;
    errorMsg = "";
    try {
      const headers = { "Content-Type": "application/json" };
      const tok = setupToken.trim();
      if (tok) headers["x-bos-setup-token"] = tok;

      const payload = {
        tenant_code: tenantCode.trim().toUpperCase() || "DEFAULT",
        tenant_name: tenantName.trim() || "Default Organization",
        company_code: trimmedCode,
        company_name: trimmedCompany,
        company_template: companyTemplate,
        base_currency: baseCurrency,
        country_code: countryCode,
        fiscal_year_start_month: Number(fiscalYearStartMonth) || 4,
        database: databaseName.trim() || undefined,
        storage_strategy: storageStrategy,
        storage_strategy_confirmed: true,
        india_residency_confirmed: countryCode === "IN" ? indiaResidencyConfirmed : undefined,
        india_backup_checklist_confirmed:
          countryCode === "IN" ? indiaBackupChecklistConfirmed : undefined,
        admin_username: trimmedAdmin,
        admin_password: trimmedPassword,
        admin_display_name: adminDisplayName.trim() || trimmedAdmin,
        admin_email: adminEmail.trim() || undefined,
        setup_token: tok || undefined,
        email_configure_later: emailConfigureLater,
        email_connector: emailConnector.trim() || "smtp",
        email_from_name: emailFromName.trim() || undefined,
        email_from_address: emailFromAddress.trim() || undefined,
        email_smtp_host: emailSmtpHost.trim() || undefined,
        email_smtp_port: Number(emailSmtpPort) || undefined,
        email_smtp_tls_mode: emailSmtpTlsMode.trim() || undefined,
        email_smtp_username: emailSmtpUsername.trim() || undefined,
        email_smtp_password: emailSmtpPassword || undefined,
        email_api_key: emailApiKey.trim() || undefined,
        email_public_base_url: emailPublicBaseUrl.trim() || undefined
      };

      const res = await fetch("/api/setup/provision", {
        method: "POST",
        headers,
        body: JSON.stringify(payload)
      });
      const data = await res.json().catch(() => ({}));
      if (!res.ok) {
        if (res.status === 401 || res.status === 403) {
          tokenVerified = false;
          tokenError = data?.message || "Setup token invalid or expired.";
        }
        errorMsg = data?.message || data?.error || `Workspace setup failed (${res.status})`;
        return;
      }

      onComplete(data);
    } catch (err) {
      errorMsg = err?.message || "Unexpected network error during workspace setup.";
    } finally {
      submitting = false;
    }
  }
</script>

<div class="min-h-screen w-full bg-[var(--bos-color-surfaceMuted,#f8fafc)] dark:bg-slate-950 flex flex-col items-center justify-center p-4 sm:p-6">
  <div class="w-full max-w-2xl bg-[var(--bos-color-surface,#ffffff)] dark:bg-slate-900 border border-[var(--bos-color-border,#e2e8f0)] dark:border-slate-800 rounded-2xl shadow-xl overflow-hidden">
    <div class="px-6 py-5 bg-gradient-to-r from-[var(--bos-color-primary,#4f46e5)] to-slate-900 text-white flex items-center justify-between gap-4">
      <div class="flex items-center gap-3">
        <div class="size-10 rounded-xl bg-white/15 backdrop-blur-xs flex items-center justify-center shrink-0">
          <Building2 class="size-5 text-white" />
        </div>
        <div>
          <h1 class="text-lg font-bold tracking-tight">Set up your BOS Workspace</h1>
          <p class="text-xs text-indigo-100">
            Four steps: company, admin, starter kit, then irreversible confirms.
          </p>
        </div>
      </div>
      {#if !setupStatus?.needsSetup}
        <Button variant="ghost" size="sm" class="text-white hover:bg-white/15 border-transparent" onclick={onGoToSignIn}>
          Sign In
        </Button>
      {/if}
    </div>

    {#if setupStatus?.tokenRequired && !tokenVerified}
      <div class="p-6 space-y-5">
        <Banner tone="warning" title="First-Run Setup Token Required" icon={Lock}>
          BOS generated a one-time setup token when the server started. Copy it from your terminal banner or run
          <code class="px-1.5 py-0.5 rounded bg-amber-100 dark:bg-amber-900/60 font-mono">bosc setup-token</code>.
        </Banner>

        {#if tokenError}
          <Banner tone="danger">{tokenError}</Banner>
        {/if}

        <Input
          id="bos-setup-token"
          type="password"
          label="Setup Token"
          bind:value={setupToken}
          placeholder="Paste one-time setup token..."
          prefixIcon={KeyRound}
        />

        <div class="flex items-center justify-between pt-2 gap-3">
          <Button variant="ghost" size="sm" onclick={onGoToSignIn}>
            Already initialized? Go to Sign In
          </Button>
          <Button
            variant="primary"
            size="md"
            icon={KeyRound}
            loading={verifyingToken}
            disabled={!setupToken.trim()}
            onclick={() => verifySetupToken()}
          >
            Unlock Setup
          </Button>
        </div>
      </div>
    {:else}
      <form onsubmit={handleSubmit} class="p-6 space-y-5">
        <nav class="flex items-center gap-1.5" aria-label="Setup progress">
          {#each STEPS as s}
            <button
              type="button"
              class={cn(
                "flex-1 h-1.5 rounded-full transition-colors cursor-pointer",
                step >= s.id
                  ? "bg-[var(--bos-color-primary,#4f46e5)]"
                  : "bg-slate-200 dark:bg-slate-800"
              )}
              aria-current={step === s.id ? "step" : undefined}
              aria-label={`Step ${s.id}: ${s.label}`}
              onclick={() => {
                if (s.id < step) step = /** @type {1|2|3|4} */ (s.id);
              }}
            ></button>
          {/each}
        </nav>
        <p class="text-[11px] font-semibold uppercase tracking-wider text-[var(--bos-color-subordinate,#64748b)]">
          Step {step} of 4 — {STEPS[step - 1].label}
        </p>

        {#if errorMsg}
          <Banner tone="danger">{errorMsg}</Banner>
        {/if}

        {#if step === 1}
          <section class="space-y-3">
            <div class="flex items-center gap-2 text-xs font-bold uppercase tracking-wider text-[var(--bos-color-subordinate,#64748b)]">
              <Building2 class="size-3.5 text-[var(--bos-color-primary,#4f46e5)]" />
              <span>Company &amp; Fiscal Year</span>
            </div>

            <div class="grid grid-cols-1 sm:grid-cols-3 gap-3">
              <div class="sm:col-span-2">
                <Input
                  id="setup-company-name"
                  label="Company Name"
                  required
                  bind:value={companyName}
                  placeholder="Acme Industries Pvt Ltd"
                />
              </div>
              <Input
                id="setup-company-code"
                label="Short Code"
                required
                maxlength={16}
                autoUppercase
                bind:value={companyCode}
                debounceMs={0}
                onDebounce={() => (codeTouched = true)}
              />
            </div>

            <div class="grid grid-cols-1 sm:grid-cols-2 gap-3">
              <Select
                id="setup-currency"
                label="Base Currency"
                bind:value={baseCurrency}
                options={CURRENCY_OPTIONS}
                searchable={false}
                onValueChange={handleCurrencyChange}
              />
              <Select
                id="setup-fy"
                label="Financial Year Cycle"
                value={fyMonthValue}
                options={FY_OPTIONS}
                searchable={false}
                onValueChange={(v) => (fiscalYearStartMonth = Number(v) || 4)}
              />
            </div>
          </section>
        {:else if step === 2}
          <section class="space-y-3">
            <div class="flex items-center gap-2 text-xs font-bold uppercase tracking-wider text-[var(--bos-color-subordinate,#64748b)]">
              <ShieldCheck class="size-3.5 text-[var(--bos-color-primary,#4f46e5)]" />
              <span>Platform Administrator</span>
            </div>

            <div class="grid grid-cols-1 sm:grid-cols-3 gap-3">
              <Input
                id="setup-admin-username"
                label="Username"
                required
                bind:value={adminUsername}
                autocomplete="username"
              />
              <Input
                id="setup-admin-name"
                label="Display Name"
                bind:value={adminDisplayName}
              />
              <Input
                id="setup-admin-email"
                type="email"
                label="Email (optional)"
                bind:value={adminEmail}
                placeholder="owner@company.in"
                prefixIcon={null}
              />
            </div>

            <div class="grid grid-cols-1 sm:grid-cols-2 gap-3">
              <Input
                id="setup-admin-password"
                type="password"
                label="Password (min 10 chars)"
                required
                bind:value={adminPassword}
                autocomplete="new-password"
                placeholder="Choose a strong password"
              />
              <Input
                id="setup-admin-password-confirm"
                type="password"
                label="Confirm Password"
                required
                bind:value={adminPasswordConfirm}
                autocomplete="new-password"
                placeholder="Re-enter password"
              />
            </div>
          </section>
        {:else if step === 3}
          <section class="space-y-2.5">
            <div class="flex items-center gap-2 text-xs font-bold uppercase tracking-wider text-[var(--bos-color-subordinate,#64748b)]">
              <Sparkles class="size-3.5 text-[var(--bos-color-primary,#4f46e5)]" />
              <span>Starter Kit</span>
            </div>

            <div class="grid grid-cols-1 sm:grid-cols-3 gap-2.5" role="radiogroup" aria-label="Company Starter Kit">
              {#each STARTER_KITS as kit}
                {@const Icon = kit.icon}
                {@const active = companyTemplate === kit.id}
                <button
                  type="button"
                  role="radio"
                  aria-checked={active}
                  onclick={() => (companyTemplate = kit.id)}
                  class={cn(
                    "p-3 rounded-xl border text-left transition-all cursor-pointer flex flex-col gap-1.5",
                    "focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-indigo-500/40",
                    active
                      ? "border-[var(--bos-color-primary,#4f46e5)] bg-indigo-50/70 dark:bg-indigo-950/40 ring-1 ring-[var(--bos-color-primary,#4f46e5)]"
                      : "border-[var(--bos-color-border,#e2e8f0)] dark:border-slate-800 hover:border-slate-300 dark:hover:border-slate-700"
                  )}
                >
                  <div class="flex items-center justify-between gap-1">
                    <div class="flex items-center gap-1.5 font-semibold text-xs text-[var(--bos-color-text,#0f172a)] dark:text-slate-100">
                      <Icon class={cn("size-3.5", active ? "text-[var(--bos-color-primary,#4f46e5)]" : "text-slate-400")} />
                      <span>{kit.title}</span>
                    </div>
                    <Badge tone={active ? "info" : kit.badgeTone}>{kit.badge}</Badge>
                  </div>
                  <p class="text-[11px] leading-snug text-[var(--bos-color-subordinate,#64748b)]">
                    {kit.desc}
                  </p>
                </button>
              {/each}
            </div>
          </section>
        {:else}
          <section class="space-y-3">
            <div class="flex items-center gap-2 text-xs font-bold uppercase tracking-wider text-[var(--bos-color-subordinate,#64748b)]">
              <Database class="size-3.5 text-[var(--bos-color-primary,#4f46e5)]" />
              <span>Irreversible Confirms</span>
            </div>

            <div class="grid grid-cols-1 sm:grid-cols-2 gap-3">
              <Input
                id="setup-db-name"
                label="Database Name"
                bind:value={databaseName}
                readonly={databaseLocked}
                helperText={databaseLocked
                  ? "Locked to the active node database — switching mid-setup is refused."
                  : ""}
              />

              <div class="sm:col-span-2 space-y-2">
                <Select
                  id="setup-storage-strategy"
                  label="Isolation Strategy (near-irreversible after first customer data)"
                  bind:value={storageStrategy}
                  options={STORAGE_OPTIONS}
                  searchable={false}
                  onValueChange={() => (storageStrategyConfirmed = false)}
                />
                <Banner tone="warning">
                  {STORAGE_CONSEQUENCES[storageStrategy] || STORAGE_CONSEQUENCES.shared_rls}
                </Banner>
                <Checkbox
                  bind:checked={storageStrategyConfirmed}
                  label="I understand this storage strategy and accept that changing it later is a scheduled migration, not a midday toggle."
                  class="items-start"
                />
              </div>

              {#if countryCode === "IN"}
                <div class="space-y-2 sm:col-span-2 p-3 rounded-xl border border-emerald-200 dark:border-emerald-900/50 bg-emerald-50/60 dark:bg-emerald-950/30">
                  <p class="text-xs font-semibold text-emerald-900 dark:text-emerald-100">India residency &amp; backup (Ops gate)</p>
                  <Checkbox
                    bind:checked={indiaResidencyConfirmed}
                    label="Primary database and WAL/backup targets will remain in Indian jurisdiction (DPDP / books-of-accounts practice)."
                    class="items-start"
                  />
                  <Checkbox
                    bind:checked={indiaBackupChecklistConfirmed}
                    label="I will complete Assisted Setup backup attestation before inviting business users (health → backup → invite)."
                    class="items-start"
                  />
                </div>
              {/if}

              <Input
                id="setup-tenant-code"
                label="Initial Tenant Code"
                autoUppercase
                bind:value={tenantCode}
              />
              <Input
                id="setup-tenant-name"
                label="Initial Tenant Name"
                bind:value={tenantName}
              />

              <div class="space-y-2 sm:col-span-2 p-3 rounded-xl border border-[var(--bos-color-border,#e2e8f0)] dark:border-slate-700 bg-[var(--bos-color-surfaceMuted,#f8fafc)] dark:bg-slate-950/40">
                <p class="text-xs font-semibold text-[var(--bos-color-text,#0f172a)] dark:text-slate-100">Outbound email account</p>
                <p class="text-[11px] text-[var(--bos-color-subordinate,#64748b)]">
                  Stored in the <code class="font-mono">email_account</code> table for password resets and invites. Configure SMTP/API now, or mark inactive and finish later in Email Setup.
                </p>
                <Checkbox
                  bind:checked={emailConfigureLater}
                  label="Configure email later (creates inactive PRIMARY account — forgot-password will not claim mail was sent)."
                  class="items-start"
                />
                {#if !emailConfigureLater}
                  <div class="grid grid-cols-1 sm:grid-cols-2 gap-3 pt-1">
                    <Select
                      id="setup-email-connector"
                      label="Connector"
                      bind:value={emailConnector}
                      options={CONNECTOR_OPTIONS}
                      searchable={false}
                    />
                    <Input
                      id="setup-email-from"
                      type="email"
                      label="From email"
                      bind:value={emailFromAddress}
                    />
                    <Input
                      id="setup-email-from-name"
                      label="From name"
                      bind:value={emailFromName}
                    />
                    <Input
                      id="setup-email-public"
                      type="url"
                      label="Public base URL"
                      placeholder="https://erp.example.com"
                      bind:value={emailPublicBaseUrl}
                      prefixIcon={Globe}
                    />
                    {#if emailConnector === "smtp"}
                      <Input
                        id="setup-smtp-host"
                        label="SMTP host"
                        bind:value={emailSmtpHost}
                      />
                      <Input
                        id="setup-smtp-port"
                        type="number"
                        label="SMTP port"
                        bind:value={emailSmtpPort}
                      />
                      <Select
                        id="setup-smtp-tls"
                        label="TLS mode"
                        bind:value={emailSmtpTlsMode}
                        options={TLS_OPTIONS}
                        searchable={false}
                      />
                      <Input
                        id="setup-smtp-user"
                        label="SMTP username"
                        bind:value={emailSmtpUsername}
                      />
                      <div class="sm:col-span-2">
                        <Input
                          id="setup-smtp-pass"
                          type="password"
                          label="SMTP password"
                          bind:value={emailSmtpPassword}
                        />
                      </div>
                    {:else}
                      <div class="sm:col-span-2">
                        <Input
                          id="setup-email-api-key"
                          type="password"
                          label="API key"
                          bind:value={emailApiKey}
                        />
                      </div>
                    {/if}
                  </div>
                {/if}
              </div>
            </div>
          </section>
        {/if}

        <div class="flex items-center justify-end pt-2 border-t border-[var(--bos-color-border,#e2e8f0)] dark:border-slate-800 gap-2">
          {#if step > 1}
            <Button variant="secondary" size="md" icon={ArrowLeft} onclick={goBack}>
              Back
            </Button>
          {/if}

          {#if step < 4}
            <Button variant="primary" size="md" onclick={goNext}>
              Continue
              <ArrowRight class="size-4" />
            </Button>
          {:else}
            <Button
              type="submit"
              variant="primary"
              size="md"
              icon={CheckCircle2}
              loading={submitting}
            >
              Launch Workspace
              <ArrowRight class="size-4" />
            </Button>
          {/if}
        </div>
      </form>
    {/if}

    <StatusBar leading={statusLeading} />
  </div>
</div>
