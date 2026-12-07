/**
 * Tolerant readers for fields of API responses. The backend is trusted to follow the GitHub
 * shapes, but a field that comes back null, missing or with the wrong type must not crash a page
 * (UI fuzzer finding 10): these return a neutral value instead.
 */

/** The value when it is an array, else `[]`. */
export function arr<T>(v: readonly T[] | null | undefined): T[];
export function arr<T = unknown>(v: unknown): T[];
export function arr<T>(v: unknown): T[] {
  return Array.isArray(v) ? (v as T[]) : [];
}

/** The value when it is a string, else `fallback`. */
export const str = (v: unknown, fallback = ''): string => (typeof v === 'string' ? v : fallback);

/** The value when it is a finite number, else `fallback`. */
export const num = (v: unknown, fallback = 0): number => (typeof v === 'number' && Number.isFinite(v) ? v : fallback);

/** Repositories (or anything with an owner) whose `owner.login` is a string; others are skipped. */
export const hasOwner = <T extends { owner?: { login?: unknown } | null } | null>(r: T): boolean => typeof r?.owner?.login === 'string';

type CommitLike = { commit?: { message?: unknown; author?: unknown; committer?: unknown } | null } | null;

/**
 * The entries of a commit list whose `commit` part (message, author, committer) is present;
 * malformed entries are left out rather than crashing the list.
 */
export function validCommits<T extends CommitLike>(list: readonly T[] | null | undefined): T[] {
  return arr<T>(list).filter((c) => {
    const k = c?.commit;
    return !!k && typeof k === 'object' && typeof k.message === 'string' && !!k.author && typeof k.author === 'object' && !!k.committer && typeof k.committer === 'object';
  });
}
