/**
 * SVG renderer for the ported ChartCard. Replaces the Highcharts renderer of the legacy
 * packages/chart-card/ChartCard/Chart.tsx (Highcharts is not a dependency of this app) and
 * reproduces the legacy look from ChartCard/chart-theme.ts: no chart background, 12 px muted
 * axis labels and titles, x axis line in `--borderColor-default`, grid lines in
 * `--borderColor-muted` (dashed on column charts and the theme default, solid on line and area
 * charts), 2 px lines without markers, column borders in `--bgColor-default`, the legend at the
 * top left (or right, code frequency), and a tooltip box (`--bgColor-default`, muted border,
 * 6 px radius, 10 px padding) with the point key and one row per series.
 *
 * The data rows that Highcharts' `getDataRows()` gave the card (View as table, Download CSV) are
 * published through the ChartCard context. Values and labels are rendered as React text.
 */
import { use, useEffect, useLayoutEffect, useMemo, useRef, useState, type ReactNode } from 'react';
import ChartCardContext from '../ChartCard/context';
import type { AxisOptions, SeriesData } from '../ChartCard/types';
import { heightOf } from '../shared';
import { DASH, dateTicks, kFormat, linearScale, minGap, project, tickCount } from './scale';
import styles from './XYChart.module.css';

export interface XYSeriesSpec {
  name: string;
  data: SeriesData;
  /** CSS colour (usually `var(--display-…)`). */
  color: string;
  fillColor?: string;
  /** Highcharts dash style name (`Solid`, `ShortDash`, …). */
  dash?: string;
}

export interface XYChartProps {
  type: 'line' | 'area' | 'column';
  series: XYSeriesSpec[];
  xAxis?: AxisOptions;
  yAxis?: AxisOptions;
  /** `normal` stacks values; `overlap` draws the series at the same x (code frequency). */
  stacking?: 'normal' | 'overlap';
  xGrid?: 'solid' | 'dash' | false;
  yGrid?: 'solid' | 'dash';
  /** Default: top when there is more than one series. */
  legend?: 'top' | 'right' | false;
  /** Highcharts column `pointPadding` / `groupPadding` (defaults 0.1 / 0.2). */
  pointPadding?: number;
  groupPadding?: number;
  borderRadius?: number;
  /** Tooltip header for a point key (category label or timestamp). */
  tooltipHeader?: (key: string | number) => string;
  /** One-line tooltip instead of the table (Pulse top committers). */
  tooltipText?: (index: number, value: number) => string;
  /** Custom x label under each category (Pulse avatars). */
  xLabel?: (index: number) => ReactNode;
  /** First column of the data table (Highcharts: `Category` / `DateTime`). */
  tableXHeader?: string;
  /** Called with the index (in x order) of the point under the pointer on click. */
  onPointClick?: (index: number) => void;
  /** Height in pixels; defaults to the card size. */
  height?: number;
}

interface Pt {
  x: number;
  y: number;
}

const charW = 6.6;
const pad2 = (n: number) => String(n).padStart(2, '0');
const isoDay = (t: number) => {
  const d = new Date(t);
  return `${d.getUTCFullYear()}-${pad2(d.getUTCMonth() + 1)}-${pad2(d.getUTCDate())}`;
};

function normalize(data: SeriesData, datetime: boolean): Pt[] {
  return (data as Array<number | [number, number]>).map((v, i) => (Array.isArray(v) ? { x: datetime ? v[0] : i, y: v[1] } : { x: i, y: v }));
}

export function XYChart({
  type,
  series,
  xAxis = {},
  yAxis = {},
  stacking,
  xGrid = type === 'column' ? false : 'solid',
  yGrid = type === 'column' ? 'dash' : 'solid',
  legend,
  pointPadding = 0.1,
  groupPadding = 0.2,
  borderRadius = 0,
  tooltipHeader,
  tooltipText,
  xLabel,
  tableXHeader,
  height: heightProp,
  onPointClick,
}: XYChartProps) {
  const { size, title, setTable } = use(ChartCardContext);
  const ref = useRef<HTMLDivElement>(null);
  const [width, setWidth] = useState(0);
  const [hover, setHover] = useState<number | null>(null);
  const datetime = xAxis.type === 'datetime';
  const sparkline = size === 'sparkline';
  const legendPos = legend ?? (series.length > 1 && !sparkline ? 'top' : false);
  const totalHeight = heightProp ?? heightOf(size ?? 'medium');

  useLayoutEffect(() => {
    const el = ref.current;
    if (!el) return;
    setWidth(el.clientWidth);
    if (typeof ResizeObserver === 'undefined') return;
    const ro = new ResizeObserver(() => setWidth(el.clientWidth));
    ro.observe(el);
    return () => ro.disconnect();
  }, []);

  const pts = useMemo(() => series.map((s) => normalize(s.data, datetime)), [series, datetime]);
  const xs = useMemo(() => {
    const set = new Set<number>();
    for (const p of pts) for (const q of p) set.add(q.x);
    return [...set].sort((a, b) => a - b);
  }, [pts]);

  // Data rows for View as table / Download CSV (Highcharts getDataRows()).
  useEffect(() => {
    const header = [tableXHeader ?? (datetime ? 'DateTime' : 'Category'), ...series.map((s) => s.name)];
    const rows = xs.map((x) => [
      datetime ? isoDay(x) : (xAxis.categories?.[x] ?? String(x)),
      ...pts.map((p) => p.find((q) => q.x === x)?.y ?? ''),
    ]);
    setTable?.({ header, rows });
  }, [xs, pts, series, datetime, xAxis.categories, tableXHeader, setTable]);

  const legendH = legendPos === 'top' ? 24 : 0;
  const height = totalHeight - legendH;

  // y extent (stacked sums for `normal`)
  let yLo = 0;
  let yHi = 0;
  if (stacking === 'normal') {
    for (const x of xs) {
      let pos = 0;
      let neg = 0;
      for (const p of pts) {
        const v = p.find((q) => q.x === x)?.y ?? 0;
        if (v >= 0) pos += v;
        else neg += v;
      }
      yHi = Math.max(yHi, pos);
      yLo = Math.min(yLo, neg);
    }
  } else {
    for (const p of pts) for (const q of p) (yHi = Math.max(yHi, q.y)), (yLo = Math.min(yLo, q.y));
  }

  const showAxes = !sparkline;
  const top = sparkline ? 2 : 8;
  const bottom = showAxes ? (xLabel ? 30 : 22) + (xAxis.title ? 16 : 0) : 2;
  const plotH = Math.max(10, height - top - bottom);
  const yScale = linearScale(yLo, yHi, tickCount(plotH, yAxis.tickPixelInterval ?? 72), { min: yAxis.min, max: yAxis.max, allowDecimals: yAxis.allowDecimals });
  const yFmt = yAxis.format ?? kFormat;
  const yLabelW = Math.max(...yScale.ticks.map((t) => yFmt(t).length)) * charW;
  const left = !showAxes ? 2 : yAxis.labelsInside ? 2 + (yAxis.title ? 18 : 0) : yLabelW + 10 + (yAxis.title ? 20 : 0);
  const right = yAxis.labelsInside ? 2 : 10;
  const plotW = Math.max(10, width - left - right);

  // x mapping
  // A category axis with `max` keeps max + 1 slots (Pulse: `xAxis: {min: 0, max: 14}`).
  const n = datetime ? xs.length : Math.max(xAxis.categories?.length ?? 0, xAxis.max !== undefined ? xAxis.max + 1 : 0, ...pts.map((p) => p.length));
  const gap = datetime ? minGap(xs) : 1;
  const xMin = datetime ? (xs[0] ?? 0) - (type === 'column' ? gap / 2 : 0) : 0;
  const xMax = datetime ? (xs.at(-1) ?? 0) + (type === 'column' ? gap / 2 : 0) : n;
  const band = datetime ? (xMax > xMin ? (gap / (xMax - xMin)) * plotW : plotW) : plotW / Math.max(1, n);
  const xPos = (x: number) => (datetime ? (xMax > xMin ? ((x - xMin) / (xMax - xMin)) * plotW : plotW / 2) : (x + 0.5) * band);
  const yPos = (v: number) => project(v, yScale, plotH, true);

  // x ticks
  let xTicks: Array<{ x: number; label: string }> = [];
  if (showAxes) {
    if (datetime) {
      xTicks = dateTicks(xMin, xMax, plotW, xAxis.tickPixelInterval ?? 100, xAxis.unit).map((t) => ({ x: xPos(t.t), label: xAxis.format ? xAxis.format(t.t) : t.label }));
    } else {
      const cats = xAxis.categories ?? [];
      const maxLen = Math.max(1, ...cats.map((c) => c.length));
      const step = Math.max(1, Math.ceil((maxLen * charW + 8) / Math.max(1, band)));
      xTicks = Array.from({ length: n }, (_, i) => i)
        .filter((i) => i % step === 0)
        .map((i) => ({ x: xPos(i), label: xLabel ? '' : (cats[i] ?? '') }));
    }
  }

  // hover
  const onMove = (e: React.MouseEvent<SVGRectElement>) => {
    const box = e.currentTarget.getBoundingClientRect();
    const px = e.clientX - box.left;
    let best = 0;
    let bestD = Infinity;
    xs.forEach((x, i) => {
      const d = Math.abs(xPos(x) - px);
      if (d < bestD) (bestD = d), (best = i);
    });
    setHover(xs.length ? best : null);
  };
  const hx = hover === null ? null : xs[hover];

  // shapes
  const shapes: ReactNode[] = [];
  const base = yPos(Math.max(yScale.min, Math.min(0, yScale.max)));
  if (type === 'column') {
    const slot = band * (1 - 2 * groupPadding);
    const per = stacking ? 1 : Math.max(1, series.length);
    const colW = Math.max(1, (slot / per) * (1 - 2 * pointPadding));
    xs.forEach((x) => {
      let pos = 0;
      let neg = 0;
      pts.forEach((p, si) => {
        const v = p.find((q) => q.x === x)?.y;
        if (v === undefined) return;
        let y0 = 0;
        let y1 = v;
        if (stacking === 'normal') {
          if (v >= 0) (y0 = pos), (y1 = pos + v), (pos += v);
          else (y0 = neg), (y1 = neg + v), (neg += v);
        }
        const cx = xPos(x) - slot / 2 + (stacking ? 0 : si * (slot / per)) + (slot / per - colW) / 2;
        const ya = yPos(y0);
        const yb = yPos(y1);
        const s = series[si];
        shapes.push(
          <rect
            key={`${si}-${x}`}
            x={cx}
            y={Math.min(ya, yb)}
            width={colW}
            height={Math.max(v === 0 ? 0 : 1, Math.abs(ya - yb))}
            rx={Math.min(borderRadius, colW / 2)}
            fill={s?.color}
            stroke="var(--bgColor-default)"
            strokeWidth={colW > 3 ? 1 : 0}
            opacity={hx !== null && hx !== x ? 0.75 : 1}
          />,
        );
      });
    });
  } else {
    const below = xs.map(() => 0);
    pts.forEach((p, si) => {
      const s = series[si];
      const line: Array<[number, number]> = [];
      const floor: Array<[number, number]> = [];
      xs.forEach((x, xi) => {
        const v = p.find((q) => q.x === x)?.y;
        if (v === undefined) return;
        const b = type === 'area' && stacking !== 'overlap' ? (below[xi] ?? 0) : 0;
        line.push([xPos(x), yPos(b + v)]);
        floor.push([xPos(x), yPos(b)]);
        if (type === 'area') below[xi] = b + v;
      });
      if (!line.length) return;
      const d = line.map(([a, b], i) => `${i ? 'L' : 'M'}${a.toFixed(1)},${b.toFixed(1)}`).join('');
      if (type === 'area') {
        const back = [...floor].reverse().map(([a, b]) => `L${a.toFixed(1)},${b.toFixed(1)}`).join('');
        shapes.push(<path key={`f${si}`} d={`${d}${back}Z`} fill={s?.fillColor ?? s?.color} fillOpacity={s?.fillColor ? 1 : 0.25} stroke="none" />);
      }
      shapes.push(<path key={`l${si}`} d={d} fill="none" stroke={s?.color} strokeWidth={sparkline ? 1.5 : 2} strokeDasharray={DASH[s?.dash ?? 'Solid']} strokeLinejoin="round" strokeLinecap="round" />);
      if (hx !== null && hx !== undefined) {
        const v = p.find((q) => q.x === hx)?.y;
        const xi = xs.indexOf(hx);
        const b = type === 'area' && stacking !== 'overlap' ? pts.slice(0, si).reduce((acc, pp) => acc + (pp.find((q) => q.x === hx)?.y ?? 0), 0) : 0;
        if (v !== undefined && xi >= 0) shapes.push(<circle key={`m${si}`} cx={xPos(hx)} cy={yPos(b + v)} r={4} fill={s?.color} stroke="var(--bgColor-default)" strokeWidth={1} />);
      }
    });
  }

  const tooltip = (() => {
    if (hx === null || hx === undefined || sparkline) return null;
    const key = datetime ? hx : (xAxis.categories?.[hx] ?? String(hx));
    const header = tooltipHeader ? tooltipHeader(key) : datetime ? isoDay(hx) : String(key);
    const vals = series.map((s, si) => ({ s, v: pts[si]?.find((q) => q.x === hx)?.y }));
    const xpx = left + xPos(hx);
    const flip = xpx > left + plotW * 0.6;
    const style = flip ? { right: Math.max(0, width - xpx + 12), top: top + 4 } : { left: xpx + 12, top: top + 4 };
    if (tooltipText) {
      return (
        <div className={styles.tooltip} style={style} role="status">
          {tooltipText(xs.indexOf(hx), vals[0]?.v ?? 0)}
        </div>
      );
    }
    return (
      <div className={styles.tooltip} style={style} role="status">
        <table className={styles.tooltipTable}>
          <thead>
            <tr>
              <th colSpan={2} className={styles.tooltipHeader}>
                {header}
              </th>
            </tr>
          </thead>
          <tbody>
            {vals.map(({ s, v }) =>
              v === undefined ? null : (
                <tr key={s.name}>
                  <td className={styles.tooltipCell}>
                    <span className={type === 'column' ? styles.symbolSquare : styles.symbolCircle} style={{ background: s.color }} /> {s.name}
                  </td>
                  <td className={styles.tooltipValue}>
                    <strong>{v.toLocaleString()}</strong>
                  </td>
                </tr>
              ),
            )}
          </tbody>
        </table>
      </div>
    );
  })();

  const legendEl = legendPos ? (
    <ul className={legendPos === 'right' ? styles.legendRight : styles.legendTop} aria-hidden="true">
      {series.map((s) => (
        <li key={s.name} className={styles.legendItem}>
          {type === 'column' ? (
            <span className={styles.symbolSquare} style={{ background: s.color }} />
          ) : (
            <svg width="16" height="10" className={styles.legendLine}>
              <line x1="0" y1="5" x2="16" y2="5" stroke={s.color} strokeWidth="2" strokeDasharray={DASH[s.dash ?? 'Solid']} />
            </svg>
          )}
          <span>{s.name}</span>
        </li>
      ))}
    </ul>
  ) : null;

  return (
    <div className={legendPos === 'right' ? styles.rowWrap : undefined}>
      {legendPos === 'top' ? legendEl : null}
      <div ref={ref} className={styles.container} style={{ height }} onMouseLeave={() => setHover(null)}>
        {width > 0 ? (
          <svg width={width} height={height} role="img" aria-label={`${title ? `${title}. ` : ''}Use the Chart options menu to view the data as a table.`} className={styles.svg}>
            <g transform={`translate(${left},${top})`}>
              {showAxes &&
                yScale.ticks.map((t) => (
                  <line key={`g${t}`} x1={0} x2={plotW} y1={yPos(t)} y2={yPos(t)} stroke="var(--borderColor-muted)" strokeWidth={1} strokeDasharray={yGrid === 'dash' ? '4 3' : undefined} shapeRendering="crispEdges" />
                ))}
              {showAxes &&
                xGrid &&
                xTicks.map((t, i) => <line key={`xg${i}`} x1={t.x} x2={t.x} y1={0} y2={plotH} stroke="var(--borderColor-muted)" strokeWidth={1} strokeDasharray={xGrid === 'dash' ? '4 3' : undefined} shapeRendering="crispEdges" />)}
              {shapes}
              {yScale.min < 0 && showAxes ? <line x1={0} x2={plotW} y1={base} y2={base} stroke="var(--borderColor-default)" shapeRendering="crispEdges" /> : null}
              {showAxes ? <line x1={0} x2={plotW} y1={plotH} y2={plotH} stroke="var(--borderColor-default)" strokeWidth={1} shapeRendering="crispEdges" /> : null}
              {showAxes &&
                yScale.ticks.map((t) =>
                  yAxis.labelsInside ? (
                    <text key={`y${t}`} x={5} y={yPos(t) - 4} className={styles.label}>
                      {yFmt(t)}
                    </text>
                  ) : (
                    <text key={`y${t}`} x={-8} y={yPos(t) + 4} textAnchor="end" className={styles.label}>
                      {yFmt(t)}
                    </text>
                  ),
                )}
              {showAxes &&
                xTicks.map((t, i) => (
                  <text key={`x${i}`} x={t.x} y={plotH + 16} textAnchor="middle" className={styles.label}>
                    {t.label}
                  </text>
                ))}
              {showAxes && yAxis.title ? (
                <text transform={`translate(${yAxis.labelsInside ? -6 : -left + 12},${plotH / 2}) rotate(-90)`} textAnchor="middle" className={styles.label}>
                  {yAxis.title}
                </text>
              ) : null}
              {showAxes && xAxis.title ? (
                <text x={plotW / 2} y={plotH + 34} textAnchor="middle" className={styles.label}>
                  {xAxis.title}
                </text>
              ) : null}
              {!sparkline ? <rect x={0} y={0} width={plotW} height={plotH} fill="transparent" onMouseMove={onMove} onClick={() => hover !== null && onPointClick?.(hover)} style={onPointClick ? { cursor: "pointer" } : undefined} /> : null}
            </g>
          </svg>
        ) : null}
        {xLabel && width > 0 ? (
          <div className={styles.xLabels} style={{ left, top: top + plotH + 4, width: plotW }}>
            {Array.from({ length: n }, (_, i) => (
              <div key={i} className={styles.xLabel} style={{ left: xPos(i) }}>
                {xLabel(i)}
              </div>
            ))}
          </div>
        ) : null}
        {tooltip}
      </div>
      {legendPos === 'right' ? legendEl : null}
    </div>
  );
}

