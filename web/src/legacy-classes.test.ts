// Guard: @primer/css 22 removed the legacy global component classes (Box, Label, blankslate, ...).
// Markup must use Primer React components or CSS modules with @primer/primitives tokens instead;
// a removed class in `className` would silently render unstyled. Run: npm test
import { test } from 'vitest';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const REMOVED = [
  /^Box(-[a-z-]+|--[a-z-]+)?$/,
  /^avatar(-[a-z0-9-]+)?$/,
  /^Label(--[a-z-]+)?$/,
  /^blankslate(-[a-z-]+)?$/,
  /^UnderlineNav(-[a-z-]+)?$/,
  /^menu(-item|-heading)?$/,
  /^Link--[a-z]+$/,
  /^Truncate(-text)?(--[a-z-]+)?$/,
  /^TimelineItem(-[a-z-]+)?(--[a-z-]+)?$/,
  /^flash(-[a-z-]+)?$/,
  /^Layout(-[a-z-]+)?(--[a-z-]+)?$/,
  /^Counter(--[a-z-]+)?$/,
  /^State(--[a-z-]+)?$/,
  /^Subhead(-[a-z-]+)?$/,
];

const src = path.dirname(fileURLToPath(import.meta.url));

function files(dir: string): string[] {
  return fs.readdirSync(dir, { withFileTypes: true }).flatMap((e) => {
    const p = path.join(dir, e.name);
    if (e.isDirectory()) return files(p);
    return /\.(tsx|ts)$/.test(e.name) && !e.name.endsWith('.test.ts') ? [p] : [];
  });
}

/** Class names written as string literals inside `className={...}` / `className="..."` and `clsx(...)`. */
export function literalClasses(code: string): string[] {
  const out: string[] = [];
  const exprs: string[] = [];
  const attr = /className\s*=\s*("[^"]*"|'[^']*'|\{)/g;
  let m: RegExpExecArray | null;
  while ((m = attr.exec(code))) {
    const v = m[1] ?? '';
    if (v !== '{') {
      exprs.push(v);
      continue;
    }
    let depth = 1;
    let i = attr.lastIndex;
    while (i < code.length && depth > 0) {
      if (code[i] === '{') depth++;
      else if (code[i] === '}') depth--;
      i++;
    }
    exprs.push(code.slice(attr.lastIndex, i - 1));
  }
  for (const c of code.matchAll(/\bclsx\(([^)]*)\)/g)) exprs.push(c[1] ?? '');
  for (const e of exprs) {
    for (const s of e.matchAll(/"([^"]*)"|'([^']*)'|`([^`]*)`/g)) {
      const text = (s[1] ?? s[2] ?? s[3] ?? '').replace(/\$\{[^}]*\}/g, ' ');
      out.push(...text.split(/\s+/).filter(Boolean));
    }
  }
  return out;
}

test('no className uses a global class removed from @primer/css', () => {
  const hits: string[] = [];
  for (const f of files(src)) {
    for (const cls of literalClasses(fs.readFileSync(f, 'utf8'))) {
      if (REMOVED.some((r) => r.test(cls))) hits.push(`${path.relative(src, f)}: ${cls}`);
    }
  }
  assert.deepEqual(hits, [], 'Use Primer React components or a CSS module instead');
});

test('the scanner finds literal classes in the usual forms', () => {
  const code = 'a className="Box p-2" b className={`Link--muted ${x}`} c className={clsx("Label", y && \'f6\')} clsx(\'flash\') d({className = \'Box-row\'})';
  assert.deepEqual(literalClasses(code), ['Box', 'p-2', 'Link--muted', 'Label', 'f6', 'Box-row', 'Label', 'f6', 'flash']);
});
