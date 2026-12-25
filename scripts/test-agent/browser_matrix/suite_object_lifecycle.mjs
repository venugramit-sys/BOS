/**
 * Creates, applies, runs, and deletes package bos.lifecycle against the live node.
 * Signs in as the super admin, then uses that session for the catalog API.
 */
import { execFileSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import { createBrowser, createPageSession, loginAs, takeSnapshot, BASE_URL } from "./helpers.mjs";

const PKG = "bos.lifecycle";

const wasmBytes = Buffer.from([
  0x00, 0x61, 0x73, 0x6d, 0x01, 0x00, 0x00, 0x00,
  0x01, 0x05, 0x01, 0x60, 0x00, 0x01, 0x7f,
  0x03, 0x02, 0x01, 0x00,
  0x07, 0x07, 0x01, 0x03, 0x72, 0x75, 0x6e, 0x00, 0x00,
  0x0a, 0x06, 0x01, 0x04, 0x00, 0x41, 0x01, 0x0b,
]);

function sqlValue(statement) {
  const script = [
    "import os, re, pg8000",
    "text = open('bos-node.toml', encoding='utf-8').read()",
    "url = re.search(r'url\\s*=\\s*\"([^\"]+)\"', text).group(1)",
    "rest = url.split('://', 1)[1]",
    "userpass, hostdb = rest.split('@', 1)",
    "user, password = userpass.split(':', 1)",
    "hostport, db = hostdb.split('/', 1)",
    "host, port = hostport.split(':')",
    "conn = pg8000.connect(user=user, password=password, host=host, port=int(port), database=db)",
    "cur = conn.cursor()",
    "cur.execute(os.environ['BOS_SQL'])",
    "row = cur.fetchone() if cur.description else None",
    "conn.commit()",
    "print(row[0] if row else 'ok')",
    "conn.close()",
  ].join("\n");
  return execFileSync("python", ["-c", script], {
    encoding: "utf8",
    env: { ...process.env, BOS_SQL: statement },
  }).trim();
}

function scriptFor(kind) {
  switch (kind) {
    case "enum":
      return `enum LifecycleStatus {\n    extensible = true;\n    Draft;\n    Active;\n}\n`;
    case "enumextension":
      return `enumextension LifecycleStatusExt extends LifecycleStatus {\n    Archived;\n}\n`;
    case "table":
      return `table LifecycleDoc {\n    caption = "LifecycleDoc";\n    tableType = Document;\n    code: String(20) { notNull = true; };\n    name: String(100);\n    status: Enum(LifecycleStatus);\n    primaryKey(code);\n}\n`;
    case "tablelogic":
      return `tablelogic LifecycleDocLogic for LifecycleDoc {\n    onInsert(rec, ctx) {\n        ctx.ui.notify("success", "inserted");\n    }\n}\n`;
    case "tableextension":
      return `tableextension LifecycleDocExt extends LifecycleDoc {\n    customNote: String(50);\n}\n`;
    case "tablelogicextension":
      return `tablelogicextension LifecycleDocLogicExt for LifecycleDoc {\n    onModify(rec, xRec, ctx) {\n        ctx.ui.notify("success", "modified");\n    }\n}\n`;
    case "codeunit":
      return `codeunit LifecycleRunner {\n    procedure execute(rec: any): boolean {\n        return true;\n    }\n}\n`;
    case "statemachine":
      return `statemachine LifecycleFlow for LifecycleDoc.status {\n    initial state Open {\n        allowModify: true;\n        allowDelete: true;\n    }\n    state Released {\n        allowModify: false;\n        allowDelete: false;\n    }\n    transition release from Open to Released;\n}\n`;
    case "statemachineextension":
      return `statemachineextension LifecycleFlowExt extends LifecycleFlow {\n    state Closed {}\n    transition close from Released to Closed;\n}\n`;
    case "page":
      return `page LifecycleCard for LifecycleDoc {\n    pageType = Card;\n    caption = "Lifecycle Card";\n    layout {\n        area(Content) {\n            group(General) {\n                caption = "General";\n                field(code) { caption = "Code"; }\n                field(status) { caption = "Status"; }\n            }\n        }\n    }\n}\n`;
    case "pageextension":
      return `pageextension LifecycleCardExt extends LifecycleCard {\n    actions {\n        action(LifecycleApprove) { caption = "Lifecycle Approve"; }\n    }\n}\n`;
    case "report":
      return `report LifecycleReport {\n    caption = "Lifecycle Report";\n    dataset: LifecycleDoc;\n}\n`;
    case "reportextension":
      return `reportextension LifecycleReportExt extends LifecycleReport {\n    dataset {\n        dataitem(LifecycleDoc; LifecycleDoc) {}\n    }\n}\n`;
    case "query":
      return `query LifecycleQuery {\n    sourceTable: LifecycleDoc;\n    columns { column(code, code); }\n}\n`;
    case "view":
      return `view LifecycleView {\n    caption = "Lifecycle View";\n    select { code }\n    from LifecycleDoc\n}\n`;
    case "interface":
      return `interface LifecycleCalc {\n    calculate(amount: Decimal): Decimal;\n}\n`;
    case "permissionset":
      return `permissionset LifecycleAccess {\n    caption = "Lifecycle Access";\n    permissions = { LifecycleDoc = RIMD; };\n}\n`;
    case "navmenu":
      return `navmenu LifecycleMenu {\n    label = "Lifecycle Menu";\n    role = "SUPER";\n    items {\n        item OpenLifecycle {\n            label = "Open Lifecycle";\n            page = LifecycleCard;\n        }\n    }\n}\n`;
    case "custommetadata":
      return `custommetadata LifecycleSetting {\n    settingKey: String(50);\n    settingValue: String(250);\n}\n`;
    case "job":
      return `job LifecycleNightly {\n    description = "Lifecycle nightly";\n    cron = "* * * * *";\n    codeunit = "LifecycleRunner";\n    procedure = "execute";\n    timeout = 60;\n    enabled = true;\n}\n`;
    case "wasmplugin":
      return `wasmplugin LifecycleWasm {\n    description = "Lifecycle wasm";\n    path = "plugins/LifecycleWasm.wasm";\n    memoryLimit = 16;\n    exports = "run";\n}\n`;
    default:
      throw new Error(`no script for ${kind}`);
  }
}

const KINDS = [
  ["enum", "LifecycleStatus"],
  ["enumextension", "LifecycleStatusExt"],
  ["table", "LifecycleDoc"],
  ["tablelogic", "LifecycleDocLogic"],
  ["tableextension", "LifecycleDocExt"],
  ["tablelogicextension", "LifecycleDocLogicExt"],
  ["codeunit", "LifecycleRunner"],
  ["statemachine", "LifecycleFlow"],
  ["statemachineextension", "LifecycleFlowExt"],
  ["page", "LifecycleCard"],
  ["pageextension", "LifecycleCardExt"],
  ["report", "LifecycleReport"],
  ["reportextension", "LifecycleReportExt"],
  ["query", "LifecycleQuery"],
  ["view", "LifecycleView"],
  ["interface", "LifecycleCalc"],
  ["permissionset", "LifecycleAccess"],
  ["navmenu", "LifecycleMenu"],
  ["custommetadata", "LifecycleSetting"],
  ["job", "LifecycleNightly"],
  ["wasmplugin", "LifecycleWasm"],
];

async function api(page, urlPath, options = {}) {
  return page.evaluate(async ({ urlPath, options }) => {
    const token = window.__bos_shell?.token || "";
    const headers = { ...(options.headers || {}) };
    if (options.body !== undefined) headers["Content-Type"] = "application/json";
    if (token) headers.Authorization = `Bearer ${token}`;
    const res = await fetch(urlPath, {
      method: options.method || "GET",
      headers,
      body: options.body === undefined ? undefined : JSON.stringify(options.body),
    });
    const data = await res.json().catch(() => ({}));
    return { status: res.status, data };
  }, { urlPath, options });
}

export async function runObjectLifecycleSuite() {
  const passed = [];
  const failed = [];
  const snapshots = [];
  const check = (name, ok, detail = "") => {
    if (ok) passed.push(name);
    else failed.push(`${name}${detail ? `: ${detail}` : ""}`);
  };

  fs.mkdirSync("plugins", { recursive: true });
  fs.writeFileSync(path.join("plugins", "LifecycleWasm.wasm"), wasmBytes);

  const browser = await createBrowser();
  const { page } = await createPageSession(browser);
  try {
    sqlValue("DELETE FROM _bos_meta_objects WHERE package_name = 'bos.core' AND object_name IN ('LifecycleQuery', 'LifecycleAccess')");
    sqlValue("DROP TABLE IF EXISTS public.lifecycle_doc CASCADE");
    sqlValue("DROP TABLE IF EXISTS public.lifecycle_doc_state_history");
    await loginAs(page, "super");
    snapshots.push(await takeSnapshot(page, "lifecycle-signed-in"));

    const kinds = await api(page, "/api/meta/kinds");
    check("kinds endpoint", kinds.status === 200 && Array.isArray(kinds.data?.kinds) && kinds.data.kinds.length >= 21, JSON.stringify(kinds.data).slice(0, 180));
    const pageTypes = (kinds.data?.page_types || []).map((item) => item.id || item);
    check("page types include RoleCenter", pageTypes.includes("RoleCenter"));
    check("page types omit Workspace", !pageTypes.includes("Workspace"));

    for (const [kind, name] of KINDS) {
      const compiled = await api(page, "/api/script/compile", {
        method: "POST",
        body: { script: scriptFor(kind), package_name: PKG, apply: false },
      });
      const compileOk = compiled.status === 200 && (compiled.data.success === true || compiled.data.status === "success" || !compiled.data.error);
      check(`compile ${kind}`, compileOk, compiled.data.message || compiled.data.error || String(compiled.status));
      if (kind === "table") {
        const sync = compiled.data.schema_sync;
        const steps = JSON.stringify(sync?.steps || []);
        check("compile shows create table", /create table/i.test(steps), steps.slice(0, 240));
        const ir = JSON.stringify(compiled.data.compiled_ir || {});
        check("table field uses LifecycleStatus", ir.includes("LifecycleStatus"));
      }
      const applied = await api(page, "/api/script/apply", {
        method: "POST",
        body: { script: scriptFor(kind), package_name: PKG, apply: true, allow_destructive: true },
      });
      check(`apply ${kind}`, applied.status === 200 && applied.data.applied === true, applied.data.message || applied.data.error || String(applied.status));
    }

    const catalog = await api(page, "/api/meta/objects");
    const rows = Array.isArray(catalog.data) ? catalog.data : catalog.data?.objects || [];
    const menu = rows.find((row) => row.object_name === "LifecycleMenu" || row.name === "LifecycleMenu");
    const menuText = JSON.stringify(menu?.definition || {});
    check(
      "shell catalog contains Lifecycle menu item",
      menuText.includes("LifecycleCard") || menuText.includes("Open Lifecycle"),
      menuText.slice(0, 240)
    );

    const resolved = await api(page, "/api/v1/pages/LifecycleCard");
    const resolvedText = JSON.stringify(resolved.data || {});
    check("resolved page includes the card", resolved.status === 200 && resolvedText.includes("Lifecycle Card"), `${resolved.status} ${resolvedText.slice(0, 180)}`);
    check("resolved page includes the extension action", resolvedText.includes("LifecycleApprove"), resolvedText.slice(0, 180));
    await page.evaluate(() => { window.location.hash = "#/LifecycleCard"; });
    try {
      await page.getByText("Lifecycle Card").first().waitFor({ timeout: 8000 });
      check("lifecycle card is rendered", true);
    } catch (err) {
      check("lifecycle card is rendered", false, err.message);
    }
    snapshots.push(await takeSnapshot(page, "lifecycle-page"));

    const codeunit = await api(page, "/api/codeunits/LifecycleRunner/run", {
      method: "POST",
      body: { method: "execute", params: {} },
    });
    check("run codeunit", codeunit.status === 200 && !codeunit.data?.error && !codeunit.data?.code, codeunit.data?.message || codeunit.data?.error || String(codeunit.status));

    const query = await api(page, "/api/queries/LifecycleQuery/run", { method: "POST", body: {} });
    check("run query", query.status === 200 && !query.data?.error && !query.data?.code, query.data?.message || query.data?.error || String(query.status));

    const view = await api(page, "/api/views/LifecycleView");
    check("run view", view.status === 200 && !view.data?.error && !view.data?.code, view.data?.message || view.data?.error || String(view.status));

    const report = await api(page, "/api/v1/reports/LifecycleReport/execute", { method: "POST", body: {} });
    check("run report", report.status === 200 && !report.data?.error && !report.data?.code, report.data?.message || report.data?.error || String(report.status));

    const job = await api(page, "/api/jobs/enqueue", {
      method: "POST",
      body: { job_type: "scheduled", codeunit_name: "LifecycleRunner", method_name: "execute", payload: {} },
    });
    check("enqueue job", job.status === 202 && job.data?.success === true && Boolean(job.data?.job_id), job.data?.message || job.data?.error || String(job.status));
    await page.waitForTimeout(2500);
    const scheduled = sqlValue("SELECT COUNT(*) FROM _bos_job_queue WHERE codeunit_name = 'LifecycleRunner' AND job_type = 'scheduled'");
    check("scheduler enqueued the due job", Number(scheduled) >= 1, scheduled);
    for (let attempt = 0; attempt < 5; attempt += 1) {
      const ready = sqlValue("SELECT COUNT(*) FROM _bos_job_queue WHERE codeunit_name = 'LifecycleRunner' AND status = 'ready'");
      if (Number(ready) === 0) break;
      await api(page, "/api/jobs/process-next", { method: "POST", body: {} });
    }
    const completed = sqlValue("SELECT COUNT(*) FROM _bos_job_queue WHERE codeunit_name = 'LifecycleRunner' AND status = 'completed' AND COALESCE(error_message, '') = '' AND created_at > NOW() - INTERVAL '5 minutes'");
    check("worker completed the scheduled job", Number(completed) >= 1, completed);
    await page.waitForTimeout(2000);
    const scheduledAfter = sqlValue("SELECT COUNT(*) FROM _bos_job_queue WHERE codeunit_name = 'LifecycleRunner' AND job_type = 'scheduled'");
    check("the same minute is not enqueued twice", Number(scheduledAfter) === Number(scheduled), `${scheduled} then ${scheduledAfter}`);

    const wasm = await api(page, "/api/wasm/LifecycleWasm/execute", {
      method: "POST",
      body: { export: "run", params: [] },
    });
    check("execute wasm", wasm.status === 200 && wasm.data.success === true, wasm.data.message || wasm.data.error || String(wasm.status));

    const merged = await api(page, "/api/meta/objects/LifecycleDoc");
    check("extension field is on the table", JSON.stringify(merged.data).includes("customNote"), JSON.stringify(merged.data).slice(0, 180));
    const enumObject = await api(page, "/api/meta/objects/LifecycleStatus");
    check("enum extension value is present", JSON.stringify(enumObject.data).includes("Archived"), JSON.stringify(enumObject.data).slice(0, 180));
    const machine = await api(page, "/api/meta/objects/LifecycleFlow");
    check("state machine extension state is present", JSON.stringify(machine.data).includes("Closed"), JSON.stringify(machine.data).slice(0, 180));

    const snake = (name) => name.replace(/([a-z0-9])([A-Z])/g, "$1_$2").toLowerCase();
    const removeObject = (name) => api(page, `/api/meta/objects/${encodeURIComponent(name)}?allow_destructive=true&package=${encodeURIComponent(PKG)}`, { method: "DELETE" });
    for (const tableType of (kinds.data?.table_types || []).map((item) => item.id || item)) {
      const name = `Lifecycle${tableType}`;
      const script = `table ${name} {\n    caption = "${name}";\n    tableType = ${tableType};\n    code: String(20) { notNull = true; };\n    primaryKey(code);\n}\n`;
      const applied = await api(page, "/api/script/apply", { method: "POST", body: { script, package_name: PKG, apply: true, allow_destructive: true } });
      check(`apply table ${tableType}`, applied.status === 200 && applied.data.applied === true, applied.data.message || applied.data.error || String(applied.status));
      const reg = sqlValue(`SELECT to_regclass('public.${snake(name)}') IS NOT NULL`);
      check(`sql for table ${tableType}`, tableType === "Virtual" ? reg === "False" : reg === "True", reg);
      if (tableType === "Ledger") continue;
      const removed = await removeObject(name);
      check(`delete table ${tableType}`, removed.status === 200 && removed.data.deleted === true, removed.data?.message || JSON.stringify(removed.data).slice(0, 160));
      if (tableType !== "Virtual") {
        const gone = sqlValue(`SELECT to_regclass('public.${snake(name)}') IS NULL`);
        check(`dropped table ${tableType}`, gone === "True", gone);
      }
    }
    for (const pageType of pageTypes) {
      const name = `LifecyclePage${pageType}`;
      const script = `page ${name} for LifecycleDoc {\n    pageType = ${pageType};\n    caption = "${name}";\n    layout {\n        area(Content) {\n            group(General) {\n                field(code) { caption = "Code"; }\n            }\n        }\n    }\n}\n`;
      const applied = await api(page, "/api/script/apply", { method: "POST", body: { script, package_name: PKG, apply: true, allow_destructive: true } });
      check(`apply page ${pageType}`, applied.status === 200 && applied.data.applied === true, applied.data.message || applied.data.error || String(applied.status));
      const removed = await removeObject(name);
      check(`delete page ${pageType}`, removed.status === 200 && removed.data.deleted === true, removed.data?.message || JSON.stringify(removed.data).slice(0, 160));
    }

    await page.goto(`${BASE_URL}/studio`);
    await page.waitForLoadState("networkidle");
    const create = page.getByRole("button", { name: "Create Meta-Object" });
    const createVisible = await create.isVisible().catch(() => false);
    check("studio create button is visible", createVisible, page.url());
    if (createVisible) {
      await create.click();
      const tableKind = page.getByText("Table", { exact: true });
      await tableKind.waitFor({ timeout: 8000 }).catch(() => {});
      const kindsReady = await tableKind.isVisible().catch(() => false)
        && await page.getByText("Wasm Plugin").isVisible().catch(() => false)
        && !(await page.getByText("Object kinds unavailable").isVisible().catch(() => false));
      check("studio kinds come from the server", kindsReady);
      await page.keyboard.press("Escape");
    }
    const ledger = page.getByText("LifecycleLedger").first();
    await ledger.waitFor({ timeout: 8000 }).catch(() => {});
    const ledgerVisible = await ledger.isVisible().catch(() => false);
    check("studio lists the ledger table", ledgerVisible);
    if (ledgerVisible) {
      await ledger.click();
      await page.getByRole("button", { name: "Run" }).click();
      const ran = page.getByText("Ran");
      await ran.waitFor({ timeout: 8000 }).catch(() => {});
      check("studio run completes", await ran.isVisible().catch(() => false));
      await page.getByRole("button", { name: "Delete" }).first().click();
      await page.getByPlaceholder("Object name").fill("LifecycleLedger");
      const confirm = page.getByRole("dialog").getByRole("button", { name: "Delete" });
      await confirm.click();
      const deletedToast = page.getByText("Deleted");
      await deletedToast.waitFor({ timeout: 8000 }).catch(() => {});
      check("studio typed-name delete completes", await deletedToast.isVisible().catch(() => false));
    }
    const ledgerLeft = await api(page, "/api/meta/objects/LifecycleLedger");
    if (ledgerLeft.status === 200) {
      const removed = await removeObject("LifecycleLedger");
      check("ledger table removed", removed.status === 200 && removed.data.deleted === true, JSON.stringify(removed.data).slice(0, 160));
    } else {
      check("ledger table removed", ledgerLeft.status === 404, String(ledgerLeft.status));
    }

    for (const [kind, name] of [...KINDS].reverse()) {
      if (kind === "tableextension") {
        const removed = await removeObject(name);
        check(`delete ${kind}`, removed.status === 200 && removed.data.deleted === true, removed.data?.message || JSON.stringify(removed.data).slice(0, 180));
        const base = await api(page, "/api/meta/objects/LifecycleDoc");
        check("extension field is removed", !JSON.stringify(base.data).includes("customNote"), JSON.stringify(base.data).slice(0, 180));
        continue;
      }
      if (kind === "enumextension") {
        const removed = await removeObject(name);
        check(`delete ${kind}`, removed.status === 200 && removed.data.deleted === true, removed.data?.message || JSON.stringify(removed.data).slice(0, 180));
        const base = await api(page, "/api/meta/objects/LifecycleStatus");
        check("enum extension value is removed", !JSON.stringify(base.data).includes("Archived"), JSON.stringify(base.data).slice(0, 180));
        continue;
      }
      if (kind === "statemachineextension") {
        const removed = await removeObject(name);
        check(`delete ${kind}`, removed.status === 200 && removed.data.deleted === true, removed.data?.message || JSON.stringify(removed.data).slice(0, 180));
        const base = await api(page, "/api/meta/objects/LifecycleFlow");
        check("state machine extension state is removed", !JSON.stringify(base.data).includes("Closed"), JSON.stringify(base.data).slice(0, 180));
        continue;
      }
      if (kind === "pageextension") {
        const removed = await removeObject(name);
        check(`delete ${kind}`, removed.status === 200 && removed.data.deleted === true, removed.data?.message || JSON.stringify(removed.data).slice(0, 180));
        const base = await api(page, "/api/v1/pages/LifecycleCard");
        check("page extension action is removed", !JSON.stringify(base.data).includes("LifecycleApprove"), JSON.stringify(base.data).slice(0, 180));
        continue;
      }
      const removed = await removeObject(name);
      const gone = removed.status === 200 && removed.data.deleted === true;
      check(`delete ${kind}`, gone, removed.data?.message || JSON.stringify(removed.data?.dependents || removed.data?.matches || removed.data?.schema_sync?.blocked || removed.data).slice(0, 180));
    }

    const uninstall = await api(page, `/api/packages/${encodeURIComponent(PKG)}/uninstall`, {
      method: "POST",
      body: { allow_destructive: true },
    });
    check("uninstall package", uninstall.status === 200 || uninstall.status === 404, uninstall.data?.message || String(uninstall.status));

    const after = await api(page, "/api/meta/objects");
    const left = (Array.isArray(after.data) ? after.data : []).filter((row) => row.package_name === PKG || String(row.object_name || row.name || "").startsWith("Lifecycle"));
    check("catalog has no bos.lifecycle rows", left.length === 0, `${left.length} remaining`);

    const doc = sqlValue("SELECT to_regclass('public.lifecycle_doc') IS NULL");
    const history = sqlValue("SELECT to_regclass('public.lifecycle_doc_state_history') IS NULL");
    check("lifecycle table is gone", doc === "True", doc);
    check("state history table is gone", history === "True", history);
  } catch (err) {
    failed.push(`suite crashed: ${err.message}`);
  } finally {
    await browser.close();
  }

  return { passed, failed, snapshots };
}

if (process.argv[1] && process.argv[1].endsWith("suite_object_lifecycle.mjs")) {
  const result = await runObjectLifecycleSuite();
  console.log(JSON.stringify({ passed: result.passed.length, failed: result.failed }, null, 2));
  if (result.failed.length) process.exitCode = 1;
}
