/**
 * Dev mock routes for the Actions endpoints (VITE_GITVAULT_MOCK=1). Bodies follow the
 * gitvault-api-actions crate (GitHub-shaped): workflows, runs (with the list filters), jobs, job
 * logs (plain text, served as a JSON string because the mock layer only speaks JSON), artifacts,
 * check-run annotations, and the write actions (cancel, re-run, re-run failed, re-run job, delete,
 * workflow enable/disable), which change the in-memory state until reload.
 */
import type { MockResponse, MockRoute } from '../../../mock';
import type { Job, Workflow, WorkflowRun } from '../../actions';
import { avatarFor } from '../fixtures';
import { annotationsFor, artifactsFor, jobsFor, logFor, RUNS, WORKFLOWS } from './actions-fixtures';

const json = (body: unknown, status = 200, headers: Record<string, string> = {}): MockResponse => ({ status, body, headers });
const notFound = (): MockResponse => json({ message: 'Not Found', documentation_url: 'https://docs.gitvault.com/rest', status: '404' }, 404);
const conflict = (message: string): MockResponse => json({ message, documentation_url: 'https://docs.gitvault.com/rest', status: '409' }, 409);
const noContent = (): MockResponse => ({ status: 204, body: null, headers: {} });

const R = '^/repos/([^/]+)/([^/]+)/actions';
const route = (method: string, tail: string, handler: MockRoute['handler']): MockRoute => ({ method, path: new RegExp(`${R}${tail}$`), handler });

// Mutable state shared by all repositories (fixtures are repository-agnostic).
const runs: WorkflowRun[] = RUNS.map((r) => ({ ...r }));
const workflows: Workflow[] = WORKFLOWS.map((w) => ({ ...w }));
const jobOverrides = new Map<number, Job[]>();

/** Fill the `{owner}/{repo}` placeholders of the fixtures and add avatars. */
function localize<T>(value: T, owner: string, repo: string): T {
  const text = JSON.stringify(value).replaceAll('{owner}', owner).replaceAll('{repo}', repo);
  return JSON.parse(text, (_key, v: unknown) => {
    if (v && typeof v === 'object' && !Array.isArray(v) && 'login' in v && 'id' in v && !('avatar_url' in v)) {
      const u = v as { login: string; id: number };
      return { ...u, avatar_url: avatarFor(u.login, u.id), html_url: `http://127.0.0.1:8080/${u.login}` };
    }
    return v;
  }) as T;
}

const jobs = (run: WorkflowRun): Job[] => jobOverrides.get(run.id) ?? jobsFor(run);
const findRun = (id: string | undefined) => runs.find((r) => String(r.id) === id);
function findJob(id: string | undefined): { run: WorkflowRun; job: Job } | null {
  const runId = Math.floor(Number(id) / 10);
  const run = runs.find((r) => r.id === runId);
  const job = run && jobs(run).find((j) => String(j.id) === id);
  return run && job ? { run, job } : null;
}

const STATUS_VALUES = new Set(['requested', 'queued', 'pending', 'waiting', 'in_progress', 'completed']);

function filterRuns(list: WorkflowRun[], url: URL): WorkflowRun[] {
  const p = url.searchParams;
  return list.filter((r) => {
    const branch = p.get('branch');
    if (branch && r.head_branch !== branch) return false;
    const event = p.get('event');
    if (event && r.event !== event) return false;
    const actor = p.get('actor');
    if (actor && r.actor?.login !== actor) return false;
    const status = p.get('status');
    if (status && (STATUS_VALUES.has(status) ? r.status !== status : r.conclusion !== status)) return false;
    return true;
  });
}

function pageOf<T>(items: T[], url: URL, key: string): MockResponse {
  const perPage = Math.min(100, Math.max(1, Number(url.searchParams.get('per_page') ?? 30) || 30));
  const page = Math.max(1, Number(url.searchParams.get('page') ?? 1) || 1);
  return json({ total_count: items.length, [key]: items.slice((page - 1) * perPage, page * perPage) });
}

function restart(run: WorkflowRun, onlyFailed: boolean, jobId?: number) {
  const now = new Date().toISOString().replace(/\.\d{3}Z$/, 'Z');
  const previous = jobs(run);
  run.status = 'queued';
  run.conclusion = null;
  run.run_attempt += 1;
  run.run_started_at = now;
  run.updated_at = now;
  jobOverrides.set(
    run.id,
    previous.map((j) => {
      const rerun = jobId !== undefined ? j.id === jobId : !onlyFailed || (j.conclusion !== 'success' && j.conclusion !== 'skipped');
      if (!rerun) return j;
      return { ...j, status: 'queued', conclusion: null, started_at: null, completed_at: null, run_attempt: run.run_attempt, steps: j.steps.map((s) => ({ ...s, status: 'queued', conclusion: null, started_at: null, completed_at: null })) };
    }),
  );
}

export const actionsMockRoutes: MockRoute[] = [
  route('GET', '/workflows', ([, o = '', r = ''], url) => pageOf(localize(workflows, o, r), url, 'workflows')),
  route('GET', '/workflows/([^/]+)', ([, o = '', r = '', id]) => {
    const wf = workflows.find((w) => String(w.id) === id || w.path.endsWith(`/${decodeURIComponent(id ?? '')}`));
    return wf ? json(localize(wf, o, r)) : notFound();
  }),
  route('PUT', '/workflows/([^/]+)/(enable|disable)', ([, , , id, action]) => {
    const wf = workflows.find((w) => String(w.id) === id || w.path.endsWith(`/${decodeURIComponent(id ?? '')}`));
    if (!wf) return notFound();
    wf.state = action === 'enable' ? 'active' : 'disabled_manually';
    return noContent();
  }),
  route('GET', '/workflows/([^/]+)/runs', ([, o = '', r = '', id], url) => {
    const wf = workflows.find((w) => String(w.id) === id || w.path.endsWith(`/${decodeURIComponent(id ?? '')}`));
    if (!wf) return notFound();
    return pageOf(localize(filterRuns(runs.filter((x) => x.workflow_id === wf.id), url), o, r), url, 'workflow_runs');
  }),
  route('GET', '/runs', ([, o = '', r = ''], url) => pageOf(localize(filterRuns(runs, url), o, r), url, 'workflow_runs')),
  route('GET', '/runs/(\\d+)', ([, o = '', r = '', id]) => {
    const run = findRun(id);
    return run ? json(localize(run, o, r)) : notFound();
  }),
  route('DELETE', '/runs/(\\d+)', ([, , , id]) => {
    const i = runs.findIndex((x) => String(x.id) === id);
    if (i < 0) return notFound();
    if (runs[i]?.status !== 'completed') return conflict('Cannot delete a workflow run that is not completed.');
    runs.splice(i, 1);
    return noContent();
  }),
  route('GET', '/runs/(\\d+)/jobs', ([, o = '', r = '', id], url) => {
    const run = findRun(id);
    return run ? pageOf(localize(jobs(run), o, r), url, 'jobs') : notFound();
  }),
  route('GET', '/runs/(\\d+)/artifacts', ([, o = '', r = '', id], url) => {
    const run = findRun(id);
    return run ? pageOf(localize(artifactsFor(run), o, r), url, 'artifacts') : notFound();
  }),
  route('POST', '/runs/(\\d+)/cancel', ([, , , id]) => {
    const run = findRun(id);
    if (!run) return notFound();
    if (run.status === 'completed') return conflict('Cannot cancel a workflow run that is completed.');
    jobOverrides.set(
      run.id,
      jobs(run).map((j) => (j.status === 'completed' ? j : { ...j, status: 'completed', conclusion: 'cancelled', completed_at: new Date().toISOString() })),
    );
    run.status = 'completed';
    run.conclusion = 'cancelled';
    return json({}, 202);
  }),
  route('POST', '/runs/(\\d+)/rerun', ([, , , id]) => {
    const run = findRun(id);
    if (!run) return notFound();
    restart(run, false);
    return json({}, 201);
  }),
  route('POST', '/runs/(\\d+)/rerun-failed-jobs', ([, , , id]) => {
    const run = findRun(id);
    if (!run) return notFound();
    restart(run, true);
    return json({}, 201);
  }),
  route('GET', '/jobs/(\\d+)', ([, o = '', r = '', id]) => {
    const hit = findJob(id);
    return hit ? json(localize(hit.job, o, r)) : notFound();
  }),
  route('GET', '/jobs/(\\d+)/logs', ([, o = '', r = '', id]) => {
    const hit = findJob(id);
    if (!hit) return notFound();
    return json(localize(logFor(hit.job), o, r));
  }),
  route('POST', '/jobs/(\\d+)/rerun', ([, , , id]) => {
    const hit = findJob(id);
    if (!hit) return notFound();
    restart(hit.run, false, hit.job.id);
    return json({}, 201);
  }),
  route('DELETE', '/artifacts/(\\d+)', () => noContent()),
  {
    method: 'GET',
    path: /^\/repos\/([^/]+)\/([^/]+)\/check-runs\/(\d+)\/annotations$/,
    handler: ([, o = '', r = '', id]) => {
      const hit = findJob(id);
      return hit ? json(localize(annotationsFor(hit.job), o, r)) : notFound();
    },
  },
];
