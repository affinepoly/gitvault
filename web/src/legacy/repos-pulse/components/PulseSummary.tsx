/**
 * Legacy sources: packages/repos-pulse/components/PulseSummary.tsx, BlankslateCommits.tsx,
 * ErrorMessage.tsx and loaders/SummaryLoaders.tsx. PulseSummary.module.css is copied unchanged.
 *
 * Changed: the Top committers ChartCard column chart renders through the SVG ChartCard
 * (legacy/chart-card); the avatars under the columns, which legacy injected as Highcharts HTML
 * labels (`overrideOptionsNotRecommended`), are React elements (UserAvatar linking to the
 * profile route), and the tooltip text "N commits authored by login" is kept. Hovercards,
 * `hpcAttrs` and the `Link--muted`/`lines-changed` classes are dropped (the link uses `muted`).
 * The "Fork this repository" action of the blankslate is omitted (no fork write API exposed).
 */
import { Link, Spinner } from '@primer/react';
import { Blankslate, SkeletonText } from '@primer/react/experimental';
import { clsx } from 'clsx';
import type { PulseAuthorCommitsDataPoint, PulseDiffstatSummary } from '../../../api/insights';
import { ChartCard } from '../../chart-card/ChartCard';
import { UserAvatar } from '../../../shell/UserAvatar';
import { usePulsePeriod } from '../contexts/PulsePeriodContext';
import { hasHave, pluralize } from '../helpers/infographic-helpers';
import styles from './PulseSummary.module.css';

const NUM_AUTHORS = 15;

export const ErrorMessage = ({ errorMessage }: { errorMessage: string }) => (
  <div className="text-center p-3">
    <p>{errorMessage}</p>
  </div>
);

export function BlankslateCommits({ owner, repo }: { owner: string; repo: string }) {
  const { selectedPeriod: period } = usePulsePeriod();
  return (
    <div className="mt-3">
      <Blankslate>
        <Blankslate.Heading>
          There hasn&apos;t been any commit activity on {owner}/{repo} over the last {period}
        </Blankslate.Heading>
      </Blankslate>
    </div>
  );
}

const SkeletonLoaderSummary = () => (
  <div className={styles.text}>
    <SkeletonText />
    <SkeletonText />
    <SkeletonText />
  </div>
);

const SkeletonLoaderChart = () => (
  <div className={clsx(styles.summaryBox, 'd-flex flex-items-center flex-justify-center')}>
    <Spinner />
  </div>
);

interface PulseSummaryProps {
  owner: string;
  repo: string;
  committerData: PulseAuthorCommitsDataPoint[];
  diffstatSummary: PulseDiffstatSummary | null;
  loaded: boolean;
  error?: string;
}

export function PulseSummary({ owner, repo, committerData, diffstatSummary, loaded, error }: PulseSummaryProps) {
  if (loaded && !error && (!diffstatSummary || diffstatSummary.totalCommits === 0)) return <BlankslateCommits owner={owner} repo={repo} />;
  const top = committerData.slice(0, NUM_AUTHORS);
  const d = diffstatSummary;
  return (
    <div className={styles.container}>
      <div className={styles.summaryBox}>
        <div>
          <h3 className={styles.title}>Summary</h3>
        </div>
        {loaded && d && !error ? (
          <>
            <div>
              <p className={styles.text}>
                <span>Excluding merges, </span>
                <strong className={styles.strong}>
                  {d.authorsWithCommits} {pluralize(d.authorsWithCommits, 'author')}
                </strong>
                <span> {hasHave(d.authorsWithCommits)} pushed </span>
                <strong className={styles.strong}>
                  {d.masterCommits} {pluralize(d.masterCommits, 'commit')}
                </strong>
                <span> to {d.defaultBranch} and </span>
                <strong className={styles.strong}>
                  {d.totalCommits} {pluralize(d.totalCommits, 'commit')}
                </strong>
                <span> to all branches.</span>
              </p>
            </div>
            <div>
              <p className={`${styles.text} color-fg-muted`}>
                <span>On {d.defaultBranch}, </span>
                <strong className="color-fg-default">
                  {d.filesChanged} {pluralize(d.filesChanged, 'file')}
                </strong>
                <span> {hasHave(d.filesChanged)} changed and there have been </span>
                <Link href={d.comparePathUrl || undefined} muted>
                  <strong className="color-fg-success">{d.additions.toLocaleString()}</strong> <strong className="color-fg-default">{pluralize(d.additions, 'addition')}</strong>
                  <span> and </span>
                  <strong className="color-fg-danger">{d.deletions.toLocaleString()}</strong> <strong className="color-fg-default">{pluralize(d.deletions, 'deletion')}</strong>
                </Link>
              </p>
            </div>
          </>
        ) : error ? (
          <div className="d-flex flex-items-center flex-justify-center">
            <ErrorMessage errorMessage={error} />
          </div>
        ) : (
          <SkeletonLoaderSummary />
        )}
      </div>
      <div className={styles.chartContainer}>
        {loaded && !error ? (
          <ChartCard size="small" border padding="normal" visibleControls>
            <ChartCard.Title as="h2">Top committers</ChartCard.Title>
            <ChartCard.ColumnChart
              series={[{ name: 'Commits', data: top.map((u) => u.commits) }]}
              theme="green"
              options={{
                yAxis: { title: 'Commits', allowDecimals: false, min: 0, max: Math.max(1, ...top.map((u) => u.commits)) },
                xAxis: { title: '', categories: top.map((u, i) => u.login || `User ${i}`), min: 0, max: NUM_AUTHORS - 1 },
              }}
              tableXHeader="Author"
              pointPadding={0.1}
              groupPadding={0.2}
              xLabel={(i) => {
                const u = top[i];
                if (!u) return null;
                return u.login ? (
                  <Link href={`#/${encodeURIComponent(u.login)}`} aria-label={u.login} className="d-block">
                    <UserAvatar login={u.login} src={u.gravatar ?? undefined} size={16} square />
                  </Link>
                ) : (
                  <UserAvatar login={u.name ?? '?'} size={16} square />
                );
              }}
              tooltipText={(i, v) => `${v} ${v === 1 ? 'commit' : 'commits'} authored by ${top[i]?.login || top[i]?.name || 'Unknown'}`}
            />
          </ChartCard>
        ) : error ? null : (
          <SkeletonLoaderChart />
        )}
      </div>
    </div>
  );
}
