/**
 * Legacy sources: packages/repos-contributors-chart/contexts/RangeSelectionContext.tsx and
 * components/RangePicker.tsx.
 * Changed: the range lives in the hash route's `?from=&to=` (react-router `useSearchParams`)
 * instead of `history.pushState` on the page URL, written as YYYY-MM-DD; the
 * `repos_contributors_limited_default_range` feature flag is treated as off (default range: All).
 * The CalculatedMax reset is not needed (the shared max is computed from the data, see
 * src/api/insights.ts `paddedMax`).
 */
import { ActionList, ActionMenu } from '@primer/react';
import { createContext, use, useCallback, useMemo, useTransition, type PropsWithChildren } from 'react';
import { useSearchParams } from 'react-router-dom';
import { getPreviousSaturday } from '../../api/insights';

export type RangeSelectionContextValues = {
  /** Earliest chart date, ms since the epoch */
  from?: number;
  /** Latest chart date, ms since the epoch */
  to?: number;
  setDate: (date: { from?: number; to?: number }) => void;
  isTransitioning: boolean;
};

const RangeSelectionContext = createContext<RangeSelectionContextValues>({} as RangeSelectionContextValues);

const ymd = (t: number) => {
  const d = new Date(t);
  return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, '0')}-${String(d.getDate()).padStart(2, '0')}`;
};
const parse = (s: string | null) => {
  if (!s) return undefined;
  const m = /^(\d{4})-(\d{2})-(\d{2})$/.exec(s);
  const t = m ? new Date(Number(m[1]), Number(m[2]) - 1, Number(m[3])).getTime() : new Date(s).getTime();
  return Number.isNaN(t) ? undefined : t;
};

export function RangeSelectionProvider({ children }: PropsWithChildren) {
  const [params, setParams] = useSearchParams();
  const from = parse(params.get('from'));
  const to = parse(params.get('to'));
  const [isTransitioning, startTransition] = useTransition();
  const setDate = useCallback(
    ({ from: f, to: t }: { from?: number; to?: number }) =>
      startTransition(() =>
        setParams((prev) => {
          const p = new URLSearchParams(prev);
          if (f) p.set('from', ymd(f));
          else p.delete('from');
          if (t) p.set('to', ymd(t));
          else p.delete('to');
          return p;
        }),
      ),
    [setParams],
  );
  const value = useMemo(() => ({ from, to, setDate, isTransitioning }), [from, to, setDate, isTransitioning]);
  return <RangeSelectionContext value={value}>{children}</RangeSelectionContext>;
}

export function useRangeSelection() {
  return use(RangeSelectionContext);
}

type TimePeriod = { name: string; from: number };

function timePeriods(): TimePeriod[] {
  return [
    { name: 'All', from: 0 },
    { name: 'Last month', from: getPreviousSaturday({ periodType: 'month', offset: 1 }) },
    { name: 'Last 3 months', from: getPreviousSaturday({ periodType: 'month', offset: 3 }) },
    { name: 'Last 6 months', from: getPreviousSaturday({ periodType: 'month', offset: 6 }) },
    { name: 'Last 12 months', from: getPreviousSaturday({ periodType: 'month', offset: 12 }) },
    { name: 'Last 24 months', from: getPreviousSaturday({ periodType: 'month', offset: 24 }) },
  ];
}

export function RangePicker({ minDate = 0 }: { minDate?: number }) {
  const rangeSelection = useRangeSelection();
  const periods = useMemo(timePeriods, []);
  const selected = useMemo<TimePeriod | undefined>(() => {
    if (!rangeSelection.from) return periods[0];
    if (rangeSelection.to) return undefined;
    return periods.find(({ from }) => ymd(from) === ymd(rangeSelection.from ?? 0));
  }, [rangeSelection, periods]);

  const valid = useMemo(() => {
    const index = periods.slice(1).findIndex(({ from }) => from <= minDate);
    return index === -1 ? periods : periods.slice(0, index + 2);
  }, [minDate, periods]);

  return (
    <ActionMenu>
      <ActionMenu.Button>
        <span className="text-bold">Period</span>: {selected?.name || 'Custom range'}
      </ActionMenu.Button>
      <ActionMenu.Overlay width="auto">
        <ActionList selectionVariant="single">
          {valid.map(({ name, from }) => (
            <ActionList.Item
              key={name}
              onSelect={() => (name === 'All' ? rangeSelection.setDate({}) : rangeSelection.setDate({ from }))}
              selected={(name === 'All' && !rangeSelection.from) || selected?.name === name}
            >
              {name}
            </ActionList.Item>
          ))}
        </ActionList>
      </ActionMenu.Overlay>
    </ActionMenu>
  );
}
