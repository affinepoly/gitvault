/**
 * Map minified stack frames (`…/assets/x-hash.js:LINE:COL`) back to `src/…:line` through the
 * build's source maps, when the served build has them (`npm run build -- --sourcemap`). Without
 * maps the frames are returned unchanged. A tiny VLQ decoder: no dependency.
 */
const B64 = new Map([...'ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/'].map((c, i) => [c, i]));

function decodeVlq(seg: string): number[] {
  const out: number[] = [];
  let value = 0;
  let shift = 0;
  for (const ch of seg) {
    const d = B64.get(ch);
    if (d === undefined) break;
    value += (d & 31) << shift;
    if (d & 32) shift += 5;
    else {
      out.push(value & 1 ? -(value >>> 1) : value >>> 1);
      value = 0;
      shift = 0;
    }
  }
  return out;
}

interface Parsed {
  sources: string[];
  /** Per generated line: [genCol, srcIdx, srcLine, srcCol][] */
  lines: [number, number, number, number][][];
}

const cache = new Map<string, Promise<Parsed | null>>();

async function load(url: string): Promise<Parsed | null> {
  let p = cache.get(url);
  if (!p) {
    p = (async () => {
      try {
        const res = await fetch(`${url}.map`);
        if (!res.ok) return null;
        const map = (await res.json()) as { sources: string[]; mappings: string };
        const lines: Parsed['lines'] = [];
        let src = 0;
        let sLine = 0;
        let sCol = 0;
        for (const line of map.mappings.split(';')) {
          const segs: [number, number, number, number][] = [];
          let gCol = 0;
          for (const seg of line.split(',')) {
            if (!seg) continue;
            const v = decodeVlq(seg);
            gCol += v[0] ?? 0;
            if (v.length >= 4) {
              src += v[1] ?? 0;
              sLine += v[2] ?? 0;
              sCol += v[3] ?? 0;
              segs.push([gCol, src, sLine, sCol]);
            }
          }
          lines.push(segs);
        }
        return { sources: map.sources, lines };
      } catch {
        return null;
      }
    })();
    cache.set(url, p);
  }
  return p;
}

/** `src/views/x.tsx:12` for a generated position, or null. Lines are 1-based, columns 1-based. */
export async function mapPosition(url: string, line: number, col: number): Promise<string | null> {
  const m = await load(url);
  const segs = m?.lines[line - 1];
  if (!m || !segs || !segs.length) return null;
  let best: [number, number, number, number] | null = null;
  for (const s of segs) {
    if (s[0] <= col - 1) best = s;
    else break;
  }
  if (!best) return null;
  const src = (m.sources[best[1]] ?? '?').replace(/^(\.\.\/)+/, '').replace(/^.*?\/web\//, '');
  return `${src}:${best[2] + 1}`;
}

/** Rewrite every `URL:line:col` frame in a stack with its source position (first app frame first). */
export async function symbolicate(stack: string): Promise<{ text: string; firstApp: string | null }> {
  const re = /(https?:\/\/[^\s()]+\.js):(\d+):(\d+)/g;
  let firstApp: string | null = null;
  const parts: string[] = [];
  for (const line of stack.split('\n')) {
    let out = line;
    for (const m of [...line.matchAll(re)]) {
      const pos = await mapPosition(m[1] as string, Number(m[2]), Number(m[3]));
      if (pos) {
        out = out.replace(m[0], pos);
        if (!firstApp && pos.startsWith('src/')) firstApp = pos;
      }
    }
    parts.push(out);
  }
  return { text: parts.join('\n'), firstApp };
}
