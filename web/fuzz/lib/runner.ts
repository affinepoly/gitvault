/**
 * Sequence execution (generated or replayed), minimisation of a failing step list (ddmin-style
 * chunk removal), and screenshots of a reproduced failure.
 */
import type { Browser } from 'playwright';
import { describe, run, type Action } from './actions.ts';
import { generator, type Mode } from './gen.ts';
import { Rng } from './rng.ts';
import { Session, signature, type Finding } from './session.ts';

export interface SeqResult {
  mode: Mode;
  seed: number;
  steps: Action[];
  findings: Finding[];
  ms: number;
  writes: string[];
}

const STEP_TIMEOUT = 45_000;

async function withTimeout<T>(p: Promise<T>, ms: number, what: string): Promise<T> {
  let timer: NodeJS.Timeout | undefined;
  try {
    return await Promise.race([p, new Promise<T>((_, rej) => (timer = setTimeout(() => rej(new Error(`timeout: ${what}`)), ms)))]);
  } finally {
    clearTimeout(timer);
  }
}

async function doStep(s: Session, x: Action, i: number) {
  s.stepNo = i;
  await run(s, x);
  await s.settle(x.a === 'goto' || x.a === 'reload' ? 300 : 120);
  const blank = await s.check();
  // Recover from a crash so the rest of the sequence still exercises something.
  if (blank) await s.page.reload({ waitUntil: 'domcontentloaded' }).catch(() => {});
}

export interface RunOpts {
  width?: number;
  colorScheme?: 'light' | 'dark';
  /** Stop as soon as a finding with this signature appears (replay / minimise). */
  stopAt?: string;
  /** Leave the session open (for screenshots); the caller closes it. */
  keep?: boolean;
  log?: (line: string) => void;
}

/** Generate and run `n` steps for (mode, seed). */
export async function generate(browser: Browser, token: string, mode: Mode, seed: number, n: number, opts: RunOpts = {}): Promise<SeqResult> {
  const t0 = Date.now();
  const s = new Session(browser, token);
  await s.open({ width: opts.width, colorScheme: opts.colorScheme });
  const gen = generator(mode, new Rng(seed));
  const steps: Action[] = [];
  try {
    for (let i = 0; i < n; i++) {
      let x: Action;
      try {
        x = await withTimeout(gen(s, i), 15_000, 'generate');
      } catch {
        x = { a: 'reload' };
      }
      steps.push(x);
      opts.log?.(`    ${i} ${describe(x)}`);
      try {
        await withTimeout(doStep(s, x, i), STEP_TIMEOUT, describe(x));
      } catch (e) {
        s.add('nav-error', 'step hung', `step ${i} (${describe(x)}) did not finish: ${String(e).slice(0, 200)}`);
        break;
      }
    }
    await s.finalSpinnerCheck().catch(() => {});
  } finally {
    await s.close();
  }
  return { mode, seed, steps, findings: s.findings, writes: s.writes, ms: Date.now() - t0 };
}

/** Replay a step list; returns the findings (and the open session when `keep`). */
export async function replay(browser: Browser, token: string, steps: Action[], opts: RunOpts = {}): Promise<{ findings: Finding[]; session: Session | null; failedAt: number }> {
  const s = new Session(browser, token);
  await s.open({ width: opts.width, colorScheme: opts.colorScheme });
  let failedAt = -1;
  try {
    for (let i = 0; i < steps.length; i++) {
      const x = steps[i] as Action;
      opts.log?.(`    ${i} ${describe(x)}`);
      try {
        await withTimeout(doStep(s, x, i), STEP_TIMEOUT, describe(x));
      } catch (e) {
        s.add('nav-error', 'step hung', `step ${i} (${describe(x)}) did not finish: ${String(e).slice(0, 200)}`);
        break;
      }
      if (opts.stopAt && s.findings.some((f) => signature(f) === opts.stopAt)) {
        failedAt = i;
        break;
      }
    }
    if (opts.stopAt && failedAt < 0 && opts.stopAt.startsWith('stuck-spinner')) {
      await s.finalSpinnerCheck().catch(() => {});
      if (s.findings.some((f) => signature(f) === opts.stopAt)) failedAt = steps.length - 1;
    }
  } finally {
    if (!opts.keep) await s.close();
  }
  return { findings: s.findings, session: opts.keep ? s : null, failedAt };
}

/** The first step that needs a page (anything but resize/theme/api/wait) must be a goto. */
function anchored(steps: Action[]): boolean {
  const first = steps.find((x) => !['resize', 'theme', 'api', 'wait'].includes(x.a));
  return first?.a === 'goto';
}

/**
 * Shrink a failing step list while the failure (by signature) still reproduces. Steps after the
 * failing one are dropped first, then chunks of decreasing size. `budget` caps replays.
 */
export async function minimise(browser: Browser, token: string, steps: Action[], sig: string, failStep: number, budget = 18, log?: (l: string) => void): Promise<{ steps: Action[]; reproduced: boolean; tries: number }> {
  let cur = steps.slice(0, failStep + 1);
  let tries = 0;
  const reproduces = async (cand: Action[]) => {
    tries++;
    const r = await replay(browser, token, cand, { stopAt: sig });
    return r.failedAt >= 0 ? cand.slice(0, r.failedAt + 1) : null;
  };
  const first = await reproduces(cur);
  if (!first) {
    // One more try: some failures are timing-dependent.
    const again = await reproduces(cur);
    if (!again) return { steps: cur, reproduced: false, tries };
    cur = again;
  } else cur = first;
  let chunk = Math.max(1, Math.floor(cur.length / 2));
  while (chunk >= 1 && tries < budget && cur.length > 1) {
    let removed = false;
    for (let start = 0; start < cur.length && tries < budget; start += chunk) {
      const cand = [...cur.slice(0, start), ...cur.slice(start + chunk)];
      if (!cand.length) continue;
      // Keep the sequence anchored on a page.
      if (!anchored(cand)) continue;
      const got = await reproduces(cand);
      if (got) {
        cur = got;
        removed = true;
        log?.(`      shrunk to ${cur.length} steps`);
        start -= chunk;
      }
    }
    if (!removed) chunk = Math.floor(chunk / 2);
  }
  return { steps: cur, reproduced: true, tries };
}
