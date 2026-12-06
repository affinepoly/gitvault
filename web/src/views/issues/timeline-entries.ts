/**
 * Timeline assembly for the issue and pull request pages (legacy issue-viewer
 * timeline/timeline-assembly.ts and VirtualIssueTimelinePage `shouldAddDivider`), kept free of
 * React so it can be unit tested.
 */
import { str, validCommits } from '../../api/shape';
import type { Issue, SimpleUser, TimelineComment, TimelineItem } from '../../api/issues';
import type { Review } from '../../api/pulls';
import type { Commit } from '../../api/types';
import type { TimelineLabel } from '../../legacy/timeline-items/events';

/** Events legacy treats as major (VALUES.timeline.majorEventTypes), by REST name. */
const MAJOR = new Set(['commented', 'closed', 'reopened', 'cross-referenced', 'referenced', 'reviewed']);
const ROLLUP_WINDOW_MS = 5 * 60 * 1000;

export type TimelineEntry =
  | { kind: 'comment'; key: string; item: TimelineComment }
  | { kind: 'labels'; key: string; actor: SimpleUser | null; createdAt: string; id: number; added: TimelineLabel[]; removed: TimelineLabel[] }
  | { kind: 'assignees'; key: string; actor: SimpleUser | null; createdAt: string; id: number; added: Array<SimpleUser | null>; removed: Array<SimpleUser | null> }
  | { kind: 'event'; key: string; item: Exclude<TimelineItem, TimelineComment> }
  | { kind: 'review'; key: string; review: Review }
  | { kind: 'commits'; key: string; actor: SimpleUser | null; createdAt: string; commits: Commit[] };

/** Pull request timeline events that carry no `created_at` and are rendered from their own endpoints. */
const PULL_OWN_EVENTS = new Set<string>(['committed', 'reviewed', 'line-commented', 'commit-commented']);

const NAMES = { comment: 'commented', labels: 'labeled', assignees: 'assigned', review: 'reviewed', commits: 'committed' } as const;
const eventName = (e: TimelineEntry) => (e.kind === 'event' ? e.item.event : NAMES[e.kind]);

/** When the entry happened, for merging pull request reviews and commits into the issue timeline. */
export function entryTime(e: TimelineEntry): number {
  switch (e.kind) {
    case 'comment':
      return Date.parse(e.item.created_at);
    case 'event':
      return Date.parse(e.item.created_at);
    case 'review':
      return Date.parse(e.review.submitted_at ?? '');
    default:
      return Date.parse(e.createdAt);
  }
}

/**
 * Pull request timeline: the issue timeline (comments and events, which the backend serves)
 * plus submitted reviews and commits, which the REST timeline does not list yet. Entries are
 * merged in time order; consecutive commits by one author collapse into one "added N commits"
 * row like the legacy pull request timeline.
 */
export function buildPullEntries(items: TimelineItem[], reviews: Review[], commits: Commit[]): TimelineEntry[] {
  const extra: TimelineEntry[] = [
    ...reviews.filter((r) => r.state !== 'PENDING' && r.submitted_at).map((r): TimelineEntry => ({ kind: 'review', key: `r${r.id}`, review: r })),
    ...validCommits(commits).map(
      (c): TimelineEntry => ({
        kind: 'commits',
        key: `k${c.sha}`,
        actor: c.author ? { login: c.author.login, id: 0, avatar_url: c.author.avatar_url } : null,
        createdAt: str(c.commit.committer.date),
        commits: [c],
      }),
    ),
  ];
  // The pull request timeline also lists commits, reviews and review comments; they come from
  // their own endpoints above (with their own dates), so skip the timeline's copies.
  const own = items.filter((i) => !PULL_OWN_EVENTS.has(i.event));
  const all = [...buildEntries(own), ...extra]
    .map((e, i) => ({ e, i, t: entryTime(e) }))
    .sort((a, b) => (a.t || 0) - (b.t || 0) || a.i - b.i)
    .map((x) => x.e);
  const out: TimelineEntry[] = [];
  for (const e of all) {
    const prev = out[out.length - 1];
    if (e.kind === 'commits' && prev?.kind === 'commits' && prev.actor?.login === e.actor?.login) prev.commits.push(...e.commits);
    else out.push(e.kind === 'commits' ? { ...e, commits: [...e.commits] } : e);
  }
  return out;
}

/** Group consecutive label / assignment changes by the same actor (legacy rollups). */
export function buildEntries(items: TimelineItem[]): TimelineEntry[] {
  const out: TimelineEntry[] = [];
  for (const item of items) {
    if (item.event === 'commented') {
      out.push({ kind: 'comment', key: `c${item.id}`, item: item as TimelineComment });
      continue;
    }
    const prev = out[out.length - 1];
    const close = (p: { actor: SimpleUser | null; createdAt: string }) =>
      p.actor?.login === item.actor?.login && Math.abs(Date.parse(item.created_at) - Date.parse(p.createdAt)) <= ROLLUP_WINDOW_MS;
    if (item.event === 'labeled' || item.event === 'unlabeled') {
      const label = { name: item.label.name ?? '', color: item.label.color ?? 'ededed' };
      if (prev?.kind === 'labels' && close(prev)) (item.event === 'labeled' ? prev.added : prev.removed).push(label);
      else
        out.push({
          kind: 'labels',
          key: `e${item.id}`,
          id: item.id,
          actor: item.actor,
          createdAt: item.created_at,
          added: item.event === 'labeled' ? [label] : [],
          removed: item.event === 'unlabeled' ? [label] : [],
        });
      continue;
    }
    if (item.event === 'assigned' || item.event === 'unassigned') {
      if (prev?.kind === 'assignees' && close(prev)) (item.event === 'assigned' ? prev.added : prev.removed).push(item.assignee);
      else
        out.push({
          kind: 'assignees',
          key: `e${item.id}`,
          id: item.id,
          actor: item.actor,
          createdAt: item.created_at,
          added: item.event === 'assigned' ? [item.assignee] : [],
          removed: item.event === 'unassigned' ? [item.assignee] : [],
        });
      continue;
    }
    // An entry without a usable date (an event type this page does not know) is left out rather
    // than crashing the date formatting.
    if (!Number.isFinite(Date.parse(item.created_at ?? ''))) continue;
    out.push({ kind: 'event', key: `e${item.id}`, item });
  }
  return out;
}

/** Legacy VirtualIssueTimelinePage `shouldAddDivider`. */
export function shouldAddDivider(entries: TimelineEntry[], index: number): boolean {
  if (index === 0) return true;
  const item = entries[index];
  const previous = entries[index - 1];
  if (!item || !previous) return false;
  const a = eventName(item);
  const b = eventName(previous);
  if (MAJOR.has(a) === MAJOR.has(b) && a !== 'commented' && b !== 'commented') return false;
  return true;
}

/** Everyone who opened, commented on or acted in the issue, in order of appearance. */
export function participantsOf(issue: Issue, timeline: TimelineItem[], reviews: Review[] = []): SimpleUser[] {
  const seen = new Map<string, SimpleUser>();
  const add = (u: SimpleUser | null | undefined) => u && !seen.has(u.login) && seen.set(u.login, u);
  add(issue.user);
  for (const t of timeline) add(t.event === 'commented' ? (t.user ?? t.actor) : t.actor);
  for (const r of reviews) add(r.user);
  return [...seen.values()];
}
