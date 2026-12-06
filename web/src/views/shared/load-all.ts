/** Fetch up to `maxPages` pages of 100 and concatenate them (stops at a short page). */
export async function loadAll<T>(page: (page: number, perPage: number) => Promise<T[]>, maxPages = 3): Promise<T[]> {
  const out: T[] = [];
  for (let p = 1; p <= maxPages; p++) {
    const items = await page(p, 100);
    out.push(...items);
    if (items.length < 100) break;
  }
  return out;
}
