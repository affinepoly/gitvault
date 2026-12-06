/**
 * Legacy sources: packages/repos-traffic/routes/Traffic.tsx, components/{RealTrafficGraph,
 * TrafficGraph,TrafficDataTable,TrafficError,TrafficLoading}.tsx, components/tables/
 * {SitesTrafficTable,ContentTrafficTable}.tsx, utils/transform-traffic-data.ts and
 * components/Traffic.module.css (copied unchanged as Traffic.module.css).
 *
 * Kept: "Git clones" and "Visitors" sections with two medium line-chart cards each (title,
 * "N Clones"/"N Unique cloners"/… description, y axis title, MM/DD categories, forced max 1 for
 * all-zero data, the "No data to show for this period." blankslate), the Referring sites and
 * Popular content DataTables (Site/Content, Views, Unique Visitors; 200px truncation), the
 * empty-table blankslate, the loading text, and the push-access error message.
 * Changed: data comes from the REST traffic endpoints (views, clones `?per=day`,
 * popular/referrers, popular/paths) instead of the Rails `graphs/traffic-data` payload, so the
 * referring-pages drill-down (`top_referrer_paths`, not in REST) is not offered; links to popular
 * content open the hash route of the path; hovercards are dropped; the charts render through the
 * SVG ChartCard.
 */
import { GraphIcon } from '@primer/octicons-react';
import { Heading, Link, Spinner, Truncate } from '@primer/react';
import { Blankslate, DataTable, Table, type Column } from '@primer/react/experimental';
import { clsx } from 'clsx';
import type { ReactNode } from 'react';
import { ChartCard } from '../chart-card/ChartCard';
import styles from './Traffic.module.css';
import type { TrafficChartData, TrafficDataItem } from './transform-traffic-data';

export * from './transform-traffic-data';

export function LoadingState() {
  return (
    <div className="text-center p-3">
      <Spinner />
      <p className="mt-2">Crunching the latest data, just for you. Hang tight…</p>
    </div>
  );
}

export function TrafficError({ error }: { error: string }) {
  return (
    <div className="text-center p-3">
      <p>
        {error.includes('Not Found') || error.includes('Forbidden') || error.includes('push access')
          ? 'Traffic data is only available for private repositories with push access.'
          : 'There was an error fetching the data'}
      </p>
    </div>
  );
}

function describe(title: string, summary: TrafficChartData['summary']): string {
  const t = title.toLowerCase();
  if (t.includes('unique')) {
    if (t.includes('cloner')) return `${summary.unique.toLocaleString()} Unique cloners`;
    if (t.includes('visitor')) return `${summary.unique.toLocaleString()} Unique visitors`;
    return `${summary.unique.toLocaleString()} Unique`;
  }
  if (t.includes('clone')) return `${summary.total.toLocaleString()} Clones`;
  if (t.includes('view')) return `${summary.total.toLocaleString()} Views`;
  return `${summary.total.toLocaleString()} Total`;
}

export function RealTrafficGraph({ data, loading, title, yAxisTitle }: { data: TrafficChartData | undefined; loading: boolean; title: string; yAxisTitle: string }) {
  if (loading)
    return (
      <div className={`flex-1 min-width-0 ${styles.containerHeight}`}>
        <LoadingState />
      </div>
    );
  if (!data || !data.chartData.length || !data.categories.length) {
    return (
      <div className={clsx(styles.bottomSectionColumn, 'pb-6')}>
        <h3 className="f4 text-semibold mb-2">{title}</h3>
        <div className="mt-3">
          <Blankslate border>
            <Blankslate.Visual>
              <GraphIcon size="medium" />
            </Blankslate.Visual>
            <Blankslate.Heading as="h4" className="mb-2 f5">
              No data to show for this period.
            </Blankslate.Heading>
          </Blankslate>
        </div>
      </div>
    );
  }
  return (
    <div className="flex-1 min-width-0">
      <ChartCard size="medium">
        <ChartCard.Title as="h3">{title}</ChartCard.Title>
        <ChartCard.Description>{describe(title, data.summary)}</ChartCard.Description>
        <ChartCard.LineChart series={data.chartData} options={{ xAxis: { categories: data.categories, title: '' }, yAxis: { title: yAxisTitle, max: data.maxValue > 0 ? undefined : 1 } }} />
      </ChartCard>
    </div>
  );
}

function TrafficDataTable({ title, id, data, columns, emptyMessage }: { title: ReactNode; id: string; data: TrafficDataItem[]; columns: Array<Column<TrafficDataItem>>; emptyMessage: string }) {
  return (
    <div className={clsx(styles.bottomSectionColumn, 'pb-6')}>
      <Heading as="h2" id={id} className="f3 text-semibold mb-1 color-fg-default">
        {title}
      </Heading>
      <div className="mt-3">
        {data.length > 0 ? (
          <Table.Container>
            <DataTable aria-labelledby={id} data={data} columns={columns} />
          </Table.Container>
        ) : (
          <Blankslate border>
            <Blankslate.Heading as="h3" className="mb-2 f4">
              {emptyMessage}
            </Blankslate.Heading>
            <Blankslate.Description className="f5">Data in this table may take several days to appear.</Blankslate.Description>
          </Blankslate>
        )}
      </div>
    </div>
  );
}

const hasData = (d: TrafficDataItem[]) => d.some((i) => i.views > 0 || i.uniqueVisitors > 0);

export function SitesTrafficTable({ referringSites }: { referringSites: TrafficDataItem[] }) {
  return (
    <TrafficDataTable
      title="Referring sites"
      id="referring-sites"
      data={hasData(referringSites) ? referringSites : []}
      emptyMessage="No referring sites data available for this period"
      columns={[
        {
          header: 'Site',
          field: 'site',
          rowHeader: true,
          renderCell: (item) => (
            <Truncate title={item.site || 'Unknown'} inline maxWidth="200px">
              {item.site || 'Unknown'}
            </Truncate>
          ),
        },
        { header: 'Views', field: 'views' },
        { header: 'Unique Visitors', field: 'uniqueVisitors' },
      ]}
    />
  );
}

export function ContentTrafficTable({ data }: { data: TrafficDataItem[] }) {
  return (
    <TrafficDataTable
      title="Popular content"
      id="popular-content"
      data={hasData(data) ? data : []}
      emptyMessage="No popular content data available for this period"
      columns={[
        {
          header: 'Content',
          field: 'site',
          rowHeader: true,
          renderCell: (item) => {
            const display = item.title || item.site || 'Unknown';
            const path = item.path ?? '';
            return path.startsWith('/') ? (
              <Link href={`#${path}`}>
                <Truncate title={display} maxWidth="200px" inline>
                  {display}
                </Truncate>
              </Link>
            ) : (
              <Truncate title={display} maxWidth="200px" inline>
                {display}
              </Truncate>
            );
          },
        },
        { header: 'Views', field: 'views' },
        { header: 'Unique Visitors', field: 'uniqueVisitors' },
      ]}
    />
  );
}

export interface TrafficProps {
  clones?: TrafficChartData;
  cloners?: TrafficChartData;
  views?: TrafficChartData;
  visitors?: TrafficChartData;
  referringSites: TrafficDataItem[];
  popularContent: TrafficDataItem[];
  isLoading: boolean;
  error?: string;
}

export function Traffic({ clones, cloners, views, visitors, referringSites, popularContent, isLoading, error }: TrafficProps) {
  return (
    <div className="width-full">
      {error && <TrafficError error={error} />}
      <Heading as="h2" className="f3 text-semibold mb-1 color-fg-default mt-3">
        Git clones
      </Heading>
      <div className="d-flex flex-wrap mt-2" style={{ gap: 'var(--base-size-24)' }}>
        <RealTrafficGraph data={clones} loading={isLoading} title="Clones in last 14 days" yAxisTitle="Clones" />
        <RealTrafficGraph data={cloners} loading={isLoading} title="Unique cloners in last 14 days" yAxisTitle="Cloners" />
      </div>
      <Heading as="h2" className="f3 text-semibold mb-1 color-fg-default mt-4">
        Visitors
      </Heading>
      <div className="d-flex flex-wrap mt-2" style={{ gap: 'var(--base-size-24)' }}>
        <RealTrafficGraph data={views} loading={isLoading} title="Total views in last 14 days" yAxisTitle="Total views" />
        <RealTrafficGraph data={visitors} loading={isLoading} title="Unique visitors in last 14 days" yAxisTitle="Unique visitors" />
      </div>
      <div className="d-flex flex-wrap mt-4" style={{ gap: 'var(--base-size-24)' }}>
        {isLoading ? (
          <LoadingState />
        ) : (
          <>
            <SitesTrafficTable referringSites={referringSites} />
            <ContentTrafficTable data={popularContent} />
          </>
        )}
      </div>
    </div>
  );
}
