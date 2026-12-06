// Guard against Primer usage that throws at render time (a white page before the error boundary
// existed). `ActionList.GroupHeading` without `as` throws inside a plain list ("You are setting a
// heading for a list, that requires a heading level"); it is only allowed where the list is a
// menu or listbox (inside `ActionMenu.Overlay`, `SelectPanel`, or an explicit `role="menu"` /
// `role="listbox"`). Run: npm test
import { test } from 'vitest';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const src = path.dirname(fileURLToPath(import.meta.url));

/** Fragments rendered only inside a menu built elsewhere (checked by hand). */
const MENU_FRAGMENTS = new Set([
  'legacy/blackbird-search/components/SortMenu.tsx', // `onlyGroup` group: dropped into a mobile ActionMenu
  'legacy/list-view-items-issues-prs/sorting/SortingDropdown.tsx', // `primaryMenu`: ActionMenu overlay or the ActionBar overflow menu
]);

function files(dir: string): string[] {
  return fs.readdirSync(dir, { withFileTypes: true }).flatMap((e) => {
    const p = path.join(dir, e.name);
    if (e.isDirectory()) return files(p);
    return /\.tsx$/.test(e.name) ? [p] : [];
  });
}

/** Whether the heading at `index` sits in a menu-like list (open ActionMenu overlay or SelectPanel, or a menu/listbox role on the nearest ActionList). */
function inMenu(text: string, index: number): boolean {
  const before = text.slice(0, index);
  const count = (re: RegExp) => (before.match(re) ?? []).length;
  if (count(/<ActionMenu\.Overlay\b/g) > count(/<\/ActionMenu\.Overlay>/g)) return true;
  if (count(/<SelectPanel\b/g) > count(/<\/SelectPanel>|<SelectPanel\b[^>]*\/>/g)) return true;
  const tag = before.slice(before.lastIndexOf('<ActionList')).split('>')[0] ?? '';
  return /role="(menu|listbox)"/.test(tag);
}

test('ActionList.GroupHeading has a heading level outside menus', () => {
  const bad: string[] = [];
  for (const file of files(src)) {
    if (MENU_FRAGMENTS.has(path.relative(src, file).split(path.sep).join('/'))) continue;
    const text = fs.readFileSync(file, 'utf8');
    for (const m of text.matchAll(/<ActionList\.GroupHeading\b([^>]*)>/g)) {
      if (/\bas=/.test(m[1] ?? '')) continue;
      if (inMenu(text, m.index ?? 0)) continue;
      const line = text.slice(0, m.index).split('\n').length;
      bad.push(`${path.relative(src, file)}:${line}`);
    }
  }
  assert.deepEqual(bad, [], `GroupHeading without \`as\` in a plain list:\n${bad.join('\n')}`);
});

test('ActionList.Item never gets onClick next to onSelect (it replaces Primer\'s click handler)', () => {
  const bad: string[] = [];
  for (const file of files(src)) {
    const text = fs.readFileSync(file, 'utf8');
    for (const m of text.matchAll(/<ActionList\.Item\b/g)) {
      // The opening tag: up to the first `>` that closes it at brace depth 0.
      let depth = 0;
      let end = m.index ?? 0;
      for (let i = end; i < text.length; i++) {
        const ch = text[i];
        if (ch === '{') depth++;
        else if (ch === '}') depth--;
        else if (ch === '>' && depth === 0 && text[i - 1] !== '=') {
          end = i;
          break;
        }
      }
      const tag = text.slice(m.index, end);
      if (/\bonSelect=/.test(tag) && /\sonClick=/.test(tag)) bad.push(`${path.relative(src, file)}:${text.slice(0, m.index).split('\n').length}`);
    }
  }
  assert.deepEqual(bad, [], `ActionList.Item with both onSelect and onClick:\n${bad.join('\n')}`);
});
