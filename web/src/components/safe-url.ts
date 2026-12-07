/**
 * User-supplied links (repository homepage, profile and organisation website) are rendered as
 * links only when they are http(s) URLs; anything else (`javascript:`, `data:`, `vbscript:`,
 * garbage) is shown as plain text. Legacy did the same on the server (`safe_link_to`).
 */

/** The URL when it is an absolute http(s) URL, else null. */
export function httpUrl(raw: string | null | undefined): string | null {
  if (typeof raw !== 'string') return null;
  const s = raw.trim();
  if (!/^https?:\/\//i.test(s)) return null;
  try {
    const u = new URL(s);
    return u.protocol === 'http:' || u.protocol === 'https:' ? u.href : null;
  } catch {
    return null;
  }
}

/** An image `src` from the API: http(s), a same-origin path or inline image data, else ''. */
export function imageSrc(raw: string | null | undefined): string {
  if (typeof raw !== 'string') return '';
  const s = raw.trim();
  return /^https?:\/\//i.test(s) || /^\/(?!\/)/.test(s) || /^data:image\//i.test(s) ? s : '';
}

/**
 * A website field: an http(s) URL as is, a bare host (`example.com/x`) as `https://…`, anything
 * with another scheme or that does not parse as null.
 */
export function websiteUrl(raw: string | null | undefined): string | null {
  if (typeof raw !== 'string') return null;
  const s = raw.trim();
  if (!s) return null;
  if (/^https?:\/\//i.test(s)) return httpUrl(s);
  // A scheme (`javascript:`, `mailto:`) or protocol-relative / path forms are not a bare host.
  if (/^[a-z][a-z0-9+.-]*:/i.test(s) || s.startsWith('/') || s.startsWith('\\')) return null;
  return httpUrl(`https://${s}`);
}
