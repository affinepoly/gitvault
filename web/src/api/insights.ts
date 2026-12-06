/**
 * Client for the repository Insights pages: statistics (legacy app/api/repository_stats.rb),
 * traffic (app/api/traffic.rb), forks (gitvault-api-repo-admin), the SBOM export
 * (app/api/repository_dependency_graph_sbom.rb, gitvault-api-dependency-graph) and the Pulse
 * summary, which legacy rendered from Rails-only JSON (`/pulse/{period}` data paths) and which is
 * aggregated here from the REST lists (`/pulls`, `/issues`, `/releases`, `/commits`, `/compare`).
 *
 * The statistics endpoints answer 202 (empty body) while the graph is computed in the background,
 * and 204 when the repository is empty or the data is unusable: `fetchStats` polls the 202s like
 * the legacy `fetchJsonPoll` (1 s, then x1.5) a few times and then reports `computing`.
 * Pure aggregation helpers are exported for the unit tests (insights.test.ts).
 */
import type { Client } from './client';
import type { Commit, Comparison, Release, Repo } from './types';
import { getPage, qs, repoBase, request, type Page } from './http';

// ---------- statistics ----------

export interface StatsUser {
  login: string;
  id: number;
  avatar_url?: string;
  html_url?: string;
  type?: string;
}

/** `{w: week start (unix s), a: additions, d: deletions, c: commits}` */
export interface RawWeek {
  w: number;
  a: number;
  d: number;
  c: number;
}

export interface ContributorStats {
  author: StatsUser | null;
  total: number;
  weeks: RawWeek[];
}

/** `[week (unix s), additions, deletions (negative)]` */
export type CodeFrequencyWeek = [number, number, number];

export interface CommitActivityWeek {
  /** Commits per day, Sunday first. */
  days: number[];
  total: number;
  week: number;
}

export interface Participation {
  all: number[];
  owner: number[];
}

export type StatsKind = 'contributors' | 'code_frequency' | 'commit_activity' | 'participation' | 'punch_card';

export type StatsResult<T> = { status: 'ok'; data: T } | { status: 'computing' } | { status: 'empty' };

export interface PollOptions {
  /** Requests before giving up with `computing` (default 5). */
  tries?: number;
  /** First wait in ms (default 1000, then x1.5 like legacy fetchJsonPoll). */
  wait?: number;
  sleep?: (ms: number) => Promise<void>;
}

const defaultSleep = (ms: number) => new Promise<void>((r) => setTimeout(r, ms));

export async function fetchStats<T>(api: Client, owner: string, repo: string, kind: StatsKind, opts: PollOptions = {}): Promise<StatsResult<T>> {
  const tries = opts.tries ?? 5;
  const sleep = opts.sleep ?? defaultSleep;
  let wait = opts.wait ?? 1000;
  for (let i = 0; i < tries; i++) {
    const r = await request<T>(api, 'GET', `${repoBase(owner, repo)}/stats/${kind}`);
    if (r.status === 202) {
      if (i < tries - 1) await sleep(wait);
      wait *= 1.5;
      continue;
    }
    if (r.status === 204 || r.data === undefined) return { status: 'empty' };
    return { status: 'ok', data: r.data };
  }
  return { status: 'computing' };
}

// ---------- traffic ----------

export interface TrafficPoint {
  timestamp: string;
  count: number;
  uniques: number;
}

export interface TrafficViews {
  count: number;
  uniques: number;
  views: TrafficPoint[];
}

export interface TrafficClones {
  count: number;
  uniques: number;
  clones: TrafficPoint[];
}

export interface Referrer {
  referrer: string;
  count: number;
  uniques: number;
}

export interface PopularPath {
  path: string;
  title: string;
  count: number;
  uniques: number;
}

export const trafficViews = (api: Client, owner: string, repo: string) => api.get<TrafficViews>(`${repoBase(owner, repo)}/traffic/views?per=day`);
export const trafficClones = (api: Client, owner: string, repo: string) => api.get<TrafficClones>(`${repoBase(owner, repo)}/traffic/clones?per=day`);
export const popularReferrers = (api: Client, owner: string, repo: string) => api.get<Referrer[]>(`${repoBase(owner, repo)}/traffic/popular/referrers`);
export const popularPaths = (api: Client, owner: string, repo: string) => api.get<PopularPath[]>(`${repoBase(owner, repo)}/traffic/popular/paths`);

/** Legacy `transformTrafficData` input point (repos-traffic/hooks/traffic-types). */
export interface TrafficDataPoint {
  date: Date;
  total: number;
  unique: number;
}

/** REST traffic points to the legacy chart input, sorted by day. */
export const toTrafficPoints = (points: TrafficPoint[]): TrafficDataPoint[] =>
  points.map((p) => ({ date: new Date(p.timestamp), total: p.count, unique: p.uniques })).sort((a, b) => a.date.getTime() - b.date.getTime());

// ---------- forks ----------

export type ForkSort = 'newest' | 'oldest' | 'stargazers' | 'watchers';

export function listForks(api: Client, owner: string, repo: string, params: { sort?: ForkSort; page?: number; per_page?: number } = {}): Promise<Page<Repo>> {
  return getPage<Repo>(api, `${repoBase(owner, repo)}/forks${qs({ sort: params.sort ?? 'newest', page: params.page, per_page: params.per_page ?? 30 })}`);
}

// ---------- dependency graph (SBOM) ----------

export interface SbomPackage {
  SPDXID: string;
  name: string;
  versionInfo?: string;
  downloadLocation?: string;
  licenseConcluded?: string;
  licenseDeclared?: string;
  externalRefs?: Array<{ referenceCategory: string; referenceLocator: string; referenceType: string }>;
}

export interface Sbom {
  sbom: {
    SPDXID: string;
    spdxVersion: string;
    name: string;
    creationInfo: { created: string; creators: string[] };
    packages: SbomPackage[];
    relationships?: Array<{ spdxElementId: string; relatedSpdxElement: string; relationshipType: string }>;
  };
}

export const getSbom = (api: Client, owner: string, repo: string) => api.get<Sbom>(`${repoBase(owner, repo)}/dependency-graph/sbom`);

export interface Dependency {
  id: string;
  name: string;
  version: string;
  ecosystem: string;
  license: string;
  purl: string;
}

/** Package rows from an SBOM: the repository's own package is skipped; ecosystem from the purl type. */
export function dependenciesFromSbom(s: Sbom): Dependency[] {
  const rootIds = new Set((s.sbom.relationships ?? []).filter((r) => r.relationshipType === 'DESCRIBES').map((r) => r.relatedSpdxElement));
  return s.sbom.packages
    .filter((p) => !rootIds.has(p.SPDXID))
    .map((p) => {
      const purl = p.externalRefs?.find((r) => r.referenceType === 'purl')?.referenceLocator ?? '';
      const eco = /^pkg:([^/]+)\//.exec(purl)?.[1] ?? '';
      const license = p.licenseConcluded ?? p.licenseDeclared ?? '';
      return { id: p.SPDXID, name: p.name.replace(/^[a-z]+:/, ''), version: p.versionInfo ?? '', ecosystem: eco, license: license === 'NOASSERTION' ? '' : license, purl };
    })
    .sort((a, b) => a.name.localeCompare(b.name));
}

// ---------- pulse ----------

/** Legacy repos-pulse `Period` keys and labels. */
export const PERIODS = { daily: '24 hours', halfweekly: '3 days', weekly: '1 week', monthly: '1 month' } as const;
export type PeriodKey = keyof typeof PERIODS;

export function periodStart(period: PeriodKey, now: Date): Date {
  const d = new Date(now);
  if (period === 'monthly') d.setUTCMonth(d.getUTCMonth() - 1);
  else d.setTime(d.getTime() - { daily: 1, halfweekly: 3, weekly: 7 }[period] * 86_400_000);
  return d;
}

/** `November 29, 2026 – December 6, 2026` (legacy `rangeLabel`). */
export function rangeLabel(since: Date, until: Date): string {
  const f = (d: Date) => d.toLocaleDateString('en-US', { month: 'long', day: 'numeric', year: 'numeric', timeZone: 'UTC' });
  return `${f(since)} – ${f(until)}`;
}

/** The fields of the REST issue and pull request bodies the Pulse aggregation reads. */
export interface PulseItem {
  number: number;
  title: string;
  state: string;
  created_at: string;
  closed_at?: string | null;
  updated_at?: string;
  merged_at?: string | null;
  comments?: number;
  user?: { login: string } | null;
  pull_request?: unknown;
}

/** Legacy repos-pulse `InfographicDataPoint`. */
export interface InfographicDataPoint {
  title: string;
  createdAt: string;
  mergedAt?: string;
  closedAt?: string;
  number: number;
  path: string;
  commentsCount?: number;
}

/** Legacy repos-pulse `PulseOverviewDataPoint`. */
export interface PulseOverviewDataPoint {
  period: string;
  rangeLabel: string;
  totalPullRequests: number;
  totalIssues: number;
  mergedPulls: InfographicDataPoint[];
  numAuthorsMergedPulls: number;
  newPulls: InfographicDataPoint[];
  numAuthorsNewPulls: number;
  closedIssues: InfographicDataPoint[];
  numAuthorsClosedIssues: number;
  newIssues: InfographicDataPoint[];
  numAuthorsNewIssues: number;
  discussions: InfographicDataPoint[];
  releases: InfographicDataPoint[];
  numAuthorsReleases: number;
}

/** Legacy repos-pulse `PulseAuthorCommitsDataPoint`. */
export interface PulseAuthorCommitsDataPoint {
  name: string | null;
  login: string | null;
  gravatar: string | null;
  commits: number;
}

/** Legacy repos-pulse `PulseDiffstatSummary`. */
export interface PulseDiffstatSummary {
  authorsWithCommits: number;
  filesChanged: number;
  additions: number;
  deletions: number;
  totalCommits: number;
  masterCommits: number;
  defaultBranch: string;
  comparePathUrl: string;
}

const within = (iso: string | null | undefined, since: number, until: number) => {
  if (!iso) return false;
  const t = Date.parse(iso);
  return t >= since && t <= until;
};
const authors = (items: PulseItem[]) => new Set(items.map((i) => i.user?.login).filter(Boolean)).size;

export interface OverviewInput {
  pulls: PulseItem[];
  issues: PulseItem[];
  releases: Release[];
  since: Date;
  until: Date;
  period: PeriodKey;
  /** Hash route of an issue / pull request / the releases page. */
  paths: { issue: (n: number) => string; pull: (n: number) => string; release: (tag: string) => string };
}

/**
 * Pulse overview from REST lists: pull requests merged in the period, opened in the period (and
 * not merged), issues closed / opened in the period, releases published in the period, and
 * "unresolved conversations" (open items created before the period, commented on during it).
 */
export function computeOverview({ pulls, issues, releases, since, until, period, paths }: OverviewInput): PulseOverviewDataPoint {
  const s = since.getTime();
  const u = until.getTime();
  const realIssues = issues.filter((i) => !i.pull_request);
  const merged = pulls.filter((p) => within(p.merged_at, s, u)).sort((a, b) => Date.parse(b.merged_at ?? '') - Date.parse(a.merged_at ?? ''));
  const opened = pulls.filter((p) => within(p.created_at, s, u) && !p.merged_at).sort((a, b) => Date.parse(b.created_at) - Date.parse(a.created_at));
  const closed = realIssues.filter((i) => i.state === 'closed' && within(i.closed_at, s, u));
  const newIssues = realIssues.filter((i) => within(i.created_at, s, u));
  const convo = [...realIssues, ...pulls].filter((i) => i.state === 'open' && Date.parse(i.created_at) < s && within(i.updated_at, s, u) && (i.comments ?? 0) > 0);
  const rel = releases.filter((r) => !r.draft && within(r.published_at, s, u));
  const pt = (i: PulseItem, path: string): InfographicDataPoint => ({
    title: i.title,
    createdAt: i.created_at,
    number: i.number,
    path,
    ...(i.merged_at ? { mergedAt: i.merged_at } : {}),
    ...(i.closed_at && !i.merged_at ? { closedAt: i.closed_at } : {}),
  });
  return {
    period,
    rangeLabel: rangeLabel(since, until),
    totalPullRequests: merged.length + opened.length,
    totalIssues: closed.length + newIssues.length,
    mergedPulls: merged.map((p) => pt(p, paths.pull(p.number))),
    numAuthorsMergedPulls: authors(merged),
    newPulls: opened.map((p) => pt(p, paths.pull(p.number))),
    numAuthorsNewPulls: authors(opened),
    closedIssues: closed.map((i) => pt(i, paths.issue(i.number))),
    numAuthorsClosedIssues: authors(closed),
    newIssues: newIssues.map((i) => pt(i, paths.issue(i.number))),
    numAuthorsNewIssues: authors(newIssues),
    discussions: convo.map((i) => ({ ...pt(i, i.pull_request || 'merged_at' in i ? paths.pull(i.number) : paths.issue(i.number)), commentsCount: i.comments })),
    releases: rel.map((r) => ({ title: r.name ?? r.tag_name, createdAt: r.published_at ?? r.created_at, number: r.id, path: paths.release(r.tag_name) })),
    numAuthorsReleases: rel.length ? 1 : 0,
  };
}

/** Commits per author, most first (legacy top committers, `NUM_AUTHORS = 15` is applied by the chart). */
export function committers(commits: Commit[]): PulseAuthorCommitsDataPoint[] {
  const by = new Map<string, PulseAuthorCommitsDataPoint>();
  for (const c of commits) {
    if (c.parents.length > 1) continue; // excluding merges
    const login = c.author?.login ?? null;
    const key = login ?? c.commit.author?.email ?? c.commit.author?.name ?? '?';
    const e = by.get(key) ?? { name: c.commit.author?.name ?? null, login, gravatar: c.author?.avatar_url ?? null, commits: 0 };
    e.commits++;
    by.set(key, e);
  }
  return [...by.values()].sort((a, b) => b.commits - a.commits || (a.login ?? '').localeCompare(b.login ?? ''));
}

export interface PulseData {
  overview: PulseOverviewDataPoint;
  committers: PulseAuthorCommitsDataPoint[];
  diffstat: PulseDiffstatSummary;
  /** Which sources failed (404 on this server); their sections stay empty. */
  missing: string[];
}

/**
 * Load everything the Pulse page shows. Each list is optional: a source the server does not
 * serve yet (404) leaves its sections empty and is reported in `missing`.
 */
export async function loadPulse(
  api: Client,
  owner: string,
  repo: string,
  defaultBranch: string,
  period: PeriodKey,
  paths: OverviewInput['paths'] & { compare: (base: string, head: string) => string },
  now = new Date(),
): Promise<PulseData> {
  const since = periodStart(period, now);
  const base = repoBase(owner, repo);
  const missing: string[] = [];
  const opt = async <T,>(name: string, p: Promise<T>, fallback: T): Promise<T> => {
    try {
      return await p;
    } catch {
      missing.push(name);
      return fallback;
    }
  };
  const iso = since.toISOString().replace(/\.\d{3}Z$/, 'Z');
  const [pulls, issues, releases, commits, before] = await Promise.all([
    opt('pulls', api.get<PulseItem[]>(`${base}/pulls${qs({ state: 'all', sort: 'updated', direction: 'desc', per_page: 100 })}`), [] as PulseItem[]),
    opt('issues', api.get<PulseItem[]>(`${base}/issues${qs({ state: 'all', since: iso, per_page: 100 })}`), [] as PulseItem[]),
    opt('releases', api.get<Release[]>(`${base}/releases?per_page=100`), [] as Release[]),
    opt('commits', api.get<Commit[]>(`${base}/commits${qs({ sha: defaultBranch, since: iso, per_page: 100 })}`), [] as Commit[]),
    opt('commits', api.get<Commit[]>(`${base}/commits${qs({ sha: defaultBranch, until: iso, per_page: 1 })}`), [] as Commit[]),
  ]);
  // The REST commit list may ignore `since`; filter on the author date as well.
  const inPeriod = commits.filter((c) => {
    const t = Date.parse(c.commit.author?.date ?? c.commit.committer?.date ?? '');
    return Number.isNaN(t) || t >= since.getTime();
  });
  const top = committers(inPeriod);
  let files = 0;
  let additions = 0;
  let deletions = 0;
  const head = inPeriod[0]?.sha;
  const baseSha = before[0]?.sha ?? inPeriod.at(-1)?.parents[0]?.sha;
  if (head && baseSha && baseSha !== head) {
    const cmp = await opt('compare', api.get<Comparison>(`${base}/compare/${encodeURIComponent(baseSha)}...${encodeURIComponent(head)}`), null);
    for (const f of cmp?.files ?? []) (files++, (additions += f.additions), (deletions += f.deletions));
  }
  const overview = computeOverview({ pulls, issues, releases, since, until: now, period, paths });
  const nonMerge = inPeriod.filter((c) => c.parents.length <= 1).length;
  return {
    overview,
    committers: top,
    diffstat: {
      authorsWithCommits: top.length,
      filesChanged: files,
      additions,
      deletions,
      // The REST list covers one branch; all-branch counts need a server-side summary.
      totalCommits: nonMerge,
      masterCommits: nonMerge,
      defaultBranch,
      comparePathUrl: head && baseSha ? paths.compare(baseSha, head) : '',
    },
    missing: [...new Set(missing)],
  };
}

// ---------- contributors (legacy repos-contributors-chart helpers) ----------

/** Legacy contributors chart week. */
export interface Week {
  commits: number;
  additions: number;
  deletions: number;
  week: number;
  date: Date;
}

export type Metric = 'commits' | 'additions' | 'deletions';
export type Totals = Record<Metric, number>;
export type SummarizedCommitMetrics = Record<Metric, Array<[number, number]>>;

/** Legacy helpers/transform-weeks.ts (a single week gets an empty week before it). */
export function transformWeeks(weeks: RawWeek[]): Week[] {
  if (weeks.length === 0) return [];
  let w = weeks;
  if (w.length === 1) w = [{ c: 0, a: 0, d: 0, w: (w[0]?.w || 0) - 7 * 24 * 60 * 60 }, ...w];
  return w.map((x) => ({ commits: x.c, additions: x.a, deletions: x.d, week: x.w * 1000, date: new Date(x.w * 1000) }));
}

/** Legacy helpers/merge-weeks-from-contributors.ts */
export function mergeWeeksFromContributors(contributors: Array<Pick<ContributorStats, 'weeks'>>): Week[] {
  return contributors
    .map((c) => transformWeeks(c.weeks))
    .reduce<Week[]>(
      (acc, weeks) =>
        weeks.map((week, i) => ({
          ...week,
          commits: week.commits + (acc[i]?.commits || 0),
          additions: week.additions + (acc[i]?.additions || 0),
          deletions: week.deletions + (acc[i]?.deletions || 0),
        })),
      [],
    );
}

/** Legacy helpers/compute-metrics-from-weeks.ts */
export function computeMetricsFromWeeks(weeks: Week[]): { totals: Totals; metrics: SummarizedCommitMetrics } {
  const metrics: SummarizedCommitMetrics = {
    commits: weeks.map(({ week, commits }) => [week, commits]),
    additions: weeks.map(({ week, additions }) => [week, additions]),
    deletions: weeks.map(({ week, deletions }) => [week, deletions]),
  };
  const sum = (m: Array<[number, number]>) => m.reduce((acc, [, v]) => acc + v, 0);
  return { metrics, totals: { commits: sum(metrics.commits), additions: sum(metrics.additions), deletions: sum(metrics.deletions) } };
}

/** Legacy helpers/get-week-range-indices.ts */
export function getWeekRangeIndices(weeks: Array<Pick<Week, 'week'>>, range?: { from?: number; to?: number }): { from: number; to: number } {
  const to = range?.to ?? Date.now();
  if (!range || !range.from || !to) return { from: 0, to: weeks.length - 1 };
  const startIndex = weeks.findIndex(({ week }) => week >= (range.from || 0));
  const reverseEndIndex = [...weeks].reverse().findIndex(({ week }) => week <= to);
  if ((startIndex === 0 && reverseEndIndex === -1) || (startIndex === -1 && reverseEndIndex === 0)) return { from: 0, to: weeks.length - 1 };
  return { from: startIndex, to: weeks.length - 1 - reverseEndIndex };
}

/** Legacy helpers/get-previous-saturday.ts */
export function getPreviousSaturday(props?: { periodType: 'week' | 'month'; offset: number }, now = new Date()): number {
  const date = new Date(now);
  date.setHours(0, 0, 0, 0);
  if (props?.periodType === 'week') date.setDate(date.getDate() - props.offset * 7);
  else if (props?.periodType === 'month') date.setMonth(date.getMonth() - props.offset);
  date.setDate(date.getDate() - ((date.getDay() + 1) % 7));
  return date.getTime();
}

/** Legacy CalculatedMaxContext: the shared y max of the per-author charts, padded by 10%. */
export const paddedMax = (values: number[]): number => {
  const m = Math.max(0, ...values);
  return Math.ceil(m + m / 10);
};
