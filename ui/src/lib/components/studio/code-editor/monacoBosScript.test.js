import { beforeEach, describe, it } from 'node:test';
import assert from 'node:assert/strict';
import {
  registerBosScriptLanguage,
  setAvailableIconsForIntelliSense,
  setBosScriptOpenObjectHandler,
  updateBosScriptCatalogContext,
} from './monacoBosScript.js';

function createMockMonaco() {
  const providers = {
    completion: null,
    hover: null,
    definition: null,
  };
  const makeEnum = (keys) => Object.fromEntries(keys.map((k, idx) => [k, idx + 1]));

  const monaco = {
    languages: {
      CompletionItemKind: makeEnum([
        'Text', 'Method', 'Function', 'Constructor', 'Field', 'Variable',
        'Class', 'Interface', 'Module', 'Property', 'Unit', 'Value',
        'Enum', 'Keyword', 'Snippet', 'Color', 'File', 'Reference',
        'Folder', 'EnumMember', 'Constant', 'Struct', 'Event', 'Operator',
        'TypeParameter',
      ]),
      CompletionItemInsertTextRule: { InsertAsSnippet: 4 },
      SymbolKind: makeEnum([
        'Struct', 'Class', 'Interface', 'Enum', 'Namespace',
        'Field', 'Method', 'Event', 'Key', 'Module',
      ]),
      FoldingRangeKind: { Region: 3 },
      getLanguages: () => [],
      register: () => {},
      setMonarchTokensProvider: () => ({ dispose: () => {} }),
      setLanguageConfiguration: () => ({ dispose: () => {} }),
      registerCompletionItemProvider: (_lang, provider) => {
        providers.completion = provider;
        return { dispose: () => {} };
      },
      registerHoverProvider: (_lang, provider) => {
        providers.hover = provider;
        return { dispose: () => {} };
      },
      registerSignatureHelpProvider: () => ({ dispose: () => {} }),
      registerDocumentSymbolProvider: () => ({ dispose: () => {} }),
      registerCodeActionProvider: () => ({ dispose: () => {} }),
      registerDocumentFormattingEditProvider: () => ({ dispose: () => {} }),
      registerDocumentRangeFormattingEditProvider: () => ({ dispose: () => {} }),
      registerFoldingRangeProvider: () => ({ dispose: () => {} }),
      registerDefinitionProvider: (_lang, provider) => {
        providers.definition = provider;
        return { dispose: () => {} };
      },
    },
  };

  registerBosScriptLanguage(monaco);
  return { monaco, providers };
}

function createTextModelAndPos(sourceWithCursor) {
  const cursorIdx = sourceWithCursor.indexOf('|');
  assert.notEqual(cursorIdx, -1, 'source must include | marker');
  const source = sourceWithCursor.slice(0, cursorIdx) + sourceWithCursor.slice(cursorIdx + 1);
  const lines = source.split('\n');
  const before = sourceWithCursor.slice(0, cursorIdx).split('\n');
  const position = {
    lineNumber: before.length,
    column: before[before.length - 1].length + 1,
  };

  const wordAt = (pos, untilOnly) => {
    const line = lines[pos.lineNumber - 1] ?? '';
    const offset = Math.max(0, pos.column - 1);
    const left = line.slice(0, offset).match(/[A-Za-z0-9_]*$/)?.[0] ?? '';
    const right = untilOnly ? '' : (line.slice(offset).match(/^[A-Za-z0-9_]*/)?.[0] ?? '');
    const word = left + right;
    if (!word && !untilOnly) return null;
    return {
      word,
      startColumn: pos.column - left.length,
      endColumn: pos.column + right.length,
    };
  };

  const model = {
    uri: 'inmemory://editor.bos',
    getValue: () => source,
    getLineCount: () => lines.length,
    getLineContent: (ln) => lines[ln - 1] ?? '',
    getLineMaxColumn: (ln) => (lines[ln - 1] ?? '').length + 1,
    getWordUntilPosition: (pos) => wordAt(pos, true),
    getWordAtPosition: (pos) => wordAt(pos, false),
    getValueInRange: (r) => {
      const slice = [];
      for (let ln = r.startLineNumber; ln <= r.endLineNumber; ln++) {
        const line = lines[ln - 1] ?? '';
        const start = ln === r.startLineNumber ? r.startColumn - 1 : 0;
        const end = ln === r.endLineNumber ? r.endColumn - 1 : line.length;
        slice.push(line.slice(start, end));
      }
      return slice.join('\n');
    },
  };
  return { model, position };
}

function getCompletions(providers, sourceWithCursor) {
  const { model, position } = createTextModelAndPos(sourceWithCursor);
  const res = providers.completion.provideCompletionItems(model, position);
  return res?.suggestions ?? [];
}

function getHover(providers, sourceWithCursor) {
  const { model, position } = createTextModelAndPos(sourceWithCursor);
  return providers.hover.provideHover(model, position);
}

function getDef(providers, sourceWithCursor) {
  const { model, position } = createTextModelAndPos(sourceWithCursor);
  return providers.definition.provideDefinition(model, position);
}

function labelOf(item) {
  return typeof item.label === 'object' && item.label !== null ? item.label.label : String(item.label ?? '');
}

describe('monacoBosScript schema-driven IntelliSense', () => {
  let providers;

  beforeEach(() => {
    const setup = createMockMonaco();
    providers = setup.providers;
    setBosScriptOpenObjectHandler(null);
    setAvailableIconsForIntelliSense(['Users', 'UserCheck', 'Shield', 'Settings']);
    updateBosScriptCatalogContext({
      replace: true,
      tables: [
        {
          name: 'User',
          fields: [
            { name: 'id', data_type: 'Id', is_primary_key: true },
            { name: 'username', data_type: 'String(50)' },
            { name: 'fullName', data_type: 'String(100)' },
            { name: 'email', data_type: 'Email' },
            { name: 'userType', data_type: 'Enum(UserRole)' },
            { name: 'company_id', data_type: 'UUID' },
            { name: 'total_orders', data_type: 'Integer', is_flow_field: true },
          ],
        },
        {
          name: 'Company',
          fields: [
            { name: 'id', data_type: 'Id', is_primary_key: true },
            { name: 'name', data_type: 'String(100)' },
          ],
        },
      ],
      enums: [
        { name: 'UserRole', values: ['Admin', 'Manager', 'Viewer'] },
      ],
      codeunits: [
        {
          name: 'SalesPost',
          methods: [
            { name: 'postOrder', params: 'rec: SalesHeader', return_type: 'boolean' },
            { name: 'validateLines', params: 'headerId: UUID', return_type: 'void' },
          ],
        },
      ],
      interfaces: [
        { name: 'ITaxProvider', methods: ['calculateTax'] },
      ],
      pages: [
        { name: 'UserList', source_table: 'User', page_type: 'List', controls: ['UsersRepeater', 'username'], actions: ['CreateUser'] },
        { name: 'UserCard', source_table: 'User', page_type: 'Card', controls: ['General', 'username', 'email'], actions: ['SaveUser'] },
        { name: 'CompanyFactbox', source_table: 'Company', page_type: 'CardPart', controls: ['Summary'], actions: [] },
      ],
      statemachines: [
        { name: 'UserLifecycle', target_table: 'User', states: ['Pending', 'Active', 'Suspended'], transitions: ['activate', 'suspend'] },
      ],
      reports: [
        { name: 'UserActivityReport', source_table: 'User' },
      ],
      views: [{ name: 'ActiveUsersView', source_table: 'User' }],
      queries: [{ name: 'UserSummaryQuery', source_table: 'User' }],
      permissionsets: [{ name: 'SuperAdminSet' }],
      navmenus: [{ name: 'CoreNav' }],
    });
  });

  it('reproduces screenshot fix: page UserList for User { pageT| } completes pageType and excludes top-level snippets', () => {
    const suggestions = getCompletions(providers, `page UserList for User {
    pageT|
    caption = "Users";
}`);
    const labels = suggestions.map(labelOf);
    assert.ok(labels.includes('pageType'), 'expected pageType property suggestion');
    assert.ok(!labels.includes('page (Meta-Object Snippet)'), 'must never leak page snippet inside object body');
    assert.ok(!labels.includes('pageextension (Meta-Object Snippet)'), 'must never leak pageextension snippet inside object body');
    assert.ok(labels.includes('layout'), 'expected layout block suggestion');
    assert.ok(!labels.includes('caption'), 'already-defined caption property should be excluded');
  });

  it('suggests all 14 PageType options after pageType = |', () => {
    const suggestions = getCompletions(providers, `page UserList for User {
    pageType = |
}`);
    const insertTexts = suggestions.map((s) => s.insertText);
    for (const pt of [
      'Card', 'List', 'Document', 'ListPart', 'CardPart', 'Worksheet',
      'StandardDialog', 'ConfirmationDialog', 'NavigatePage', 'RoleCenter',
      'Api', 'Board', 'Timeline', 'Custom',
    ]) {
      assert.ok(insertTexts.includes(pt), `expected PageType option ${pt}`);
    }
  });

  it('enforces PageType::allows filtering for Card vs List layout containers', () => {
    const cardControls = getCompletions(providers, `page UserCard for User {
    pageType = Card;
    layout {
        area(Content) {
            |
        }
    }
}`).map(labelOf);
    assert.ok(cardControls.includes('group'));
    assert.ok(cardControls.includes('field'));
    assert.ok(!cardControls.includes('repeater'), 'Card pages must disallow repeater');

    const listControls = getCompletions(providers, `page UserList for User {
    pageType = List;
    layout {
        area(Content) {
            |
        }
    }
}`).map(labelOf);
    assert.ok(listControls.includes('repeater'), 'List pages must allow repeater');
    assert.ok(listControls.includes('group'));
  });

  it('completes page field(|) from sourceTable + variables without duplicating closing paren', () => {
    const insideEmpty = getCompletions(providers, `page UserList for User {
    pageType = List;
    variables {
        searchFilter: String(50);
    }
    layout {
        area(Content) {
            repeater(Users) {
                field(|)
            }
        }
    }
}`);
    const unameItem = insideEmpty.find((s) => labelOf(s) === 'username');
    assert.ok(unameItem, 'expected User.username inside field(|)');
    assert.equal(unameItem.insertText, 'username', 'must not insert duplicate closing paren');
    assert.ok(insideEmpty.some((s) => labelOf(s) === 'searchFilter'), 'expected page variable inside field(|)');

    const openCall = getCompletions(providers, `page UserList for User {
    layout {
        area(Content) {
            field(|
        }
    }
}`);
    const emailItem = openCall.find((s) => labelOf(s) === 'email');
    assert.ok(emailItem.insertText.includes('caption = "${1:Email}"'), 'open field( should expand block with canonical =');
  });

  it('completes control props, style tokens, responsive, action areas/triggers, view props, and Lucide icons', () => {
    const fieldProps = getCompletions(providers, `page UserCard for User {
    layout { area(Content) { field(email) { | } } }
}`).map(labelOf);
    assert.ok(fieldProps.includes('caption'));
    assert.ok(fieldProps.includes('style'));
    assert.ok(fieldProps.includes('responsive'));
    assert.ok(fieldProps.includes('onValidate (Trigger)'));

    const styleProps = getCompletions(providers, `page UserCard for User {
    layout { area(Content) { field(email) { style { | } } } }
}`).map(labelOf);
    assert.ok(styleProps.includes('textColor'));
    assert.ok(styleProps.includes('shadow'));

    const respProps = getCompletions(providers, `page UserCard for User {
    layout { area(Content) { field(email) { responsive { | } } } }
}`).map(labelOf);
    assert.ok(respProps.includes('colSpan'));
    assert.ok(respProps.includes('hideBelow'));

    const actionAreas = getCompletions(providers, `page UserCard for User {
    actions { area(|) }
}`).map(labelOf);
    assert.ok(actionAreas.includes('Processing'));
    assert.ok(!actionAreas.includes('FactBoxes'));

    const actionMembers = getCompletions(providers, `page UserCard for User {
    actions { area(Processing) { action(Save) { | } } }
}`);
    const onAct = actionMembers.find((s) => labelOf(s) === 'onAction (Trigger)');
    assert.ok(onAct);
    assert.ok(onAct.insertText.includes('onAction(rec, ctx)'));
    assert.ok(!onAct.insertText.includes('trigger onAction'));

    const viewProps = getCompletions(providers, `page UserList for User {
    views { view(Active) { | } }
}`).map(labelOf);
    assert.ok(viewProps.includes('where'));
    assert.ok(viewProps.includes('sort'));

    const iconVals = getCompletions(providers, `page UserList for User {
    icon = "|"
}`);
    const usersIcon = iconVals.find((s) => labelOf(s) === 'Users');
    assert.ok(usersIcon);
    assert.equal(usersIcon.insertText, 'Users', 'must not double-quote inside already opened quotes');
  });

  it('completes valid TableTypeIR, DataClassificationIR, 29+ field types, relations, and prevents SQL leak in pages', () => {
    const tblTypes = getCompletions(providers, `table Customer {
    tableType = |
}`).map(labelOf);
    for (const valid of ['Normal', 'Document', 'Ledger', 'Temporal', 'Temporary', 'Virtual', 'Setup']) {
      assert.ok(tblTypes.some((l) => l.startsWith(valid)), `expected TableTypeIR ${valid}`);
    }
    assert.ok(!tblTypes.some((l) => l.startsWith('Master')), 'Master is not a valid TableTypeIR variant');

    const dataClasses = getCompletions(providers, `table Customer {
    dataClassification = |
}`).map(labelOf);
    for (const dc of ['CustomerContent', 'EUII', 'EUPI', 'OII', 'AccountData', 'SystemMetadata', 'ToBeClassified']) {
      assert.ok(dataClasses.some((l) => l.startsWith(dc)), `expected DataClassification ${dc}`);
    }

    const colTypes = getCompletions(providers, `table Customer {
    email: |
}`).map(labelOf);
    for (const ft of ['Id', 'UUID', 'String', 'Decimal', 'Money', 'Email', 'PostingDate', 'FlowFilter', 'Enum(UserRole)']) {
      assert.ok(colTypes.includes(ft), `expected field type ${ft}`);
    }

    const relFields = getCompletions(providers, `table User {
    company_id: UUID relation(Company.|)
}`).map(labelOf);
    assert.ok(relFields.includes('name'));

    const onDel = getCompletions(providers, `table User {
    company_id: UUID onDelete(|)
}`).map(labelOf);
    assert.deepEqual(onDel.sort(), ['cascade', 'noAction', 'restrict', 'setNull']);

    const flowAggs = getCompletions(providers, `table User {
    total_orders: Integer flowField(|)
}`).map(labelOf);
    assert.ok(flowAggs.includes('sum(...)'));
    assert.ok(flowAggs.includes('lookup(...)'));

    const pageCaptionRhs = getCompletions(providers, `page UserCard for User {
    caption: |
}`).map(labelOf);
    assert.ok(!pageCaptionRhs.includes('UUID'), 'must never leak SQL column types into page caption:');
    assert.ok(!pageCaptionRhs.includes('Decimal'));
  });

  it('supports remaining meta-objects (pageextension, statemachine, report, query, view, permissionset, navmenu, enum, job, wasmplugin, custommetadata, interface)', () => {
    const extModify = getCompletions(providers, `pageextension UserListExt extends UserList {
    layout { modify(|) }
}`).map(labelOf);
    assert.ok(extModify.includes('UsersRepeater'));

    const smFrom = getCompletions(providers, `statemachine OrderWF for User.username {
    states = [Draft, Released, Closed];
    transition release from |
}`).map(labelOf);
    assert.deepEqual(smFrom, ['Draft', 'Released', 'Closed']);

    const rptBand = getCompletions(providers, `report UserRep for User {
    rendering { layout(Default) { bands { band(|) } } }
}`).map(labelOf);
    assert.ok(rptBand.includes('ReportHeader'));
    assert.ok(rptBand.includes('Detail'));

    const rptReqPage = getCompletions(providers, `report UserRep for User {
    requestpage { layout { area(Content) { | } } }
}`).map(labelOf);
    assert.ok(rptReqPage.includes('group'));

    const queryCol = getCompletions(providers, `query TopUsers {
    elements {
        dataitem(U; User) {
            column(u_email; |)
        }
    }
}`).map(labelOf);
    assert.ok(queryCol.includes('email'));

    const viewProps = getCompletions(providers, `view ActiveUsers {
    |
}`).map(labelOf);
    assert.ok(viewProps.includes('materialized'));
    assert.ok(viewProps.includes('leftJoin'));

    const permFlags = getCompletions(providers, `permissionset Admin {
    permissions = {
        User = |
    }
}`).map(labelOf);
    assert.ok(permFlags.includes('RIMD'));

    const navMethod = getCompletions(providers, `navmenu AppNav {
    group(Ops) {
        item(Run) {
            codeunit = SalesPost;
            method = |
        }
    }
}`).map(labelOf);
    assert.ok(navMethod.includes('postOrder'));

    const jobProc = getCompletions(providers, `job DailyRun {
    codeunit = SalesPost;
    procedure = |
}`).map(labelOf);
    assert.ok(jobProc.includes('validateLines'));

    const wasmProps = getCompletions(providers, `wasmplugin TaxKernel {
    |
}`).map(labelOf);
    assert.ok(wasmProps.includes('memoryLimitMb'));

    const ifaceMembers = getCompletions(providers, `interface IPricer {
    |
}`).map(labelOf);
    assert.ok(ifaceMembers.some((l) => l.startsWith('procedure')));

    const topLevelAll = getCompletions(providers, '|').map(labelOf);
    assert.ok(topLevelAll.includes('reportextension (Meta-Object Snippet)'));
    assert.ok(topLevelAll.includes('job (Meta-Object Snippet)'));
    assert.ok(topLevelAll.includes('wasmplugin (Meta-Object Snippet)'));
  });

  it('provides string-arg completions, Codeunit dot access, vm.rs-synced APIs (without postLedger/dimension), hover & definition', () => {
    const testFieldArgs = getCompletions(providers, `page UserCard for User {
    actions {
        area(Processing) {
            action(Check) {
                onAction(rec, ctx) {
                    rec.testField("|")
                }
            }
        }
    }
}`).map(labelOf);
    assert.ok(testFieldArgs.includes('username'));
    assert.ok(testFieldArgs.includes('email'));

    const ctxCallCu = getCompletions(providers, `codeunit Runner {
    procedure go() {
        ctx.call("SalesPost", "|")
    }
}`).map(labelOf);
    assert.ok(ctxCallCu.includes('postOrder'));

    const openModalPages = getCompletions(providers, `codeunit Runner {
    procedure go() {
        ctx.ui.openModal("|")
    }
}`).map(labelOf);
    assert.ok(openModalPages.includes('UserCard'));
    assert.ok(openModalPages.includes('UserList'));

    const cuDot = getCompletions(providers, `codeunit Runner {
    procedure go() {
        SalesPost.|
    }
}`).map(labelOf);
    assert.ok(cuDot.includes('postOrder'));
    assert.ok(!cuDot.includes('toLowerCase'), 'must resolve catalog Codeunit methods instead of String.prototype');

    const ctxRoot = getCompletions(providers, `codeunit Runner {
    procedure go() {
        ctx.|
    }
}`).map(labelOf);
    assert.ok(!ctxRoot.includes('postLedger'), 'postLedger was removed in vm.rs');
    assert.ok(!ctxRoot.includes('dimension'), 'dimension was removed in vm.rs');
    for (const ns of ['lock', 'noseries', 'sequence', 'str', 'date', 'tax', 'email', 'rules', 'user', 'isProduction', 'assert', 'ok', 'err']) {
      assert.ok(ctxRoot.includes(ns), `expected ctx.${ns} from vm.rs`);
    }

    const cryptoMembers = getCompletions(providers, `codeunit Runner {
    procedure go() {
        ctx.crypto.|
    }
}`).map(labelOf);
    assert.ok(cryptoMembers.includes('argon2Hash'));
    assert.ok(cryptoMembers.includes('passwordHash'));
    assert.ok(cryptoMembers.includes('passwordNeedsRehash'));
    assert.ok(cryptoMembers.includes('totpVerify'));
    assert.ok(cryptoMembers.includes('hmacSha256'));

    const eventMembers = getCompletions(providers, `codeunit Runner {
    procedure go() {
        ctx.events.|
    }
}`).map(labelOf);
    assert.ok(eventMembers.includes('enqueueOutbox'));

    const reqMembers = getCompletions(providers, `codeunit Runner {
    procedure go() {
        ctx.request.|
    }
}`).map(labelOf);
    assert.ok(reqMembers.includes('ipAddress'));
    assert.ok(reqMembers.includes('trustedDeviceToken'));

    const pageProps = getCompletions(providers, `page PortalLogin {
    pub|
}`).map(labelOf);
    assert.ok(pageProps.includes('publicAccess'));

    const recMembers = getCompletions(providers, `tablelogic UserLogic for User {
    onModify(rec, xRec, ctx) {
        rec.|
    }
}`).map(labelOf);
    assert.ok(recMembers.includes('transferFields'));
    assert.ok(recMembers.includes('testEmail'));
    assert.ok(recMembers.includes('orError'));

    const hoverPageType = getHover(providers, `page UserList for User {
    page|Type = List;
}`);
    assert.ok(hoverPageType && hoverPageType.contents.some((c) => c.value.includes('ListPart')));

    const hoverRepeater = getHover(providers, `page UserList for User {
    layout { area(Content) { rep|eater(Users) {} } }
}`);
    assert.ok(hoverRepeater && hoverRepeater.contents.some((c) => c.value.includes('repeater')));

    const opened = [];
    setBosScriptOpenObjectHandler((name, mode, type) => opened.push({ name, mode, type }));
    const defRes = getDef(providers, `codeunit Runner {
    procedure go() {
        ctx.ui.openModal("User|Card")
    }
}`);
    assert.ok(defRes);
    assert.deepEqual(opened[0], { name: 'UserCard', mode: 'code', type: 'page' });
  });
});
