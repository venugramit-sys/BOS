# packages/ - Agent Notes & BOS-Script Cheatsheet

**Scope**: Modular business packages (`.bospkg`), manifests (`bos.json`), and the 12 BOS meta-objects (`.bos`, `*.bl.bos`).
**Owners**: `package-developer` / `bos-developer`.
**Specs**: `crate ARCHITECTURE.md `crate ARCHITECTURE.md `scripts/cloud/DAY0_SETUP.md and crate ARCHITECTURE.md

### Golden path (one screen)
```powershell
npm run bos:check -- packages/<id>
npm run bos:pkg -- build packages/<id> -o packages/<id>/<id>.bospkg
npm run bos:pkg -- install packages/<id>/<id>.bospkg --db postgres://postgres:postgres@127.0.0.1:5432/bos_dev
```
HelloWorld sample: `packages/hello/`. Scaffold with `bosc package new` when available. Full CLI: `scripts/cloud/DAY0_SETUP.md and crate ARCHITECTURE.md

---

## 1. Package Structure
```
packages/<pkg_id>/
├── bos.json                # Manifest: id, name, version, dependencies, objects
├── *.bos                   # meta-objects (table, codeunit, page, statemachine, enum, view, menu...)
└── *.bl.bos                # tablelogic companion files (validations, triggers, methods)
```
- Core base package: `packages/bos.core` (`bos.auth`, `User`, `Role`, `Session`, `NumberSeries`, `Dimension`).

---

## 2. Invariants & Rules (Zero Exceptions)

1. **Naming & Boundaries**:
   - Tables: Singular PascalCase (`OrderHeader`, `Customer`, `Item`). Maps to singular snake_case in PostgreSQL (`order_header`).
   - `table`: Schema, keys, FlowFields only. No procedural logic.
   - `tablelogic` (`*.bl.bos`): Field validations (`validate field(val, oldVal)`), lifecycle triggers (`onInsert`, `onModify`, `onDelete`), and record methods.
   - `codeunit`: Cross-record orchestrations, batch transactions, domain events (`@businessEvent`).
2. **Mandatory Module Setup Singleton**:
   - Every module MUST define `<ModuleName>Setup` (`tableType = Setup; primaryKey: String(10)`) and `<ModuleName>SetupCard` (FastTabs: General, Policies, Defaults, Numbering). Setup tables auto-seed a 'PRIMARY' record with schema defaults on installation.
   - Zero magic numbers: read all thresholds, policies, and defaults from `<ModuleName>Setup.get("PRIMARY")`.
3. **Execution Scope & Traps**:
   - `this` is `undefined` in QuickJS codeunit execution: **NEVER** use `this.Method()`. Use `ctx.call("Codeunit", "Method", params)` or `Table.get(...)`.
   - Triggers: Extract variables via `const vars = (ctx.page && ctx.page.variables) || {};` (never assume `vars` is a positional arg).
   - Action triggers MUST explicitly `return res;` so clients receive `res.return_value`.
   - Dialog footer actions: In `StandardDialog`, `ConfirmationDialog`, `NavigatePage`, declare footer actions directly in `actions { ... }` with `inFooterBar = true;` (do **NOT** wrap in `area(...)`). `inFooterBar = false` keeps the action off the footer so a layout `action(SameName)` can draw it. `showFooter = false` skips the default Cancel/OK pair.
   - Primary action: Mark the default action `primary = true;` for Enter-key QuickEntry.
   - Page types: Multi-record pages MUST use `pageType = Worksheet;` (never `pageType = List;`), with `cardPage = <CardPage>;` (auto-resolved when a `Card` or `Document` shares the same `sourceTable`). Embedded subforms continue using `pageType = ListPart;`.
4. **Exact Decimal Math**:
   - **NEVER** use IEEE-754 floats (`number`, `0.1 + 0.2`) for money or quantities. Always use `ctx.decimal(...)`:
     ```typescript
     const total = ctx.decimal(rec.quantity).mul(rec.unitPrice);
     rec.amount = total.sub(total.mul(rec.discountPct).div(100));
     ```
5. **Zero N+1 Queries**:
   - Use declarative FlowFields: `computed = sum(SalesLine.amount where (orderNo = orderNo));`
   - Or batch lookups: `findMany({ where: { id: { in: ids } } })`.
6. **Deterministic Lock Ordering (Zero Deadlocks / DBI-06)**:
   - When posting or updating documents comprising a parent header and child lines (e.g. `SalesHeader` and `SalesLine`, `PurchHeader` and `PurchLine`), **ALWAYS** lock the header record first (`Header.get(no)` / `FOR UPDATE`) before locking or inserting child lines.
   - Process line rows in deterministic primary key order (`line_no ASC`). Never lock lines before their parent header.
7. **Number Series Architecture & Throughput Knob (SCL-06)**:
   - **Legal / Statutory Series (`gapAllowed = false`, default)**:
     - Mandatory for tax invoices (GST, VAT, Excise) where unassigned numbers violate statutory audit standards.
     - Enforces strict chronological date order and row-level pessimistic lock (`SELECT ... FOR UPDATE` via `NoSeriesLine.lock`).
   - **High-Throughput Operational Series (`gapAllowed = true`)**:
     - Ideal for Sales Quotes, Orders, Warehouse Activities, Draft Documents, and Telemetry.
     - Uses PostgreSQL atomic sequences (`CREATE SEQUENCE IF NOT EXISTS`, `SELECT nextval(...)`), eliminating row-lock convoys and supporting 200+ concurrent posters without blocking.
8. **Layer 3 Summary Balance Tables (I12 Opt-In Rule)**:
   - **Default (Layers 1 & 2)**:
     - Live `SUM` over open ledger entries using a covering index:
       `computed = sum(VendorLedgerEntry.amount where (vendorNo = vendorNo, isOpen = true));`
     - Do NOT display live aggregate totals on `List` pages by default (`H05`). FactBoxes and Cards compute single-parent totals on demand.
   - **Opt-In Summary Tables (`I12`)**:
     - Allowed ONLY when `EXPLAIN (ANALYZE, BUFFERS)` on millions of rows proves a sequential scan bottleneck AND the product owner explicitly mandates a live total column on the list screen.
     - Implement **one** dedicated balance table per parent (e.g. `VendorLedgerBalance` or `ItemLedgerBalance`).
     - Maintained strictly in the **same posting transaction** using exact `ctx.decimal` math and atomic `get` / `update` / `insert`.
     - Zero Redis, zero separate background eventual-consistency daemons, zero multi-SIFT index tax.

---

## 3. Quick Reference: Runtime APIs (`ctx`)

- **Table Proxies**: `Table.get(pk)`, `Table.insert(data)`, `Table.insertMany(records)` (L1-10 batch insert for ledger/posting lines), `Table.update(pk, data)`, `Table.delete(pk)`, `Table.findMany({ where: ... })`.
- **Cross-Codeunit Calls**: `ctx.call("CodeunitName", "ProcedureName", params)`.
- **Crypto & Security**: `ctx.crypto.bcryptHash(pwd)`, `ctx.crypto.bcryptVerify(pwd, hash)`, `ctx.crypto.randomUUID()`.
- **UI Notifications**: `ctx.ui.notify("success" | "error" | "warning", "Message")`.
- **Tenancy & Auth**: `ctx.tenantId`, `ctx.companyId`, `ctx.user.id`, `ctx.user.roles`. `ctx.user.id` is the user UUID. Resolve the signed-in username with `User.get(ctx.user.id).username` when a person-facing audit field must show a name. `UserRole.assignedBy` and `UserGroupMember.assignedBy` store that username.
- **Assertions**:
  - `rec.testField("status", "Open", "Cannot edit locked record")`
  - `rec.testPositive("unitPrice")`
  - `rec.testEmail("contactEmail")`
  - `rec.testRange("discountPct", 0, 100)`
  - `rec.testNotEmpty("name")`
  - `require(condition, "Error message")`

---

## 4. Build & Verify Commands
```bash
# 1. Build package bundle (.bospkg)
cargo run -p bosc-cli -q -- package build packages/<id> -o packages/<id>.bospkg

# 2. Install into local dev database
cargo run -p bosc-cli -q -- package install -i packages/<id>.bospkg -d postgres://postgres:postgres@localhost:5432/bos_dev

# 3. Fast static check (zero mocks / fakes)
node scripts/test-agent/detector_scan.mjs packages/<id>
```
