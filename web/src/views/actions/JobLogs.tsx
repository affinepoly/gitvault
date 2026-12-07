/**
 * Job logs (`/{o}/{r}/actions/runs/{id}/job/{jobId}`), after decoded
 * app/views/checks/_checks_steps_container.html.erb (CheckRun header: job name, "succeeded /
 * failed … in …" line, "Search logs", re-run job button, gear menu with "Show timestamps",
 * "Show full screen" and "View raw logs") and app/assets/modules/gitvault/workflow-runs/check-step.ts
 * (one collapsible step per row: chevron, status icon, name, precise duration; the failed step
 * opens by default). Lines are numbered per step and link to `#step:line`, `##[group]` blocks
 * collapse, `##[error]` / `##[warning]` / `##[command]` lines are styled, ANSI colours are
 * rendered from the ported parser (log-model.ts, ansi.ts) as React text — never as HTML.
 *
 * Changed: REST serves one log per job (`GET .../actions/jobs/{id}/logs`), split into steps by
 * timestamp; logs are fetched once (and every 5 s while the job runs) instead of streamed.
 */
import { ChevronDownIcon, ChevronRightIcon, ChevronUpIcon, GearIcon, SearchIcon, SyncIcon } from '@primer/octicons-react';
import { ActionList, ActionMenu, IconButton, TextInput } from '@primer/react';
import { RelativeTime } from '../../components/RelativeTime';
import { Blankslate } from '@primer/react/experimental';
import { clsx } from 'clsx';
import { memo, useEffect, useMemo, useState, type ReactElement } from 'react';
import { useLocation, useParams, useSearchParams } from 'react-router-dom';
import { useApi } from '../../app/ApiContext';
import { jobLogs, type Job, type JobStep } from '../../api/actions';
import { StatusIcon } from '../../legacy/actions-run-jobs-list/StatusIcon';
import type { CheckRunConclusion, CheckRunStatus } from '../../legacy/actions-run-jobs-list/types';
import { NodeType } from '../../legacy/workflow-run-logs/parser-types';
import { isNotServed } from '../repo-tabs/Unavailable';
import { ansiInlineStyle } from './ansi';
import { buildStepLog, lineRuns, preciseDuration, splitJobLog, stepToExpand, type LogItem, type LogLine } from './log-model';
import { useRunContext } from './RunLayout';
import { useLoad } from './use-load';
import styles from './Actions.module.css';

const POLL_MS = 5000;

/** `checks/_checks_header`: "succeeded 3 minutes ago in 1m 12s". */
function JobHeaderLine({ job }: { job: Job }) {
  if (job.status !== 'completed') {
    if (job.started_at)
      return (
        <span className="text-small color-fg-muted">
          Started <RelativeTime datetime={job.started_at} />
        </span>
      );
    return <span className="text-small color-fg-muted">{job.status === 'waiting' ? 'Waiting' : 'Queued'}</span>;
  }
  const verb: Record<string, string> = {
    success: 'succeeded',
    failure: 'failed',
    cancelled: 'was cancelled',
    skipped: 'was skipped',
    timed_out: 'timed out',
    neutral: 'completed',
    action_required: 'requires action',
  };
  return (
    <span className="text-small color-fg-muted">
      {verb[job.conclusion ?? ''] ?? 'completed'} {job.completed_at && <RelativeTime datetime={job.completed_at} />}
      {job.started_at && job.completed_at && ` in ${preciseDuration(job.started_at, job.completed_at)}`}
    </span>
  );
}

export function JobLogs() {
  const { api } = useApi();
  const { jobId = '' } = useParams();
  const { jobs, owner, repo, canWrite, rerunJob } = useRunContext();
  const job = jobs.find((j) => String(j.id) === jobId);
  const running = job ? job.status !== 'completed' : false;
  const [timestamps, setTimestamps] = useState(false);
  const [fullscreen, setFullscreen] = useState(false);
  const [query, setQuery] = useState('');
  const [hit, setHit] = useState(0);
  const { pathname } = useLocation();
  const [searchParams, setSearchParams] = useSearchParams();
  // Selected line `?l=step:line` (legacy `#step:4:12`; the hash router cannot carry a second `#`).
  const selected = searchParams.get('l') ?? undefined;
  const select = (key: string) => setSearchParams((sp) => (sp.set('l', key), sp), { replace: true });

  const log = useLoad(
    async () => {
      if (!job || !job.started_at) return null;
      try {
        return await jobLogs(api, owner, repo, job.id);
      } catch (e) {
        if (isNotServed(e)) return undefined;
        throw e;
      }
    },
    [api, owner, repo, jobId, job?.status, job?.run_attempt],
    running ? POLL_MS : undefined,
  );

  const perStep = useMemo(() => (typeof log.data === 'string' && job ? splitJobLog(log.data, job.steps) : new Map<number, string[]>()), [log.data, job]);

  useEffect(() => {
    if (!fullscreen) return;
    const onKey = (e: KeyboardEvent) => e.key === 'Escape' && setFullscreen(false);
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [fullscreen]);

  if (!job) return <div className="color-fg-muted p-3">This job does not exist in this run.</div>;

  // Search: line keys (`step:line`) whose text contains the query.
  const matches: string[] = [];
  const q = query.trim().toLowerCase();
  const steps = job.steps.length ? job.steps : [{ name: job.name, number: 0, status: job.status, conclusion: job.conclusion, started_at: job.started_at, completed_at: job.completed_at } as JobStep];
  const parsed = new Map<number, LogItem[]>();
  for (const s of steps) {
    const raw = perStep.get(s.number);
    const items = raw ? buildStepLog(raw) : [];
    parsed.set(s.number, items);
    if (q)
      for (const it of items) for (const l of it.kind === 'line' ? [it.line] : [it.header, ...it.lines]) if (l.text.toLowerCase().includes(q)) matches.push(`${s.number}:${l.number}`);
  }
  const current = matches.length ? matches[((hit % matches.length) + matches.length) % matches.length] : undefined;

  return (
    <div
      id="logs"
      className={styles.checkRun}
      style={fullscreen ? { position: 'fixed', inset: 0, zIndex: 100, minHeight: 0, overflow: 'auto', borderRadius: 0 } : undefined}
    >
      <div className={styles.checkRunHeader}>
        <span className={clsx(styles.checkRunTitle, 'color-fg-default')}>
          <div className="f4">
            <a href={pathname} className="text-bold color-fg-default" style={{ textDecoration: 'none' }}>
              {job.name}
            </a>
          </div>
          <JobHeaderLine job={job} />
        </span>
        <div className="d-flex flex-items-center color-fg-muted">
          {typeof log.data === 'string' && (
            <div className={clsx(styles.checkRunSearch, 'd-none d-md-block')}>
              <TextInput
                block
                size="medium"
                leadingVisual={SearchIcon}
                aria-label="Search logs"
                placeholder="Search logs"
                autoComplete="off"
                value={query}
                onChange={(e) => {
                  setQuery(e.target.value);
                  setHit(0);
                }}
                onKeyDown={(e) => {
                  if (e.key === 'Enter') setHit((h) => h + (e.shiftKey ? -1 : 1));
                }}
                trailingVisual={q ? `${matches.length ? (((hit % matches.length) + matches.length) % matches.length) + 1 : 0}/${matches.length}` : undefined}
              />
            </div>
          )}
          {q && matches.length > 0 && (
            <>
              <IconButton icon={ChevronUpIcon} variant="invisible" size="small" aria-label="Go to previous result" onClick={() => setHit((h) => h - 1)} />
              <IconButton icon={ChevronDownIcon} variant="invisible" size="small" aria-label="Go to next result" onClick={() => setHit((h) => h + 1)} />
            </>
          )}
          {canWrite && job.status === 'completed' && <IconButton icon={SyncIcon} variant="invisible" aria-label="Re-run this job" className="ml-2" onClick={() => rerunJob(job)} />}
          <ActionMenu>
            <ActionMenu.Anchor>
              <IconButton icon={GearIcon} variant="invisible" aria-label="Show options" className="ml-2" />
            </ActionMenu.Anchor>
            <ActionMenu.Overlay width="medium" align="end">
              <ActionList>
                <ActionList.Item role="menuitemcheckbox" aria-checked={timestamps} onSelect={() => setTimestamps((t) => !t)}>
                  <ActionList.LeadingVisual>{timestamps ? '✓' : null}</ActionList.LeadingVisual>
                  Show timestamps
                </ActionList.Item>
                <ActionList.Item role="menuitemcheckbox" aria-checked={fullscreen} onSelect={() => setFullscreen((f) => !f)}>
                  <ActionList.LeadingVisual>{fullscreen ? '✓' : null}</ActionList.LeadingVisual>
                  Show full screen
                </ActionList.Item>
                {typeof log.data === 'string' && (
                  <>
                    <ActionList.Divider />
                    <ActionList.Item
                      onSelect={() => {
                        const url = URL.createObjectURL(new Blob([log.data as string], { type: 'text/plain' }));
                        window.open(url, '_blank', 'noopener');
                        setTimeout(() => URL.revokeObjectURL(url), 60_000);
                      }}
                    >
                      View raw logs
                    </ActionList.Item>
                  </>
                )}
              </ActionList>
            </ActionMenu.Overlay>
          </ActionMenu>
        </div>
      </div>

      {log.data === undefined && log.status !== 'loading' && (
        <p className="px-4 color-fg-muted text-small">Logs are not available from this GitVault server yet; only the steps are shown.</p>
      )}
      {log.status === 'error' && <p className="px-4 color-fg-danger text-small">The log could not be loaded.</p>}
      {job.steps.length === 0 && !job.started_at ? (
        <Blankslate>
          <Blankslate.Visual>
            <StatusIcon status={job.status as CheckRunStatus} conclusion={(job.conclusion ?? null) as CheckRunConclusion} size={24} />
          </Blankslate.Visual>
          <Blankslate.Heading>{job.status === 'waiting' ? 'This job is waiting' : 'This job has not started yet'}</Blankslate.Heading>
        </Blankslate>
      ) : (
        <JobSteps job={job} steps={steps} parsed={parsed} timestamps={timestamps} query={q} current={current} selected={selected} onSelect={select} pathname={pathname} />
      )}
    </div>
  );
}

interface LineSelection {
  selected?: string;
  onSelect: (key: string) => void;
  pathname: string;
}

function JobSteps({ job, steps, parsed, timestamps, query, current, selected, onSelect, pathname }: { job: Job; steps: JobStep[]; parsed: Map<number, LogItem[]>; timestamps: boolean; query: string; current?: string } & LineSelection) {
  const target = /^(\d+):(\d+)$/.exec(selected ?? '');
  const initial = target ? Number(target[1]) : stepToExpand(job.steps, (n) => (parsed.get(n)?.length ?? 0) > 0);
  const [open, setOpen] = useState<Set<number>>(() => new Set(initial !== null ? [initial] : []));
  // The log arrives after the first render: open the step once it is known.
  const [autoOpened, setAutoOpened] = useState(initial !== null);
  if (!autoOpened && initial !== null) {
    setAutoOpened(true);
    setOpen((o) => new Set(o).add(initial));
  }
  const currentStep = current ? Number(current.split(':')[0]) : null;
  const shown = new Set(open);
  if (currentStep !== null) shown.add(currentStep);
  if (query) for (const [n, items] of parsed) if (items.some((it) => (it.kind === 'line' ? [it.line] : [it.header, ...it.lines]).some((l) => l.text.toLowerCase().includes(query)))) shown.add(n);

  useEffect(() => {
    if (!current) return;
    document.getElementById(`line-${current}`)?.scrollIntoView({ block: 'center' });
  }, [current]);
  useEffect(() => {
    if (target) document.getElementById(`line-${target[0]}`)?.scrollIntoView({ block: 'center' });
    // Only on first render: later selections are clicks on visible lines.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  return (
    <div>
      {steps.map((s) => {
        const items = parsed.get(s.number) ?? [];
        const disabled = items.length === 0;
        const expanded = shown.has(s.number) && !disabled;
        return (
          <div key={s.number} className={styles.step} id={`step-${s.number}`} data-conclusion={s.conclusion ?? ''}>
            <button
              type="button"
              className={styles.stepHeader}
              aria-expanded={expanded}
              disabled={disabled}
              onClick={() =>
                setOpen((o) => {
                  const n = new Set(o);
                  if (n.has(s.number)) n.delete(s.number);
                  else n.add(s.number);
                  return n;
                })
              }
            >
              <span className={styles.chevron} style={disabled ? { visibility: "hidden" } : undefined}><ChevronRightIcon /></span>
              <StatusIcon status={s.status as CheckRunStatus} conclusion={(s.conclusion ?? null) as CheckRunConclusion} />
              <span className={styles.stepName}>{s.name}</span>
              <span className={styles.stepDuration}>
                {s.started_at && s.completed_at ? preciseDuration(s.started_at, s.completed_at) : s.started_at && s.status === 'in_progress' ? <RelativeTime datetime={s.started_at} format="elapsed" /> : null}
              </span>
            </button>
            {expanded && <StepLog step={s.number} items={items} timestamps={timestamps} query={query} current={current} selected={selected} onSelect={onSelect} pathname={pathname} />}
          </div>
        );
      })}
    </div>
  );
}

const TYPE_CLASS: Partial<Record<number, string>> = {
  [NodeType.Command]: styles.typeCommand,
  [NodeType.Error]: styles.typeError,
  [NodeType.Warning]: styles.typeWarning,
  [NodeType.Notice]: styles.typeNotice,
  [NodeType.Section]: styles.typeSection,
};

const LABEL: Partial<Record<number, string>> = {
  [NodeType.Error]: 'Error: ',
  [NodeType.Warning]: 'Warning: ',
  [NodeType.Notice]: 'Notice: ',
};

function StepLog({ step, items, timestamps, query, current, ...sel }: { step: number; items: LogItem[]; timestamps: boolean; query: string; current?: string } & LineSelection) {
  const [collapsed, setCollapsed] = useState<Set<number>>(new Set());
  return (
    <div className={styles.stepLog}>
      {items.map((it) =>
        it.kind === 'line' ? (
          <Line key={it.line.number} step={step} line={it.line} timestamps={timestamps} query={query} current={current} {...sel} />
        ) : (
          <div key={it.header.number}>
            <Line
              step={step}
              line={it.header}
              timestamps={timestamps}
              query={query}
              current={current}
              {...sel}
              group={{
                open: !collapsed.has(it.header.number) || it.lines.some((l) => `${step}:${l.number}` === current),
                toggle: () =>
                  setCollapsed((c) => {
                    const n = new Set(c);
                    if (n.has(it.header.number)) n.delete(it.header.number);
                    else n.add(it.header.number);
                    return n;
                  }),
              }}
            />
            {(!collapsed.has(it.header.number) || it.lines.some((l) => `${step}:${l.number}` === current)) &&
              it.lines.map((l) => <Line key={l.number} step={step} line={l} timestamps={timestamps} query={query} current={current} {...sel} indent />)}
          </div>
        ),
      )}
    </div>
  );
}

/** Highlight `query` inside a text run (case-insensitive), as plain React text. */
function highlight(text: string, query: string, hitClass: string) {
  if (!query) return text;
  const lower = text.toLowerCase();
  const out: (string | ReactElement)[] = [];
  let i = 0;
  let k = 0;
  for (let at = lower.indexOf(query); at !== -1; at = lower.indexOf(query, at + query.length)) {
    if (at > i) out.push(text.slice(i, at));
    out.push(
      <mark key={k++} className={hitClass}>
        {text.slice(at, at + query.length)}
      </mark>,
    );
    i = at + query.length;
  }
  if (i < text.length) out.push(text.slice(i));
  return out;
}

const Line = memo(function Line({
  step,
  line,
  timestamps,
  query,
  current,
  indent,
  group,
  selected,
  onSelect,
  pathname,
}: {
  step: number;
  line: LogLine;
  timestamps: boolean;
  query: string;
  current?: string;
  indent?: boolean;
  group?: { open: boolean; toggle: () => void };
} & LineSelection) {
  const key = `${step}:${line.number}`;
  const runs = useMemo(() => lineRuns(line), [line]);
  const content = (
    <span className={clsx(styles.lineText, group && styles.typeLabel)} style={indent ? { paddingLeft: 20 } : undefined}>
      {LABEL[line.type] && <span className={styles.typeLabel}>{LABEL[line.type]}</span>}
      {runs.map((run, ri) => (
        <span key={ri} className={clsx(run.style.bold && styles.bold, run.style.italic && styles.italic, run.style.underline && styles.underline)} style={ansiInlineStyle(run.style)}>
          {run.sections.map((sec, si) => {
            const text = sec.parts.map((p) => p.text).join('');
            return sec.href && /^https?:\/\//i.test(sec.href) ? (
              <a key={si} href={sec.href} target="_blank" rel="noopener noreferrer">
                {highlight(text, query, styles.searchHit ?? '')}
              </a>
            ) : (
              <span key={si}>{highlight(text, query, styles.searchHit ?? '')}</span>
            );
          })}
        </span>
      ))}
    </span>
  );
  return (
    <div id={`line-${key}`} className={clsx(styles.line, TYPE_CLASS[line.type], (current === key || selected === key) && styles.lineSelected)}>
      <a className={styles.lineNumber} href={`${pathname}?l=${key}`} onClick={(e) => (e.preventDefault(), onSelect(key))}>
        {line.number}
      </a>
      {timestamps && line.timestamp && <span className={styles.timestamp}>{line.timestamp.replace(/(\.\d{3})\d*Z$/, '$1Z')}</span>}
      {group ? (
        <button type="button" className={styles.groupHeader} aria-expanded={group.open} onClick={group.toggle}>
          <ChevronRightIcon className={styles.chevron} />
          {content}
        </button>
      ) : (
        content
      )}
    </div>
  );
});
