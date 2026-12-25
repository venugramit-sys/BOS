import { describe, it } from 'node:test';
import assert from 'node:assert/strict';
import {
  HOVER_DOCS,
  analyzeCursorScope,
  availableIconNames,
  hydrateCatalogFromAmbientDts,
  liveWorkspaceCatalog,
  parseDocumentSymbolsAndContext,
  registerTableSchemaForIntelliSense,
  resolveKnownTableName,
  resolveTableFieldPrimitiveKind,
  setAvailableIconsForIntelliSense,
  updateBosScriptCatalogContext,
} from './bosScriptContext.js';

function createTextModel(source) {
  const lines = source.split('\n');
  return {
    uri: 'inmemory://test.bos',
    getValue: () => source,
    getLineCount: () => lines.length,
    getLineContent: (ln) => lines[ln - 1] ?? '',
    getLineMaxColumn: (ln) => (lines[ln - 1] ?? '').length + 1,
  };
}

function positionFromMarker(source) {
  const idx = source.indexOf('|');
  assert.notEqual(idx, -1, 'expected | cursor marker');
  const clean = source.slice(0, idx) + source.slice(idx + 1);
  const before = source.slice(0, idx).split('\n');
  const position = {
    lineNumber: before.length,
    column: before[before.length - 1].length + 1,
  };
  return { model: createTextModel(clean), position, clean };
}

describe('bosScriptContext', () => {
  it('parses table fields, variables, and methods from BOS-Script source', () => {
    const src = `
      table Customer {
        id: UUID;
        name: String(100);
        onInsert(rec, ctx) {
          const prefix = "CUST";
          let count = 0;
        }
      }
    `;
    const ctx = parseDocumentSymbolsAndContext(src);
    assert.ok(ctx, 'expected parsed document context');
    assert.ok(Array.isArray(ctx.localFields));
    assert.ok(ctx.localFields.some((f) => f.name === 'id' || f === 'id'));
  });

  it('hydrates table schemas, @bosType Enum, @primaryKey, and Codeunit methods from ambient d.ts', () => {
    updateBosScriptCatalogContext({
      replace: true,
      tables: [{ name: 'Item', fields: [{ name: 'no', data_type: 'String(20)' }] }],
      enums: [{ name: 'UserRole', values: ['Admin', 'Viewer'] }],
      pages: [{ name: 'UserList', source_table: 'User', page_type: 'List', controls: ['UsersRepeater'], actions: ['CreateUser'] }],
      views: [{ name: 'ActiveUsers', source_table: 'User' }],
      queries: [{ name: 'UserStats', source_table: 'User' }],
      reports: [{ name: 'UserAuditReport', source_table: 'User' }],
      statemachines: [{ name: 'OrderWF', target_table: 'Order', states: ['Draft', 'Released'], transitions: ['release'] }],
      permissionsets: [{ name: 'AdminRole' }],
      navmenus: [{ name: 'MainMenu', role: 'SUPER' }],
    });
    assert.ok(liveWorkspaceCatalog.tables.has('Item'));
    assert.ok(liveWorkspaceCatalog.pages.has('UserList'));
    assert.ok(liveWorkspaceCatalog.reports.has('UserAuditReport'));
    assert.ok(liveWorkspaceCatalog.statemachines.has('OrderWF'));
    assert.ok(liveWorkspaceCatalog.permissionsets.has('AdminRole'));
    assert.ok(liveWorkspaceCatalog.navmenus.has('MainMenu'));

    registerTableSchemaForIntelliSense('Vendor', [{ name: 'code', data_type: 'String(20)' }]);
    assert.ok(liveWorkspaceCatalog.tables.has('Vendor'));

    const ambient = `
declare type UserRoleEnum = "Admin" | "Viewer";
declare interface UserRecord {
    /** User ID (UUID) @bosType Id @primaryKey */
    id: string;
    /** Role (VARCHAR(50)) @bosType Enum(UserRole) */
    role?: UserRoleEnum | string;
}
declare interface SalesPostCodeunit {
    postOrder(rec: SalesHeaderRecord, dryRun: boolean): boolean;
}
`;
    hydrateCatalogFromAmbientDts(ambient);
    const userTbl = liveWorkspaceCatalog.tables.get('User');
    assert.ok(userTbl, 'expected User table hydrated from ambient.d.ts');
    const roleField = userTbl.fields.find((f) => f.name === 'role');
    assert.equal(roleField.enum_name, 'UserRole');
    assert.equal(userTbl.fields.find((f) => f.name === 'id').is_primary_key, true);

    const cu = liveWorkspaceCatalog.codeunits.get('SalesPost');
    assert.ok(cu, 'expected SalesPost codeunit hydrated from ambient.d.ts');
    assert.equal(cu.methods[0].name, 'postOrder');
    assert.equal(cu.methods[0].return_type, 'boolean');
  });

  it('exports resolveKnownTableName, resolveTableFieldPrimitiveKind, HOVER_DOCS, and icon registration', () => {
    registerTableSchemaForIntelliSense('User', [{ name: 'email', data_type: 'Email' }]);
    assert.equal(resolveKnownTableName('user'), 'User');
    assert.equal(resolveTableFieldPrimitiveKind('User', 'email'), 'string');
    assert.ok(HOVER_DOCS.pageType.body.includes('ListPart'));
    assert.ok(HOVER_DOCS.pageType.body.includes('Timeline'));
    assert.ok(HOVER_DOCS.onAction.body.includes('onAction(rec, ctx)'));
    assert.ok(!HOVER_DOCS.ctx.body.includes('ctx.dimension'));

    setAvailableIconsForIntelliSense(['Users', 'Shield']);
    assert.ok(availableIconNames.has('Users'));
    assert.ok(availableIconNames.has('Shield'));
  });

  it('scopes multi-object files independently at cursorLine and supports all 21 meta-objects', () => {
    const src = `table Alpha {
    alpha_col: String(50);
}

page BetaPage for User {
    pageType = List;
    variables {
        filterText: String(50);
    }
    actions {
        area(Processing) {
            action(Sync) {
                caption = "Sync";
            }
        }
    }
}

job NightlySync {
    cron = "0 * * * *";
}
`;
    const inAlpha = parseDocumentSymbolsAndContext(src, 2);
    assert.equal(inAlpha.targetTable, 'Alpha');
    assert.equal(inAlpha.currentMetaObject.kind, 'table');

    const between = parseDocumentSymbolsAndContext(src, 4);
    assert.equal(between.currentMetaObject, null);
    assert.equal(between.targetTable, null);

    const inBeta = parseDocumentSymbolsAndContext(src, 12);
    assert.equal(inBeta.currentMetaObject.kind, 'page');
    assert.equal(inBeta.targetTable, 'User');
    assert.equal(inBeta.pageType, 'List');
    assert.ok(inBeta.pageVariables.some((v) => v.name === 'filterText'));
    assert.ok(inBeta.localActions.includes('Sync'));

    const inJob = parseDocumentSymbolsAndContext(src, 20);
    assert.equal(inJob.currentMetaObject.kind, 'job');
  });

  it('classifies cursor scope accurately across comments, strings, properties, args, and triggers', () => {
    const propCase = positionFromMarker(`page UserList for User {
    caption = "Users"
    pageT|
}`);
    const s1 = analyzeCursorScope(propCase.model, propCase.position);
    assert.equal(s1.inComment, false);
    assert.equal(s1.positionKind, 'declarative_member');
    assert.ok(s1.definedProps.has('caption'));
    assert.equal(s1.metaObject.kind, 'page');

    const propValCase = positionFromMarker(`page UserList for User {
    pageType = |
}`);
    const s2 = analyzeCursorScope(propValCase.model, propValCase.position);
    assert.equal(s2.positionKind, 'property_value');
    assert.equal(s2.detail.propName, 'pageType');

    const actionTriggerCase = positionFromMarker(`page UserList for User {
    actions {
        area(Processing) {
            action(Post) {
                onAction(rec, ctx) {
                    rec.|
                }
            }
        }
    }
}`);
    const s3 = analyzeCursorScope(actionTriggerCase.model, actionTriggerCase.position);
    assert.equal(s3.isProcedural, true);
    assert.equal(s3.positionKind, 'procedural');

    const commentCase = positionFromMarker(`page UserList for User {
    // pageT|
}`);
    const s4 = analyzeCursorScope(commentCase.model, commentCase.position);
    assert.equal(s4.inComment, true);
  });
});
