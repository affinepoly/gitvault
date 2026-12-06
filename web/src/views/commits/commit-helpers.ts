/** Pure helpers of the commit pages (no React or Primer imports, for unit tests). */

/** Commits per page, as legacy. */
export const COMMITS_PER_PAGE = 35;

/** The commits URL with `author` / `page` changed (legacy `addOrModifyUrlParameters`). */
export function commitsHref(base: string, params: URLSearchParams, change: Record<string, string | null>): string {
  const next = new URLSearchParams(params);
  for (const [k, v] of Object.entries(change)) {
    if (v === null) next.delete(k);
    else next.set(k, v);
  }
  const s = next.toString();
  return s ? `${base}?${s}` : base;
}

/** Subject and body of a commit message (legacy `shortMessage` / `bodyMessage`). */
export function splitMessage(message: string): { subject: string; body: string } {
  const [subject = '', ...rest] = message.split('\n');
  return { subject, body: rest.join('\n').replace(/^\n+/, '').trimEnd() };
}
