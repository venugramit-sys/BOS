import crypto from 'node:crypto';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { execFileSync } from 'node:child_process';
import { createBrowser, createPageSession, takeSnapshot, loginAs, BASE_URL } from './helpers.mjs';

const REPO_ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '../../..');
const DEEP_PKG = 'bos.lifecycle.deep';

function sqlValue(statement) {
  const script = [
    'import os, re, pg8000',
    "text = open('bos-node.toml', encoding='utf-8').read()",
    'url = re.search(r\'url\\s*=\\s*"([^"]+)"\', text).group(1)',
    "rest = url.split('://', 1)[1]",
    "userpass, hostdb = rest.split('@', 1)",
    "user, password = userpass.split(':', 1)",
    "hostport, db = hostdb.split('/', 1)",
    "host, port = hostport.split(':')",
    'conn = pg8000.connect(user=user, password=password, host=host, port=int(port), database=db)',
    'cur = conn.cursor()',
    "cur.execute(os.environ['BOS_SQL'])",
    'row = cur.fetchone() if cur.description else None',
    'conn.commit()',
    "print(row[0] if row else 'ok')",
    'conn.close()',
  ].join('\n');
  return execFileSync('python', ['-c', script], {
    cwd: REPO_ROOT,
    encoding: 'utf8',
    env: { ...process.env, BOS_SQL: statement },
  }).trim();
}

function base32ToBuffer(base32) {
  const alphabet = 'ABCDEFGHIJKLMNOPQRSTUVWXYZ234567';
  const clean = String(base32 || '').toUpperCase().replace(/[^A-Z2-7]/g, '');
  let bits = 0;
  let value = 0;
  const bytes = [];
  for (const ch of clean) {
    const idx = alphabet.indexOf(ch);
    if (idx === -1) continue;
    value = (value << 5) | idx;
    bits += 5;
    if (bits >= 8) {
      bytes.push((value >>> (bits - 8)) & 0xff);
      bits -= 8;
    }
  }
  return Buffer.from(bytes);
}

function computeTotp(base32Secret, stepSeconds = 30) {
  const key = base32ToBuffer(base32Secret);
  const counter = Math.floor(Date.now() / 1000 / stepSeconds);
  const msg = Buffer.alloc(8);
  msg.writeBigUInt64BE(BigInt(counter));
  const hmac = crypto.createHmac('sha1', key).update(msg).digest();
  const offset = hmac[hmac.length - 1] & 0x0f;
  const code =
    ((hmac[offset] & 0x7f) << 24) |
    ((hmac[offset + 1] & 0xff) << 16) |
    ((hmac[offset + 2] & 0xff) << 8) |
    (hmac[offset + 3] & 0xff);
  return String(code % 1_000_000).padStart(6, '0');
}

async function api(page, urlPath, options = {}) {
  return page.evaluate(
    async ({ urlPath, options }) => {
      const token = window.__bos_shell?.token || '';
      const headers = { ...(options.headers || {}) };
      if (options.body !== undefined) headers['Content-Type'] = 'application/json';
      if (token) headers.Authorization = `Bearer ${token}`;
      const res = await fetch(urlPath, {
        method: options.method || 'GET',
        headers,
        body: options.body === undefined ? undefined : JSON.stringify(options.body),
      });
      const data = await res.json().catch(() => ({}));
      return { status: res.status, data };
    },
    { urlPath, options }
  );
}

const DEEP_SCRIPT = `
enum QaTicketStatus {
    extensible = true;
    Draft;
    Submitted;
    Approved;
}

table QaTicket {
    caption = "QA Ticket";
    tableType = Document;
    code: String(20) { notNull = true; };
    title: String(100);
    estimatedHours: Integer;
    status: Enum(QaTicketStatus);
    auditNote: String(200);
    primaryKey(code);
}

tablelogic QaTicketLogic for QaTicket {
    validate estimatedHours(val) {
        if (val !== undefined && val !== null && Number(val) < 0) {
            throw new Error("Estimated hours cannot be negative");
        }
    }

    onInsert(rec, ctx) {
        if (rec.estimatedHours !== undefined && rec.estimatedHours !== null) {
            rec.validateEstimatedHours(rec.estimatedHours);
        }
        if (!rec.status) {
            rec.status = "Draft";
        }
        rec.auditNote = "INSERTED";
    }

    onModify(rec, xRec, ctx) {
        rec.auditNote = "MODIFIED";
    }

    onDelete(rec, ctx) {
        if (rec.status === "Approved") {
            throw new Error("Approved tickets cannot be deleted");
        }
    }
}

tableextension QaTicketExt extends QaTicket {
    extTag: String(50);
}

tablelogicextension QaTicketLogicExt for QaTicket {
    onInsert(rec, ctx) {
        rec.extTag = "EXT-CHAINED";
    }
}

statemachine QaTicketFlow for QaTicket.status {
    initial state Draft {
        allowModify: true;
        allowDelete: true;
    }
    state Submitted {
        allowModify: true;
        allowDelete: false;
    }
    state Approved {
        allowModify: false;
        allowDelete: false;
    }

    transition submit from Draft to Submitted {
        guard (rec) {
            return Number(rec.estimatedHours) > 0;
        }
    }
    transition approve from Submitted to Approved;
}

codeunit QaTicketEvents {
    @businessEvent
    OnTicketApproved(code: String) {}

    EmitApproved(code: String): any {
        ctx.events.emit("QaTicketEvents", "OnTicketApproved", { code: code });
        return { emitted: true, code: code };
    }

    MarkFromEvent(code: String): any {
        const c = (rec && rec.code) ? rec.code : code;
        const ticket = QaTicket.get(c);
        if (ticket) {
            ticket.extTag = "EVENT-SUBSCRIBED";
            QaTicket.modify(ticket);
        }
        return { handled: true, code: c };
    }
}

page QaTicketCard for QaTicket {
    pageType = Card;
    caption = "QA Ticket Card";
    layout {
        area(Content) {
            group(General) {
                caption = "General";
                field(code) { caption = "Ticket Code"; required = true; }
                field(title) { caption = "Title"; }
                field(estimatedHours) { caption = "Estimated Hours"; }
                field(status) { caption = "Status"; }
                field(extTag) { caption = "Extension Tag"; }
            }
        }
    }
}
`;

export async function runStudioAndTriggersDeepSuite() {
  console.log('\n======================================================');
  console.log('▶ SUITE 8: Visual Studio, Deep Triggers & E2E Workflows');
  console.log('======================================================');

  const passed = [];
  const failed = [];
  const snapshots = [];
  const pageErrors = [];
  const check = (name, ok, detail = '') => {
    if (ok) {
      console.log(`    ✓ ${name}`);
      passed.push(name);
    } else {
      console.error(`    ✗ ${name}: ${detail}`);
      failed.push(`${name}${detail ? `: ${detail}` : ''}`);
    }
  };

  const browser = await createBrowser();
  const session = await createPageSession(browser);
  const page = session.page;
  page.on('pageerror', (err) => pageErrors.push(err.message));

  const createdDeepObjects = [
    'QaTicketCard',
    'QaTicketEvents',
    'QaTicketFlow',
    'QaTicketLogicExt',
    'QaTicketExt',
    'QaTicketLogic',
    'QaTicket',
    'QaTicketStatus',
  ];

  try {
    // -------------------------------------------------------------------------
    // PART 1: Visual Studio Designers & Build -> Apply (F-22) + Rapid Unmount
    // -------------------------------------------------------------------------
    await loginAs(page, 'super');
    await page.waitForTimeout(800);

    console.log('  [8.1] Opening Developer Studio (/dev-studio.html)...');
    await page.goto(`${BASE_URL}/dev-studio.html`);
    await page.waitForLoadState('networkidle');
    await page.waitForTimeout(1500);

    const openPaletteItem = async (objectName) => {
      await page.keyboard.press('Control+k');
      const search = page.locator('[data-command-input], input[placeholder*="Search objects"]').first();
      await search.waitFor({ state: 'visible', timeout: 5000 });
      await search.fill(objectName);
      await page.waitForTimeout(300);
      const item = page.getByText(new RegExp(`^${objectName}\\s*·`)).first();
      await item.waitFor({ timeout: 5000 });
      await item.click();
      await page.waitForTimeout(700);
      await page.keyboard.press('Escape').catch(() => {});
    };

    const designerTargets = [
      ['Vendor', 'TableDesigner'],
      ['VendorCard', 'PageDesigner'],
      ['PurchaseOrderWorkflow', 'StateMachineDesigner'],
      ['VendorSpendAnalytics', 'QueryDesigner'],
      ['ProcurementBuyer', 'PermissionSetDesigner'],
      ['ProcurementNavigation', 'NavMenuDesigner'],
      ['VendorTrialBalance', 'ReportDesigner'],
    ];

    for (const [objName, label] of designerTargets) {
      try {
        await openPaletteItem(objName);
        check(`Studio opens ${label} (${objName})`, true);
      } catch (err) {
        check(`Studio opens ${label} (${objName})`, false, err.message);
      }
    }

    // Rapidly toggle Design <-> Code (Monaco) on TableDesigner to test unmount safety
    try {
      await openPaletteItem('Vendor');
      const codeBtn = page.getByRole('button', { name: 'Code' }).first();
      if (await codeBtn.isVisible().catch(() => false)) {
        await codeBtn.click();
        await page.waitForTimeout(150);
        const designBtn = page.getByRole('button', { name: /Design/i }).first();
        await designBtn.click();
        await page.waitForTimeout(150);
        await codeBtn.click();
        await page.waitForTimeout(300);
        await designBtn.click();
        await page.waitForTimeout(200);
      }
      check('Studio rapid Design <-> Code tab switching causes zero pageerrors', pageErrors.length === 0, pageErrors.join('; '));
    } catch (err) {
      check('Studio rapid Design <-> Code tab switching causes zero pageerrors', false, err.message);
    }

    // Test F-22: Build -> Apply (Compile & Sync) enabled when a tab is open
    try {
      const buildMenuBtn = page.locator('[data-slot="menubar"]').getByText('Build', { exact: true }).first();
      await buildMenuBtn.click();
      await page.waitForTimeout(200);
      const applyMenuItem = page.getByRole('menuitem', { name: /Apply \(Compile & Sync\)/i }).first();
      const applyDisabled = await applyMenuItem.getAttribute('aria-disabled');
      check('Build -> Apply (Compile & Sync) menu item is enabled (F-22)', applyDisabled !== 'true', `aria-disabled=${applyDisabled}`);
      await applyMenuItem.click();
      await page.waitForTimeout(1200);
      snapshots.push(await takeSnapshot(page, 'studio_build_apply'));
    } catch (err) {
      check('Build -> Apply (Compile & Sync) menu item is enabled (F-22)', false, err.message);
    }

    // Open Relationships ERD viewer
    try {
      const viewMenuBtn = page.locator('[data-slot="menubar"]').getByText('View', { exact: true }).first();
      await viewMenuBtn.click();
      await page.waitForTimeout(200);
      await page.getByRole('menuitem', { name: /Relationships/i }).first().click();
      await page.waitForTimeout(700);
      check('Studio Relationships ERD viewer opens', true);
      await page.keyboard.press('Escape');
    } catch (err) {
      check('Studio Relationships ERD viewer opens', false, err.message);
    }

    // Back to main shell for runtime tests
    await page.goto(`${BASE_URL}/`);
    await page.waitForLoadState('networkidle');
    await page.waitForTimeout(1000);

    // -------------------------------------------------------------------------
    // PART 2: Deep Trigger, Validation, Guard, Extension Chain & EventBus
    // -------------------------------------------------------------------------
    console.log('  [8.2] Applying bos.lifecycle.deep triggers/workflows...');
    sqlValue("DELETE FROM _bos_event_subscribers WHERE publisher = 'QaTicketEvents'");
    sqlValue(`DELETE FROM _bos_meta_objects WHERE package_name = '${DEEP_PKG}'`);
    sqlValue('DROP TABLE IF EXISTS public.qa_ticket CASCADE');
    sqlValue('DROP TABLE IF EXISTS public.qa_ticket_state_history CASCADE');

    const applyDeep = await api(page, '/api/script/apply', {
      method: 'POST',
      body: { script: DEEP_SCRIPT, package_name: DEEP_PKG, apply: true, allow_destructive: true },
    });
    check(
      'Apply deep trigger/workflow script (bos.lifecycle.deep)',
      applyDeep.status === 200 && applyDeep.data?.applied === true,
      applyDeep.data?.message || JSON.stringify(applyDeep.data).slice(0, 200)
    );

    // Register subscriber for QaTicketEvents.OnTicketApproved
    const subRes = await api(page, '/api/events/subscribers', {
      method: 'POST',
      body: {
        publisher: 'QaTicketEvents',
        event_name: 'OnTicketApproved',
        subscriber_name: 'QaTicketEvents',
        method_name: 'MarkFromEvent',
        priority: 10,
        script: 'const c = (typeof rec !== "undefined" && rec && rec.code) ? rec.code : "QA-001"; const row = QaTicket.get(c); if (row) { row.extTag = "EVENT-SUBSCRIBED"; QaTicket.modify(row); }',
      },
    });
    check('Register event subscriber on QaTicketEvents.OnTicketApproved', subRes.status === 201 || subRes.status === 200, JSON.stringify(subRes.data));

    // Negative estimatedHours rejected by validate trigger
    const negRes = await api(page, '/api/entities/QaTicket', {
      method: 'POST',
      body: { code: 'QA-BAD', title: 'Invalid Hours', estimatedHours: -5 },
    });
    check(
      'Table validate() rejects negative estimatedHours',
      negRes.status >= 400 && /negative/i.test(JSON.stringify(negRes.data)),
      `status=${negRes.status} body=${JSON.stringify(negRes.data)}`
    );

    // Valid insert triggers onInsert AND tablelogicextension onInsert
    const insRes = await api(page, '/api/entities/QaTicket', {
      method: 'POST',
      body: { code: 'QA-001', title: 'Deep Trigger Ticket', estimatedHours: 0 },
    });
    const insertedId =
      insRes.data?._id ||
      insRes.data?.id ||
      insRes.data?.record?._id ||
      sqlValue("SELECT _id FROM public.qa_ticket WHERE code = 'QA-001'");
    const insertedRow = insertedId && insertedId !== 'ok'
      ? (await api(page, `/api/entities/QaTicket/${insertedId}`)).data
      : { insertStatus: insRes.status, insertBody: insRes.data };
    check(
      'onInsert + tablelogicextension onInsert both executed',
      insRes.status < 400 &&
        (insertedRow?.audit_note ?? insertedRow?.auditNote) === 'INSERTED' &&
        (insertedRow?.ext_tag ?? insertedRow?.extTag) === 'EXT-CHAINED',
      `insertStatus=${insRes.status} insertBody=${JSON.stringify(insRes.data)} row=${JSON.stringify(insertedRow)}`
    );

    // StateMachine guard blocks Draft -> Submitted while estimatedHours == 0
    const guardFail = await api(page, `/api/entities/QaTicket/${insertedId}/transition`, {
      method: 'POST',
      body: { from_state: 'Draft', to_state: 'Submitted', action: 'submit' },
    });
    check(
      'StateMachine guard blocks Draft -> Submitted when estimatedHours == 0',
      guardFail.status >= 400 && !/Invalid UUID format/i.test(JSON.stringify(guardFail.data)),
      `status=${guardFail.status} body=${JSON.stringify(guardFail.data)}`
    );

    // Modify triggers onModify; then guard passes
    const modRes = await api(page, `/api/entities/QaTicket/${insertedId}`, {
      method: 'PUT',
      body: {
        _system_version: insertedRow?._system_version ?? 1,
        estimatedHours: 8,
        title: 'Deep Trigger Ticket Updated',
      },
    });
    const modRow = (await api(page, `/api/entities/QaTicket/${insertedId}`)).data;
    check(
      'onModify updates auditNote to MODIFIED',
      modRes.status === 200 &&
        (modRow?.audit_note ?? modRow?.auditNote) === 'MODIFIED' &&
        Number(modRow?.estimated_hours ?? modRow?.estimatedHours) === 8,
      JSON.stringify(modRow)
    );

    const submitOk = await api(page, `/api/entities/QaTicket/${insertedId}/transition`, {
      method: 'POST',
      body: { from_state: 'Draft', to_state: 'Submitted', action: 'submit', comments: 'Ready for QA' },
    });

    // Publish business event while Submitted (allowModify: true) -> subscriber runs MarkFromEvent
    const emitRes = await api(page, '/api/codeunits/QaTicketEvents/run', {
      method: 'POST',
      body: { method: 'EmitApproved', params: { code: 'QA-001' } },
    });
    const afterEventRow = (await api(page, `/api/entities/QaTicket/${insertedId}`)).data;
    check(
      'BusinessEvent + EventSubscriber executed cleanly',
      emitRes.status === 200 && (afterEventRow?.ext_tag ?? afterEventRow?.extTag) === 'EVENT-SUBSCRIBED',
      `emit=${emitRes.status} emitBody=${JSON.stringify(emitRes.data)} row=${JSON.stringify(afterEventRow)}`
    );

    const approveOk = await api(page, `/api/entities/QaTicket/${insertedId}/transition`, {
      method: 'POST',
      body: { from_state: 'Submitted', to_state: 'Approved', action: 'approve', comments: 'Approved' },
    });
    const histCount = sqlValue("SELECT COUNT(*) FROM public.qa_ticket_state_history WHERE entity_id::text = '" + insertedId + "'");
    check(
      'StateMachine transitions Draft -> Submitted -> Approved and logs state history',
      submitOk.status === 200 && approveOk.status === 200 && Number(histCount) >= 2,
      `submit=${submitOk.status} approve=${approveOk.status} history=${histCount}`
    );

    // onDelete blocks deleting Approved ticket
    const delFail = await api(page, `/api/entities/QaTicket/${insertedId}`, { method: 'DELETE' });
    check(
      'onDelete blocks deletion when status == Approved',
      delFail.status >= 400 && /Approved/i.test(JSON.stringify(delFail.data)),
      `status=${delFail.status} body=${JSON.stringify(delFail.data)}`
    );

    // Open QaTicketCard in live browser UI & check rendered record
    await page.evaluate((recId) => {
      window.__bos_shell?.openTab?.({
        id: 'QaTicketCard',
        title: 'QA Ticket Card',
        page: 'QaTicketCard',
        pageType: 'card',
        type: 'page',
        params: { recordId: recId },
      });
    }, insertedId && insertedId !== 'ok' ? insertedId : 'QA-001');
    await page.waitForLoadState('networkidle');
    await page.waitForTimeout(1500);
    const cardBody = await page.locator('body').innerText();
    const cardInputVals = await page.evaluate(() =>
      Array.from(document.querySelectorAll('input, textarea, select')).map((el) => el.value || '').join(' ')
    );
    const combinedCardText = `${cardBody}\n${cardInputVals}`;
    check(
      'QaTicketCard renders saved record in UI',
      combinedCardText.includes('Ticket Code') && (combinedCardText.includes('Deep Trigger Ticket Updated') || combinedCardText.includes('QA-001')),
      combinedCardText.slice(0, 300)
    );

    // -------------------------------------------------------------------------
    // PART 3: Procurement Header + Lines -> Approve -> PurchasePost (F-11)
    // -------------------------------------------------------------------------
    console.log('  [8.3] Testing End-to-End Procurement Workflow & Line Preservation (F-11)...');
    const runTag = Date.now().toString().slice(-6);
    const vendorNo = `VD${runTag}`;
    const poNo = `PO-D${runTag}`;

    await api(page, '/api/entities/Vendor', {
      method: 'POST',
      body: { no: vendorNo, name: 'Deep Test Supplier', tier: 'Standard', isBlocked: false },
    });
    const poCreateRes = await api(page, '/api/entities/PurchaseOrderHeader', {
      method: 'POST',
      body: { orderNo: poNo, vendorNo: vendorNo, totalAmount: 500, notes: 'Deep QA PO' },
    });
    const poId = poCreateRes.data?._id || sqlValue(`SELECT _id FROM public.purchase_order_header WHERE order_no = '${poNo}'`);
    await api(page, '/api/entities/PurchaseOrderLine', {
      method: 'POST',
      body: { orderNo: poNo, itemDescription: 'Server Rack Unit', quantity: 4, unitPrice: 125 },
    });

    const stepSubmit = await api(page, '/api/codeunits/ProcurementManagement/run', {
      method: 'POST',
      body: { method: 'SubmitPurchaseOrder', params: { orderNo: poNo } },
    });
    const stepApprove = await api(page, '/api/codeunits/ProcurementManagement/run', {
      method: 'POST',
      body: { method: 'ApprovePurchaseOrder', params: { orderNo: poNo } },
    });
    const stepPost = await api(page, '/api/codeunits/PurchasePost/run', {
      method: 'POST',
      body: { method: 'Run', params: { orderNo: poNo } },
    });
    const poAfterPost = (await api(page, `/api/entities/PurchaseOrderHeader/${poId}`)).data;
    const poLinesPreserved = sqlValue(`SELECT COUNT(*) FROM public.purchase_order_line WHERE order_no = '${poNo}'`);
    const invCount = sqlValue(`SELECT COUNT(*) FROM public.purch_inv_header WHERE order_no = '${poNo}'`);
    check(
      'Procurement workflow Submit -> Approve -> PurchasePost creates invoice & preserves PO lines (F-11)',
      stepSubmit.status === 200 &&
        stepApprove.status === 200 &&
        stepPost.status === 200 &&
        poAfterPost?.status === 'Closed' &&
        Number(invCount) >= 1 &&
        Number(poLinesPreserved) >= 1,
      `post=${stepPost.status} status=${poAfterPost?.status} lines=${poLinesPreserved} inv=${invCount} postBody=${JSON.stringify(stepPost.data)}`
    );

    // -------------------------------------------------------------------------
    // PART 4: UserCard Conditional Actions (F-06) & Server TOTP Enrollment (F-13)
    // -------------------------------------------------------------------------
    console.log('  [8.4] Testing UserCard (F-06) & Server-Backed TOTP MFA (F-13)...');
    await page.evaluate(() => {
      window.__bos_shell?.openTab?.({
        id: 'UserCard:admin',
        title: 'User Card',
        page: 'UserCard',
        pageType: 'card',
        type: 'page',
        params: { recordId: 'admin' },
      });
    });
    await page.waitForLoadState('networkidle');
    await page.waitForTimeout(1200);
    const unlockVisibleForActive = await page.getByRole('button', { name: 'Unlock Account' }).first().isVisible().catch(() => false);
    check('Unlock Account action hidden for Active admin user (F-06)', !unlockVisibleForActive);

    // Open UserProfilePage via shell helper and complete real server-backed TOTP enrollment
    await page.evaluate(() => {
      window.__bos_shell?.openUserProfile?.();
    });
    await page.waitForTimeout(800);

    const configTotpBtn = page.getByRole('button', { name: /Configure App|Enabled \(TOTP\)/i }).first();
    if (await configTotpBtn.isVisible().catch(() => false)) {
      await configTotpBtn.click();
      await page.waitForTimeout(800);
      const secretLocator = page.getByRole('dialog').locator('.font-mono.select-all').first();
      const serverSecret = (await secretLocator.innerText().catch(() => '')).trim();
      const totpCode = computeTotp(serverSecret);
      await page.locator('#enroll-code').fill(totpCode);
      await page.getByRole('dialog').getByRole('button', { name: /Confirm & Activate/i }).click();
      await page.waitForTimeout(900);

      const mfaDbEnabled = sqlValue("SELECT COALESCE(mfa_enabled, false) FROM public.user_security_setting WHERE username = 'admin'");
      check(
        'UserProfilePage TOTP enrollment verifies & persists mfa_enabled=true in PostgreSQL (F-13)',
        serverSecret.length >= 16 && mfaDbEnabled === 'True',
        `secretLen=${serverSecret.length} mfa_enabled=${mfaDbEnabled}`
      );
      snapshots.push(await takeSnapshot(page, 'totp_mfa_enrolled'));
      // Clean up test MFA flag on admin so subsequent test runs sign in without TOTP step-up
      sqlValue("UPDATE public.user_security_setting SET mfa_enabled = false, mfa_method = 'None', mfa_secret = NULL WHERE username = 'admin'");
    } else {
      check('UserProfilePage TOTP enrollment opens from user menu (F-13)', false, 'Configure App button not found');
    }
  } catch (err) {
    failed.push(`Suite 8 crashed: ${err.message}`);
  } finally {
    // Cleanup temporary procurement & deep lifecycle objects
    try {
      await api(page, '/api/meta/objects/QaTicketFlow', { method: 'DELETE' }).catch(() => {});
      for (const objName of createdDeepObjects) {
        await api(page, `/api/meta/objects/${encodeURIComponent(objName)}?allow_destructive=true&package=${encodeURIComponent(DEEP_PKG)}`, {
          method: 'DELETE',
        }).catch(() => {});
      }
      sqlValue("DELETE FROM _bos_event_subscribers WHERE publisher = 'QaTicketEvents'");
      sqlValue(`DELETE FROM _bos_meta_objects WHERE package_name = '${DEEP_PKG}'`);
      sqlValue("DROP TABLE IF EXISTS public.qa_ticket CASCADE");
      sqlValue("DROP TABLE IF EXISTS public.qa_ticket_state_history CASCADE");
    } catch {
      // ignore cleanup failures
    }
    await browser.close();
  }

  return { passed, failed, snapshots };
}

if (process.argv[1] && process.argv[1].endsWith('suite_studio_and_triggers_deep.mjs')) {
  runStudioAndTriggersDeepSuite().then((res) => {
    console.log(JSON.stringify({ passed: res.passed.length, failed: res.failed }, null, 2));
    if (res.failed.length > 0) process.exit(1);
  });
}
