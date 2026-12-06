/**
 * Legacy source: packages/repos-contributors-chart/components/ReposContributorsChart.tsx
 * (ReposContributorsChart.module.css only kept its class map; the two rules are re-written in
 * ReposContributorsChart.module.css with tokens).
 *
 * Kept: the ChartCard per chart (`medium` for the repository, `small` per author), the title
 * ("Commits over time" / author login link), the description ("Weekly from … to …" / commit
 * count link and ++/-- totals), the 40px avatar as leading visual, the `#place` Label as trailing
 * visual, the column series in the theme blue with 2px radius and no padding, the tooltip
 * "Week of %e %b, %Y", left-aligned y labels inside the plot (25 px tick interval for authors),
 * the CSV header "Week of", and the shared y max for the author charts.
 * Changed: the SVG ChartCard replaces Highcharts, so the range navigator/scrollbar under the
 * main chart is not drawn (the Period menu sets the range) and the per-author charts render
 * directly instead of waiting for an IntersectionObserver; hovercards are dropped; links use
 * hash routes.
 */
import { Label, Link } from '@primer/react';
import type { Metric, SummarizedCommitMetrics, Totals, Week } from '../../api/insights';
import { ChartCard } from '../chart-card/ChartCard';
import { weekOf } from '../chart-card/chart/scale';
import { UserAvatar } from '../../shell/UserAvatar';
import { useRangeSelection } from './RangeSelection';
import styles from './ReposContributorsChart.module.css';

export interface Author {
  id: number;
  login: string;
  avatar?: string;
  path: string;
}

export interface ReposContributorsChartProps {
  author?: Author;
  weeks: Week[];
  totals: Totals;
  metrics: SummarizedCommitMetrics;
  selectedMetric: Metric;
  onlyCommits?: boolean;
  place?: number;
  /** Shared y max of the author charts (legacy CalculatedMaxContext). */
  max?: number;
  /** `#/{owner}/{repo}` for the commit links. */
  repoHref: string;
}

const DATE_FORMAT_OPTIONS: Intl.DateTimeFormatOptions = { month: 'short', day: 'numeric', year: 'numeric' };

export default function ReposContributorsChart({ author, weeks, totals, metrics, selectedMetric, onlyCommits = false, place, max, repoHref }: ReposContributorsChartProps) {
  const rangeSelection = useRangeSelection();
  const metricDisplayName = `${selectedMetric.slice(0, 1).toUpperCase()}${selectedMetric.slice(1)}`;
  const firstDate = rangeSelection.from ? new Date(rangeSelection.from) : weeks[0]?.date;
  const lastDate = rangeSelection.to ? new Date(rangeSelection.to) : weeks.at(-1)?.date;
  const size = author ? 'small' : 'medium';
  const data = author ? metrics[selectedMetric] : metrics[selectedMetric].filter(([t]) => (!rangeSelection.from || t >= rangeSelection.from) && (!rangeSelection.to || t <= rangeSelection.to));

  return (
    <ChartCard size={size}>
      <ChartCard.Title as="h2">
        {author ? (
          <span className="d-flex flex-items-center flex-justify-start">
            <Link href={author.path}>{author.login}</Link>
            <span className="sr-only">&apos;s {metricDisplayName}</span>
          </span>
        ) : (
          <span>{metricDisplayName} over time</span>
        )}
      </ChartCard.Title>
      <ChartCard.Description>
        {author ? (
          <AuthorDescription author={author} totals={totals} onlyCommits={onlyCommits} repoHref={repoHref} />
        ) : (
          <span>
            Weekly from {firstDate?.toLocaleDateString(undefined, DATE_FORMAT_OPTIONS)} to {lastDate?.toLocaleDateString(undefined, DATE_FORMAT_OPTIONS)}
          </span>
        )}
      </ChartCard.Description>
      {author ? (
        <ChartCard.LeadingVisual>
          <Link href={author.path}>
            <UserAvatar login={author.login} src={author.avatar} size={40} />
            <span className="sr-only">{author.login}</span>
          </Link>
        </ChartCard.LeadingVisual>
      ) : null}
      {place ? (
        <ChartCard.TrailingVisual>
          <Label>#{place}</Label>
        </ChartCard.TrailingVisual>
      ) : null}
      <ChartCard.Chart
        type="column"
        series={[{ name: metricDisplayName, data }]}
        yAxisTitle={author ? undefined : 'Contributions'}
        xAxisOptions={{ type: 'datetime' }}
        yAxisOptions={{ labelsInside: true, tickPixelInterval: author ? 25 : 29, ...(author && max ? { min: 0, max } : {}) }}
        pointPadding={0}
        groupPadding={0}
        borderRadius={2}
        tooltipHeader={(t) => weekOf(Number(t))}
        tableXHeader="Week of"
      />
    </ChartCard>
  );
}

function AuthorDescription({ author, onlyCommits, totals: { additions, deletions, commits }, repoHref }: { author: Author; onlyCommits: boolean; totals: Totals; repoHref: string }) {
  return (
    <div className={styles.authorDescriptionWrapper}>
      <Link href={`${repoHref}/commits?author=${encodeURIComponent(author.login)}`} muted>
        {commits.toLocaleString()} commit{commits > 1 ? 's' : ''}
      </Link>
      {!onlyCommits ? (
        <span className={styles.additionsDeletionsWrapper}>
          <span className="color-fg-success">{additions.toLocaleString()} ++</span>
          <span className="color-fg-danger">{deletions.toLocaleString()} --</span>
        </span>
      ) : null}
    </div>
  );
}
