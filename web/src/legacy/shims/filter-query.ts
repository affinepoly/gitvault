/**
 * Local equivalent of legacy `filter-query` `tokenizeQuery` for what the
 * ported code needs: splits a search query into `key:value` filters and text.
 */
export type QuerySegment =
  | { type: 'text'; value: string }
  | { type: 'filter'; key: string; isNegated: boolean; values: string[]; quotedValues: string[]; raw: string };

const dropWrappingQuotes = (v: string) => (v.length > 1 && v.startsWith('"') && v.endsWith('"') ? v.slice(1, -1) : v);

export function tokenizeQuery(query: string): QuerySegment[] {
  if (query.length > 1000) return [{ type: 'text', value: query }];
  const out: QuerySegment[] = [];
  for (const m of query.matchAll(/(-?[\w.#-]+):("[^"]*"|\S*)|"[^"]*"|\S+/g)) {
    const raw = m[0];
    if (m[1] !== undefined) {
      const isNegated = m[1].startsWith('-');
      const quotedValues = (m[2] ?? '').split(',').filter((v) => v !== '');
      out.push({ type: 'filter', key: isNegated ? m[1].slice(1) : m[1], isNegated, values: quotedValues.map(dropWrappingQuotes), quotedValues, raw });
    } else {
      out.push({ type: 'text', value: raw });
    }
  }
  return out;
}
