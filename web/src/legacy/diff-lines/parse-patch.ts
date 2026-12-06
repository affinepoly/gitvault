/*
 * New (no legacy source): turns the unified `patch` text of a REST compare file into the
 * `DiffLine[]` rows the legacy diff-lines components render. In the legacy app the server sent
 * these rows ready-made (GraphQL `diffLines`), with the same left/right numbering:
 * a HUNK row per `@@ -a,b +c,d @@` header, then CONTEXT / ADDITION / DELETION rows.
 */
import type { DiffLine } from './types';

const HUNK_RE = /^@@ -(\d+)(?:,\d+)? \+(\d+)(?:,\d+)? @@/;

export function parsePatch(patch: string | undefined | null): DiffLine[] {
  if (!patch) return [];
  const out: DiffLine[] = [];
  let left = 0;
  let right = 0;
  const raw = patch.split('\n');
  // A trailing newline in the patch yields one empty element that is not a context line.
  if (raw.length && raw[raw.length - 1] === '') raw.pop();

  for (const text of raw) {
    const position = out.length;
    const hunk = HUNK_RE.exec(text);
    if (hunk) {
      left = Number(hunk[1]);
      right = Number(hunk[2]);
      out.push({ type: 'HUNK', left: null, right: null, blobLineNumber: Math.max(right - 1, 0), position, text, key: `h${position}` });
      continue;
    }
    if (text.startsWith('\\')) {
      // "\ No newline at end of file" applies to the previous row.
      const prev = out.pop();
      if (prev) out.push({ ...prev, displayNoNewLineWarning: true });
      continue;
    }
    const c = text[0];
    if (c === '+') {
      out.push({ type: 'ADDITION', left: null, right, blobLineNumber: right, position, text, key: `R${right}` });
      right++;
    } else if (c === '-') {
      out.push({ type: 'DELETION', left, right: null, blobLineNumber: left, position, text, key: `L${left}` });
      left++;
    } else {
      out.push({ type: 'CONTEXT', left, right, blobLineNumber: right, position, text, key: `R${right}` });
      left++;
      right++;
    }
  }
  return out;
}
