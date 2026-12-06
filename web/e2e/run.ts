#!/usr/bin/env node
/**
 * GitVault end-to-end pass against a running dev instance (see e2e/README.md).
 *
 *   npm run e2e                          # every flow
 *   GITVAULT_E2E_ONLY=3,4 npm run e2e    # some flows
 *
 * Exit code 1 when a step failed. report.md / report.json and screenshots go to GITVAULT_E2E_OUT.
 */
import { BASE, OUT, Recorder, Session, readToken } from './lib.ts';
import { flows } from './flows.ts';

const only = (process.env.GITVAULT_E2E_ONLY ?? '')
  .split(',')
  .map((x) => x.trim())
  .filter(Boolean);
const token = readToken();
const rec = new Recorder(token);
const s = new Session(rec);
console.log(`GitVault e2e against ${BASE}, output in ${OUT}`);
await s.open();
try {
  for (const f of flows) {
    if (only.length && !only.includes(f.id)) continue;
    rec.flow = `${f.id}-${f.name}`;
    console.log(`flow ${rec.flow}`);
    await s.newContext();
    try {
      await f.run(s, token);
    } catch (e) {
      rec.add({ kind: 'fail', detail: `flow aborted: ${rec.clean(e instanceof Error ? e.message : String(e))}` });
    }
  }
} finally {
  await s.close();
  rec.write();
}
const failed = rec.steps.filter((x) => !x.ok).length;
const counts = new Map<string, number>();
for (const p of rec.problems) counts.set(p.kind, (counts.get(p.kind) ?? 0) + 1);
console.log(`\n${rec.steps.length} steps, ${failed} failed; problems: ${[...counts].map(([k, n]) => `${k} ${n}`).join(', ') || 'none'}`);
console.log(`report: ${OUT}/report.md`);
process.exitCode = failed ? 1 : 0;
