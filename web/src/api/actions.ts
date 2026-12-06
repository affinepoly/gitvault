/**
 * Typed client for the GitHub-Actions-compatible REST endpoints of
 * crates/api/gitvault-api-actions (workflows, runs, jobs, artifacts) and the
 * check-run annotations of crates/api/gitvault-api-checks. Shapes follow the
 * legacy serializers (`workflow_runs_dependency.rb`, `jobs_dependency.rb`,
 * `artifacts_dependency.rb`) as reproduced by the Rust bodies (`runs.rs`,
 * `workflows.rs`).
 *
 * GETs go through the cached `Client`; writes use `send` (which drops the
 * cache). Per-job logs are plain text (`GET .../actions/jobs/{id}/logs`).
 */
import { ApiError, errorFromBody, parseRateLimit, type Client } from './client';
import { qs, repoBase, send } from './http';

export type RunStatus = 'requested' | 'queued' | 'pending' | 'waiting' | 'in_progress' | 'completed';
export type RunConclusion = 'success' | 'failure' | 'neutral' | 'cancelled' | 'skipped' | 'timed_out' | 'action_required' | 'stale' | 'startup_failure';

export interface ActionsUser {
  login: string;
  id: number;
  avatar_url?: string;
  html_url?: string;
  type?: string;
}

export interface Workflow {
  id: number;
  node_id: string;
  name: string;
  path: string;
  state: 'active' | 'disabled_manually' | 'disabled_inactivity' | 'disabled_fork' | 'deleted' | string;
  created_at: string;
  updated_at: string;
  url: string;
  html_url: string;
  badge_url: string;
}

export interface WorkflowRun {
  id: number;
  name: string;
  node_id: string;
  head_branch: string | null;
  head_sha: string;
  path: string;
  display_title: string;
  run_number: number;
  event: string;
  status: RunStatus;
  conclusion: RunConclusion | null;
  workflow_id: number;
  check_suite_id: number;
  url: string;
  html_url: string;
  pull_requests: { number: number; head?: { ref: string }; base?: { ref: string } }[];
  created_at: string;
  updated_at: string;
  actor: ActionsUser | null;
  triggering_actor?: ActionsUser | null;
  run_attempt: number;
  run_started_at: string;
  jobs_url: string;
  logs_url: string;
  artifacts_url: string;
  cancel_url: string;
  rerun_url: string;
  previous_attempt_url: string | null;
  workflow_url: string;
  head_commit: { id: string; message: string; timestamp?: string; author?: { name: string; email?: string } } | null;
}

export interface JobStep {
  name: string;
  status: RunStatus;
  conclusion: RunConclusion | null;
  number: number;
  started_at: string | null;
  completed_at: string | null;
}

export interface Job {
  id: number;
  run_id: number;
  workflow_name: string;
  head_branch: string | null;
  run_url: string;
  run_attempt: number;
  node_id: string;
  head_sha: string;
  url: string;
  html_url: string;
  status: RunStatus;
  conclusion: RunConclusion | null;
  created_at: string;
  started_at: string | null;
  completed_at: string | null;
  name: string;
  steps: JobStep[];
  check_run_url: string;
  labels: string[];
  runner_id: number | null;
  runner_name: string | null;
  runner_group_id: number | null;
  runner_group_name: string | null;
  /**
   * Job ids this job waits for. Not part of the REST body (the legacy graph came from the
   * parsed workflow file); used by the run graph when present, otherwise jobs share one stage.
   */
  needs?: number[];
}

export interface Artifact {
  id: number;
  node_id: string;
  name: string;
  size_in_bytes: number;
  url: string;
  archive_download_url: string;
  expired: boolean;
  digest: string | null;
  created_at: string;
  updated_at: string;
  expires_at: string;
}

/** `check_annotation_hash` (checks API). */
export interface Annotation {
  path: string;
  start_line: number;
  end_line: number;
  start_column: number | null;
  end_column: number | null;
  annotation_level: 'notice' | 'warning' | 'failure';
  title: string | null;
  message: string;
  raw_details: string | null;
}

export interface RunListParams {
  workflow?: string | number;
  branch?: string;
  event?: string;
  status?: string;
  actor?: string;
  created?: string;
  page?: number;
  per_page?: number;
}

const base = (owner: string, repo: string) => `${repoBase(owner, repo)}/actions`;

export async function listWorkflows(api: Client, owner: string, repo: string, page = 1, perPage = 100): Promise<{ total_count: number; workflows: Workflow[] }> {
  return api.get(`${base(owner, repo)}/workflows${qs({ page, per_page: perPage })}`);
}

export function getWorkflow(api: Client, owner: string, repo: string, idOrFile: string | number): Promise<Workflow> {
  return api.get(`${base(owner, repo)}/workflows/${encodeURIComponent(String(idOrFile))}`);
}

export function listRuns(api: Client, owner: string, repo: string, p: RunListParams = {}): Promise<{ total_count: number; workflow_runs: WorkflowRun[] }> {
  const { workflow, ...rest } = p;
  const path = workflow !== undefined ? `${base(owner, repo)}/workflows/${encodeURIComponent(String(workflow))}/runs` : `${base(owner, repo)}/runs`;
  return api.get(path + qs({ ...rest }));
}

export const getRun = (api: Client, owner: string, repo: string, runId: number | string): Promise<WorkflowRun> =>
  api.get(`${base(owner, repo)}/runs/${encodeURIComponent(String(runId))}`);

export const listJobs = (api: Client, owner: string, repo: string, runId: number | string): Promise<{ total_count: number; jobs: Job[] }> =>
  api.get(`${base(owner, repo)}/runs/${encodeURIComponent(String(runId))}/jobs?per_page=100`);

export const getJob = (api: Client, owner: string, repo: string, jobId: number | string): Promise<Job> =>
  api.get(`${base(owner, repo)}/jobs/${encodeURIComponent(String(jobId))}`);

export const listRunArtifacts = (api: Client, owner: string, repo: string, runId: number | string): Promise<{ total_count: number; artifacts: Artifact[] }> =>
  api.get(`${base(owner, repo)}/runs/${encodeURIComponent(String(runId))}/artifacts?per_page=100`);

/** Check-run id of a job, from its `check_run_url` (`.../check-runs/{id}`), falling back to the job id. */
export function checkRunId(job: Pick<Job, 'id' | 'check_run_url'>): number {
  const m = /\/check-runs\/(\d+)$/.exec(job.check_run_url ?? '');
  return m ? Number(m[1]) : job.id;
}

export const listAnnotations = (api: Client, owner: string, repo: string, checkRun: number): Promise<Annotation[]> =>
  api.get(`${repoBase(owner, repo)}/check-runs/${checkRun}/annotations?per_page=100`);

/**
 * Plain-text log of one job (`GET .../actions/jobs/{id}/logs`). Not cached: logs of running jobs
 * change. A JSON string body (the dev mock layer only speaks JSON) is accepted as well.
 */
export async function jobLogs(api: Client, owner: string, repo: string, jobId: number | string): Promise<string> {
  const headers: Record<string, string> = { Accept: 'text/plain, application/json' };
  const t = api.getToken();
  if (t) headers.Authorization = `token ${t}`;
  let res: Response;
  try {
    res = await api.fetchImpl(`${api.base}${base(owner, repo)}/jobs/${encodeURIComponent(String(jobId))}/logs`, { headers, cache: 'no-cache' });
  } catch (e) {
    throw new ApiError(0, `Network error: ${e instanceof Error ? e.message : String(e)}`, undefined);
  }
  const rl = parseRateLimit(res.headers);
  if (rl.limit !== null || rl.remaining !== null) api.onRateLimit(rl);
  const text = await res.text();
  if (!res.ok) {
    const err = errorFromBody(res.status, text);
    if (res.status === 401) api.onUnauthorized(err);
    throw err;
  }
  if ((res.headers.get('Content-Type') ?? '').includes('json')) {
    try {
      const v: unknown = JSON.parse(text);
      if (typeof v === 'string') return v;
    } catch {
      /* fall through: treat as text */
    }
  }
  return text;
}

const runPath = (owner: string, repo: string, runId: number | string) => `${base(owner, repo)}/runs/${encodeURIComponent(String(runId))}`;

export const cancelRun = (api: Client, owner: string, repo: string, runId: number | string) => send(api, 'POST', `${runPath(owner, repo, runId)}/cancel`);
export const rerunRun = (api: Client, owner: string, repo: string, runId: number | string, enableDebugLogging = false) =>
  send(api, 'POST', `${runPath(owner, repo, runId)}/rerun`, { enable_debug_logging: enableDebugLogging });
export const rerunFailedJobs = (api: Client, owner: string, repo: string, runId: number | string, enableDebugLogging = false) =>
  send(api, 'POST', `${runPath(owner, repo, runId)}/rerun-failed-jobs`, { enable_debug_logging: enableDebugLogging });
export const rerunJob = (api: Client, owner: string, repo: string, jobId: number | string, enableDebugLogging = false) =>
  send(api, 'POST', `${base(owner, repo)}/jobs/${encodeURIComponent(String(jobId))}/rerun`, { enable_debug_logging: enableDebugLogging });
export const deleteRun = (api: Client, owner: string, repo: string, runId: number | string) => send(api, 'DELETE', runPath(owner, repo, runId));
export const deleteArtifact = (api: Client, owner: string, repo: string, artifactId: number) =>
  send(api, 'DELETE', `${base(owner, repo)}/artifacts/${artifactId}`);
export const disableWorkflow = (api: Client, owner: string, repo: string, workflowId: number) =>
  send(api, 'PUT', `${base(owner, repo)}/workflows/${workflowId}/disable`);
export const enableWorkflow = (api: Client, owner: string, repo: string, workflowId: number) =>
  send(api, 'PUT', `${base(owner, repo)}/workflows/${workflowId}/enable`);

/** Qualifiers of the legacy runs filter (`workflow:`, `event:`, `is:`/`status:`, `branch:`, `actor:`, `created:`). */
export interface RunsQuery {
  workflow?: string;
  event?: string;
  status?: string;
  branch?: string;
  actor?: string;
  created?: string;
  /** Words without a qualifier (matched against run titles on the loaded page). */
  text: string;
}

const QUALIFIERS = { workflow: 'workflow', event: 'event', is: 'status', status: 'status', branch: 'branch', actor: 'actor', created: 'created' } as const;

/** Parse a runs filter string. Values may be quoted (`workflow:"CI build"`); unknown qualifiers stay in the text. */
export function parseRunsQuery(raw: string): RunsQuery {
  const out: RunsQuery = { text: '' };
  const words: string[] = [];
  const re = /(\w+):(?:"([^"]*)"|(\S+))|"([^"]*)"|(\S+)/g;
  for (const m of raw.matchAll(re)) {
    const key = m[1]?.toLowerCase();
    const value = m[2] ?? m[3];
    if (key && value !== undefined && key in QUALIFIERS) {
      out[QUALIFIERS[key as keyof typeof QUALIFIERS]] = value;
    } else {
      words.push(m[0]);
    }
  }
  out.text = words.join(' ');
  return out;
}

/** REST list parameters for a parsed query; `status` maps legacy `is:` values onto the REST `status` filter. */
export function runsQueryParams(q: RunsQuery): Omit<RunListParams, 'workflow' | 'page' | 'per_page'> {
  return { branch: q.branch, event: q.event, status: q.status, actor: q.actor, created: q.created };
}
