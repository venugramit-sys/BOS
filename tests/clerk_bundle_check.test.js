import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';

test('F04: Clerk entry index.html contains zero monaco references', () => {
  const indexPath = path.resolve('ui/dist/index.html');
  assert.ok(fs.existsSync(indexPath), 'ui/dist/index.html must exist (run npm run build --prefix ui first)');
  const html = fs.readFileSync(indexPath, 'utf8');
  assert.ok(!html.includes('monaco'), 'ui/dist/index.html must not contain monaco');
});

test('F04: ui package.json has test script running all unit tests', () => {
  const pkgPath = path.resolve('ui/package.json');
  const pkg = JSON.parse(fs.readFileSync(pkgPath, 'utf8'));
  assert.ok(pkg.scripts?.test, 'ui/package.json must have scripts.test');
  assert.ok(pkg.scripts.test.includes('src/**/*.test.js'), 'scripts.test must run src/**/*.test.js');
});
