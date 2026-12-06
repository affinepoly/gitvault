/**
 * Axis maths for the SVG chart renderer that replaces Highcharts in the ported ChartCard
 * (legacy packages/chart-card/ChartCard/Chart.tsx rendered through Highcharts). The rules follow
 * Highcharts' defaults as the legacy charts used them: "nice" linear ticks (1, 2, 2.5, 5 x 10^n)
 * spaced by `tickPixelInterval` (72 px on the y axis), datetime ticks by year, month, week or day
 * with Highcharts' default label formats, and the D3-like `k` formatter of the Pulse chart.
 * Pure functions (no DOM), unit tested in scale.test.ts.
 */

export interface LinearScale {
  min: number;
  max: number;
  ticks: number[];
}

const NICE = [1, 2, 2.5, 5, 10];

/** Smallest "nice" step (1, 2, 2.5, 5 x 10^n) that is at least `raw`. */
export function niceStep(raw: number): number {
  if (!(raw > 0) || !Number.isFinite(raw)) return 1;
  const mag = 10 ** Math.floor(Math.log10(raw));
  const norm = raw / mag;
  const m = NICE.find((n) => n >= norm - 1e-9) ?? 10;
  return m * mag;
}

/**
 * Linear axis covering [dataMin, dataMax] with about `maxTicks` intervals, extended to whole
 * steps (Highcharts `startOnTick`/`endOnTick`). An all-zero axis becomes 0..1 (the traffic
 * graphs force `max: 1` so the zero line sits at the bottom). `allowDecimals: false` keeps the
 * step at least 1.
 */
export function linearScale(dataMin: number, dataMax: number, maxTicks = 5, opts: { min?: number; max?: number; allowDecimals?: boolean } = {}): LinearScale {
  let lo = opts.min ?? Math.min(0, dataMin);
  let hi = opts.max ?? Math.max(0, dataMax);
  if (hi <= lo) hi = lo + 1;
  let step = niceStep((hi - lo) / Math.max(1, maxTicks));
  if (opts.allowDecimals === false && step < 1) step = 1;
  if (opts.min === undefined) lo = Math.floor(lo / step + 1e-9) * step;
  if (opts.max === undefined) hi = Math.ceil(hi / step - 1e-9) * step;
  const ticks: number[] = [];
  const first = Math.ceil(lo / step - 1e-9) * step;
  for (let v = first; v <= hi + step * 1e-6; v += step) ticks.push(round(v));
  return { min: lo, max: hi, ticks };
}

const round = (v: number) => Math.round(v * 1e9) / 1e9 + 0;

/** Number of y intervals for a plot height (Highcharts `tickPixelInterval`, default 72). */
export const tickCount = (plotHeight: number, tickPixelInterval = 72): number => Math.max(1, Math.round(plotHeight / tickPixelInterval));

/** Map a value to a pixel offset in [0, length] (y axes pass `invert` so larger values go up). */
export function project(v: number, s: Pick<LinearScale, 'min' | 'max'>, length: number, invert = false): number {
  const t = s.max === s.min ? 0 : (v - s.min) / (s.max - s.min);
  return invert ? length - t * length : t * length;
}

/** Legacy Pulse y labels: numbers below 1000 as they are, larger ones as `12k`. */
export function kFormat(v: number): string {
  if (Math.abs(v) < 1000) return String(round(v));
  return `${(v / 1000).toFixed(0)}k`;
}

const DAY = 86_400_000;
export const WEEK = 7 * DAY;
const MONTHS = ['Jan', 'Feb', 'Mar', 'Apr', 'May', 'Jun', 'Jul', 'Aug', 'Sep', 'Oct', 'Nov', 'Dec'];

export type DateUnit = 'year' | 'month' | 'week' | 'day';

export interface DateTick {
  t: number;
  label: string;
}

/** Highcharts' default `dateTimeLabelFormats`: year `%Y`, month `%b '%y`, week and day `%e. %b` (UTC). */
export function formatDateTick(t: number, unit: DateUnit): string {
  const d = new Date(t);
  const mon = MONTHS[d.getUTCMonth()] ?? '';
  if (unit === 'year') return String(d.getUTCFullYear());
  if (unit === 'month') return `${mon} '${String(d.getUTCFullYear()).slice(2)}`;
  return `${d.getUTCDate()}. ${mon}`;
}

/** `%b` (the commit activity chart's month labels). */
export const monthLabel = (t: number): string => MONTHS[new Date(t).getUTCMonth()] ?? '';

/** Tooltip header `Week of %e %b, %Y` (contributors, code frequency, commit activity). */
export function weekOf(t: number): string {
  const d = new Date(t);
  return `Week of ${d.getUTCDate()} ${MONTHS[d.getUTCMonth()] ?? ''}, ${d.getUTCFullYear()}`;
}

/**
 * Datetime ticks between `min` and `max` (ms), about `plotWidth / tickPixelInterval` of them
 * (Highcharts x axis default: 100 px). Picks the smallest unit whose tick count fits.
 */
export function dateTicks(min: number, max: number, plotWidth: number, tickPixelInterval = 100, unit?: DateUnit): DateTick[] {
  if (!(max > min)) return [{ t: min, label: formatDateTick(min, 'day') }];
  const want = Math.max(2, Math.floor(plotWidth / tickPixelInterval));
  const span = max - min;
  // Highcharts allows multiples of a unit (days 1-2, weeks 1-2, months 1-6) before moving up.
  const chosen: DateUnit = unit ?? (span / DAY <= want * 2 ? 'day' : span / WEEK <= want * 2 ? 'week' : span / (30 * DAY) <= want * 6 ? 'month' : 'year');
  const ticks: DateTick[] = [];
  if (chosen === 'day' || chosen === 'week') {
    const stepDays = chosen === 'day' ? Math.max(1, Math.ceil(span / DAY / want)) : 7 * Math.max(1, Math.ceil(span / WEEK / want));
    const start = Math.ceil(min / DAY) * DAY;
    for (let t = start; t <= max; t += stepDays * DAY) ticks.push({ t, label: formatDateTick(t, chosen) });
  } else if (chosen === 'month') {
    const months = Math.max(1, Math.ceil(span / (30 * DAY) / want));
    const d = new Date(min);
    let y = d.getUTCFullYear();
    let m = d.getUTCMonth() + (d.getUTCDate() > 1 || d.getUTCHours() > 0 ? 1 : 0);
    for (;;) {
      y += Math.floor(m / 12);
      m %= 12;
      const t = Date.UTC(y, m, 1);
      if (t > max) break;
      ticks.push({ t, label: formatDateTick(t, 'month') });
      m += months;
    }
  } else {
    const years = Math.max(1, Math.ceil(span / (365 * DAY) / want));
    for (let y = new Date(min).getUTCFullYear() + 1; ; y += years) {
      const t = Date.UTC(y, 0, 1);
      if (t > max) break;
      ticks.push({ t, label: String(y) });
    }
  }
  return ticks;
}

/** Smallest gap between consecutive x values (the column width of datetime series). */
export function minGap(xs: number[]): number {
  let gap = Infinity;
  for (let i = 1; i < xs.length; i++) {
    const g = (xs[i] ?? 0) - (xs[i - 1] ?? 0);
    if (g > 0 && g < gap) gap = g;
  }
  return Number.isFinite(gap) ? gap : WEEK;
}

/** Highcharts dash styles (multiplied by the 2 px line width) as SVG `stroke-dasharray`. */
export const DASH: Record<string, string | undefined> = {
  Solid: undefined,
  ShortDash: '6 2',
  Dot: '2 6',
  DashDot: '8 6 2 6',
  LongDash: '16 6',
  ShortDashDotDot: '6 2 2 2 2 2',
  ShortDot: '2 2',
  LongDashDot: '16 6 2 6',
  Dash: '8 6',
  ShortDashDot: '6 2 2 2',
  LongDashDotDot: '16 6 2 6 2 6',
};
export const SERIES_DASH_STYLES = ['Solid', 'ShortDash', 'Dot', 'DashDot', 'LongDash', 'ShortDashDotDot', 'ShortDot', 'LongDashDot', 'Dash', 'ShortDashDot', 'LongDashDotDot'];

/** Escape one CSV field (quotes doubled; fields with comma, quote or newline quoted). */
export function csvField(v: string | number): string {
  const s = String(v);
  return /[",\n\r]/.test(s) ? `"${s.replace(/"/g, '""')}"` : s;
}

export function toCsv(header: string[], rows: Array<Array<string | number>>): string {
  return [header, ...rows].map((r) => r.map(csvField).join(',')).join('\n');
}
