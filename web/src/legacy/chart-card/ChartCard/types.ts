/**
 * Legacy source: packages/chart-card/ChartCard/types.ts.
 * Changed: the Highcharts option types are replaced by the small option set the SVG renderer
 * (chart/XYChart.tsx) understands; `MarkColor` is unchanged.
 */
export const MarkColor = {
  auburn: '--display-auburn-scale-6',
  blue: '--display-blue-scale-4',
  brown: '--display-brown-scale-5',
  coral: '--display-coral-scale-5',
  cyan: '--display-cyan-scale-5',
  gray: '--display-gray-scale-5',
  green: '--display-green-scale-4',
  indigo: '--display-indigo-scale-7',
  lemon: '--display-lemon-scale-4',
  lime: '--display-lime-scale-4',
  olive: '--display-olive-scale-5',
  orange: '--display-orange-scale-4',
  pine: '--display-pine-scale-5',
  pink: '--display-pink-scale-5',
  plum: '--display-plum-scale-7',
  purple: '--display-purple-scale-5',
  red: '--display-red-scale-6',
  teal: '--display-teal-scale-4',
  yellow: '--display-yellow-scale-4',
} as const;

export type Colors = keyof typeof MarkColor;

/** Category values (`number[]`) or datetime points (`[ms, value][]`). */
export type SeriesData = number[] | Array<[number, number]>;

export type Series = {
  data: SeriesData;
  name: string;
  color?: Colors;
};

export type AxisOptions = {
  title?: string;
  /** Category labels (category axis). */
  categories?: string[];
  type?: 'datetime' | 'category';
  min?: number;
  max?: number;
  allowDecimals?: boolean;
  /** Pixels between ticks (Highcharts `tickPixelInterval`). */
  tickPixelInterval?: number;
  /** Label formatter (y values, or x timestamps on a datetime axis). */
  format?: (v: number) => string;
  /** Datetime x axis: fixed tick unit. */
  unit?: 'year' | 'month' | 'week' | 'day';
  /** y labels drawn inside the plot, left aligned (Highcharts `labels: {align: 'left', x: 5}`). */
  labelsInside?: boolean;
};

export type ChartOptions = {
  xAxis?: AxisOptions;
  yAxis?: AxisOptions;
};

export type Theme = 'green' | 'pine' | 'teal' | 'cyan' | 'blue' | 'indigo' | 'purple' | 'orange';
