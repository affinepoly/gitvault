/**
 * Property tests for the job-log pipeline (`buildStepLog` → `lineRuns` → `ansiInlineStyle`) with a
 * seeded generator (no fast-check in the dependencies). `GITVAULT_FUZZ_ITERS` raises the case count
 * for long runs and `GITVAULT_FUZZ_SEED` picks the base seed; see docs/testing/fuzzing.md.
 *
 * Properties: nothing throws; every run is plain text that comes from the line (each section's text
 * is a substring of the line and the texts appear in line order, so no markup can be introduced);
 * links are http(s) URLs that occur in the line; styles are only the palette tokens or `rgb()`
 * triples; time is linear-ish in the line length.
 */
import { describe, expect, it } from 'vitest';
import { ansiInlineStyle } from './ansi';
import { buildStepLog, lineRuns, type LogItem, type LogLine } from './log-model';

const ITERS = Number(process.env.GITVAULT_FUZZ_ITERS ?? 400);
const SEED = Number(process.env.GITVAULT_FUZZ_SEED ?? 0x5eed);

/** xorshift32; deterministic per seed. */
function rng(seed: number) {
  let x = (seed ^ 0x9e3779b9) >>> 0 || 1;
  const next = () => {
    x ^= x << 13;
    x >>>= 0;
    x ^= x >>> 17;
    x ^= x << 5;
    x >>>= 0;
    return x;
  };
  const below = (n: number) => (n <= 0 ? 0 : next() % n);
  const pick = <T,>(xs: readonly T[]): T => xs[below(xs.length)] as T;
  return { next, below, pick };
}

const ESC = '\u001b';
const VOCAB = [
  'plain text ', 'x', ' ', '\t', '<script>alert(1)</script>', '<img src=x onerror=alert(1)>', '&amp;', '&lt;', '"', "'",
  '</span>', '<a href="javascript:alert(1)">', 'javascript:alert(1)', 'https://example.com/path?q=1', 'http://a.b/c',
  '(https://example.com/x)', '[https://example.com]', '{https://e.co}', 'https://e.co/a)b', 'data:text/html,<b>x</b>',
  `${ESC}[0m`, `${ESC}[1m`, `${ESC}[3;4m`, `${ESC}[31m`, `${ESC}[91m`, `${ESC}[38;5;196m`, `${ESC}[48;5;12m`,
  `${ESC}[38;2;255;0;0m`, `${ESC}[48;2;1;2;3m`, `${ESC}[38;2;999;0;0m`, `${ESC}[38;5;999m`, `${ESC}[38;2;1;2m`, `${ESC}[`,
  `${ESC}[;;;m`, `${ESC}[?25l`, `${ESC}[#m`, `${ESC}[2K`, `${ESC}[1;31;42;4;22;23;24;39;49m`, ESC, '\u0000', '\r',
  '##[group]', '##[endgroup]', '##[error]', '##[warning]', '##[notice]', '##[command]', '##[section]', '##[debug]',
  '[command]', '##[', '#', ']', 'é', '😀', '‮', ' ',
];

function line(r: ReturnType<typeof rng>, maxTokens: number): string {
  let s = r.below(3) === 0 ? '2026-12-01T10:00:00.1234567Z ' : '';
  const n = r.below(maxTokens);
  for (let i = 0; i < n; i++) {
    const t = r.pick(VOCAB);
    s += r.below(40) === 0 ? t.repeat(r.below(200)) : t;
  }
  return s;
}

function linesOf(items: LogItem[]): LogLine[] {
  return items.flatMap((it) => (it.kind === 'line' ? [it.line] : [it.header, ...it.lines]));
}

const STYLE = /^(var\(--color-ansi-[a-z]+(-bright)?\)|rgb\(\d{1,3}, \d{1,3}, \d{1,3}\))$/;

function checkLine(l: LogLine) {
  const runs = lineRuns(l);
  let cursor = 0;
  for (const run of runs) {
    const style = ansiInlineStyle(run.style);
    for (const v of [style?.color, style?.backgroundColor]) {
      if (v !== undefined) expect(v).toMatch(STYLE);
    }
    for (const sec of run.sections) {
      const text = sec.parts.map((p) => p.text).join('');
      // Text only, taken from the line in order: nothing is synthesized.
      const at = l.text.indexOf(text, cursor);
      expect(at, `section ${JSON.stringify(text)} not in line ${JSON.stringify(l.text)}`).toBeGreaterThanOrEqual(0);
      cursor = at + text.length;
      if (sec.href !== undefined) {
        expect(sec.href).toMatch(/^https?:\/\//i);
        expect(l.text.includes(sec.href)).toBe(true);
      }
    }
  }
}

describe('job log properties (seeded)', () => {
  it(`never throws and emits only text from the line (${ITERS} cases)`, () => {
    for (let i = 0; i < ITERS; i++) {
      const r = rng(SEED + i);
      const raw = Array.from({ length: r.below(12) }, () => line(r, 40));
      let items: LogItem[] = [];
      try {
        items = buildStepLog(raw);
        for (const l of linesOf(items)) checkLine(l);
      } catch (e) {
        throw new Error(`case ${i} (GITVAULT_FUZZ_SEED=${SEED + i} GITVAULT_FUZZ_ITERS=1): ${String(e)}\n${JSON.stringify(raw)}`);
      }
    }
  }, 10_000 + ITERS * 10);

  it('runs in linear-ish time on long lines', () => {
    const r = rng(SEED);
    const units = [
      Array.from({ length: 64 }, () => r.pick(VOCAB)).join(''),
      '((((https://example.com/a))))',
      '[https://ab.cd/',
      'https://e.co/ ',
      `${ESC}[38;2;1;2;3mx${ESC}[`,
      '##[group]',
    ];
    for (const unit of units) {
      const time = (n: number) => {
        const text = unit.repeat(n);
        const start = performance.now();
        const items = buildStepLog([text]);
        for (const l of linesOf(items)) lineRuns(l);
        return performance.now() - start;
      };
      time(50); // warm up
      const small = Math.max(time(400), 2);
      const large = time(3200);
      // 8x the input: linear is ~8x; quadratic would be ~64x.
      expect(large / small, `${JSON.stringify(unit)}: 400 units ${small.toFixed(1)} ms, 3200 units ${large.toFixed(1)} ms`).toBeLessThan(24);
    }
  });
});
