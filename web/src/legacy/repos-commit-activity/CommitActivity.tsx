/**
 * Legacy sources: packages/repos-commit-activity/routes/Index.tsx and components/CommitActivity.tsx.
 *
 * Kept: heading "Commits over the last year of owner/repo", the `xl` ChartCard "Commits" /
 * "Number of commits per week" with a green column series (pointPadding 0.05, groupPadding 0.02,
 * no border), monthly `%b` x labels, the "Week of %e %b, %Y" tooltip, the "Sorry, No Data Found"
 * blankslate and the loading text.
 * Added (from the older D3 commit activity graph the React chart replaced): clicking a week shows
 * its commits per weekday in a second, medium column chart; the last week is shown by default.
 * Changed: data comes from `GET /repos/{o}/{r}/stats/commit_activity` instead of the Rails
 * `graphs/commit-activity-data` path; rendering uses the SVG ChartCard.
 */
import { GraphIcon } from '@primer/octicons-react';
import { Blankslate } from '@primer/react/experimental';
import { useState } from 'react';
import type { CommitActivityWeek } from '../../api/insights';
import { ChartCard } from '../chart-card/ChartCard';
import { monthLabel, weekOf } from '../chart-card/chart/scale';

export const DAYS = ['Sunday', 'Monday', 'Tuesday', 'Wednesday', 'Thursday', 'Friday', 'Saturday'];

export function NoCommitActivity() {
  return (
    <Blankslate>
      <Blankslate.Visual>
        <GraphIcon size={24} />
      </Blankslate.Visual>
      <Blankslate.Heading>Sorry, No Data Found</Blankslate.Heading>
      <Blankslate.Description>This repository has no recorded commit activity.</Blankslate.Description>
    </Blankslate>
  );
}

export function CommitActivity({ owner, repo, weeks }: { owner: string; repo: string; weeks: CommitActivityWeek[] }) {
  const [selected, setSelected] = useState(weeks.length - 1);
  if (!weeks.length) return <NoCommitActivity />;
  const commits: Array<[number, number]> = weeks.map((w) => [w.week * 1000, w.total]);
  const week = weeks[selected] ?? weeks[weeks.length - 1];
  return (
    <>
      <h2 className="text-normal d-flex flex-row flex-items-center flex-wrap mb-4">
        <div>
          <span>Commits over the last year of </span>
          <strong>
            {owner}/{repo}
          </strong>
        </div>
      </h2>
      <ChartCard size="xl" border padding="normal" visibleControls>
        <ChartCard.Title as="h3">Commits</ChartCard.Title>
        <ChartCard.Description>Number of commits per week</ChartCard.Description>
        <ChartCard.ColumnChart
          options={{ yAxis: { title: 'Commits', allowDecimals: false }, xAxis: { type: 'datetime', unit: 'month', format: monthLabel, tickPixelInterval: 40 } }}
          colors={['green']}
          series={[{ name: 'Commits', data: commits }]}
          pointPadding={0.05}
          groupPadding={0.02}
          tooltipHeader={(t) => weekOf(Number(t))}
          tableXHeader="Week of"
          onPointClick={setSelected}
        />
      </ChartCard>
      {week ? (
        <div className="mt-3">
          <ChartCard size="medium" border padding="normal" visibleControls>
            <ChartCard.Title as="h3">Commits by day</ChartCard.Title>
            <ChartCard.Description>{weekOf(week.week * 1000)}. Select a week above to change it.</ChartCard.Description>
            <ChartCard.ColumnChart
              options={{ yAxis: { title: 'Commits', allowDecimals: false }, xAxis: { title: '', categories: DAYS.map((d) => d.slice(0, 3)) } }}
              colors={['green']}
              series={[{ name: 'Commits', data: week.days }]}
              pointPadding={0.05}
              groupPadding={0.1}
              tableXHeader="Day"
            />
          </ChartCard>
        </div>
      ) : null}
    </>
  );
}
