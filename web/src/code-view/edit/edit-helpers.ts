/**
 * Pure helpers of the web editor (legacy packages/code-view/components/blob-edit and
 * packages/web-commit-dialog): default commit message, default new-branch name, file name
 * checks and the line diff shown by the Preview tab for files that are not rendered.
 */

/** Legacy placeholder: "Create {name}" for new files, "Update {name}" (or a rename) otherwise. */
export function defaultCommitMessage(o: { isNewFile: boolean; fileName: string; oldPath?: string; newPath?: string }): string {
  if (o.isNewFile) return `Create ${o.fileName || 'new file'}`;
  if (o.oldPath && o.newPath && o.oldPath !== o.newPath) return `Rename ${o.oldPath} to ${o.newPath}`;
  return `Update ${o.fileName}`;
}

/** Legacy `{login}-patch-{n}`: the first n that is not a branch yet. */
export function defaultNewBranchName(login: string, branches: readonly string[]): string {
  const taken = new Set(branches);
  for (let n = 1; ; n++) {
    const name = `${login}-patch-${n}`;
    if (!taken.has(name)) return name;
  }
}

/** Why a file path cannot be committed, or null. Slashes in the name create directories (as in legacy). */
export function fileNameProblem(path: string): string | null {
  if (!path.trim()) return 'File name is required.';
  if (path !== path.trim()) return 'File names cannot start or end with whitespace.';
  const parts = path.split('/');
  if (parts.some((p) => p === '')) return 'File names cannot contain empty path segments.';
  if (parts.some((p) => p === '.' || p === '..')) return 'File names cannot contain "." or ".." segments.';
  if (parts.some((p) => p === '.git')) return 'File names cannot contain ".git".';
  return null;
}

/** Why a branch name is not valid for git (check-ref-format, simplified), or null. */
export function branchNameProblem(name: string): string | null {
  if (!name) return 'Branch name is required.';
  if (name === 'HEAD') return 'New branch name can not be "HEAD"';
  if (/[\s~^:?*[\\\x00-\x1f\x7f]/.test(name) || name.includes('..') || name.includes('@{')) return 'Branch name contains characters that are not allowed.';
  if (name.startsWith('/') || name.endsWith('/') || name.endsWith('.') || name.endsWith('.lock') || name.includes('//') || name.startsWith('-')) {
    return 'Branch name is not a valid git ref name.';
  }
  return null;
}

export type DiffLine = { type: 'context' | 'add' | 'del'; text: string; oldNo: number | null; newNo: number | null };

const splitLines = (s: string): string[] => (s === '' ? [] : s.replace(/\n$/, '').split('\n'));

/**
 * Line diff (LCS) of the original and edited text, for the Preview tab. Inputs above
 * `limit` lines on either side fall back to "all removed / all added".
 */
export function lineDiff(before: string, after: string, limit = 4000): DiffLine[] {
  const a = splitLines(before);
  const b = splitLines(after);
  const out: DiffLine[] = [];
  let pre = 0;
  while (pre < a.length && pre < b.length && a[pre] === b[pre]) pre++;
  let suf = 0;
  while (suf < a.length - pre && suf < b.length - pre && a[a.length - 1 - suf] === b[b.length - 1 - suf]) suf++;
  for (let i = 0; i < pre; i++) out.push({ type: 'context', text: a[i] ?? '', oldNo: i + 1, newNo: i + 1 });
  const am = a.slice(pre, a.length - suf);
  const bm = b.slice(pre, b.length - suf);
  if (am.length > limit || bm.length > limit) {
    am.forEach((t, i) => out.push({ type: 'del', text: t, oldNo: pre + i + 1, newNo: null }));
    bm.forEach((t, i) => out.push({ type: 'add', text: t, oldNo: null, newNo: pre + i + 1 }));
  } else {
    // lcs[i][j]: LCS length of am[i..] and bm[j..].
    const lcs: number[][] = Array.from({ length: am.length + 1 }, () => new Array<number>(bm.length + 1).fill(0));
    for (let i = am.length - 1; i >= 0; i--) {
      const row = lcs[i] as number[];
      const next = lcs[i + 1] as number[];
      for (let j = bm.length - 1; j >= 0; j--) row[j] = am[i] === bm[j] ? (next[j + 1] ?? 0) + 1 : Math.max(next[j] ?? 0, row[j + 1] ?? 0);
    }
    let i = 0;
    let j = 0;
    while (i < am.length || j < bm.length) {
      if (i < am.length && j < bm.length && am[i] === bm[j]) {
        out.push({ type: 'context', text: am[i] ?? '', oldNo: pre + i + 1, newNo: pre + j + 1 });
        i++;
        j++;
      } else if (i < am.length && (j >= bm.length || (lcs[i + 1]?.[j] ?? 0) >= (lcs[i]?.[j + 1] ?? 0))) {
        // Removals before additions, as in a unified diff.
        out.push({ type: 'del', text: am[i] ?? '', oldNo: pre + i + 1, newNo: null });
        i++;
      } else {
        out.push({ type: 'add', text: bm[j] ?? '', oldNo: null, newNo: pre + j + 1 });
        j++;
      }
    }
  }
  for (let k = 0; k < suf; k++) {
    const oi = a.length - suf + k;
    const ni = b.length - suf + k;
    out.push({ type: 'context', text: a[oi] ?? '', oldNo: oi + 1, newNo: ni + 1 });
  }
  return out;
}
