// Ported from /work/frontend/packages/dependabot-alert-list/components/AlertSortMenu.tsx.
// Changed: `addSortToQuery` is `replaceQualifier(query, 'sort', ...)`; navigation through react-router.
import { useCallback, useState } from 'react';
import { ActionList, ActionMenu } from '@primer/react';
import { useNavigate } from 'react-router-dom';

import { replaceQualifier } from '../../api/security';
import { ListFilterButton } from '../list-filter-button/ListFilterButton';
import { dependabotAlertListPath } from './paths';
import type { DependabotAlertListRepository, DependabotAlertSort } from './types';

type AlertSortMenuProps = {
  repository: DependabotAlertListRepository;
  queryString: string;
  currentSort?: DependabotAlertSort | null;
};

const sortOptions = [
  { label: 'Most important', value: 'most-important' },
  { label: 'Newest', value: 'newest' },
  { label: 'Oldest', value: 'oldest' },
  { label: 'Severity', value: 'severity' },
  { label: 'EPSS', value: 'epss-percentage' },
  { label: 'Manifest path', value: 'manifest-path' },
  { label: 'Package name', value: 'package-name' },
];

type AlertSortOption = (typeof sortOptions)[number]['value'];

export const AlertSortMenu = ({ repository, queryString, currentSort }: AlertSortMenuProps) => {
  const navigate = useNavigate();
  const [open, setOpen] = useState(false);
  const selectedSort = currentSort ?? 'most-important';

  const handleSelect = useCallback(
    (sort: AlertSortOption) => {
      const nextSort = sort === 'most-important' || sort === currentSort ? undefined : sort;
      const nextQueryString = replaceQualifier(queryString, 'sort', nextSort);

      if (nextQueryString === queryString) return;

      navigate(dependabotAlertListPath({ repository, queryString: nextQueryString }));
    },
    [currentSort, navigate, queryString, repository],
  );

  return (
    <ActionMenu open={open} onOpenChange={setOpen}>
      <ActionMenu.Anchor>
        <ListFilterButton aria-label="Sort by" aria-expanded={open} aria-haspopup="menu">
          Sort
        </ListFilterButton>
      </ActionMenu.Anchor>
      <ActionMenu.Overlay align="end">
        <ActionList selectionVariant="single">
          {sortOptions.map((option) => (
            <ActionList.Item key={option.value} selected={selectedSort === option.value} onSelect={() => handleSelect(option.value)}>
              {option.label}
            </ActionList.Item>
          ))}
        </ActionList>
      </ActionMenu.Overlay>
    </ActionMenu>
  );
};
