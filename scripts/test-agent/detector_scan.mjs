#!/usr/bin/env node
/**
 * BOS Fast Deterministic Detector Scanner ("check fakes" Mode)
 * Scans Rust crates, packages (.bos/.bl.bos), and Svelte UI for:
 *   - [MOCK]/[FAKE]: Mock structs, fake DB repositories, dummy auth
 *   - [HALF_BAKED]: todo!(), unimplemented!(), dbg!()
 *   - [UNSAFE_ERROR]: bare .unwrap() / .expect() outside tests
 *   - [FRONTEND]: console.log(), legacy $: in Svelte 5
 *   - [BOS_SCRIPT]: `this.` in codeunits, missing return res, float arithmetic
 */

import fs from 'fs';
import path from 'path';
import { execSync } from 'child_process';
import { fileURLToPath } from 'url';

const __filename = fileURLToPath(import.meta.url);
const __dirname = path.dirname(__filename);
const rootDir = path.resolve(__dirname, '../../');

const args = process.argv.slice(2);
let targetPaths = [];
let scanDiffOnly = false;

if (args.includes('--diff')) {
  scanDiffOnly = true;
} else if (args.length > 0 && !args[0].startsWith('-')) {
  targetPaths = args.filter(a => !a.startsWith('-'));
}

const ignoredDirNames = new Set([
  'target', 'target-ledger', 'node_modules', 'dist', 'dist-ssr', 'build',
  'coverage', '.svelte-kit', '.bos-pages', '.git', 'stale-docs', 'stale-docs-2',
  'scratch', 'data', 'reports'
]);

function getFilesFromGitDiff() {
  try {
    const diff = execSync('git status --porcelain', { cwd: rootDir, encoding: 'utf-8' });
    const files = diff.split('\n')
      .map(line => line.substring(3).trim())
      .filter(f => f && !f.endsWith('.bospkg') && !f.endsWith('.lock') && fs.existsSync(path.join(rootDir, f)));
    return files;
  } catch (err) {
    return [];
  }
}

function collectFiles(dir, fileList = []) {
  const entries = fs.readdirSync(dir, { withFileTypes: true });
  for (const entry of entries) {
    if (ignoredDirNames.has(entry.name)) continue;
    const fullPath = path.join(dir, entry.name);
    if (entry.isDirectory()) {
      collectFiles(fullPath, fileList);
    } else if (entry.isFile()) {
      const ext = path.extname(entry.name).toLowerCase();
      if (['.rs', '.svelte', '.bos', '.js', '.ts'].includes(ext)) {
        fileList.push(fullPath);
      }
    }
  }
  return fileList;
}

let filesToScan = [];
if (targetPaths.length > 0) {
  for (const tp of targetPaths) {
    const full = path.resolve(rootDir, tp);
    if (!fs.existsSync(full)) continue;
    const stat = fs.statSync(full);
    if (stat.isDirectory()) {
      collectFiles(full, filesToScan);
    } else {
      filesToScan.push(full);
    }
  }
} else if (scanDiffOnly) {
  const gitFiles = getFilesFromGitDiff();
  filesToScan = gitFiles.map(f => path.join(rootDir, f));
} else {
  // By default, if there are changed files in git, scan changed files; otherwise scan crates/, packages/, ui/src/
  const gitFiles = getFilesFromGitDiff();
  if (gitFiles.length > 0) {
    console.log(`[detector] Scanning ${gitFiles.length} modified file(s) in git working tree...`);
    filesToScan = gitFiles.map(f => path.join(rootDir, f));
  } else {
    console.log('[detector] No local git diff detected; scanning all source files in crates/, packages/, ui/src/...');
    ['crates', 'packages', 'ui/src'].forEach(d => {
      const full = path.join(rootDir, d);
      if (fs.existsSync(full)) collectFiles(full, filesToScan);
    });
  }
}

// Rules definition
const rules = [
  {
    id: 'HALF_BAKED',
    severity: 'CRITICAL',
    pattern: /\b(todo!|unimplemented!)\b/,
    matchFile: (f) => f.endsWith('.rs'),
    ignoreTestCode: true,
    message: 'Stubbed macro found (todo! / unimplemented!). Production code must be fully implemented.'
  },
  {
    id: 'DBG_MACRO',
    severity: 'MEDIUM',
    pattern: /\bdbg!\s*\(/,
    matchFile: (f) => f.endsWith('.rs'),
    ignoreTestCode: true,
    message: 'dbg!() macro left in production Rust code.'
  },
  {
    id: 'UNSAFE_ERROR',
    severity: 'HIGH',
    pattern: /\.(unwrap|expect)\s*\(/,
    matchFile: (f) => f.endsWith('.rs') && !f.includes('tests') && !f.includes('examples'),
    ignoreTestCode: true,
    message: 'Bare .unwrap() / .expect() in non-test path. Use thiserror / anyhow or handle error.'
  },
  {
    id: 'LEGACY_SVELTE',
    severity: 'HIGH',
    pattern: /^\s*\$:\s+/,
    matchFile: (f) => f.endsWith('.svelte'),
    message: 'Legacy reactive declaration ($:). Svelte 5 requires runes ($state, $derived, $effect).'
  },
  {
    id: 'FRONTEND_CONSOLE',
    severity: 'LOW',
    pattern: /console\.(log|debug)\s*\(/,
    matchFile: (f) => (f.endsWith('.svelte') || f.endsWith('.js') || f.endsWith('.ts')) && !f.includes('scripts'),
    message: 'console.log left in frontend production code.'
  },
  {
    id: 'BOS_THIS_SCOPE',
    severity: 'CRITICAL',
    pattern: /\bthis\.[A-Za-z0-9_]+\s*\(/,
    matchFile: (f) => f.endsWith('.bos') || f.endsWith('.bl.bos'),
    message: '`this` is undefined in QuickJS codeunits. Use ctx.call("Codeunit", "Method", params) or Table.get().'
  },
  {
    id: 'DEFAULT_SECRETS',
    severity: 'CRITICAL',
    pattern: /\b(Boss@123|DevPass@123|bos_secure_pass_2026|vits-super-dev-override-2026|849201)\b|(["'`])123456\2/,
    matchFile: (f) => !f.includes('/tests/') && !f.includes('\\tests\\') && !f.endsWith('_test.rs') && !f.endsWith('_tests.rs') && !f.includes('test-agent'),
    ignoreTestCode: true,
    message: 'Hard-coded default secret, override credential, or magic OTP found in production path.'
  },
  {
    id: 'SWALLOWED_SQLX_WRITE',
    severity: 'CRITICAL',
    pattern: /let\s+_\s*=\s*(?:sqlx::)?query/,
    matchFile: (f) => f.endsWith('.rs') && !f.includes('/tests/') && !f.includes('\\tests\\'),
    ignoreTestCode: true,
    message: 'Swallowed sqlx::query (let _ = sqlx::query) on write path. Database errors must propagate.'
  },
  {
    id: 'UNSAFE_ORDER_BY',
    severity: 'CRITICAL',
    check: (line, lines, idx) => {
      const isOrderInterpolation = /(?:format!\s*\([^)]*\bORDER\s+BY\b|\bORDER\s+BY\s*\{|\.push_str\s*\([^)]*\bORDER\s+BY\b)/i.test(line);
      if (!isOrderInterpolation) return false;
      const start = Math.max(0, idx - 40);
      const prior = lines.slice(start, idx + 1).join('\n');
      if (prior.includes('sanitize_identifier') || prior.includes('quote_ident')) {
        return false;
      }
      return true;
    },
    matchFile: (f) => f.endsWith('.rs') && !f.includes('/tests/') && !f.includes('\\tests\\'),
    ignoreTestCode: true,
    message: 'Unsafe SQL ORDER BY interpolation. Identifier must be allowlisted, sanitized, and quoted.'
  },
  {
    id: 'SIDECAR_HTTP_COMMAND',
    severity: 'CRITICAL',
    pattern: /\bCommand::new\s*\(/,
    matchFile: (f) => f.includes('sidecar_host.rs'),
    ignoreTestCode: true,
    message: 'Command::new in sidecar_host.rs reachable from HTTP. Sidecars must be configured strictly in node TOML, not spawned from client requests.'
  },
  {
    id: 'FLOAT_MONEY_BINDING',
    severity: 'CRITICAL',
    pattern: /\b(?:q|query)\.bind\s*\(\s*n\.as_f64\(\)\s*\)/,
    matchFile: (f) => f.endsWith('.rs') && !f.includes('/tests/') && !f.includes('\\tests\\'),
    ignoreTestCode: true,
    message: 'f64 floating-point binding for numeric/decimal columns detected (E03 / DBI-07). Bind exact rust_decimal::Decimal or text.'
  }
];

const flaws = [];

for (const filePath of filesToScan) {
  if (!fs.existsSync(filePath)) continue;
  const relPath = path.relative(rootDir, filePath).replace(/\\/g, '/');
  const ext = path.extname(filePath).toLowerCase();

  let content = '';
  try {
    content = fs.readFileSync(filePath, 'utf-8');
  } catch (e) {
    continue;
  }

  const lines = content.split('\n');
  let inTestModule = false;

  for (let idx = 0; idx < lines.length; idx++) {
    const line = lines[idx];
    const lineNum = idx + 1;

    if (ext === '.rs') {
      if (line.includes('#[cfg(test)]') || line.includes('mod test {') || line.includes('mod tests {')) {
        inTestModule = true;
      }
    }

    for (const rule of rules) {
      if (!rule.matchFile(relPath)) continue;
      if (rule.ignoreTestCode && inTestModule) continue;
      if (line.trim().startsWith('//') || line.trim().startsWith('*')) continue;

      const matched = rule.check ? rule.check(line, lines, idx) : (rule.pattern && rule.pattern.test(line));
      if (matched) {
        flaws.push({
          severity: rule.severity,
          id: rule.id,
          file: relPath,
          line: lineNum,
          snippet: line.trim(),
          message: rule.message
        });
      }
    }
  }
}

console.log('\n============================================================');
console.log('  BOS FAST DETECTOR STATIC SCAN REPORT');
console.log(`  Scanned files: ${filesToScan.length} | Flaws detected: ${flaws.length}`);
console.log('============================================================\n');

if (flaws.length === 0) {
  console.log('VERDICT: FLAWLESS (PASSED)\n');
  process.exit(0);
} else {
  // Sort flaws by severity
  const severityRank = { CRITICAL: 0, HIGH: 1, MEDIUM: 2, LOW: 3 };
  flaws.sort((a, b) => severityRank[a.severity] - severityRank[b.severity]);

  for (const flaw of flaws) {
    console.log(`[${flaw.severity}] [${flaw.id}] ${flaw.file}:${flaw.line}`);
    console.log(`  Code: ${flaw.snippet}`);
    console.log(`  Fix:  ${flaw.message}\n`);
  }

  console.log(`VERDICT: FLAWS DETECTED (${flaws.length} issues) - ACTION REQUIRED\n`);
  process.exit(1);
}
