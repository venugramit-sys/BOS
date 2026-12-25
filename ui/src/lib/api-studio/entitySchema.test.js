import { describe, it } from 'node:test';
import assert from 'node:assert/strict';
import { fillKindFor, isUuid, parseEntityRequest, sqlTableName } from './entitySchema.js';

describe('entitySchema', () => {
  it('converts object names to snake_case SQL table names', () => {
    assert.equal(sqlTableName('SalesHeader'), 'sales_header');
    assert.equal(sqlTableName('Customer'), 'customer');
    assert.equal(sqlTableName(''), '');
  });

  it('validates UUID v4/v7 format', () => {
    assert.equal(isUuid('01932e4a-7b2c-7000-8000-000000000001'), true);
    assert.equal(isUuid('not-a-uuid'), false);
    assert.equal(isUuid(''), false);
  });

  it('parses entity routes and determines sample fill kind', () => {
    const col = parseEntityRequest('/api/entities/Customer?limit=10');
    assert.deepEqual(col, { table: 'Customer', action: 'collection' });
    assert.equal(fillKindFor('POST', col), 'create');

    const batch = parseEntityRequest('/api/entities/Customer/batch');
    assert.deepEqual(batch, { table: 'Customer', action: 'batch' });
    assert.equal(fillKindFor('POST', batch), 'batch');

    const rec = parseEntityRequest('/api/entities/Customer/42');
    assert.deepEqual(rec, { table: 'Customer', action: 'record', id: '42' });
    assert.equal(fillKindFor('PATCH', rec), 'update');

    assert.equal(parseEntityRequest('/api/health'), null);
    assert.equal(fillKindFor('GET', col), null);
  });
});
