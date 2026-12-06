/** Legacy source: packages/repos-code-frequency/types.ts (MetricDataPoint) and the series split of
 * components/CodeFrequencyChart.tsx. */
import type { CodeFrequencyWeek } from '../../api/insights';

/** `[ms, value]`, the client representation of additions or deletions (legacy MetricDataPoint). */
export type MetricDataPoint = [number, number];

export function toMetrics(data: CodeFrequencyWeek[]): { additions: MetricDataPoint[]; deletions: MetricDataPoint[] } {
  return { additions: data.map((d) => [d[0] * 1000, d[1]]), deletions: data.map((d) => [d[0] * 1000, d[2]]) };
}

