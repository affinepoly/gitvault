/**
 * Legacy source: packages/chart-card/ChartCard.tsx (with ChartCard/{Title,Description,
 * LeadingVisual,TrailingVisual,context}.tsx and ChartCard.module.css copied unchanged).
 *
 * Kept: the card layout (border, padding presets, header with leading visual, title,
 * description, trailing visual and the kebab "Chart options" menu), the slots, the
 * "View as table" dialog with a Primer DataTable inside `Table.Container`, Download CSV, and
 * focus returning to the menu button when the dialog closes.
 * Changed: the chart is drawn by chart/XYChart.tsx (SVG) instead of Highcharts, so the table
 * rows come from the renderer through the context instead of `chart.getDataRows()`, and the CSV
 * is built locally (chart/scale.ts `toCsv`). Dropped: Download PNG (Highcharts exporting) and
 * the gear "Customization settings" dialog (Highcharts contrast/labels/line style settings).
 */
import { ActionList, ActionMenu, IconButton } from '@primer/react';
import { DataTable, Dialog, Table, useSlots, type DialogProps } from '@primer/react/experimental';
import { KebabHorizontalIcon } from '@primer/octicons-react';
import type React from 'react';
import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { clsx } from 'clsx';
import Title from './ChartCard/Title';
import Description from './ChartCard/Description';
import { LeadingVisual, TrailingVisual } from './ChartCard/Visuals';
import ChartCardContext, { type ChartTable, type ContextProps } from './ChartCard/context';
import { AreaChart, Chart, ColumnChart, LineChart } from './ChartCard/ChartByType/charts';
import { toCsv } from './chart/scale';
import type { Size } from './shared';
import styles from './ChartCard.module.css';

function DialogBodyWithoutPadding({ children }: React.PropsWithChildren<DialogProps>) {
  return <Dialog.Body className={styles.ChartCardDialogBody}>{children}</Dialog.Body>;
}

export interface ChartCardProps {
  /** `xl` 432px, `large` 320px, `medium` 256px (default), `small` 128px, `sparkline`, or pixels. */
  size?: Size;
  border?: boolean;
  padding?: 'normal' | 'none' | 'spacious';
  visibleControls?: boolean;
  className?: string;
  children: React.ReactNode;
}

/** Download `csv` as `name.csv` (a Blob URL, revoked right after the click). */
function downloadText(name: string, csv: string) {
  const url = URL.createObjectURL(new Blob([csv], { type: 'text/csv;charset=utf-8' }));
  const a = document.createElement('a');
  a.href = url;
  a.download = `${name.replace(/[^\w.-]+/g, '-').replace(/^-+|-+$/g, '') || 'chart'}.csv`;
  document.body.append(a);
  a.click();
  a.remove();
  URL.revokeObjectURL(url);
}

function Card({ size = 'medium', border: _border, padding = 'normal', visibleControls: _visibleControls, className, children }: ChartCardProps) {
  const visibleControls = _visibleControls ?? size !== 'sparkline';
  const border = _border ?? size !== 'sparkline';

  const [slots, ...rest] = useSlots(children, {
    leadingVisual: LeadingVisual,
    title: Title,
    description: Description,
    trailingVisual: TrailingVisual,
    chart: Chart,
  });

  const [title, setTitle] = useState<ContextProps['title']>('');
  const [description, setDescription] = useState<ContextProps['description']>('');
  const [table, setTable] = useState<ChartTable | null>(null);
  const contextProviderValue = useMemo(() => ({ title, setTitle, description, setDescription, size, table, setTable }), [title, description, size, table]);

  const menuButtonRef = useRef<HTMLButtonElement>(null);
  const [dialogOpen, setDialogOpen] = useState<boolean | undefined>();
  const openDialog = useCallback(() => setDialogOpen(true), []);
  const closeDialog = useCallback(() => setDialogOpen(false), []);

  useEffect(() => {
    if (dialogOpen === false) menuButtonRef.current?.focus();
  }, [dialogOpen]);

  const downloadCSV = useCallback(() => {
    if (table) downloadText(title || 'chart', toCsv(table.header, table.rows));
  }, [table, title]);

  /** Legacy collision-safe field names for the DataTable columns. */
  const fields = useMemo(() => {
    const used = new Set<string>();
    return (table?.header ?? []).map((label, i) => {
      let f = label.replace(/\./g, '_') || `field_${i}`;
      let n = 0;
      const base = f;
      while (used.has(f)) f = `${base}_${++n}`;
      used.add(f);
      return f;
    });
  }, [table]);
  const dialogData = useMemo(
    () => (table?.rows ?? []).map((row, id) => row.reduce<{ [k: string]: string | number; id: number }>((acc, v, i) => ({ ...acc, [fields[i] ?? `field_${i}`]: v }), { id })),
    [table, fields],
  );
  const dialogColumns = useMemo(() => (table?.header ?? []).map((header, i) => ({ header, field: fields[i] ?? `field_${i}`, rowHeader: i === 0 })), [table, fields]);

  const hasHeaderContent = !!(slots.leadingVisual || slots.trailingVisual || visibleControls || slots.title || slots.description);

  return (
    <ChartCardContext value={contextProviderValue}>
      <div
        className={clsx(
          styles.ChartCardContainer,
          border && styles.ChartCardContainerBordered,
          padding === 'none' ? styles.ChartCardPaddingNone : padding === 'spacious' ? styles.ChartCardPaddingSpacious : styles.ChartCardPaddingNormal,
          className,
        )}
      >
        <div className={clsx(styles.ChartCardHeaderContainer, !hasHeaderContent && styles.ChartCardHeaderContainerHidden, size !== 'sparkline' && styles.ChartCardHeaderContainerSpaced)}>
          <div className={styles.ChartCardContentContainer}>
            <div className={clsx(styles.ChartCardLeadingVisualContainer, slots.leadingVisual && styles.ChartCardLeadingVisualContainerSpaced)}>{slots.leadingVisual}</div>
            <div>
              {slots.title}
              {slots.description}
            </div>
          </div>
          <div className={styles.ChartCardActionsContainer}>
            <div className={clsx(slots.leadingVisual && styles.ChartCardTrailingVisualSpaced)}>{slots.trailingVisual}</div>
            {visibleControls && (
              <ActionMenu anchorRef={menuButtonRef}>
                <ActionMenu.Anchor>
                  <IconButton aria-label="Chart options" icon={KebabHorizontalIcon} variant="invisible" size="small" />
                </ActionMenu.Anchor>
                <ActionMenu.Overlay width="auto">
                  <ActionList>
                    <ActionList.Item onSelect={openDialog}>View as table</ActionList.Item>
                    <ActionList.Item onSelect={downloadCSV}>Download CSV</ActionList.Item>
                  </ActionList>
                </ActionMenu.Overlay>
              </ActionMenu>
            )}
          </div>
        </div>
        {slots.chart ?? rest}
      </div>
      {dialogOpen && (
        <Dialog title={title} onClose={closeDialog} footerButtons={[{ buttonType: 'default', content: 'Download CSV', onClick: downloadCSV }]} renderBody={DialogBodyWithoutPadding}>
          <Table.Container className={styles.ChartCardTableContainer}>
            <DataTable data={dialogData} columns={dialogColumns} />
          </Table.Container>
        </Dialog>
      )}
    </ChartCardContext>
  );
}
Card.displayName = 'ChartCard';

/** ChartCard positions a chart with its title, description and menu, plus optional leading/trailing visuals. */
export const ChartCard = Object.assign(Card, {
  LeadingVisual,
  Title,
  Description,
  TrailingVisual,
  Chart,
  LineChart,
  ColumnChart,
  AreaChart,
  Context: ChartCardContext,
});
