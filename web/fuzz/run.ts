#!/usr/bin/env node
/**
 * GitVault UI fuzzer (see fuzz/README.md). Runs against an isolated instance only.
 *
 *   npm run fuzz -- --modes monkey,input,url,api --seeds 1-40 --steps 30
 *   npm run fuzz -- --replay /work/.build-cache/uifuzz/run-…/repro/003.json
 *   npm run fuzz -- --merge run-a run-b …        # one report over several runs
 */
import { mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import path from 'node:path';
import { chromium, type Browser } from 'playwright';
import { describe, type Action } from './lib/actions.ts';
import { BASE, OUT_ROOT, assertIsolated, detectRouting, readToken, routingMode } from './lib/config.ts';
import { MODES, type Mode } from './lib/gen.ts';
import { Aggregator, type Agg } from './lib/report.ts';
import { generate, minimise, replay } from './lib/runner.ts';
import { symbolicate } from './lib/sourcemap.ts';
import { selftest } from './lib/selftest.ts';
import { seedContent } from './lib/storedseed.ts';
import { signature } from './lib/session.ts';

interface Args {
  modes: Mode[];
  seeds: number[];
  steps: number;
  budget: number;
  minimise: boolean;
  minBudget: number;
  replay?: string;
  reminimise?: string;
  selftest: boolean;
  seedContent: boolean;
  merge?: string[];
  out?: string;
  verbose: boolean;
  width?: number;
}

function parseSeeds(s: string): number[] {
  const out: number[] = [];
  for (const part of s.split(',')) {
    const m = /^(\d+)-(\d+)$/.exec(part.trim());
    if (m) for (let i = Number(m[1]); i <= Number(m[2]); i++) out.push(i);
    else if (part.trim()) out.push(Number(part));
  }
  return out;
}

function parseArgs(argv: string[]): Args {
  const a: Args = { modes: MODES, seeds: parseSeeds('1-10'), steps: 30, budget: Infinity, minimise: true, minBudget: 14, verbose: false, selftest: false, seedContent: false };
  for (let i = 0; i < argv.length; i++) {
    const k = argv[i];
    const v = () => argv[++i] ?? '';
    if (k === '--modes') a.modes = v().split(',') as Mode[];
    else if (k === '--seeds') a.seeds = parseSeeds(v());
    else if (k === '--steps') a.steps = Number(v());
    else if (k === '--budget') a.budget = Number(v());
    else if (k === '--no-minimise' || k === '--no-minimize') a.minimise = false;
    else if (k === '--min-budget') a.minBudget = Number(v());
    else if (k === '--replay') a.replay = v();
    else if (k === '--reminimise' || k === '--reminimize') a.reminimise = v();
    else if (k === '--merge') a.merge = argv.slice(i + 1);
    else if (k === '--out') a.out = v();
    else if (k === '--width') a.width = Number(v());
    else if (k === '-v' || k === '--verbose') a.verbose = true;
    else if (k === '--selftest') a.selftest = true;
    else if (k === '--seed-content') a.seedContent = true;
    if (k === '--merge') break;
  }
  return a;
}

const args = parseArgs(process.argv.slice(2));
const runId = new Date().toISOString().replace(/\D/g, '').slice(2, 14);

if (args.merge) {
  const agg = new Aggregator();
  for (const d of args.merge) {
    const dir = path.isAbsolute(d) ? d : path.join(OUT_ROOT, d);
    const j = JSON.parse(readFileSync(path.join(dir, 'findings.json'), 'utf8')) as { sequences: number; actions: number; byMode: Record<string, { sequences: number; actions: number }>; findings: Agg[] };
    agg.merge(j);
  }
  const out = args.out ?? path.join(OUT_ROOT, `merged-${runId}`);
  mkdirSync(out, { recursive: true });
  agg.write(out, { merged: args.merge.join(', ') });
  console.log(`merged report: ${out}/report-auto.md (${agg.map.size} unique failures, ${agg.actions} actions)`);
  process.exit(0);
}

assertIsolated();
const token = readToken();
const browser: Browser = await chromium.launch();
const cleanup = async () => {
  await browser.close().catch(() => {});
};
process.on('SIGINT', () => void cleanup().then(() => process.exit(130)));

try {
  const routing = await detectRouting(browser);
  const log = args.verbose ? (l: string) => console.log(l) : undefined;

  if (args.selftest) {
    console.log(`oracle self-test against ${BASE} [${routing} routing]`);
    process.exitCode = (await selftest(browser, token)) ? 0 : 1;
  } else if (args.reminimise) {
    // Retry minimisation for the failures of an earlier run that did not reproduce.
    const dir = args.reminimise;
    const j = JSON.parse(readFileSync(path.join(dir, 'findings.json'), 'utf8')) as { meta: Record<string, unknown>; sequences: number; actions: number; byMode: Record<string, { sequences: number; actions: number }>; findings: Agg[] };
    const agg = new Aggregator();
    agg.merge(j);
    await finish(agg, dir, j.meta, (f) => !f.repro?.reproduced, log);
  } else if (args.replay) {
    const r = JSON.parse(readFileSync(args.replay, 'utf8')) as { sig?: string; steps: Action[]; width?: number };
    console.log(`replay ${args.replay} (${r.steps.length} steps) against ${BASE} [${routing} routing]`);
    r.steps.forEach((x, i) => console.log(`  ${i + 1}. ${describe(x)}`));
    const res = await replay(browser, token, r.steps, { log, keep: true });
    const hit = r.sig ? res.findings.some((f) => signature(f) === r.sig) : false;
    for (const f of res.findings) {
      console.log(`  ${signature(f) === r.sig ? '>>' : '  '} [${f.kind}] step ${f.step + 1}: ${f.detail.split('\n')[0]}`);
      // -v: the whole detail with stack frames mapped to sources (needs a build with source maps).
      if (args.verbose) console.log((await symbolicate(f.detail)).text.replace(/^/gm, '        '));
    }
    if (res.session) {
      const shot = args.replay.replace(/\.json$/, `-replay-${runId}.png`);
      await res.session.page.screenshot({ path: shot, fullPage: false }).catch(() => {});
      console.log(`  screenshot: ${shot}`);
      await res.session.close();
    }
    console.log(r.sig ? (hit ? `REPRODUCED ${r.sig}` : `not reproduced: ${r.sig}`) : 'done');
    process.exitCode = r.sig && !hit ? 1 : 0;
  } else {
    const out = args.out ?? path.join(OUT_ROOT, `run-${runId}`);
    mkdirSync(path.join(out, 'repro'), { recursive: true });
    mkdirSync(path.join(out, 'shots'), { recursive: true });
    if (args.seedContent) {
      const writes = await seedContent(token);
      console.log(`stored payloads written: ${writes.join(', ')}`);
    }
    const agg = new Aggregator();
    const corpus: string[] = [];
    console.log(`GitVault UI fuzz against ${BASE} [${routing} routing]; modes ${args.modes.join(',')}; seeds ${args.seeds[0]}..${args.seeds[args.seeds.length - 1]}; ${args.steps} steps; out ${out}`);
    const t0 = Date.now();
    outer: for (const seed of args.seeds) {
      for (const mode of args.modes) {
        if (agg.actions >= args.budget) break outer;
        const res = await generate(browser, token, mode, seed, args.steps, { log, width: args.width });
        const before = agg.map.size;
        agg.addSequence(mode, seed, res.steps, res.findings);
        corpus.push(JSON.stringify({ mode, seed, steps: res.steps, writes: res.writes, findings: res.findings.map((f) => signature(f)) }));
        if (args.verbose && res.writes.length) console.log(`    writes: ${res.writes.join(', ')}`);
        const fresh = [...agg.map.values()].slice(before);
        console.log(`  ${mode.padEnd(6)} seed ${String(seed).padStart(4)}: ${res.steps.length} steps ${Math.round(res.ms / 1000)}s, ${res.findings.length} findings${fresh.length ? `, NEW: ${fresh.map((f) => f.kind).join(', ')}` : ''}`);
        for (const f of fresh) {
          console.log(`    FAIL [${f.severity}] ${f.sig}\n      seed ${seed} mode ${mode}; steps:`);
          f.steps.forEach((x, i) => console.log(`        ${i + 1}. ${describe(x)}`));
        }
        writeFileSync(path.join(out, 'corpus.jsonl'), corpus.join('\n') + '\n');
      }
    }
    console.log(`fuzzing done: ${agg.sequences} sequences, ${agg.actions} actions, ${agg.map.size} unique failures in ${Math.round((Date.now() - t0) / 1000)}s`);

    await agg.symbolicate();
    await finish(agg, out, { base: BASE, routing, modes: args.modes.join(','), seeds: `${args.seeds[0]}-${args.seeds[args.seeds.length - 1]}`, steps: args.steps }, () => true, log);
  }
} finally {
  await cleanup();
}

/**
 * Minimise the selected failures, write their repro files, screenshot them (light, and dark for
 * visual kinds) and rewrite the report after each one.
 */
async function finish(agg: Aggregator, out: string, meta: Record<string, unknown>, select: (f: Agg) => boolean, log?: (l: string) => void) {
  mkdirSync(path.join(out, 'repro'), { recursive: true });
  mkdirSync(path.join(out, 'shots'), { recursive: true });
  const all = agg.sorted();
  for (const [i, f] of all.entries()) {
    if (!select(f)) continue;
    const n = String(i + 1).padStart(3, '0');
    const file = f.repro?.file ?? path.join(out, 'repro', `${n}-${f.kind}.json`);
    const start = f.repro?.steps ?? f.steps;
    let steps = start;
    let reproduced = false;
    let tries = 0;
    if (args.minimise) {
      console.log(`  minimise ${i + 1}/${all.length} ${f.sig.slice(0, 140)}`);
      const m = await minimise(browser, token, start, f.sig, start.length - 1, args.minBudget, log);
      steps = m.steps;
      reproduced = m.reproduced;
      tries = m.tries;
    }
    const occ = f.occurrences[0];
    writeFileSync(file, JSON.stringify({ sig: f.sig, mode: occ?.mode, seed: occ?.seed, routing: routingMode(), reproduced, steps }, null, 2));
    f.repro = { steps, reproduced, file, tries };
    f.shots = [];
    const res = await replay(browser, token, steps, { keep: true, stopAt: f.sig });
    if (res.session) {
      const shot = path.join(out, 'shots', `${n}-${f.kind}-light.png`);
      await res.session.page.screenshot({ path: shot }).catch(() => {});
      f.shots.push(shot);
      if (['overflow-390', 'covered-click', 'white-page', 'stuck-spinner', 'escape-overlay', 'xss-dom', 'xss-exec'].includes(f.kind)) {
        await res.session.theme('dark');
        await res.session.page.waitForTimeout(200);
        const dark = shot.replace('-light.png', '-dark.png');
        await res.session.page.screenshot({ path: dark }).catch(() => {});
        f.shots.push(dark);
      }
      await res.session.close();
    }
    console.log(`    ${!args.minimise ? 'not minimised' : reproduced ? 'reproduced' : 'not reproduced'} in ${steps.length} steps -> ${file}`);
    agg.write(out, meta);
  }
  agg.write(out, meta);
  console.log(`report: ${out}/report-auto.md`);
}
