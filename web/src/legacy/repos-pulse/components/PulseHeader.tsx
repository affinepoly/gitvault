/**
 * Legacy sources: packages/repos-pulse/components/PulseHeader.tsx and PeriodMenu.tsx.
 * Changed: `hpcAttrs` dropped; the two components share a file.
 */
import { ActionList, ActionMenu, PageHeader } from '@primer/react';
import { SkeletonText } from '@primer/react/experimental';
import { usePulsePeriod, type Period } from '../contexts/PulsePeriodContext';

const OPTIONS: Period[] = ['24 hours', '3 days', '1 week', '1 month'];

export function PeriodMenu() {
  const { selectedPeriod, onPeriodChange } = usePulsePeriod();
  return (
    <ActionMenu>
      <ActionMenu.Button>
        <div className="d-flex" style={{ gap: 'var(--base-size-4)' }}>
          <span className="color-fg-muted">Period:</span>
          <span data-menu-button>{selectedPeriod}</span>
        </div>
      </ActionMenu.Button>
      <ActionMenu.Overlay>
        <ActionList selectionVariant="single">
          {OPTIONS.map((p) => (
            <ActionList.Item key={p} selected={selectedPeriod === p} onSelect={() => onPeriodChange(p)}>
              {p}
            </ActionList.Item>
          ))}
        </ActionList>
      </ActionMenu.Overlay>
    </ActionMenu>
  );
}

export function PulseHeader({ rangeLabel = ' ', loaded = false }: { rangeLabel: string; loaded?: boolean }) {
  return (
    <PageHeader hasBorder>
      <PageHeader.TitleArea>{loaded ? <PageHeader.Title>{rangeLabel}</PageHeader.Title> : <SkeletonText size="titleMedium" />}</PageHeader.TitleArea>
      <PageHeader.Actions>
        <PeriodMenu />
      </PageHeader.Actions>
    </PageHeader>
  );
}
