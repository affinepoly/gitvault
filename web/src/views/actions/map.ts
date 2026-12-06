/**
 * REST → legacy view models for the ported Actions components.
 *
 * The legacy runs list got its rows from the Rails presenter behind
 * `lib/proto/actions/v1/workflow_runs_route.proto` (fields mirrored in
 * src/legacy/actions-workflows/workflow-runs-route.ts). The trigger description follows
 * decoded `app/components/actions/workflow_run_item_component.html.erb` and the timing follows
 * `workflow_run_item/timing_component.html.erb` (`precise_duration`, or the humanized state).
 */
import type { Job, RunConclusion, RunStatus, Workflow as RestWorkflow, WorkflowRun as RestRun } from '../../api/actions';
import type { CheckRunConclusion, CheckRunData, CheckRunStatus, JobGroup } from '../../legacy/actions-run-jobs-list/types';
import {
  WorkflowRunActorType,
  WorkflowRunConclusion,
  WorkflowRunStatus,
  WorkflowRunTimingKind,
  type WorkflowRun,
} from '../../legacy/actions-workflows/workflow-runs-route';
import type { Workflow } from '../../legacy/actions-workflows/views/models';
import { preciseDuration } from './log-model';

const STATUS: Record<RunStatus, WorkflowRunStatus> = {
  requested: WorkflowRunStatus.REQUESTED,
  pending: WorkflowRunStatus.PENDING,
  waiting: WorkflowRunStatus.WAITING,
  queued: WorkflowRunStatus.QUEUED,
  in_progress: WorkflowRunStatus.IN_PROGRESS,
  completed: WorkflowRunStatus.COMPLETED,
};

const CONCLUSION: Record<RunConclusion, WorkflowRunConclusion> = {
  neutral: WorkflowRunConclusion.NEUTRAL,
  success: WorkflowRunConclusion.SUCCESS,
  failure: WorkflowRunConclusion.FAILURE,
  cancelled: WorkflowRunConclusion.CANCELLED,
  action_required: WorkflowRunConclusion.ACTION_REQUIRED,
  timed_out: WorkflowRunConclusion.TIMED_OUT,
  skipped: WorkflowRunConclusion.SKIPPED,
  stale: WorkflowRunConclusion.STALE,
  startup_failure: WorkflowRunConclusion.STARTUP_FAILURE,
};

export const toWorkflow = (w: RestWorkflow): Workflow => ({ id: w.id, name: w.name, path: w.path, state: w.state });

/** Rails `String#humanize`: `in_progress` → `In progress`. */
export const humanize = (s: string) => {
  const t = s.replace(/_/g, ' ');
  return t.charAt(0).toUpperCase() + t.slice(1);
};

function isBot(login: string | undefined, type: string | undefined) {
  return type === 'Bot' || Boolean(login?.endsWith('[bot]'));
}

interface Description {
  primaryText: string;
  linkText?: string;
  linkUrl?: string;
  action: string;
}

/** Trigger sentence of a run (`Commit abc1234 pushed`, `Pull request #12 opened`, `Scheduled`, ...). */
export function describeTrigger(run: Pick<RestRun, 'event' | 'head_sha' | 'head_branch' | 'pull_requests'>, owner: string, repo: string): Description {
  const repoPath = `/${owner}/${repo}`;
  const pr = run.pull_requests[0];
  switch (run.event) {
    case 'push':
      return { primaryText: 'Commit', linkText: run.head_sha.slice(0, 7), linkUrl: `${repoPath}/commit/${run.head_sha}`, action: 'pushed' };
    case 'pull_request':
    case 'pull_request_target':
      return pr
        ? { primaryText: 'Pull request', linkText: `#${pr.number}`, linkUrl: `${repoPath}/pull/${pr.number}`, action: 'opened' }
        : { primaryText: 'Pull request', action: 'opened' };
    case 'release':
      return { primaryText: 'Release', linkText: run.head_branch ?? undefined, linkUrl: run.head_branch ? `${repoPath}/releases/tag/${encodeURIComponent(run.head_branch)}` : undefined, action: 'published' };
    case 'schedule':
      return { primaryText: 'Scheduled', action: '' };
    case 'merge_group':
      return { primaryText: 'Merge group checks requested', action: '' };
    case 'repository_dispatch':
      return { primaryText: 'Repository dispatch', action: 'triggered' };
    case 'workflow_dispatch':
      return { primaryText: 'Manually run', action: '' };
    case 'deployment':
      return { primaryText: 'Deployment', action: 'created' };
    case 'issues':
      return { primaryText: 'Issue', action: 'opened' };
    case 'issue_comment':
      return { primaryText: 'Issue comment', action: 'created' };
    default:
      return { primaryText: humanize(run.event), action: 'triggered' };
  }
}

/** Duration shown in the runs list: `precise_duration`, or the humanized state when there is none. */
export function runTiming(run: Pick<RestRun, 'status' | 'conclusion' | 'run_started_at' | 'updated_at'>): { kind: WorkflowRunTimingKind; text: string } {
  const start = Date.parse(run.run_started_at);
  const end = Date.parse(run.updated_at);
  if (run.status !== 'completed' || !(end > start)) {
    return { kind: WorkflowRunTimingKind.IN_PROGRESS, text: humanize(run.conclusion ?? run.status) };
  }
  return { kind: WorkflowRunTimingKind.DURATION, text: preciseDuration(run.run_started_at, run.updated_at) };
}

function protoTimestamp(iso: string) {
  const ms = Date.parse(iso);
  return { seconds: BigInt(Math.floor(ms / 1000)), nanos: (ms % 1000) * 1e6 };
}

/** One runs-list row. `now` is injectable for tests. */
export function toRunViewModel(run: RestRun, owner: string, repo: string, opts: { canWrite: boolean; now?: Date } = { canWrite: false }): WorkflowRun {
  const now = opts.now ?? new Date();
  const created = new Date(run.created_at);
  const repoPath = `/${owner}/${repo}`;
  const d = describeTrigger(run, owner, repo);
  const actor = run.triggering_actor ?? run.actor;
  const pr = run.pull_requests[0];
  const branchRelevant = run.event !== 'release' && run.head_branch;
  return {
    id: BigInt(run.id),
    runNumber: run.run_number,
    name: run.name,
    title: run.display_title,
    workflowName: run.name,
    runUrl: `${repoPath}/actions/runs/${run.id}`,
    state: { status: STATUS[run.status] ?? WorkflowRunStatus.UNSPECIFIED, conclusion: run.conclusion ? CONCLUSION[run.conclusion] : WorkflowRunConclusion.UNSPECIFIED },
    description: {
      primaryText: d.primaryText,
      linkText: d.linkText,
      linkUrl: d.linkUrl,
      action: d.action,
      showActor: Boolean(actor),
      actorName: actor?.login,
      actorUrl: actor ? `/${actor.login}` : undefined,
      actorType: isBot(actor?.login, actor?.type) ? WorkflowRunActorType.BOT : WorkflowRunActorType.USER,
    },
    branch: branchRelevant ? { name: run.head_branch as string, title: `${owner}/${repo}:${run.head_branch}`, url: `${repoPath}/tree/${encodeURIComponent(run.head_branch as string)}` } : undefined,
    createdAt: {
      timestamp: protoTimestamp(run.created_at),
      isToday: created.toDateString() === now.toDateString(),
      isCurrentYear: created.getFullYear() === now.getFullYear(),
    },
    timing: runTiming(run),
    actions: {
      cancelUrl: opts.canWrite && run.status !== 'completed' ? `/repos/${owner}/${repo}/actions/runs/${run.id}/cancel` : undefined,
      workflowFileUrl: `${repoPath}/blob/${encodeURIComponent(run.head_branch ?? run.head_sha)}/${run.path}`,
      deleteUrl: opts.canWrite && run.status === 'completed' ? `/repos/${owner}/${repo}/actions/runs/${run.id}` : undefined,
      pullRequestUrl: pr ? `${repoPath}/pull/${pr.number}` : undefined,
      pullRequestLabel: pr ? `View #${pr.number}` : undefined,
    },
  };
}

const JOB_STATUS: Record<RunStatus, CheckRunStatus> = {
  requested: 'requested',
  pending: 'pending',
  waiting: 'waiting',
  queued: 'queued',
  in_progress: 'in_progress',
  completed: 'completed',
};

export function toCheckRunData(job: Job, owner: string, repo: string, canWrite: boolean): CheckRunData {
  return {
    id: job.id,
    jobId: job.id,
    displayName: job.name,
    href: `/${owner}/${repo}/actions/runs/${job.run_id}/job/${job.id}`,
    status: JOB_STATUS[job.status] ?? 'queued',
    conclusion: (job.conclusion ?? null) as CheckRunConclusion,
    showRerunButton: canWrite && job.status === 'completed',
  };
}

/**
 * Job groups of the run sidebar. Matrix jobs (`build (ubuntu-latest)`, `build (macos-latest)`) are
 * nested under their base name, as the legacy NavigationComponent grouped matrix expansions.
 */
export function toJobGroups(jobs: Job[], owner: string, repo: string, canWrite: boolean): JobGroup[] {
  const order: string[] = [];
  const byBase = new Map<string, Job[]>();
  for (const job of jobs) {
    const m = /^(.*?) \(.+\)$/.exec(job.name);
    const key = m?.[1] ?? job.name;
    if (!byBase.has(key)) {
      order.push(key);
      byBase.set(key, []);
    }
    byBase.get(key)?.push(job);
  }
  return order.map((name) => {
    const list = byBase.get(name) ?? [];
    const data = list.map((j) => toCheckRunData(j, owner, repo, canWrite));
    const nested = list.length > 1 || (list[0] && list[0].name !== name);
    if (!nested) return { name, nonNested: { jobs: data } };
    const agg = aggregateState(list);
    return { name, nested: { status: JOB_STATUS[agg.status], conclusion: (agg.conclusion ?? null) as CheckRunConclusion, jobs: data } };
  });
}

/** Combined state of several jobs (first non-completed status wins; then the worst conclusion). */
export function aggregateState(list: Pick<Job, 'status' | 'conclusion'>[]): { status: RunStatus; conclusion: RunConclusion | null } {
  const running = list.find((j) => j.status === 'in_progress') ?? list.find((j) => j.status !== 'completed');
  if (running) return { status: running.status, conclusion: null };
  const rank: RunConclusion[] = ['failure', 'timed_out', 'startup_failure', 'cancelled', 'action_required', 'stale', 'neutral', 'success', 'skipped'];
  let best: RunConclusion | null = null;
  for (const j of list) {
    if (!j.conclusion) continue;
    if (best === null || rank.indexOf(j.conclusion) < rank.indexOf(best)) best = j.conclusion;
  }
  return { status: 'completed', conclusion: best };
}

/**
 * Columns of the run graph: jobs ordered by dependency depth (`needs`). Jobs without `needs`
 * information all land in the first column, as the legacy graph did for a flat workflow.
 */
export function graphStages<T extends Pick<Job, 'id' | 'needs'>>(jobs: T[]): T[][] {
  const byId = new Map(jobs.map((j) => [j.id, j]));
  const depth = new Map<number, number>();
  const visiting = new Set<number>();
  const depthOf = (j: T): number => {
    const known = depth.get(j.id);
    if (known !== undefined) return known;
    if (visiting.has(j.id)) return 0; // cycle guard
    visiting.add(j.id);
    let d = 0;
    for (const n of j.needs ?? []) {
      const dep = byId.get(n);
      if (dep) d = Math.max(d, depthOf(dep) + 1);
    }
    visiting.delete(j.id);
    depth.set(j.id, d);
    return d;
  };
  const stages: T[][] = [];
  for (const j of jobs) {
    const d = depthOf(j);
    (stages[d] ??= []).push(j);
  }
  const out = stages.filter((s) => s && s.length > 0);
  // Order each later stage by the mean row of its dependencies, so connectors cross less.
  const row = new Map<number, number>();
  out[0]?.forEach((j, i) => row.set(j.id, i));
  for (let s = 1; s < out.length; s++) {
    const stage = out[s] as T[];
    const key = (j: T) => {
      const rows = (j.needs ?? []).map((n) => row.get(n)).filter((r): r is number => r !== undefined);
      return rows.length ? rows.reduce((a, b) => a + b, 0) / rows.length : Number.MAX_SAFE_INTEGER;
    };
    const sorted = stage.map((j, i) => ({ j, i, k: key(j) })).sort((a, b) => a.k - b.k || a.i - b.i).map((x) => x.j);
    out[s] = sorted;
    sorted.forEach((j, i) => row.set(j.id, i));
  }
  return out;
}

/** Legacy `number_to_human_size` as used in the artifacts table (`184 KB`, `2.68 MB`). */
export function humanSize(bytes: number): string {
  if (bytes < 1024) return `${bytes} ${bytes === 1 ? 'Byte' : 'Bytes'}`;
  const units = ['KB', 'MB', 'GB', 'TB'];
  let v = bytes / 1024;
  let i = 0;
  while (v >= 1024 && i < units.length - 1) {
    v /= 1024;
    i += 1;
  }
  const digits = v >= 100 ? 0 : v >= 10 ? 1 : 2;
  return `${Number(v.toFixed(digits))} ${units[i]}`;
}

/** `SummaryBarComponent#workflow_run_trigger_header`. */
export function triggerHeader(run: Pick<RestRun, 'event' | 'run_attempt'>): string {
  if (run.run_attempt > 1) return 'Re-run triggered';
  switch (run.event) {
    case 'issues':
    case 'issue_comment':
      return 'Triggered via issue';
    case 'pull_request':
    case 'pull_request_target':
      return 'Triggered via pull request';
    case 'release':
      return 'Triggered via release';
    case 'deployment':
      return 'Triggered via deployment';
    case 'schedule':
      return 'Triggered via schedule';
    case 'workflow_dispatch':
      return 'Manually triggered';
    case 'push':
      return 'Triggered via push';
    default:
      return run.event ? `Triggered via ${humanize(run.event).toLowerCase()}` : 'Triggered';
  }
}

/** `SummaryBarComponent#workflow_run_status_text` (pending reads as waiting). */
export function statusText(s: Pick<RestRun, 'status' | 'conclusion'>): string {
  return humanize(s.conclusion ?? (s.status === 'pending' ? 'waiting' : s.status));
}

/** `SummaryBarComponent#workflow_run_total_duration`: en dash while there is no duration. */
export function totalDuration(run: Pick<RestRun, 'status' | 'conclusion' | 'run_started_at' | 'updated_at'>, now = Date.now()): string {
  if (run.conclusion === 'startup_failure') return '–';
  const start = Date.parse(run.run_started_at);
  const end = run.status === 'completed' ? Date.parse(run.updated_at) : now;
  if (!(end - start >= 1000)) return '–';
  return preciseDuration(new Date(start).toISOString(), new Date(end).toISOString());
}

/** `AnnotationsComponent#subtitle`: "2 errors and 1 warning". */
export function annotationsSubtitle(list: readonly { annotation_level: string }[]): string {
  const count = (l: string) => list.filter((a) => a.annotation_level === l).length;
  const parts: string[] = [];
  const e = count('failure');
  const w = count('warning');
  const n = count('notice');
  if (e) parts.push(`${e} ${e === 1 ? 'error' : 'errors'}`);
  if (w) parts.push(`${w} ${w === 1 ? 'warning' : 'warnings'}`);
  if (n) parts.push(`${n} ${n === 1 ? 'notice' : 'notices'}`);
  if (parts.length <= 1) return parts.join('');
  return `${parts.slice(0, -1).join(', ')} and ${parts[parts.length - 1]}`;
}
