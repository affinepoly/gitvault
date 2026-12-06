/**
 * Legacy source: packages/repos-contributors-chart/routes/Index.tsx and components/Skeleton.tsx.
 *
 * Kept: heading "Contributors" with "Contributions per week to {branch}, excluding merge
 * commits", the Period range picker and the Contributions metric menu (`?selectedMetric=`), the
 * main chart, the grid of per-author charts sorted by the selected metric (top 100, authors
 * without commits in the range dropped, an empty cell to even the grid), the skeleton with
 * "Crunching the latest data, just for you. Hang tight…", and the critical Banner messages.
 * Changed: data comes from `GET /repos/{o}/{r}/stats/contributors` (fetchStats polls the 202s)
 * instead of the Rails `graphDataPath`; a 404 shows the calm "not available yet" state; 202 after
 * the retries shows a "still computing" banner; the large-repository "contribution insights"
 * mode (no line counts) is not reachable (the REST body has no flag for it).
 */
import { ActionList, ActionMenu, Banner, Spinner } from '@primer/react';
import { SkeletonBox, SkeletonText } from '@primer/react/experimental';
import { useMemo, useTransition } from 'react';
import { useSearchParams } from 'react-router-dom';
import {
  computeMetricsFromWeeks,
  getWeekRangeIndices,
  mergeWeeksFromContributors,
  paddedMax,
  transformWeeks,
  type ContributorStats,
  type Metric,
  type StatsResult,
} from '../../api/insights';
import ReposContributorsChart, { type Author } from './ReposContributorsChart';
import { RangePicker, useRangeSelection } from './RangeSelection';
import styles from './ReposContributorsChart.module.css';

const METRICS: { [key in Metric]: string } = { commits: 'Commits', additions: 'Additions', deletions: 'Deletions' };

export function Skeleton() {
  return (
    <div className={styles.skeletonBox}>
      <div className="m-3">
        <div className="width-full d-flex flex-column mb-2" style={{ gap: 'var(--base-size-4)' }}>
          <SkeletonText size="titleMedium" className={styles.title} />
          <SkeletonText size="bodySmall" className={styles.subtitle} />
        </div>
        <SkeletonBox className={`${styles.mainChart} rounded-2`} />
      </div>
    </div>
  );
}

export function Crunching() {
  return (
    <div className="text-center p-3">
      <Spinner />
      <p className="mt-2">Crunching the latest data, just for you. Hang tight…</p>
    </div>
  );
}

export interface IndexProps {
  result: StatsResult<ContributorStats[]> | null;
  defaultBranch: string;
  repoHref: string;
  userHref: (login: string) => string;
}

export function Index({ result, defaultBranch, repoHref, userHref }: IndexProps) {
  const [searchParams, setSearchParams] = useSearchParams();
  const raw = searchParams.get('selectedMetric') ?? 'commits';
  const selectedMetric: Metric = raw in METRICS ? (raw as Metric) : 'commits';
  const [isMetricTransitioning, startMetricTransition] = useTransition();
  const rangeSelection = useRangeSelection();
  const isTransitioning = isMetricTransitioning || rangeSelection.isTransitioning;
  const contributors = useMemo(() => (result?.status === 'ok' ? result.data.filter((c) => c.author) : []), [result]);

  const { summaryWeeks, summaryMetrics, from, to } = useMemo(() => {
    const weeks = mergeWeeksFromContributors(contributors);
    const range = getWeekRangeIndices(weeks, { from: rangeSelection.from, to: rangeSelection.to });
    return { summaryWeeks: weeks, summaryMetrics: computeMetricsFromWeeks(weeks), from: range.from, to: range.to };
  }, [contributors, rangeSelection.from, rangeSelection.to]);

  const mapped = useMemo(
    () =>
      contributors
        .map(({ author, weeks }) => {
          if (!author) return null;
          const sliced = transformWeeks(weeks).slice(from, to + 1);
          const { totals, metrics } = computeMetricsFromWeeks(sliced);
          if (totals.commits === 0) return null;
          const a: Author = { id: author.id, login: author.login, avatar: author.avatar_url, path: userHref(author.login) };
          return { author: a, weeks: sliced, totals, metrics };
        })
        .filter((c) => !!c)
        .sort((a, b) => (a.totals[selectedMetric] - b.totals[selectedMetric] < 0 ? 1 : -1))
        .slice(0, 100),
    [contributors, selectedMetric, from, to, userHref],
  );
  const sharedMax = useMemo(() => paddedMax(mapped.map((c) => Math.max(0, ...c.metrics[selectedMetric].map(([, v]) => v)))), [mapped, selectedMetric]);

  const onSelectedMetricChange = (metric: Metric) =>
    startMetricTransition(() =>
      setSearchParams((prev) => {
        const p = new URLSearchParams(prev);
        p.set('selectedMetric', metric);
        return p;
      }),
    );

  const errorMessage =
    result?.status === 'empty'
      ? 'We need at least one non-empty commit with an email to generate this graph'
      : result?.status === 'ok' && result.data.length === 0
        ? "We don't have enough data to generate this graph"
        : undefined;
  if (errorMessage) {
    return (
      <Banner variant="critical" className="mb-3" title="Graph could not be rendered" hideTitle>
        <Banner.Description>{errorMessage}</Banner.Description>
      </Banner>
    );
  }
  if (result?.status === 'computing') {
    return (
      <Banner variant="info" className="mb-3" title="Graph is being computed" hideTitle>
        <Banner.Description>The contributor statistics are still being computed. Reload the page in a moment.</Banner.Description>
      </Banner>
    );
  }

  const isLoaded = result !== null;
  return (
    <div className="d-flex flex-column" style={{ gap: 'var(--base-size-16)' }}>
      <div className="d-flex flex-wrap flex-justify-between">
        <div className={styles.titleContainer}>
          <h1 className="h2">Contributors</h1>
          <p className="color-fg-muted">Contributions per week to {defaultBranch}, excluding merge commits</p>
        </div>
        <div className="d-flex" style={{ gap: 'var(--base-size-8)' }}>
          <RangePicker minDate={summaryWeeks[0]?.week} />
          <ActionMenu>
            <ActionMenu.Button>
              <span className="color-fg-muted">Contributions:</span> {METRICS[selectedMetric]}
            </ActionMenu.Button>
            <ActionMenu.Overlay width="auto">
              <ActionList selectionVariant="single">
                {(Object.keys(METRICS) as Metric[]).map((metric) => (
                  <ActionList.Item key={metric} selected={selectedMetric === metric} onSelect={() => onSelectedMetricChange(metric)}>
                    {METRICS[metric]}
                  </ActionList.Item>
                ))}
              </ActionList>
            </ActionMenu.Overlay>
          </ActionMenu>
        </div>
      </div>
      <div key={selectedMetric} className="d-flex flex-column" style={{ gap: 'var(--base-size-16)' }}>
        {isLoaded && !isTransitioning ? (
          <>
            <ReposContributorsChart selectedMetric={selectedMetric} weeks={summaryWeeks} repoHref={repoHref} {...summaryMetrics} />
            <ul className={styles.chartList}>
              {mapped.map((c, index) => (
                <li key={c.author.id} className={styles.chartListItem}>
                  <ReposContributorsChart {...c} place={index + 1} selectedMetric={selectedMetric} max={sharedMax} repoHref={repoHref} />
                </li>
              ))}
              {mapped.length % 2 !== 0 && <li className={styles.chartListItem} />}
            </ul>
          </>
        ) : (
          <>
            <Skeleton />
            <Crunching />
          </>
        )}
      </div>
    </div>
  );
}
