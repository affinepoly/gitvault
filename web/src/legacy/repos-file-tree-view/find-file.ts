/*
 * File matcher for "Go to file", standing in for the legacy
 * packages/code-view-shared/worker-jobs/find-file.ts (fzy.js scoring in a web worker).
 * Changed: a small in-thread subsequence matcher with a simple score.
 */
/**
 * Positions of `query` in `text` (case-insensitive), or null when it does not match. A contiguous
 * match is preferred (its last occurrence, which favours the file name); otherwise the characters
 * are matched in order. Stands in for fzy.js `positions`.
 */
export function matchPositions(query: string, text: string): number[] | null {
  const q = query.toLowerCase();
  const t = text.toLowerCase();
  if (!q) return [];
  const at = t.lastIndexOf(q);
  if (at >= 0) return Array.from({ length: q.length }, (_, i) => at + i);
  const positions: number[] = [];
  let from = 0;
  for (const ch of q) {
    const i = t.indexOf(ch, from);
    if (i < 0) return null;
    positions.push(i);
    from = i + 1;
  }
  return positions;
}

function score(positions: number[], text: string): number {
  const nameStart = text.lastIndexOf('/') + 1;
  let s = 0;
  for (let i = 0; i < positions.length; i++) {
    const p = positions[i] ?? 0;
    if (i > 0 && p === (positions[i - 1] ?? -2) + 1) s += 2;
    if (p >= nameStart) s += 1;
    if (p === nameStart || text[p - 1] === '/' || text[p - 1] === '.' || text[p - 1] === '-' || text[p - 1] === '_') s += 1;
  }
  return s - text.length / 1000;
}

/** Filter and rank `list` by `query` (legacy find-file worker job). */
export function filterPaths(list: readonly string[], query: string): string[] {
  const scored: Array<[string, number]> = [];
  for (const path of list) {
    const positions = matchPositions(query, path);
    if (positions) scored.push([path, score(positions, path)]);
  }
  return scored.sort((a, b) => b[1] - a[1] || a[0].localeCompare(b[0])).map(([p]) => p);
}

