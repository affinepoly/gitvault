/**
 * Legacy sources: packages/repos-code-frequency/routes/Index.tsx, components/CodeFrequencyChart.tsx,
 * types.ts and routes/Index.module.css (the `tooLargeWrapper` rule, inlined below as utilities).
 *
 * Kept: heading "Code frequency over the history of owner/repo", the `xl` ChartCard
 * "Code frequency" / "Additions and deletions per week", the Additions (data green) and
 * Deletions (data red, negative) column series drawn at the same x (`stacking: 'overlap'`) with
 * 2px radius and no padding, the y title "Frequency" with left-aligned labels inside the plot,
 * the legend at the right, the "Week of %e %b, %Y" tooltip, and the "too many commits" message.
 * Changed: data comes from `GET /repos/{o}/{r}/stats/code_frequency` (`[week, additions,
 * deletions]`, unix seconds) instead of the Rails `graphDataPath`; rendering uses the SVG ChartCard.
 */
import { Link } from '@primer/react';
import type { CodeFrequencyWeek } from '../../api/insights';
import { toMetrics } from './types';
import { ChartCard } from '../chart-card/ChartCard';
import { weekOf } from '../chart-card/chart/scale';

export * from './types';

export function TooLarge() {
  return (
    <div className="d-flex flex-column flex-items-center text-center mx-auto my-6" style={{ maxWidth: 544 }}>
      <h2 className="h3">There are too many commits to generate this graph.</h2>
      <p>
        More information about this data can be found in the{' '}
        <Link inline href="https://docs.gitvault.com/repositories/viewing-activity-and-data-for-your-repository">
          activity documentation
        </Link>
        .
      </p>
    </div>
  );
}

export function CodeFrequency({ owner, repo, data }: { owner: string; repo: string; data: CodeFrequencyWeek[] }) {
  if (!data.length) return null;
  const { additions, deletions } = toMetrics(data);
  return (
    <>
      <h2 className="text-normal d-flex flex-row flex-items-center flex-wrap mb-4">
        <div>
          <span>Code frequency over the history of </span>
          <strong>
            {owner}/{repo}
          </strong>
        </div>
      </h2>
      <ChartCard size="xl">
        <ChartCard.Title>Code frequency</ChartCard.Title>
        <ChartCard.Description>Additions and deletions per week</ChartCard.Description>
        <ChartCard.Chart
          type="column"
          series={[
            { name: 'Additions', data: additions },
            { name: 'Deletions', data: deletions },
          ]}
          yAxisTitle="Frequency"
          colors={['var(--data-green-color-emphasis, var(--data-green-color))', 'var(--data-red-color-emphasis, var(--data-red-color))']}
          xAxisOptions={{ type: 'datetime' }}
          yAxisOptions={{ labelsInside: true }}
          stacking="overlap"
          pointPadding={0}
          groupPadding={0}
          borderRadius={2}
          legend="right"
          tooltipHeader={(t) => weekOf(Number(t))}
          tableXHeader="Week of"
        />
      </ChartCard>
    </>
  );
}
