import fs from 'fs';
import path from 'path';

const dirs = ['crates', 'packages', 'ui/src'];
const issues = [];

function checkFile(f) {
  let content;
  try {
    content = fs.readFileSync(f, 'utf-8');
  } catch {
    return;
  }
  const lines = content.split('\n');
  let inTest = false;

  for (let i = 0; i < lines.length; i++) {
    const l = lines[i];
    if (f.endsWith('.rs')) {
      if (l.includes('#[cfg(test)]') || l.includes('mod test {') || l.includes('mod tests {')) {
        inTest = true;
      }
    }
    if (l.trim().startsWith('//') || l.trim().startsWith('/*') || l.trim().startsWith('*')) continue;

    // Check for stubs
    if (/\b(todo!|unimplemented!)\b/.test(l)) {
      issues.push({ file: f, line: i + 1, type: 'HALF_BAKED', text: l.trim() });
    }

    // Check for legacy Svelte 4 $:
    if (f.endsWith('.svelte') && /^\s*\$:\s+/.test(l)) {
      issues.push({ file: f, line: i + 1, type: 'LEGACY_SVELTE_REACTIVE', text: l.trim() });
    }

    // Check for bare .unwrap() in non-test Rust production code
    if (f.endsWith('.rs') && !inTest && !f.includes('tests') && !f.includes('test_') && !f.includes('golden.rs')) {
      if (/\.unwrap\(\)/.test(l)) {
        issues.push({ file: f, line: i + 1, type: 'UNSAFE_UNWRAP', text: l.trim() });
      }
    }
  }
}

function walk(dir) {
  for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
    if (['node_modules', 'target', 'dist', '.git', 'stale-docs', 'stale-docs-2', 'scratch', '.svelte-kit'].includes(entry.name)) continue;
    const full = path.join(dir, entry.name);
    if (entry.isDirectory()) {
      walk(full);
    } else if (['.rs', '.svelte', '.bos', '.bl.bos'].some(ext => entry.name.endsWith(ext))) {
      checkFile(full);
    }
  }
}

dirs.forEach(walk);

console.log('=== CODE AUDIT SUMMARY ===');
console.log('Total flagged issues:', issues.length);

const grouped = {};
for (const iss of issues) {
  grouped[iss.type] = grouped[iss.type] || [];
  grouped[iss.type].push(iss);
}

for (const [k, v] of Object.entries(grouped)) {
  console.log(`\nCategory: ${k} (${v.length} instances)`);
  v.slice(0, 10).forEach(x => console.log(`  ${x.file}:${x.line} -> ${x.text.slice(0, 80)}`));
  if (v.length > 10) console.log(`  ... and ${v.length - 10} more`);
}
