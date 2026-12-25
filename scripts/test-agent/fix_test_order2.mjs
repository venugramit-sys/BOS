import fs from 'fs';

let s = fs.readFileSync('ui/src/lib/bos-ui/page-kit/page-kit.test.js', 'utf8');
s = s.replace(
  /assert\.deepEqual\(fields\.sort\(\), \["_id", "_system_version", "balance", "name", "no"\]\);\r?\n\s*assert\.ok\(derivedFields\.includes\("_system_version"\)\);\r?\n\s*const derivedFields = extractPageLoadFields\(\{\}, C\);/,
  'assert.deepEqual(fields.sort(), ["_id", "_system_version", "balance", "name", "no"]);\n\n  const derivedFields = extractPageLoadFields({}, C);\n  assert.ok(derivedFields.includes("_system_version"));'
);
fs.writeFileSync('ui/src/lib/bos-ui/page-kit/page-kit.test.js', s, 'utf8');
console.log('Fixed regex');
