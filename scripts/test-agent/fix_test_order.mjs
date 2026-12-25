import fs from 'fs';

let s = fs.readFileSync('ui/src/lib/bos-ui/page-kit/page-kit.test.js', 'utf8');
s = s.replace(
  '  assert.deepEqual(fields.sort(), ["_id", "_system_version", "balance", "name", "no"]);\r\n  assert.ok(derivedFields.includes("_system_version"));\r\n\r\n  const derivedFields = extractPageLoadFields({}, C);',
  '  assert.deepEqual(fields.sort(), ["_id", "_system_version", "balance", "name", "no"]);\r\n\r\n  const derivedFields = extractPageLoadFields({}, C);\r\n  assert.ok(derivedFields.includes("_system_version"));'
);
fs.writeFileSync('ui/src/lib/bos-ui/page-kit/page-kit.test.js', s, 'utf8');
console.log('Fixed test order');
