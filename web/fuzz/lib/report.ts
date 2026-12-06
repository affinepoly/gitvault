/** Aggregation of findings by signature and the Markdown / JSON report. */
import { writeFileSync } from 'node:fs';
import path from 'node:path';
import { describe, type Action } from './actions.ts';
import { routeTemplate } from './config.ts';
import type { Mode } from './gen.ts';
import { symbolicate } from './sourcemap.ts';
import { SEVERITY, signature, type Finding, type Kind, type Severity } from './session.ts';

export interface Occurrence {
  mode: Mode;
  seed: number;
  step: number;
}
export interface Agg {
  sig: string;
  kind: Kind;
  severity: Severity;
  side: Finding['side'];
  route: string;
  detail: string;
  count: number;
  occurrences: Occurrence[];
  /** Steps of the first sequence that hit it (up to the failing step). */
  steps: Action[];
  repro?: { steps: Action[]; reproduced: boolean; file: string; tries: number };
  shots: string[];
  /** First app frame of the stack, mapped through the source maps (src/…:line). */
  suspect?: string;
}

export const SEV_ORDER: Severity[] = ['critical', 'high', 'medium', 'low'];

export class Aggregator {
  map = new Map<string, Agg>();
  sequences = 0;
  actions = 0;
  byMode: Record<string, { sequences: number; actions: number }> = {};

  addSequence(mode: Mode, seed: number, steps: Action[], findings: Finding[]) {
    this.sequences++;
    this.actions += steps.length;
    const m = (this.byMode[mode] ??= { sequences: 0, actions: 0 });
    m.sequences++;
    m.actions += steps.length;
    for (const f of findings) {
      const sig = signature(f);
      const occ = { mode, seed, step: f.step };
      const cur = this.map.get(sig);
      if (cur) {
        cur.count++;
        if (cur.occurrences.length < 20) cur.occurrences.push(occ);
        // Prefer the shortest prefix as the minimisation start.
        if (f.step + 1 < cur.steps.length) cur.steps = steps.slice(0, f.step + 1);
        continue;
      }
      this.map.set(sig, { sig, kind: f.kind, severity: f.api && SEVERITY[f.kind] === 'high' ? 'medium' : SEVERITY[f.kind], side: f.side, route: f.route, detail: f.api ? `[under API mutation: ${f.api}]\n${f.detail}` : f.detail, count: 1, occurrences: [occ], steps: steps.slice(0, f.step + 1), shots: [] });
    }
  }

  /** Map stack frames in the details to source positions (needs a build with source maps). */
  async symbolicate() {
    for (const f of this.map.values()) {
      if (!/\.js:\d+:\d+/.test(f.detail)) continue;
      const r = await symbolicate(f.detail);
      f.detail = r.text;
      f.suspect ??= r.firstApp ?? undefined;
    }
  }

  sorted(): Agg[] {
    return [...this.map.values()].sort((a, b) => SEV_ORDER.indexOf(a.severity) - SEV_ORDER.indexOf(b.severity) || b.count - a.count);
  }

  merge(other: { sequences: number; actions: number; byMode: Record<string, { sequences: number; actions: number }>; findings: Agg[] }) {
    this.sequences += other.sequences;
    this.actions += other.actions;
    for (const [k, v] of Object.entries(other.byMode)) {
      const m = (this.byMode[k] ??= { sequences: 0, actions: 0 });
      m.sequences += v.sequences;
      m.actions += v.actions;
    }
    for (const a of other.findings) {
      const cur = this.map.get(a.sig);
      if (!cur) this.map.set(a.sig, a);
      else {
        cur.count += a.count;
        cur.occurrences.push(...a.occurrences.slice(0, 20 - cur.occurrences.length));
        if (!cur.repro?.reproduced && a.repro?.reproduced) {
          cur.repro = a.repro;
          cur.shots = a.shots;
        }
      }
    }
  }

  write(dir: string, meta: Record<string, unknown>) {
    const findings = this.sorted();
    writeFileSync(path.join(dir, 'findings.json'), JSON.stringify({ meta, sequences: this.sequences, actions: this.actions, byMode: this.byMode, findings }, null, 2));
    const L: string[] = [];
    L.push(`# GitVault UI fuzz run`, '');
    for (const [k, v] of Object.entries(meta)) L.push(`- ${k}: ${typeof v === 'string' ? v : JSON.stringify(v)}`);
    L.push(`- sequences: ${this.sequences}, actions: ${this.actions}`);
    L.push(`- by mode: ${Object.entries(this.byMode).map(([k, v]) => `${k} ${v.sequences} seq / ${v.actions} actions`).join(', ')}`);
    L.push(`- unique failures: ${findings.length} (${SEV_ORDER.map((s) => `${s} ${findings.filter((f) => f.severity === s).length}`).join(', ')})`, '');
    L.push('| # | Severity | Kind | Side | Route | Signature | Hits | Repro |', '| --- | --- | --- | --- | --- | --- | --- | --- |');
    findings.forEach((f, i) => {
      L.push(`| ${i + 1} | ${f.severity} | ${f.kind} | ${f.side} | \`${routeTemplate(f.route)}\` | ${cell(f.sig.split('|').slice(2).join('|'), 120)} | ${f.count} | ${f.repro ? (f.repro.reproduced ? `${f.repro.steps.length} steps` : 'not reproduced') : '-'} |`);
    });
    L.push('');
    findings.forEach((f, i) => {
      L.push(`## ${i + 1}. [${f.severity}] ${f.kind}: ${cell(f.sig.split('|').slice(2).join('|'), 200)}`, '');
      L.push(`- side: ${f.side}; route: \`${f.route.slice(0, 200)}\`; hits: ${f.count}${f.suspect ? `; suspect: \`web/${f.suspect}\`` : ''}`);
      L.push(`- first seen: ${f.occurrences.slice(0, 5).map((o) => `${o.mode} seed ${o.seed} step ${o.step}`).join('; ')}`);
      if (f.repro) L.push(`- repro (${f.repro.reproduced ? 'reproduced' : 'NOT reproduced, full prefix'}): \`npm run fuzz -- --replay ${f.repro.file}\``);
      for (const s of f.shots) L.push(`- screenshot: ${s}`);
      L.push('', '```', f.detail.slice(0, 1500), '```', '', 'Steps:', '');
      (f.repro?.steps ?? f.steps).forEach((x, j) => L.push(`${j + 1}. ${describe(x)}`));
      L.push('');
    });
    writeFileSync(path.join(dir, 'report-auto.md'), L.join('\n') + '\n');
  }
}

function cell(s: string, n: number): string {
  return s.replace(/\|/g, '\\|').replace(/\n/g, ' ').slice(0, n);
}
