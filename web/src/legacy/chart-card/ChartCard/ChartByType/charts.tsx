/**
 * Legacy sources: packages/chart-card/ChartCard/ChartByType/{LineChart,AreaChart,ColumnChart}.tsx
 * and shared.ts, plus the generic ChartCard/Chart.tsx entry.
 *
 * Kept: the default colour orders (LineDefaultColor, AreaDefaultColor + scale-0 fills,
 * ColumnDefaultColor, the column `theme` scales for several series), the per-series dash styles
 * of line/area charts, solid grid lines on line/area charts, dashed y grid and no x grid on
 * column charts, area stacking `normal` by default, and the ChartTheme colour list for the
 * generic chart. Changed: they render through chart/XYChart.tsx instead of Highcharts; the
 * Highcharts option objects are replaced by the AxisOptions in ../types.ts; the localStorage
 * customisation settings (contrast, labels, line styles) are dropped with the customisation dialog.
 */
import type { ChartOptions, Colors, Series, Theme } from '../types';
import { MarkColor } from '../types';
import { SERIES_DASH_STYLES } from '../../chart/scale';
import { XYChart, type XYChartProps } from '../../chart/XYChart';

const v = (token: string) => `var(${token})`;

export const LineDefaultColor: Colors[] = ['green', 'blue', 'olive', 'indigo', 'teal', 'orange', 'yellow', 'red', 'pink', 'plum', 'purple'];
export const AreaDefaultColor: Colors[] = ['green', 'teal', 'blue', 'indigo', 'orange'];
const AreaDefaultFillColor = ['--display-green-scale-0', '--display-teal-scale-0', '--display-blue-scale-0', '--display-indigo-scale-0', '--display-orange-scale-0'];
export const ColumnDefaultColor: Colors[] = ['pine', 'teal', 'cyan', 'blue', 'indigo', 'purple', 'orange'];

/** Legacy `getTheme(color, false)`, sliced and reversed by series count (`getThemeBySeriesCount`). */
export const getThemeBySeriesCount = (count: number, theme: Theme): string[] =>
  [8, 4, 2, 1, 0]
    .map((n) => `var(--display-${theme}-scale-${n})`)
    .slice(0, count)
    .reverse();

/** Highcharts ChartTheme `colors` (generic ChartCard.Chart). */
export const ChartThemeColors = ['blue', 'green', 'orange', 'pink', 'yellow', 'red', 'purple', 'auburn', 'teal', 'gray'].map((c) => `var(--data-${c}-color-emphasis, var(--data-${c}-color))`);

type Passthrough = Omit<XYChartProps, 'type' | 'series' | 'xAxis' | 'yAxis'>;

export type LineChartProps = { series?: Series[]; options?: ChartOptions; hasDashStyle?: boolean } & Passthrough;

export function LineChart({ series = [], options = {}, hasDashStyle = true, ...rest }: LineChartProps) {
  const specs = series.map((s, i) => ({
    name: s.name,
    data: s.data,
    color: v(MarkColor[s.color ?? LineDefaultColor[i % LineDefaultColor.length] ?? 'green']),
    dash: hasDashStyle ? SERIES_DASH_STYLES[i % SERIES_DASH_STYLES.length] : 'Solid',
  }));
  return <XYChart type="line" series={specs} xAxis={options.xAxis} yAxis={options.yAxis} xGrid="solid" yGrid="solid" {...rest} />;
}

export type AreaChartProps = LineChartProps;

export function AreaChart({ series = [], options = {}, hasDashStyle = true, stacking = 'normal', ...rest }: AreaChartProps) {
  const specs = series.map((s, i) => ({
    name: s.name,
    data: s.data,
    color: v(MarkColor[s.color ?? AreaDefaultColor[i % AreaDefaultColor.length] ?? 'green']),
    fillColor: s.color ? undefined : v(AreaDefaultFillColor[i % AreaDefaultFillColor.length] ?? '--display-green-scale-0'),
    dash: hasDashStyle ? SERIES_DASH_STYLES[i % SERIES_DASH_STYLES.length] : 'Solid',
  }));
  return <XYChart type="area" series={specs} xAxis={options.xAxis} yAxis={options.yAxis} xGrid="solid" yGrid="solid" stacking={stacking} {...rest} />;
}

export type ColumnChartProps = { series?: Array<Omit<Series, 'color'>>; options?: ChartOptions; theme?: Theme; colors?: Colors[] } & Passthrough;

export function ColumnChart({ series = [], options = {}, theme, colors, ...rest }: ColumnChartProps) {
  const isTheme = series.length > 1;
  const palette = isTheme ? getThemeBySeriesCount(series.length, theme ?? 'green') : (colors ?? ColumnDefaultColor).map((c) => v(MarkColor[c]));
  const specs = series.map((s, i) => ({ name: s.name, data: s.data, color: palette[i % palette.length] ?? v(MarkColor.green) }));
  return <XYChart type="column" series={specs} xAxis={options.xAxis} yAxis={options.yAxis} xGrid={false} yGrid="dash" {...rest} />;
}

export type ChartProps = {
  type: 'line' | 'area' | 'column';
  series: Array<{ name: string; data: Series['data'] }>;
  colors?: string[];
  xAxisOptions?: ChartOptions['xAxis'];
  yAxisOptions?: ChartOptions['yAxis'];
  yAxisTitle?: string;
} & Passthrough;

/** Generic `ChartCard.Chart` with the ChartTheme defaults (dashed grid lines on both axes). */
export function Chart({ type, series, colors = ChartThemeColors, xAxisOptions = {}, yAxisOptions = {}, yAxisTitle, ...rest }: ChartProps) {
  const specs = series.map((s, i) => ({ name: s.name, data: s.data, color: colors[i % colors.length] ?? ChartThemeColors[0] ?? '' }));
  return (
    <XYChart
      type={type}
      series={specs}
      xAxis={xAxisOptions}
      yAxis={{ title: yAxisTitle, ...yAxisOptions }}
      xGrid={type === 'column' ? 'dash' : 'solid'}
      yGrid="dash"
      {...rest}
    />
  );
}
