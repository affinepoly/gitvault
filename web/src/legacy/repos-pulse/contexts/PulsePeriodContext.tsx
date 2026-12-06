/**
 * Legacy source: packages/repos-pulse/contexts/PulsePeriodContext.tsx and the `Period` /
 * `PeriodMap` constants of packages/repos-pulse/types.ts.
 * Changed: `useSearchParams` comes from react-router-dom (hash routing) instead of
 * @gitvault-ui/use-navigate.
 */
import { createContext, use, useCallback, useMemo, useState, type ReactNode } from 'react';
import { useSearchParams } from 'react-router-dom';
import { PERIODS, type PeriodKey } from '../../../api/insights';

export const Period = PERIODS;
export type Period = (typeof PERIODS)[PeriodKey];
export const PeriodMap: Record<Period, PeriodKey> = { '24 hours': 'daily', '3 days': 'halfweekly', '1 week': 'weekly', '1 month': 'monthly' };

interface PulsePeriodContextType {
  selectedPeriod: Period;
  onPeriodChange: (period: Period) => void;
}

const PulsePeriodContext = createContext<PulsePeriodContextType | undefined>(undefined);

export function PulsePeriodProvider({ children, defaultPeriod = Period.weekly }: { children: ReactNode; defaultPeriod?: Period }) {
  const [searchParams, setSearchParams] = useSearchParams();
  const fromUrl = searchParams.get('period');
  const initial = fromUrl && fromUrl in Period ? Period[fromUrl as PeriodKey] : defaultPeriod;
  const [selectedPeriod, setSelectedPeriod] = useState<Period>(initial);

  const handlePeriodChange = useCallback(
    (period: Period) => {
      setSelectedPeriod(period);
      setSearchParams((prev) => {
        const params = new URLSearchParams(prev);
        params.set('period', PeriodMap[period]);
        return params;
      });
    },
    [setSearchParams],
  );

  const value = useMemo<PulsePeriodContextType>(() => ({ selectedPeriod, onPeriodChange: handlePeriodChange }), [selectedPeriod, handlePeriodChange]);
  return <PulsePeriodContext value={value}>{children}</PulsePeriodContext>;
}

export function usePulsePeriod() {
  const context = use(PulsePeriodContext);
  if (context === undefined) throw new Error('usePulsePeriod must be used within a PulsePeriodProvider');
  return context;
}
