/**
 * Turns a job log (`GET .../actions/jobs/{id}/logs`, plain text, one `<ISO timestamp> <text>` per
 * line) into per-step log trees for the job page.
 *
 * Legacy fetched one log per step (`check_step_logs_path`); REST serves the whole job, so lines are
 * assigned to steps by their timestamp and the step's started/completed times. Each step's text is
 * parsed with the ported legacy parser (src/legacy/workflow-run-logs/parser.ts): `##[group]` /
 * `##[endgroup]` become collapsible groups, `##[error]`, `##[warning]`, `##[notice]`, `##[command]`
 * and `##[section]` mark the line type, and `getStates` splits ANSI SGR styling into runs.
 */
import type { JobStep } from '../../api/actions';
import { Parser } from '../../legacy/workflow-run-logs/parser';
import { NodeType } from '../../legacy/workflow-run-logs/parser-types';
import { createAnsiTextRuns, type AnsiTextRun } from '../../legacy/workflow-run-logs/ansi-runs';

export interface LogLine {
  /** 1-based number within the step, as legacy numbered (closing group markers are not counted). */
  number: number;
  timestamp?: string;
  type: NodeType | -1;
  text: string;
}

export type LogItem = { kind: 'line'; line: LogLine } | { kind: 'group'; header: LogLine; lines: LogLine[] };

const TS = /^(\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}(?:\.\d+)?Z) ?/;

/** Split the leading ISO timestamp off a raw log line. */
export function splitTimestamp(raw: string): { timestamp?: string; text: string } {
  const m = TS.exec(raw);
  return m ? { timestamp: m[1], text: raw.slice(m[0].length) } : { text: raw };
}

/** Raw lines of a log text, without the final empty line and carriage returns. */
export function logLines(text: string): string[] {
  const lines = text.replace(/\r\n?/g, '\n').split('\n');
  if (lines.length && lines[lines.length - 1] === '') lines.pop();
  return lines;
}

/**
 * Assign the lines of a job log to its steps. A timestamped line belongs to the last step that had
 * started by then; lines without a timestamp follow the previous line. Lines before the first step
 * go to the first step. Without step times everything goes to step 0 (shown as one log).
 */
export function splitJobLog(text: string, steps: readonly Pick<JobStep, 'number' | 'started_at'>[]): Map<number, string[]> {
  const out = new Map<number, string[]>();
  const timed = steps
    .filter((s) => s.started_at)
    .map((s) => ({ number: s.number, at: Date.parse(s.started_at as string) }))
    .sort((a, b) => a.at - b.at || a.number - b.number);
  if (timed.length === 0) {
    out.set(0, logLines(text));
    return out;
  }
  let current = timed[0]?.number ?? 0;
  for (const raw of logLines(text)) {
    const { timestamp } = splitTimestamp(raw);
    if (timestamp) {
      const t = Date.parse(timestamp);
      let owner = timed[0]?.number ?? 0;
      for (const s of timed) if (s.at <= t) owner = s.number;
      current = owner;
    }
    const list = out.get(current);
    if (list) list.push(raw);
    else out.set(current, [raw]);
  }
  return out;
}

/** Parse one step's raw lines into display lines and groups. */
export function buildStepLog(rawLines: readonly string[]): LogItem[] {
  const parts = rawLines.map(splitTimestamp);
  const content = parts.map((p) => p.text).join('\n');
  if (!content && parts.length === 0) return [];
  const { lines } = new Parser().parseLines(content);
  const items: LogItem[] = [];
  let group: Extract<LogItem, { kind: 'group' }> | null = null;
  let number = 0;
  lines.forEach((line, i) => {
    const node = line.nodes[line.nodes.length - 1] ?? line.nodes[0];
    const type = (node?.type ?? -1) as NodeType | -1;
    if (type === NodeType.EndGroup) {
      group = null;
      return;
    }
    // Icon nodes come first on a line; the text node is the last one.
    let text = node ? content.substring(node.start, node.end + 1) : '';
    text = text.replace(/\n$/, '');
    number += 1;
    const entry: LogLine = { number, timestamp: parts[i]?.timestamp, type, text };
    if (type === NodeType.Group) {
      group = { kind: 'group', header: entry, lines: [] };
      items.push(group);
    } else if (group) {
      group.lines.push(entry);
    } else {
      items.push({ kind: 'line', line: entry });
    }
  });
  return items;
}

const ansiParser = new Parser();

/** ANSI-styled runs of a line's text (links only for http(s) URLs). */
export function lineRuns(line: LogLine): AnsiTextRun[] {
  return createAnsiTextRuns(ansiParser.getStates(line.text), line.number);
}

/** Legacy `CheckStepElement.preciseDuration`. */
export function preciseDuration(startedAt: string, completedAt: string): string {
  const seconds = Math.round((Date.parse(completedAt) - Date.parse(startedAt)) / 1000);
  const minutes = Math.floor(seconds / 60);
  const hours = Math.floor(minutes / 60);
  const days = Math.floor(hours / 24);
  if (seconds < 0) return '0s';
  if (minutes < 1) return `${seconds}s`;
  if (hours < 1) return `${minutes}m ${seconds % 60}s`;
  if (days < 1) return `${hours}h ${minutes % 60}m ${seconds % 60}s`;
  return `${days}d ${hours % 24}h`;
}

/** Legacy check-steps: expand the last completed, unsuccessful step that has a log. */
export function stepToExpand(steps: readonly Pick<JobStep, 'number' | 'status' | 'conclusion'>[], hasLog: (n: number) => boolean): number | null {
  for (let i = steps.length - 1; i >= 0; i--) {
    const s = steps[i];
    if (s && s.status === 'completed' && s.conclusion !== 'success' && s.conclusion !== 'skipped' && hasLog(s.number)) return s.number;
  }
  return null;
}
