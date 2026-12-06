/** Legacy source: packages/repos-traffic/utils/transform-traffic-data.ts (+ the table item type of
 * components/TrafficDataTable.tsx), adapted to the REST traffic bodies. */
import type { PopularPath, Referrer, TrafficDataPoint } from '../../api/insights';

export interface ChartDataPoint {
  name: string;
  data: number[];
}

export interface TrafficChartData {
  chartData: ChartDataPoint[];
  categories: string[];
  maxValue: number;
  summary: { total: number; unique: number };
}

/** Legacy utils/transform-traffic-data.ts `transformTrafficData`. */
export function transformTrafficData(
  data: { summary: { total: number; unique: number }; counts: TrafficDataPoint[] },
  { includeTotal = true, includeUnique = true }: { includeTotal?: boolean; includeUnique?: boolean } = {},
): TrafficChartData {
  if (!data.counts.length) return { chartData: [], categories: [], maxValue: 0, summary: { total: 0, unique: 0 } };
  const sorted = [...data.counts].sort((a, b) => a.date.getTime() - b.date.getTime());
  const categories = sorted.map((c) => `${String(c.date.getUTCMonth() + 1).padStart(2, '0')}/${String(c.date.getUTCDate()).padStart(2, '0')}`);
  const chartData: ChartDataPoint[] = [];
  if (includeTotal) chartData.push({ name: 'Total', data: sorted.map((c) => c.total) });
  if (includeUnique) chartData.push({ name: 'Unique', data: sorted.map((c) => c.unique) });
  return { chartData, categories, maxValue: Math.max(...chartData.flatMap((s) => s.data), 0), summary: data.summary };
}

export interface TrafficDataItem {
  id: string;
  site: string;
  path?: string;
  title?: string;
  views: number;
  uniqueVisitors: number;
}

export const transformReferringSites = (raw: Referrer[]): TrafficDataItem[] =>
  raw.map((item, index) => ({ id: item.referrer || `unknown-${index}`, site: item.referrer || 'Unknown', views: item.count || 0, uniqueVisitors: item.uniques || 0 }));

export const transformPopularContent = (raw: PopularPath[]): TrafficDataItem[] =>
  raw.map((item, index) => ({ id: item.path || `unknown-${index}`, site: item.title || item.path || 'Unknown', path: item.path, title: item.title, views: item.count || 0, uniqueVisitors: item.uniques || 0 }));

