/**
 * Legacy sources: packages/chart-card/ChartCard/LeadingVisual.tsx and TrailingVisual.tsx
 * (unchanged, kept in one file).
 */
import { use } from 'react';
import ChartCardContext from './context';

export interface LeadingVisualProps {
  children: React.ReactNode;
}

export const LeadingVisual = ({ children }: LeadingVisualProps) => {
  const { size } = use(ChartCardContext);
  return size !== 'sparkline' ? <>{children}</> : null;
};

export interface TrailingVisualProps {
  children: React.ReactNode;
}

export const TrailingVisual = ({ children }: TrailingVisualProps) => {
  const { size } = use(ChartCardContext);
  return size !== 'sparkline' ? <>{children}</> : null;
};
