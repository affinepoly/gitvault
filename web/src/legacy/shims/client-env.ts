/** Local equivalent of legacy `client-env` (only `getLocale` is used by ported code). */
export function getLocale(): string {
  return (typeof navigator !== 'undefined' && navigator.language) || 'en-US';
}
