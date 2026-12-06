/** "Type" filter of the legacy repository lists (ActionMenu with a single-select list). */
import { ActionList, ActionMenu } from '@primer/react';

export interface TypeOption {
  id: string;
  label: string;
}

export const USER_REPO_TYPES: TypeOption[] = [
  { id: 'all', label: 'All' },
  { id: 'public', label: 'Public' },
  { id: 'private', label: 'Private' },
  { id: 'source', label: 'Sources' },
  { id: 'fork', label: 'Forks' },
  { id: 'archived', label: 'Archived' },
  { id: 'template', label: 'Templates' },
  { id: 'mirror', label: 'Mirrors' },
];

export function TypeFilterMenu({ types, selected, onSelect }: { types: TypeOption[]; selected: string; onSelect: (id: string) => void }) {
  const current = types.find((t) => t.id === selected) ?? types[0];
  return (
    <ActionMenu>
      <ActionMenu.Button>
        <span className="color-fg-muted">Type: </span>
        {current?.label}
      </ActionMenu.Button>
      <ActionMenu.Overlay width="small">
        <ActionList selectionVariant="single" aria-label="Select type">
          <ActionList.GroupHeading>Select type</ActionList.GroupHeading>
          {types.map((t) => (
            <ActionList.Item key={t.id} selected={t.id === current?.id} onSelect={() => onSelect(t.id)}>
              {t.label}
            </ActionList.Item>
          ))}
        </ActionList>
      </ActionMenu.Overlay>
    </ActionMenu>
  );
}
