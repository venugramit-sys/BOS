/**
 * Builds bos.proof, installs the .bospkg, uses a saved document, upgrades, and uninstalls it.
 * Hits the live node and PostgreSQL.
 */
import { execFileSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { createBrowser, createPageSession, loginAs, takeSnapshot, BASE_URL } from "./helpers.mjs";

const ROOT = path.resolve("packages");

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

function boscBin() {
  if (process.env.BOSC && fs.existsSync(process.env.BOSC)) return process.env.BOSC;
  const cargo = process.env.CARGO_TARGET_DIR;
  if (cargo) {
    const built = path.join(cargo, "debug", process.platform === "win32" ? "bosc.exe" : "bosc");
    if (fs.existsSync(built)) return built;
  }
  return path.join("target", "debug", process.platform === "win32" ? "bosc.exe" : "bosc");
}

function buildPackage(dir, outFile) {
  execFileSync(boscBin(), ["package", "build", dir, "-o", outFile], {
    encoding: "utf8",
    stdio: ["ignore", "pipe", "pipe"],
  });
  return JSON.parse(fs.readFileSync(outFile, "utf8"));
}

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

function columnCount(column) {
  return sqlValue(
    `SELECT COUNT(*) FROM information_schema.columns WHERE table_schema = 'public' AND table_name = 'proof_doc' AND column_name = '${column}'`,
  );
}

export async function runPackageProofSuite() {
  const passed = [];
  const failed = [];
  const snapshots = [];
  const check = (name, ok, detail = "") => {
    if (ok) passed.push(name);
    else failed.push(`${name}${detail ? `: ${detail}` : ""}`);
  };

  const browser = await createBrowser();
  const { page } = await createPageSession(browser);
  const tmp = fs.mkdtempSync(path.join(os.tmpdir(), "bos-proof-"));
  try {
    sqlValue("DROP TABLE IF EXISTS public.proof_doc CASCADE");
    sqlValue("DROP TABLE IF EXISTS public.proof_doc_state_history");
    sqlValue("DROP TABLE IF EXISTS public.proof_doc_view");
    sqlValue("DELETE FROM _bos_meta_objects WHERE package_name IN ('bos.proof', 'bos.proof.ext')");
    sqlValue("DELETE FROM _bos_meta_packages WHERE package_id IN ('bos.proof', 'bos.proof.ext')");
    sqlValue("DELETE FROM no_series_line WHERE series_code = 'PROOF'");
    sqlValue("DELETE FROM no_series WHERE code = 'PROOF'");

    await loginAs(page, "super");
    const preview = await api(page, "/api/script/compile", {
      method: "POST",
      body: {
        script: "table ZzProofPreview {\n    code: String(20) { notNull = true; };\n    primaryKey(code);\n}\n",
        package_name: "bos.proof",
        apply: false,
      },
    });
    const previewText = JSON.stringify(preview.data?.schema_sync || {});
    check("compile preview plans create table", preview.status === 200 && /create table/i.test(previewText), previewText.slice(0, 240));
    check(
      "compile preview does not create the table",
      sqlValue("SELECT to_regclass('public.zz_proof_preview') IS NULL") === "True",
      sqlValue("SELECT COALESCE(to_regclass('public.zz_proof_preview')::text, 'missing')"),
    );

    const bareDir = path.join(tmp, "bare");
    fs.cpSync(path.join(ROOT, "bos.proof"), bareDir, { recursive: true });
    const bareSource = fs.readFileSync(path.join(bareDir, "proof.bos"), "utf8").replace(/\npermissionset USER \{[\s\S]*$/, "\n");
    fs.writeFileSync(path.join(bareDir, "proof.bos"), bareSource);
    const barePkg = buildPackage(bareDir, path.join(tmp, "bos.proof.bare.bospkg"));
    const bareInstalled = await api(page, "/api/packages/install", { method: "POST", body: barePkg });
    check("install bos.proof before its permission set", bareInstalled.status === 200 || bareInstalled.status === 201, `${bareInstalled.status} ${bareInstalled.data?.message || JSON.stringify(bareInstalled.data).slice(0, 300)}`);
    check("proof table exists", sqlValue("SELECT to_regclass('public.proof_doc') IS NOT NULL") === "True");

    const addPreview = await api(page, "/api/script/compile", {
      method: "POST",
      body: {
        script: "tableextension ProofPreviewExt extends ProofDoc {\n    previewNote: String(40);\n}\n",
        package_name: "bos.proof",
        apply: false,
      },
    });
    const addText = JSON.stringify(addPreview.data?.schema_sync || {});
    check("add column is a safe step", addPreview.status === 200 && /add_column|preview_note/i.test(addText), addText.slice(0, 300));
    check("preview column is absent", columnCount("preview_note") === "0", columnCount("preview_note"));

    const series = await api(page, "/api/entities/NoSeries", {
      method: "POST",
      body: { code: "PROOF", description: "Proof documents", isActive: true, gapAllowed: false, defaultNos: true },
    });
    check("seed number series", series.status === 200 || series.status === 201, series.data?.message || JSON.stringify(series.data).slice(0, 240));
    const line = await api(page, "/api/entities/NoSeriesLine", {
      method: "POST",
      body: {
        id: "11111111-1111-4111-8111-111111111111",
        seriesCode: "PROOF",
        lineNo: 10000,
        startingDate: "2020-01-01",
        startingNo: "PRF000001",
        incrementBy: 1,
        isOpen: true,
      },
    });
    check("seed number series line", line.status === 200 || line.status === 201, line.data?.message || JSON.stringify(line.data).slice(0, 240));

    await loginAs(page, "user");
    const denied = await api(page, "/api/entities/ProofDoc", { method: "POST", body: { amount: 10 } });
    check("role without the permission set is denied", denied.status === 403, `${denied.status} ${denied.data?.message || JSON.stringify(denied.data).slice(0, 180)}`);

    await loginAs(page, "super");
    const proofPkg = buildPackage(path.join(ROOT, "bos.proof"), path.join(tmp, "bos.proof.bospkg"));
    check("bundle keeps bos.core dependency", (proofPkg.manifest?.dependencies || []).includes("bos.core"), JSON.stringify(proofPkg.manifest?.dependencies));
    const installed = await api(page, "/api/packages/install", { method: "POST", body: proofPkg });
    check("install bos.proof", installed.status === 200 || installed.status === 201, `${installed.status} ${installed.data?.message || JSON.stringify(installed.data).slice(0, 300)}`);
    check("catalog version is 1.0.0", sqlValue("SELECT version FROM _bos_meta_packages WHERE package_id = 'bos.proof'") === "1.0.0");
    await page.waitForTimeout(600);
    await loginAs(page, "user");
    const inserted = await api(page, "/api/entities/ProofDoc", { method: "POST", body: { amount: "10" } });
    check("USER can insert", inserted.status === 200 || inserted.status === 201, `${inserted.status} ${inserted.data?.message || JSON.stringify(inserted.data).slice(0, 240)}`);
    const recordId = inserted.data?._id;
    const row = await api(page, `/api/entities/ProofDoc/${recordId}`);
    const rowText = JSON.stringify(row.data || {});
    const codeMatch = rowText.match(/PRF\d+/);
    const code = codeMatch ? codeMatch[0] : "";
    check("number series filled the code", Boolean(code) && code.startsWith("PRF"), rowText.slice(0, 300));
    check("onInsert wrote the note", rowText.includes("opened"), rowText.slice(0, 300));

    const posted = await api(page, "/api/codeunits/ProofPost/run", {
      method: "POST",
      body: { method: "post", params: { code } },
    });
    check("posting codeunit runs", posted.status === 200 && !posted.data?.error, posted.data?.message || JSON.stringify(posted.data).slice(0, 240));
    const moved = await api(page, `/api/entities/ProofDoc/${recordId}/transition`, {
      method: "POST",
      body: { from_state: "Open", to_state: "Posted", action: "post" },
    });
    check("state transition moves the row", moved.status === 200, moved.data?.message || JSON.stringify(moved.data).slice(0, 240));
    const after = JSON.stringify((await api(page, `/api/entities/ProofDoc/${recordId}`)).data || {});
    check("row status is Posted", after.includes("Posted"), after.slice(0, 300));

    const query = await api(page, "/api/queries/ProofQuery/run", { method: "POST", body: {} });
    check("query returns the row", Boolean(code) && query.status === 200 && JSON.stringify(query.data).includes(code), JSON.stringify(query.data).slice(0, 240));
    const view = await api(page, "/api/views/ProofView");
    check("view returns the row", Boolean(code) && view.status === 200 && JSON.stringify(view.data).includes(code), JSON.stringify(view.data).slice(0, 240));
    const report = await api(page, "/api/v1/reports/ProofReport/execute", { method: "POST", body: {} });
    check("dataset: ProofDoc includes the saved code", Boolean(code) && report.status === 200 && JSON.stringify(report.data).includes(code), JSON.stringify(report.data).slice(0, 240));

    await loginAs(page, "super");
    const pageCaptions = { ProofList: "Proof List", ProofDocument: "Proof Document", ProofCard: "Proof Card", ProofHome: "Proof Documents" };
    for (const pageName of ["ProofList", "ProofDocument", "ProofCard", "ProofHome"]) {
      const resolved = await api(page, `/api/v1/pages/${pageName}`);
      const resolvedText = JSON.stringify(resolved.data || {});
      await page.evaluate((name) => {
        window.location.hash = `#/${name}`;
        window.dispatchEvent(new HashChangeEvent("hashchange"));
      }, pageName);
      try {
        await page.getByText(pageCaptions[pageName], { exact: false }).first().waitFor({ timeout: 8000 });
        await page.waitForFunction((name) => {
          const text = document.body.innerText;
          return name === "ProofHome" ? text.includes("Proof Documents") : /\bcode\b/i.test(text);
        }, pageName, { timeout: 8000 });
        check(`${pageName} renders`, resolved.status === 200);
      } catch (err) {
        const visible = await page.locator("body").innerText().catch(() => "");
        check(`${pageName} renders`, false, `${err.message} :: ${resolved.status} :: ${visible.slice(0, 400)}`);
      }
    }
    snapshots.push(await takeSnapshot(page, "proof-pages"));

    const card = await api(page, "/api/v1/pages/ProofCard");
    const cardText = JSON.stringify(card.data || {});
    check("both page extensions are merged", cardText.includes("Proof Approve") && cardText.includes("Document Status"), cardText.slice(0, 240));
    check("both table extension columns exist", columnCount("ship_note") === "1" && columnCount("rank") === "1", `${columnCount("ship_note")} ${columnCount("rank")}`);
    const dropShip = await api(page, "/api/meta/objects/ProofDocShip?allow_destructive=true&package=bos.proof", { method: "DELETE" });
    check("delete one table extension", dropShip.status === 200, dropShip.data?.message || JSON.stringify(dropShip.data).slice(0, 180));
    check("the other table extension remains", columnCount("ship_note") === "0" && columnCount("rank") === "1", `${columnCount("ship_note")} ${columnCount("rank")}`);
    const dropLayout = await api(page, "/api/meta/objects/ProofCardLayout?allow_destructive=true&package=bos.proof", { method: "DELETE" });
    check("delete one page extension", dropLayout.status === 200, JSON.stringify(dropLayout.data).slice(0, 180));
    const cardAfter = JSON.stringify((await api(page, "/api/v1/pages/ProofCard")).data || {});
    check("the other page extension remains", cardAfter.includes("Proof Approve") && !cardAfter.includes("Document Status"), cardAfter.slice(0, 240));

    const upgradeDir = path.join(tmp, "upgrade");
    fs.cpSync(path.join(ROOT, "bos.proof"), upgradeDir, { recursive: true });
    const manifest = JSON.parse(fs.readFileSync(path.join(upgradeDir, "bos.json"), "utf8"));
    manifest.version = "1.1.0";
    fs.writeFileSync(path.join(upgradeDir, "bos.json"), JSON.stringify(manifest, null, 2));
    fs.writeFileSync(path.join(upgradeDir, "upgrade.bos"), "tableextension ProofDocCarrier extends ProofDoc {\n    carrierNote: String(80);\n}\n");
    const upgradedPkg = buildPackage(upgradeDir, path.join(tmp, "bos.proof.1.1.0.bospkg"));
    const upgraded = await api(page, "/api/packages/install?allow_destructive=true", { method: "POST", body: upgradedPkg });
    check("upgrade to 1.1.0", upgraded.status === 200 || upgraded.status === 201, `${upgraded.status} ${upgraded.data?.message || JSON.stringify(upgraded.data).slice(0, 300)}`);
    check("package version is 1.1.0", sqlValue("SELECT version FROM _bos_meta_packages WHERE package_id = 'bos.proof'") === "1.1.0");
    check("upgrade added the column", columnCount("carrier_note") === "1");
    check("upgrade kept the row", sqlValue(`SELECT COUNT(*) FROM proof_doc WHERE code = '${code}'`) === "1", code);

    try {
      await page.goto(`${BASE_URL}/studio`);
      await page.getByPlaceholder("Filter modules, features, objects...").fill("ProofDoc");
      await page.getByText("ProofDoc", { exact: true }).first().click();
      const codeButton = page.getByRole("button", { name: /^Code(\s*\(\.bos\))?$/ });
      const applyButton = page.getByRole("button", { name: /Save & Apply|^Apply(\s+F5)?$/ });
      await codeButton.waitFor({ timeout: 15000 });
      const gridReady = await page.getByRole("gridcell", { name: "code" }).first().isVisible().catch(() => false);
      check(
        "studio apply stays disabled before the field grid",
        !gridReady && (await codeButton.isDisabled()) && (await applyButton.isDisabled()),
        gridReady ? "field grid was already visible" : "code and apply were enabled",
      );
      await page.getByRole("gridcell", { name: "code" }).first().waitFor({ timeout: 15000 }).catch(async () => {
        await page.getByText("code", { exact: true }).first().waitFor({ timeout: 15000 });
      });
      await page.getByRole("button", { name: /^Code(\s*\(\.bos\))?$/ }).click();
      await page.locator(".monaco-editor").first().waitFor({ timeout: 15000 });
      await page.getByText("Source (.bos)", { exact: true }).waitFor({ timeout: 8000 });
      check("studio opens the table code tab", true);
      await page.getByRole("button", { name: "Design", exact: true }).click();
      await page.getByRole("button", { name: "Add field" }).click();
      await page.getByRole("button", { name: "Preview" }).click();
      const dialog = page.getByRole("dialog");
      await dialog.getByText("Schema apply preview").waitFor({ timeout: 12000 });
      const plan = await dialog.innerText();
      const beforeColumns = sqlValue("SELECT string_agg(column_name, ',' ORDER BY column_name) FROM information_schema.columns WHERE table_name = 'proof_doc'");
      check(
        "studio shows the migration step",
        /add_column/i.test(plan) && !/drop_column/i.test(plan),
        plan.slice(plan.toLowerCase().lastIndexOf("add_column"), plan.toLowerCase().lastIndexOf("add_column") + 220),
      );
      if (/drop_column/i.test(plan)) throw new Error("preview wants to drop existing columns");
      const applyWait = page.waitForResponse((response) => response.url().includes("/api/script/apply") && response.request().method() === "POST");
      await dialog.getByRole("button", { name: "Apply now" }).click();
      let applyResult = await applyWait;
      if (applyResult.status() === 409) {
        await page.getByRole("button", { name: "Apply anyway" }).click();
        applyResult = await page.waitForResponse((response) => response.url().includes("/api/script/apply") && response.request().method() === "POST");
      }
      const applyBody = await applyResult.json().catch(() => ({}));
      const afterColumns = sqlValue("SELECT string_agg(column_name, ',' ORDER BY column_name) FROM information_schema.columns WHERE table_name = 'proof_doc'");
      const sync = applyBody.schema_sync || {};
      check(
        "studio apply wrote the column",
        beforeColumns !== afterColumns,
        `steps ${JSON.stringify(sync.steps || []).slice(0, 180)} planned ${plan.slice(plan.toLowerCase().lastIndexOf("add_column"), plan.toLowerCase().lastIndexOf("add_column") + 180).replace(/\s+/g, " ")}`,
      );
      await page.keyboard.press("Control+b");
      await page.getByPlaceholder("Filter modules, features, objects...").fill("ProofHome");
      await page.getByText("ProofHome", { exact: true }).first().click();
      await page.getByRole("button", { name: "Delete" }).first().click();
      await page.getByPlaceholder("Object name").fill("ProofHome");
      await page.getByRole("button", { name: "Delete" }).last().click();
      try {
        await page.getByText("Deleted").first().waitFor({ timeout: 8000 });
        check("studio delete removes the page", true);
      } catch (err) {
        check("studio delete removes the page", false, err.message);
      }
    } catch (err) {
      check("studio plan, apply, and delete", false, err.message);
    }

    const extPkg = buildPackage(path.join(ROOT, "bos.proof.ext"), path.join(tmp, "bos.proof.ext.bospkg"));
    const extInstalled = await api(page, "/api/packages/install", { method: "POST", body: extPkg });
    check("install dependent package", extInstalled.status === 200 || extInstalled.status === 201, `${extInstalled.status} ${extInstalled.data?.message || JSON.stringify(extInstalled.data).slice(0, 300)}`);
    const blocked = await api(page, "/api/packages/bos.proof/uninstall", { method: "POST", body: { allow_destructive: true } });
    const blockedText = JSON.stringify(blocked.data || {});
    check("uninstall is refused while a package depends on it", blocked.status === 409 && blockedText.includes("bos.proof.ext"), `${blocked.status} ${blockedText.slice(0, 300)}`);
    const extGone = await api(page, "/api/packages/bos.proof.ext/uninstall", { method: "POST", body: { allow_destructive: true } });
    check("uninstall the dependent package", extGone.status === 200, extGone.data?.message || JSON.stringify(extGone.data).slice(0, 240));
    const gone = await api(page, "/api/packages/bos.proof/uninstall", { method: "POST", body: { allow_destructive: true } });
    check("uninstall bos.proof", gone.status === 200, gone.data?.message || JSON.stringify(gone.data).slice(0, 300));
    check("catalog has no proof package", sqlValue("SELECT COUNT(*) FROM _bos_meta_packages WHERE package_id IN ('bos.proof', 'bos.proof.ext')") === "0");
    check("catalog has no proof objects", sqlValue("SELECT COUNT(*) FROM _bos_meta_objects WHERE package_name IN ('bos.proof', 'bos.proof.ext') OR object_name LIKE 'Proof%'") === "0");
    check("proof table is gone", sqlValue("SELECT to_regclass('public.proof_doc') IS NULL") === "True");
    check("state history is gone", sqlValue("SELECT to_regclass('public.proof_doc_state_history') IS NULL") === "True");
  } catch (err) {
    failed.push(`suite crashed: ${err.message}`);
  } finally {
    await browser.close();
    fs.rmSync(tmp, { recursive: true, force: true });
  }
  return { passed, failed, snapshots };
}

const isDirect = process.argv[1] && process.argv[1].endsWith("suite_package_proof.mjs");
if (isDirect) {
  const result = await runPackageProofSuite();
  console.log(JSON.stringify({ passed: result.passed.length, failed: result.failed }, null, 2));
  if (result.failed.length) process.exit(1);
}
