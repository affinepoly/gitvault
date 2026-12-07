/**
 * Run summary (`/{o}/{r}/actions/runs/{id}`), after decoded
 * app/views/actions/workflow_runs/_workflow_overview.html.erb: the summary bar
 * (summary_bar_component.html.erb), the run graph (app/components/actions/graph/*), annotations
 * (annotations_component.html.erb) and artifacts (artifacts_component.html.erb).
 *
 * Changed: the graph is laid out from REST jobs. Stages come from the jobs' `needs` (not in the
 * REST job body; without it all jobs share one stage), matrix expansions (`name (…)`) are grouped
 * like MatrixComponent; zoom/pan controls are not ported (the graph scrolls). Annotations come
 * from `GET .../check-runs/{id}/annotations` per job; artifacts from `.../runs/{id}/artifacts`.
 */
import { imageSrc } from '../../components/safe-url';
import { copyText } from '../../components/copy';
import { AlertIcon, CopyIcon, GitCommitIcon, InfoIcon, PackageIcon, TrashIcon, WorkflowIcon, XCircleIcon } from '@primer/octicons-react';
import { Avatar, BranchName, IconButton, Label, Link } from '@primer/react';
import { RelativeTime } from '../../components/RelativeTime';
import { Blankslate } from '@primer/react/experimental';
import { Fragment, useLayoutEffect, useMemo, useRef, useState } from 'react';
import { Link as RouterLink } from 'react-router-dom';
import { useApi } from '../../app/ApiContext';
import { checkRunId, deleteArtifact, listAnnotations, listRunArtifacts, type Annotation, type Artifact, type Job, type WorkflowRun } from '../../api/actions';
import { StatusIcon } from '../../legacy/actions-run-jobs-list/StatusIcon';
import type { CheckRunConclusion, CheckRunStatus } from '../../legacy/actions-run-jobs-list/types';
import { isNotServed } from '../repo-tabs/Unavailable';
import { aggregateState, annotationsSubtitle, describeTrigger, graphStages, humanSize, statusText, totalDuration, triggerHeader } from './map';
import { preciseDuration } from './log-model';
import { useRunContext } from './RunLayout';
import { useLoad } from './use-load';
import styles from './Actions.module.css';

export function RunSummary() {
  const { run, jobs, owner, repo, canWrite } = useRunContext();
  return (
    <div className="pb-5">
      <SummaryBar run={run} owner={owner} repo={repo} />
      <RunGraph run={run} jobs={jobs} owner={owner} repo={repo} />
      <Annotations jobs={jobs} owner={owner} repo={repo} />
      <Artifacts run={run} owner={owner} repo={repo} canWrite={canWrite} />
    </div>
  );
}

function SummaryBar({ run, owner, repo }: { run: WorkflowRun; owner: string; repo: string }) {
  const { api } = useApi();
  const artifacts = useLoad(() => listRunArtifacts(api, owner, repo, run.id), [api, owner, repo, run.id, run.updated_at]);
  const count = artifacts.data?.total_count ?? 0;
  const actor = run.triggering_actor ?? run.actor;
  const d = describeTrigger(run, owner, repo);
  const sha = run.head_sha.slice(0, 7);
  return (
    <section aria-label="Workflow run summary" className={`${styles.module} px-3 pb-3`}>
      <div className="p-md-1 d-flex flex-wrap">
        <div className="col mt-3 mr-6">
          <span className="mb-1 d-block text-small color-fg-muted">
            {triggerHeader(run)} <RelativeTime datetime={run.run_started_at || run.created_at} tense="past" />
          </span>
          <div className="d-flex flex-wrap flex-items-center color-fg-muted">
            {actor && (
              <RouterLink to={`/${actor.login}`} className="color-fg-default text-semibold mr-1 d-inline-flex flex-items-center" style={{ textDecoration: 'none' }}>
                <Avatar src={imageSrc(actor.avatar_url)} size={16} className="mr-1" alt="" />
                {actor.login}
              </RouterLink>
            )}
            <div className="d-flex flex-items-baseline color-fg-default mr-1">
              {d.action && <span className="mr-1">{d.action}</span>}
              {run.event !== 'push' && d.linkText && d.linkUrl && (
                <Link as={RouterLink} to={d.linkUrl} className="color-fg-default">
                  {d.linkText}
                </Link>
              )}
              <Link as={RouterLink} to={`/${owner}/${repo}/commit/${run.head_sha}`} className="color-fg-default text-small ml-1 d-inline-flex flex-items-center" style={{ gap: 4 }}>
                <GitCommitIcon />
                {sha}
              </Link>
            </div>
            {run.head_branch && run.event !== 'release' && (
              <BranchName as={RouterLink} to={`/${owner}/${repo}/tree/${encodeURIComponent(run.head_branch)}`}>
                {run.head_branch}
              </BranchName>
            )}
          </div>
        </div>
        <div className="col-12 d-md-none mt-2 pt-2 border-bottom" />
        <div className="col mt-3 mr-3 mr-sm-6 ml-lg-3">
          <span className={styles.statLabel}>Status</span>
          <span className={styles.statValue}>{statusText(run)}</span>
        </div>
        <div className="col mt-3 mr-3 mr-sm-6 ml-lg-3">
          <span className={styles.statLabel}>Total duration</span>
          <span className={styles.statValue}>{totalDuration(run)}</span>
        </div>
        <div className="mt-3 ml-lg-3">
          <span className={styles.statLabel}>Artifacts</span>
          {count === 0 ? (
            <span className={styles.statValue}>–</span>
          ) : (
            <a href="#artifacts" className={styles.statValue} onClick={(e) => (e.preventDefault(), document.getElementById('artifacts')?.scrollIntoView({ behavior: 'smooth' }))}>
              {count}
            </a>
          )}
        </div>
      </div>
    </section>
  );
}

const status = (j: Pick<Job, 'status' | 'conclusion'>) => ({ status: j.status as CheckRunStatus, conclusion: (j.conclusion ?? null) as CheckRunConclusion });

interface GraphNode {
  id: number;
  needs?: number[];
  /** One job, or the matrix expansions sharing a base name. */
  jobs: Job[];
  name: string;
}

/** Group matrix expansions (`build (ubuntu)`, `build (macos)`) into one node; `needs` are unioned. */
function graphNodes(jobs: Job[]): GraphNode[] {
  const byName = new Map<string, GraphNode>();
  const nodeOf = new Map<number, number>();
  for (const j of jobs) {
    const base = /^(.*?) \(.+\)$/.exec(j.name)?.[1];
    const key = base ?? `#${j.id}`;
    let node = byName.get(key);
    if (!node) {
      node = { id: j.id, jobs: [], name: base ?? j.name, needs: [] };
      byName.set(key, node);
    }
    node.jobs.push(j);
    nodeOf.set(j.id, node.id);
  }
  const nodes = [...byName.values()];
  for (const n of nodes) {
    const needs = new Set<number>();
    for (const j of n.jobs) for (const x of j.needs ?? []) {
      const target = nodeOf.get(x);
      if (target !== undefined && target !== n.id) needs.add(target);
    }
    n.needs = [...needs];
  }
  return nodes;
}

function RunGraph({ run, jobs, owner, repo }: { run: WorkflowRun; jobs: Job[]; owner: string; repo: string }) {
  const nodes = useMemo(() => graphNodes(jobs), [jobs]);
  const stages = useMemo(() => graphStages(nodes), [nodes]);
  const containerRef = useRef<HTMLDivElement>(null);
  const [paths, setPaths] = useState<{ key: string; d: string; x1: number; y1: number; x2: number; y2: number }[]>([]);
  const [size, setSize] = useState({ w: 0, h: 0 });
  const [expanded, setExpanded] = useState<Set<number>>(new Set());

  useLayoutEffect(() => {
    const el = containerRef.current;
    if (!el) return;
    const measure = () => {
      const box = el.getBoundingClientRect();
      const rect = (id: number) => el.querySelector<HTMLElement>(`[data-node-id="${id}"]`)?.getBoundingClientRect();
      const next: typeof paths = [];
      for (const n of nodes) {
        const to = rect(n.id);
        if (!to) continue;
        for (const from of n.needs ?? []) {
          const f = rect(from);
          if (!f) continue;
          const x1 = f.right - box.left;
          const y1 = f.top - box.top + Math.min(f.height / 2, 22);
          const x2 = to.left - box.left;
          const y2 = to.top - box.top + Math.min(to.height / 2, 22);
          const mid = (x1 + x2) / 2;
          next.push({ key: `${from}-${n.id}`, d: `M ${x1} ${y1} C ${mid} ${y1}, ${mid} ${y2}, ${x2} ${y2}`, x1, y1, x2, y2 });
        }
      }
      setPaths(next);
      setSize({ w: el.scrollWidth, h: el.scrollHeight });
    };
    measure();
    const ro = new ResizeObserver(measure);
    ro.observe(el);
    return () => ro.disconnect();
  }, [nodes, expanded]);

  if (jobs.length === 0) {
    return (
      <div className={`${styles.graph} color-fg-muted`}>
        <Blankslate spacious>
          <Blankslate.Visual>
            <WorkflowIcon size="medium" />
          </Blankslate.Visual>
          <Blankslate.Heading as="h2">This workflow graph cannot be shown</Blankslate.Heading>
          <Blankslate.Description>A graph will be generated the next time this workflow is run.</Blankslate.Description>
        </Blankslate>
      </div>
    );
  }

  const jobHref = (j: Job) => `/${owner}/${repo}/actions/runs/${run.id}/job/${j.id}`;
  const JobCard = ({ j }: { j: Job }) => {
    const timing = j.started_at ? (j.completed_at ? preciseDuration(j.started_at, j.completed_at) : null) : null;
    return (
      <div className={styles.job}>
        <RouterLink className={styles.jobTitle} to={jobHref(j)} title={j.name}>
          <StatusIcon {...status(j)} />
          <span className={styles.jobName}>{j.name}</span>
          {timing && <span className={styles.jobTiming}>{timing}</span>}
          {!timing && j.started_at && j.status === 'in_progress' && (
            <span className={styles.jobTiming}>
              <RelativeTime datetime={j.started_at} format="elapsed" />
            </span>
          )}
        </RouterLink>
      </div>
    );
  };

  return (
    <section aria-label="Workflow run graph" className={styles.graph} tabIndex={0}>
      <div className={styles.graphHeader}>
        <h2 className="h4 d-flex flex-items-center">
          <Link as={RouterLink} to={`/${owner}/${repo}/blob/${encodeURIComponent(run.head_branch ?? run.head_sha)}/${run.path}`} className="color-fg-default">
            {run.path.split('/').pop()}
          </Link>
        </h2>
        <div className="text-small color-fg-muted">on: {run.event}</div>
      </div>
      <div className="px-2 mx-md-1">
        <div ref={containerRef} className={styles.graphStages}>
          <svg className={styles.connectors} width={size.w} height={size.h} aria-hidden="true">
            {paths.map((p) => (
              <Fragment key={p.key}>
                <path className={styles.connector} d={p.d} />
                <circle className={styles.connectorDot} cx={p.x1} cy={p.y1} r={3.5} />
                <circle className={styles.connectorDot} cx={p.x2} cy={p.y2} r={3.5} />
              </Fragment>
            ))}
          </svg>
          {stages.map((stage, i) => (
            <div key={i} className={styles.stage}>
              {stage.map((n) =>
                n.jobs.length === 1 && n.jobs[0]?.name === n.name ? (
                  <div key={n.id} data-node-id={n.id}>
                    <JobCard j={n.jobs[0]} />
                  </div>
                ) : (
                  <div key={n.id} data-node-id={n.id} className={styles.matrix}>
                    <div className={styles.matrixTitle}>Matrix: {n.name}</div>
                    {expanded.has(n.id) ? (
                      <div className={styles.matrixJobs}>
                        {n.jobs.map((j) => (
                          <JobCard key={j.id} j={j} />
                        ))}
                      </div>
                    ) : (
                      <MatrixCollapsed jobs={n.jobs} onExpand={() => setExpanded((s) => new Set(s).add(n.id))} />
                    )}
                  </div>
                ),
              )}
            </div>
          ))}
        </div>
      </div>
    </section>
  );
}

function MatrixCollapsed({ jobs, onExpand }: { jobs: Job[]; onExpand: () => void }) {
  const agg = aggregateState(jobs);
  const completed = jobs.filter((j) => j.status === 'completed').length;
  return (
    <button type="button" className={styles.matrixCollapsed} onClick={onExpand}>
      <span className="d-flex flex-items-center f5">
        <StatusIcon status={agg.status as CheckRunStatus} conclusion={(agg.conclusion ?? null) as CheckRunConclusion} />
        <span className="pl-2 text-semibold color-fg-default">
          {agg.status === 'completed' && completed === jobs.length ? completed : `${completed}/${jobs.length}`} {completed === 1 ? 'job completed' : 'jobs completed'}
        </span>
      </span>
      <span className="mt-2 text-small">Show all jobs</span>
    </button>
  );
}

const LEVEL = {
  failure: { icon: XCircleIcon, cls: 'color-fg-danger', name: 'Error' },
  warning: { icon: AlertIcon, cls: 'color-fg-attention', name: 'Warning' },
  notice: { icon: InfoIcon, cls: 'color-fg-muted', name: 'Notice' },
} as const;

function Annotations({ jobs, owner, repo }: { jobs: Job[]; owner: string; repo: string }) {
  const { api } = useApi();
  const key = jobs.map((j) => `${j.id}:${j.status}`).join(',');
  const state = useLoad(async () => {
    const lists = await Promise.all(
      jobs
        .filter((j) => j.status === 'completed')
        .map(async (j) => {
          try {
            return (await listAnnotations(api, owner, repo, checkRunId(j))).map((a) => ({ a, job: j }));
          } catch (e) {
            if (isNotServed(e)) return [];
            throw e;
          }
        }),
    );
    return lists.flat();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [api, owner, repo, key]);
  const list = state.data ?? [];
  if (list.length === 0) return null;
  return (
    <section aria-label="Annotations" className={`${styles.module} pt-3`}>
      <div className="mt-1 mb-3 px-3">
        <div className="mx-0 mx-md-1">
          <h2 className="text-bold h4">Annotations</h2>
          <div className="color-fg-muted text-small">{annotationsSubtitle(list.map((x) => x.a))}</div>
        </div>
      </div>
      <table className={styles.table}>
        <tbody>
          {list.map(({ a, job }, i) => (
            <AnnotationRow key={i} a={a} job={job} owner={owner} repo={repo} />
          ))}
        </tbody>
      </table>
    </section>
  );
}

function AnnotationRow({ a, job, owner, repo }: { a: Annotation; job: Job; owner: string; repo: string }) {
  const [open, setOpen] = useState(false);
  const lv = LEVEL[a.annotation_level] ?? LEVEL.notice;
  const system = a.path === '.gitvault' || a.path === '.github';
  const name = a.title || job.name;
  const long = a.message.split('\n').length > 3 || a.message.length > 300;
  const href = system ? `/${owner}/${repo}/actions/runs/${job.run_id}/job/${job.id}` : `/${owner}/${repo}/blob/${job.head_sha}/${a.path}#L${a.start_line}`;
  return (
    <tr>
      <td className="pr-3">
        <div className="d-flex">
          <div>
            <lv.icon className={lv.cls} aria-label={lv.name} />
          </div>
          <div className="ml-1 overflow-hidden">
            <RouterLink className="d-block color-fg-default" style={{ textDecoration: 'none' }} to={href}>
              <strong>
                {name}
                {!system && ': '}
              </strong>
              {!system && `${a.path}#L${a.start_line}`}
            </RouterLink>
            <div className="color-fg-muted">
              <div className={`${styles.annotationMessage} ${open ? '' : styles.annotationContracted}`}>{a.message}</div>
              {long && (
                <Link as="button" type="button" className="text-normal" onClick={() => setOpen((o) => !o)}>
                  {open ? 'Show less' : 'Show more'}
                </Link>
              )}
            </div>
          </div>
        </div>
      </td>
    </tr>
  );
}

function Artifacts({ run, owner, repo, canWrite }: { run: WorkflowRun; owner: string; repo: string; canWrite: boolean }) {
  const { api } = useApi();
  const [removed, setRemoved] = useState<Set<number>>(new Set());
  const state = useLoad(() => listRunArtifacts(api, owner, repo, run.id), [api, owner, repo, run.id, run.updated_at]);
  const artifacts = (state.data?.artifacts ?? []).filter((a) => !removed.has(a.id));
  if (artifacts.length === 0) return null;
  return (
    <section aria-label="Artifacts" id="artifacts" className={`${styles.module} pt-3`}>
      <div className="mt-1 mb-3 px-3">
        <div className="mx-0 mx-md-1">
          <h2 className="text-bold h4">Artifacts</h2>
          <div className="color-fg-muted text-small">Produced during runtime</div>
        </div>
      </div>
      <table className={styles.table}>
        <thead>
          <tr>
            <th style={{ width: '40%' }}>Name</th>
            <th style={{ width: '15%' }}>Size</th>
            <th style={{ width: '33%' }}>Digest</th>
            <th style={{ width: '12%' }} />
          </tr>
        </thead>
        <tbody>
          {artifacts.map((a) => (
            <ArtifactRow key={a.id} a={a} canWrite={canWrite} onDelete={async () => {
              await deleteArtifact(api, owner, repo, a.id);
              setRemoved((s) => new Set(s).add(a.id));
            }} />
          ))}
        </tbody>
      </table>
    </section>
  );
}

function ArtifactRow({ a, canWrite, onDelete }: { a: Artifact; canWrite: boolean; onDelete: () => Promise<void> }) {
  const [busy, setBusy] = useState(false);
  return (
    <tr data-artifact-id={a.id}>
      <td>
        <div className="d-flex flex-items-center">
          <span className="mr-2 d-flex">
            <PackageIcon className="color-fg-muted" />
          </span>
          <div className="flex-auto min-width-0">
            {a.expired ? (
              <>
                <span className="text-bold color-fg-muted mr-2" style={{ wordBreak: 'break-word' }}>
                  {a.name}
                </span>
                <Label variant="secondary">Expired</Label>
              </>
            ) : (
              <Link className="text-bold color-fg-default" style={{ wordBreak: 'break-word' }} href={a.archive_download_url} target="_blank" rel="noopener noreferrer" aria-label={`Download ${a.name} (opens in a new tab)`}>
                {a.name}
              </Link>
            )}
          </div>
        </div>
      </td>
      <td className={a.expired ? 'color-fg-muted' : undefined}>{humanSize(a.size_in_bytes)}</td>
      <td>
        {a.digest && (
          <div className="d-flex flex-items-center">
            <code style={{ whiteSpace: 'nowrap', overflow: 'hidden', textOverflow: 'ellipsis', maxWidth: '100%' }}>{a.digest}</code>
            <IconButton icon={CopyIcon} variant="invisible" size="small" aria-label="Copy artifact digest" className="ml-2" onClick={() => void copyText(a.digest ?? '')} />
          </div>
        )}
      </td>
      <td className="text-right">
        {canWrite && !a.expired && (
          <IconButton
            icon={TrashIcon}
            variant="invisible"
            size="small"
            aria-label={`Remove artifact ${a.name}`}
            disabled={busy}
            onClick={async () => {
              if (!window.confirm('Are you sure you want to delete this artifact?')) return;
              setBusy(true);
              try {
                await onDelete();
              } finally {
                setBusy(false);
              }
            }}
          />
        )}
      </td>
    </tr>
  );
}


