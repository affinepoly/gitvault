/**
 * Minimal local stand-in for the `clsx` package used by imported legacy
 * components (aliased as `clsx` in vite.config.ts and tsconfig.json).
 */
type ClassValue = string | number | null | undefined | false | Record<string, unknown> | ClassValue[];

export function clsx(...args: ClassValue[]): string {
  const out: string[] = [];
  for (const a of args) {
    if (!a) continue;
    if (typeof a === 'string' || typeof a === 'number') out.push(String(a));
    else if (Array.isArray(a)) {
      const s = clsx(...a);
      if (s) out.push(s);
    } else for (const [k, v] of Object.entries(a)) if (v) out.push(k);
  }
  return out.join(' ');
}

export default clsx;
