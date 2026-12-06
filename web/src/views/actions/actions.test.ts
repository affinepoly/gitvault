import { describe, expect, it } from 'vitest';
import { parseRunsQuery, runsQueryParams, type Job, type WorkflowRun } from '../../api/actions';
import { NodeType } from '../../legacy/workflow-run-logs/parser-types';
import { jobsFor, logFor, RUNS } from '../../api/mocks/repo-tabs/actions-fixtures';
import { ansiColor, ansiInlineStyle } from './ansi';
import { buildStepLog, lineRuns, logLines, preciseDuration, splitJobLog, splitTimestamp, stepToExpand, type LogItem } from './log-model';
import { aggregateState, annotationsSubtitle, describeTrigger, graphStages, humanSize, runTiming, statusText, toJobGroups, toRunViewModel, totalDuration, triggerHeader } from './map';
import { WorkflowRunConclusion, WorkflowRunStatus, WorkflowRunTimingKind } from '../../legacy/actions-workflows/workflow-runs-route';

const ESC = '\u001b';

describe('log text', () => {
  it('splits timestamps and lines', () => {
    expect(splitTimestamp('2026-12-01T10:00:00.1234567Z hello world')).toEqual({ timestamp: '2026-12-01T10:00:00.1234567Z', text: 'hello world' });
    expect(splitTimestamp('no stamp')).toEqual({ text: 'no stamp' });
    expect(logLines('a\r\nb\n')).toEqual(['a', 'b']);
  });

  it('assigns lines to steps by start time', () => {
    const steps = [
      { number: 1, started_at: '2026-12-01T10:00:00Z' },
      { number: 2, started_at: '2026-12-01T10:00:10Z' },
      { number: 3, started_at: null },
    ];
    const text = ['2026-12-01T09:59:59.000Z early', '2026-12-01T10:00:01.000Z one', 'continued', '2026-12-01T10:00:10.5Z two'].join('\n');
    const m = splitJobLog(text, steps);
    expect(m.get(1)).toEqual(['2026-12-01T09:59:59.000Z early', '2026-12-01T10:00:01.000Z one', 'continued']);
    expect(m.get(2)).toEqual(['2026-12-01T10:00:10.5Z two']);
    expect(m.has(3)).toBe(false);
    expect(splitJobLog('x\ny', []).get(0)).toEqual(['x', 'y']);
  });

  it('builds groups, line types and numbers (end markers are not numbered)', () => {
    const items = buildStepLog([
      '2026-12-01T10:00:00Z ##[group]Run cargo test',
      '2026-12-01T10:00:00Z cargo test',
      '2026-12-01T10:00:00Z ##[endgroup]',
      '2026-12-01T10:00:01Z ##[command]/usr/bin/git init',
      '2026-12-01T10:00:02Z plain',
      '2026-12-01T10:00:03Z ##[error]Process completed with exit code 101.',
      '2026-12-01T10:00:04Z ##[warning]careful',
    ]);
    const kinds = items.map((i) => i.kind);
    expect(kinds).toEqual(['group', 'line', 'line', 'line', 'line']);
    const g = items[0] as Extract<LogItem, { kind: 'group' }>;
    expect(g.header).toMatchObject({ number: 1, type: NodeType.Group, text: 'Run cargo test', timestamp: '2026-12-01T10:00:00Z' });
    expect(g.lines.map((l) => [l.number, l.text])).toEqual([[2, 'cargo test']]);
    const lines = items.slice(1).map((i) => (i.kind === 'line' ? i.line : null));
    expect(lines.map((l) => l?.number)).toEqual([3, 4, 5, 6]);
    expect(lines.map((l) => l?.type)).toEqual([NodeType.Command, NodeType.Plain, NodeType.Error, NodeType.Warning]);
    expect(lines[0]?.text).toBe('/usr/bin/git init');
    expect(lines[2]?.text).toBe('Process completed with exit code 101.');
  });

  it('splits ANSI styles into runs and keeps text intact', () => {
    const items = buildStepLog([`${ESC}[1m${ESC}[92m   Compiling${ESC}[0m core v0.5.0`]);
    const line = items[0]?.kind === 'line' ? items[0].line : null;
    expect(line).not.toBeNull();
    const runs = lineRuns(line!);
    const text = runs.map((r) => r.sections.map((s) => s.parts.map((p) => p.text).join('')).join('')).join('');
    expect(text).toBe('   Compiling core v0.5.0');
    const styled = runs.find((r) => r.sections.some((s) => s.parts.some((p) => p.text.includes('Compiling'))));
    expect(styled?.style.bold).toBe(true);
    expect(styled?.style.foreground).toEqual({ kind: 'palette', value: 'g-br' });
    const plain = runs.find((r) => r.sections.some((s) => s.parts.some((p) => p.text.includes('core'))));
    expect(plain?.style.foreground).toBeUndefined();
  });

  it('parses 8-bit and 24-bit colours and links http(s) URLs only', () => {
    const items = buildStepLog([`${ESC}[38;5;244mgrey${ESC}[0m ${ESC}[38;2;255;0;10mrgb${ESC}[0m see https://example.com/x and javascript:alert(1)`]);
    const line = items[0]?.kind === 'line' ? items[0].line : null;
    const runs = lineRuns(line!);
    expect(runs[0]?.style.foreground?.kind).toBe('rgb');
    expect(runs.find((r) => r.sections.some((s) => s.parts.some((p) => p.text === 'rgb')))?.style.foreground).toEqual({ kind: 'rgb', value: '255,0,10' });
    const links = runs.flatMap((r) => r.sections.filter((s) => s.href).map((s) => s.href));
    expect(links).toEqual(['https://example.com/x']);
  });

  it('parses the mock job log of a failed job', () => {
    const run = RUNS.find((r) => r.conclusion === 'failure' && r.name === 'CI') as WorkflowRun;
    const job = jobsFor(run).find((j) => j.conclusion === 'failure') as Job;
    const per = splitJobLog(logFor(job), job.steps);
    const failed = job.steps.find((s) => s.conclusion === 'failure');
    expect(failed && per.get(failed.number)?.length).toBeGreaterThan(5);
    expect(stepToExpand(job.steps, (n) => per.has(n))).toBe(failed?.number);
    const items = buildStepLog(per.get(failed!.number)!);
    expect(items.some((i) => i.kind === 'line' && i.line.type === NodeType.Error)).toBe(true);
  });
});

describe('ansi css', () => {
  it('maps palette colours to Primer tokens and validates rgb', () => {
    expect(ansiColor({ kind: 'palette', value: 'r' })).toBe('var(--color-ansi-red)');
    expect(ansiColor({ kind: 'palette', value: 'bl-br' })).toBe('var(--color-ansi-blue-bright)');
    expect(ansiColor({ kind: 'palette', value: 'gr' })).toBe('var(--color-ansi-gray)');
    expect(ansiColor({ kind: 'palette', value: 'nope' })).toBeUndefined();
    expect(ansiColor({ kind: 'rgb', value: '1,2,3' })).toBe('rgb(1, 2, 3)');
    expect(ansiColor({ kind: 'rgb', value: '300,0,0' })).toBeUndefined();
    expect(ansiColor({ kind: 'rgb', value: '1,2,3);background:url(x)' })).toBeUndefined();
    expect(ansiInlineStyle({ bold: true, italic: false, underline: false })).toBeUndefined();
    expect(ansiInlineStyle({ bold: false, italic: false, underline: false, background: { kind: 'palette', value: 'y' } })).toEqual({ color: undefined, backgroundColor: 'var(--color-ansi-yellow)' });
  });
});

describe('durations', () => {
  it('formats like CheckStepElement.preciseDuration', () => {
    const at = (s: number) => new Date(Date.UTC(2026, 0, 1) + s * 1000).toISOString();
    expect(preciseDuration(at(0), at(42))).toBe('42s');
    expect(preciseDuration(at(0), at(72))).toBe('1m 12s');
    expect(preciseDuration(at(0), at(3600 + 61))).toBe('1h 1m 1s');
    expect(preciseDuration(at(0), at(90000))).toBe('1d 1h');
    expect(preciseDuration(at(10), at(0))).toBe('0s');
  });
});

describe('runs filter', () => {
  it('parses qualifiers, quotes and free text', () => {
    const q = parseRunsQuery('is:failure branch:main workflow:"CI build" actor:alice fix tests');
    expect(q).toEqual({ status: 'failure', branch: 'main', workflow: 'CI build', actor: 'alice', text: 'fix tests' });
    expect(runsQueryParams(q)).toEqual({ status: 'failure', branch: 'main', actor: 'alice', event: undefined, created: undefined });
    expect(parseRunsQuery('foo:bar').text).toBe('foo:bar');
  });
});

describe('view models', () => {
  const base = RUNS[0] as WorkflowRun;
  const run = (o: Partial<WorkflowRun>): WorkflowRun => ({ ...base, ...o });

  it('describes triggers like the legacy run item', () => {
    expect(describeTrigger(run({ event: 'push', head_sha: 'abcdef1234' }), 'o', 'r')).toMatchObject({ primaryText: 'Commit', linkText: 'abcdef1', linkUrl: '/o/r/commit/abcdef1234', action: 'pushed' });
    expect(describeTrigger(run({ event: 'pull_request', pull_requests: [{ number: 5 }] }), 'o', 'r')).toMatchObject({ primaryText: 'Pull request', linkText: '#5', linkUrl: '/o/r/pull/5' });
    expect(describeTrigger(run({ event: 'schedule' }), 'o', 'r')).toEqual({ primaryText: 'Scheduled', action: '' });
    expect(describeTrigger(run({ event: 'workflow_dispatch' }), 'o', 'r').primaryText).toBe('Manually run');
    expect(triggerHeader(run({ event: 'push', run_attempt: 1 }))).toBe('Triggered via push');
    expect(triggerHeader(run({ event: 'check_suite', run_attempt: 1 }))).toBe('Triggered via check suite');
    expect(triggerHeader(run({ event: 'push', run_attempt: 2 }))).toBe('Re-run triggered');
  });

  it('maps a run to the legacy list row', () => {
    const r = run({ id: 7, status: 'completed', conclusion: 'failure', event: 'push', run_started_at: '2026-01-01T00:00:00Z', updated_at: '2026-01-01T00:01:12Z', created_at: '2026-01-01T00:00:00Z', head_branch: 'main' });
    const vm = toRunViewModel(r, 'o', 'r', { canWrite: true, now: new Date('2026-01-01T12:00:00Z') });
    expect(vm.id).toBe(7n);
    expect(vm.state).toEqual({ status: WorkflowRunStatus.COMPLETED, conclusion: WorkflowRunConclusion.FAILURE });
    expect(vm.timing).toEqual({ kind: WorkflowRunTimingKind.DURATION, text: '1m 12s' });
    expect(vm.createdAt?.isToday).toBe(true);
    expect(vm.actions?.deleteUrl).toBe('/repos/o/r/actions/runs/7');
    expect(vm.actions?.cancelUrl).toBeUndefined();
    expect(vm.branch?.name).toBe('main');
    const ro = toRunViewModel(run({ status: 'in_progress', conclusion: null }), 'o', 'r', { canWrite: false });
    expect(ro.actions?.cancelUrl).toBeUndefined();
    expect(ro.timing).toEqual({ kind: WorkflowRunTimingKind.IN_PROGRESS, text: 'In progress' });
    expect(runTiming(run({ status: 'completed', conclusion: 'skipped', run_started_at: '2026-01-01T00:00:00Z', updated_at: '2026-01-01T00:00:00Z' })).text).toBe('Skipped');
  });

  it('summarizes status, duration and annotations', () => {
    expect(statusText({ status: 'pending', conclusion: null })).toBe('Waiting');
    expect(statusText({ status: 'completed', conclusion: 'timed_out' })).toBe('Timed out');
    expect(totalDuration({ status: 'completed', conclusion: 'success', run_started_at: '2026-01-01T00:00:00Z', updated_at: '2026-01-01T00:07:00Z' })).toBe('7m 0s');
    expect(totalDuration({ status: 'completed', conclusion: 'startup_failure', run_started_at: '2026-01-01T00:00:00Z', updated_at: '2026-01-01T00:07:00Z' })).toBe('–');
    expect(annotationsSubtitle([{ annotation_level: 'failure' }, { annotation_level: 'failure' }, { annotation_level: 'warning' }])).toBe('2 errors and 1 warning');
    expect(annotationsSubtitle([{ annotation_level: 'notice' }])).toBe('1 notice');
    expect(humanSize(184_320)).toBe('180 KB');
    expect(humanSize(2_811_904)).toBe('2.68 MB');
    expect(humanSize(1)).toBe('1 Byte');
  });

  it('groups matrix jobs and aggregates their state', () => {
    const failed = RUNS.find((r) => r.conclusion === 'failure' && r.name === 'CI') as WorkflowRun;
    const groups = toJobGroups(jobsFor(failed), 'o', 'r', true);
    expect(groups.map((g) => g.name)).toEqual(['lint', 'build', 'test', 'web']);
    expect(groups[1]?.nested?.jobs.map((j) => j.displayName)).toEqual(['build (ubuntu-latest)', 'build (macos-latest)']);
    expect(groups[2]?.nonNested?.jobs[0]).toMatchObject({ conclusion: 'failure', showRerunButton: true, href: expect.stringContaining('/actions/runs/') });
    expect(aggregateState([{ status: 'completed', conclusion: 'success' }, { status: 'completed', conclusion: 'failure' }])).toEqual({ status: 'completed', conclusion: 'failure' });
    expect(aggregateState([{ status: 'completed', conclusion: 'success' }, { status: 'in_progress', conclusion: null }])).toEqual({ status: 'in_progress', conclusion: null });
  });

  it('lays jobs out in stages by needs, ordered to reduce crossings', () => {
    const jobs = [
      { id: 1, needs: [] },
      { id: 2, needs: [] },
      { id: 3, needs: [2] },
      { id: 4, needs: [1] },
      { id: 5, needs: [3, 4] },
      { id: 6 },
    ];
    expect(graphStages(jobs).map((s) => s.map((j) => j.id))).toEqual([[1, 2, 6], [4, 3], [5]]);
    // Cycles do not loop forever.
    expect(graphStages([{ id: 1, needs: [2] }, { id: 2, needs: [1] }]).flat()).toHaveLength(2);
  });
});
