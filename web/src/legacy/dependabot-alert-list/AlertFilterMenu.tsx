// Ported from /work/frontend/packages/dependabot-alert-list/components/AlertFilterMenu.tsx.
// Changed: options come from facet counts of the loaded alerts (legacy fetched them from Rails
// suggestion endpoints), so `useAlertFilterMenu` collapses into local state here.
import { useCallback, useMemo, useState } from 'react';
import { CounterLabel, SelectPanel } from '@primer/react';
import type { SelectPanelItemInput, SelectPanelProps } from '@primer/react';

import { ListFilterButton } from '../list-filter-button/ListFilterButton';
import type { DependabotAlertFilter, FilterOption } from './types';

export type AlertFilterMenuProps = {
  filter: DependabotAlertFilter;
  label: string;
  options: FilterOption[];
  selectedOptionIds: string[];
  onSelectedChange: (filter: DependabotAlertFilter, qualifier: string, ids: string[]) => void;
};

export const FILTER_QUALIFIERS: Record<DependabotAlertFilter, string> = {
  closedAs: 'resolution',
  ecosystem: 'ecosystem',
  manifest: 'manifest',
  package: 'package',
  severity: 'severity',
};

export const AlertFilterMenu = ({ filter, label, options, selectedOptionIds, onSelectedChange }: AlertFilterMenuProps) => {
  const [filterValue, setFilterValue] = useState('');
  const [open, setOpen] = useState(false);
  const [selectedIds, setSelectedIds] = useState(selectedOptionIds);
  const lowercaseLabel = label.toLowerCase();

  const items = useMemo(
    () =>
      options
        .filter((o) => o.label.toLowerCase().includes(filterValue.toLowerCase()))
        .map(({ id, label: text, count }) => ({ id, text, trailingVisual: <CounterLabel>{count}</CounterLabel> })),
    [options, filterValue],
  );
  const selectedItems = useMemo(() => items.filter((i) => selectedIds.includes(String(i.id))), [items, selectedIds]);
  const hasItems = items.length > 0;

  const message: SelectPanelProps['message'] = hasItems
    ? undefined
    : filterValue
      ? { title: 'No options found', body: 'Try a different search term.', variant: 'empty' }
      : { title: 'No options available', body: '', variant: 'empty' };

  const handleOpenChange = useCallback(
    (next: boolean) => {
      setOpen(next);
      if (next) setSelectedIds(selectedOptionIds);
      else {
        setFilterValue('');
        const changed = selectedIds.length !== selectedOptionIds.length || selectedIds.some((id) => !selectedOptionIds.includes(id));
        if (changed) onSelectedChange(filter, FILTER_QUALIFIERS[filter], selectedIds);
      }
    },
    [filter, onSelectedChange, selectedIds, selectedOptionIds],
  );

  const onSelectedItemsChange = useCallback((selected: SelectPanelItemInput | SelectPanelItemInput[]) => {
    const nextSelected = Array.isArray(selected) ? selected : [selected];
    setSelectedIds(nextSelected.map(({ id }) => String(id)));
  }, []);

  const renderAnchor = useCallback<NonNullable<SelectPanelProps['renderAnchor']>>(
    (anchorProps) => (
      <ListFilterButton {...anchorProps} aria-expanded={open} aria-haspopup="dialog">
        {label}
      </ListFilterButton>
    ),
    [label, open],
  );

  const secondaryAction = selectedOptionIds.length ? (
    <SelectPanel.SecondaryActionButton
      onClick={() => {
        setOpen(false);
        onSelectedChange(filter, FILTER_QUALIFIERS[filter], []);
      }}
    >
      {`Clear ${lowercaseLabel}`}
    </SelectPanel.SecondaryActionButton>
  ) : undefined;

  return (
    <SelectPanel
      align="end"
      title={`Filter by ${lowercaseLabel}`}
      inputLabel={`Search ${lowercaseLabel} options`}
      renderAnchor={renderAnchor}
      open={open}
      onOpenChange={handleOpenChange}
      onCancel={() => undefined}
      filterValue={filterValue}
      onFilterChange={setFilterValue}
      items={items}
      selected={selectedItems}
      onSelectedChange={onSelectedItemsChange}
      message={message}
      secondaryAction={secondaryAction}
      overlayProps={{ maxWidth: 'medium' }}
    />
  );
};
