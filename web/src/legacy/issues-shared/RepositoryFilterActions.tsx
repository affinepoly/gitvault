// Legacy source: packages/issues-shared/repository-filter-actions.tsx (FilterButton, NestedFilterAnchor and
// useRepositoryFilterActions kept). Changed: the item-picker packages (AssigneeRepositoryPicker, LabelPicker,
// MilestonePicker; GraphQL backed) are replaced by Primer's SelectPanel over REST data passed in by the view;
// the Projects and Types pickers are left out (no projects or issue types in the REST data).
import {MentionIcon, MilestoneIcon, PersonIcon, TagIcon, TriangleDownIcon} from '@primer/octicons-react'
import {ActionList, Button, SelectPanel} from '@primer/react'
import type {SelectPanelItemInput as ItemInput} from '@primer/react'
import {useMemo, useState} from 'react'

import type {Label, Milestone, SimpleUser} from '../../api/issues'
import {qualifierValues, setQualifier, tokenize} from '../../api/issues'
import type {Action} from '../action-bar/types'
import {GitVaultAvatar} from '../gitvault-avatar/GitVaultAvatar'
import styles from './repository-filter-actions.module.css'

export type RepositoryFilterData = {
  labels: Label[]
  milestones: Milestone[]
  /** Users for the author and assignee pickers (repository assignees). */
  users: SimpleUser[]
}

type PickerProps = {
  nested?: boolean
  data: RepositoryFilterData
  applySectionFilter: (query: string) => void
  query: string
}

type RepositoryFilterActionsProps = {
  data: RepositoryFilterData | undefined
  applySectionFilter: (query: string) => void
  query: string
}

export function useRepositoryFilterActions({data, applySectionFilter, query}: RepositoryFilterActionsProps): Action[] {
  return useMemo(() => {
    if (!data) return []
    const pickerProps = {data, applySectionFilter, query}
    return [
      {key: 'authors', render: (nested: boolean) => <RepositoryAuthorFilter {...pickerProps} nested={nested} />},
      {key: 'labels', render: (nested: boolean) => <RepositoryLabelFilter {...pickerProps} nested={nested} />},
      {key: 'milestones', render: (nested: boolean) => <RepositoryMilestoneFilter {...pickerProps} nested={nested} />},
      {key: 'assignees', render: (nested: boolean) => <RepositoryAssigneeFilter {...pickerProps} nested={nested} />},
    ]
  }, [applySectionFilter, query, data])
}

type Item = ItemInput & {id: string}

/** A SelectPanel standing in for the legacy item pickers. */
function FilterPicker({
  label,
  title,
  icon,
  nested,
  items,
  selectedIds,
  multiple,
  onChange,
}: {
  label: string
  title: string
  icon: React.ComponentType
  nested?: boolean
  items: Item[]
  selectedIds: string[]
  multiple: boolean
  onChange: (ids: string[]) => void
}) {
  const [open, setOpen] = useState(false)
  const [filter, setFilter] = useState('')
  const visible = items.filter(i => String(i.text ?? '').toLowerCase().includes(filter.toLowerCase()))
  const selected = items.filter(i => selectedIds.includes(i.id))
  const anchor = (props: React.HTMLAttributes<HTMLElement>) =>
    nested ? <NestedFilterAnchor {...props} label={label} icon={icon} /> : <FilterButton {...props} testId={`${label.toLowerCase()}-anchor-button`} label={label} />
  const common = {
    renderAnchor: anchor,
    title,
    placeholderText: `Filter ${label.toLowerCase()}`,
    open,
    onOpenChange: (o: boolean) => {
      setOpen(o)
      if (!o) setFilter('')
    },
    items: visible,
    filterValue: filter,
    onFilterChange: setFilter,
    overlayProps: {width: 'medium' as const},
  }
  return multiple ? (
    <SelectPanel
      {...common}
      selected={selected}
      onSelectedChange={(s: ItemInput[]) => onChange(s.map(i => String(i.id)))}
    />
  ) : (
    <SelectPanel
      {...common}
      selected={selected[0]}
      onSelectedChange={(s: ItemInput | undefined) => {
        onChange(s ? [String(s.id)] : [])
        setOpen(false)
      }}
    />
  )
}

function userItems(users: SimpleUser[]): Item[] {
  return users.map(u => ({
    id: u.login,
    text: u.login,
    leadingVisual: () => <GitVaultAvatar src={u.avatar_url ?? ''} size={20} alt="" />,
  }))
}

export function RepositoryAuthorFilter({data, applySectionFilter, nested, query}: PickerProps) {
  return (
    <FilterPicker
      label="Author"
      title="Filter by author"
      icon={PersonIcon}
      nested={nested}
      multiple={false}
      items={userItems(data.users)}
      selectedIds={qualifierValues(query, 'author')}
      onChange={ids => applySectionFilter(setQualifier(query, 'author', ids[0] ?? null))}
    />
  )
}

export function RepositoryLabelFilter({data, applySectionFilter, nested, query}: PickerProps) {
  const noLabel: Item = {
    id: '__no_label__',
    text: 'No labels',
    description: '',
    leadingVisual: () => <div className={styles.LabelColorIndicator} />,
  }
  const items: Item[] = [
    noLabel,
    ...data.labels.map(l => ({
      id: l.name,
      text: l.name,
      description: l.description ?? undefined,
      descriptionVariant: 'block' as const,
      leadingVisual: () => <LabelColor color={l.color} />,
    })),
  ]
  const selectedIds = [...qualifierValues(query, 'label'), ...(tokenize(query).includes('no:label') ? [noLabel.id] : [])]
  return (
    <FilterPicker
      label="Labels"
      title="Filter by label"
      icon={TagIcon}
      nested={nested}
      multiple
      items={items}
      selectedIds={selectedIds}
      onChange={ids => {
        let q = tokenize(query)
          .filter(t => !t.toLowerCase().startsWith('label:') && t !== 'no:label')
          .join(' ')
        for (const id of ids) q = id === noLabel.id ? `${q} no:label` : setQualifier(q, 'label', id, true)
        applySectionFilter(q.trim())
      }}
    />
  )
}

function LabelColor({color}: {color: string}) {
  return (
    <div
      className={styles.LabelColorIndicator}
      style={{backgroundColor: `#${color}`, borderColor: `#${color}`}}
      aria-hidden="true"
    />
  )
}

export function RepositoryMilestoneFilter({data, applySectionFilter, nested, query}: PickerProps) {
  const items: Item[] = [
    {id: '__no_milestone__', text: 'No milestone'},
    ...data.milestones.map(m => ({id: m.title, text: m.title, leadingVisual: MilestoneIcon})),
  ]
  const selectedIds = tokenize(query).includes('no:milestone') ? ['__no_milestone__'] : qualifierValues(query, 'milestone')
  return (
    <FilterPicker
      label="Milestones"
      title="Filter by milestone"
      icon={MilestoneIcon}
      nested={nested}
      multiple={false}
      items={items}
      selectedIds={selectedIds}
      onChange={ids => {
        const q = tokenize(query)
          .filter(t => t !== 'no:milestone')
          .join(' ')
        const id = ids[0]
        applySectionFilter(id === '__no_milestone__' ? `${setQualifier(q, 'milestone', null)} no:milestone` : setQualifier(q, 'milestone', id ?? null))
      }}
    />
  )
}

export function RepositoryAssigneeFilter({data, applySectionFilter, nested, query}: PickerProps) {
  const items: Item[] = [{id: '__no_assignee__', text: 'No assignees'}, ...userItems(data.users)]
  const selectedIds = tokenize(query).includes('no:assignee') ? ['__no_assignee__'] : qualifierValues(query, 'assignee')
  return (
    <FilterPicker
      label="Assignees"
      title="Filter by assignees"
      icon={MentionIcon}
      nested={nested}
      multiple={false}
      items={items}
      selectedIds={selectedIds}
      onChange={ids => {
        const q = tokenize(query)
          .filter(t => t !== 'no:assignee')
          .join(' ')
        const id = ids[0]
        applySectionFilter(id === '__no_assignee__' ? `${setQualifier(q, 'assignee', null)} no:assignee` : setQualifier(q, 'assignee', id ?? null))
      }}
    />
  )
}

function FilterButton({
  testId,
  label,
  ariaLabel,
  ...props
}: React.HTMLAttributes<HTMLButtonElement> & {testId: string; label: string; ariaLabel?: string}) {
  return (
    <Button
      variant="invisible"
      data-testid={testId}
      trailingVisual={TriangleDownIcon}
      aria-label={ariaLabel ?? `Filter by ${label.toLowerCase()}`}
      className={styles.FilterButton}
      {...props}
    >
      {label}
    </Button>
  )
}

function NestedFilterAnchor({
  label,
  ariaLabel,
  icon: Icon,
  ...props
}: React.HTMLAttributes<HTMLElement> & {label: string; ariaLabel?: string; icon: React.ComponentType}) {
  return (
    <ActionList.Item {...(props as object)} aria-label={ariaLabel ?? `Filter by ${label.toLowerCase()}`} role="menuitem">
      <ActionList.LeadingVisual>
        <Icon />
      </ActionList.LeadingVisual>
      {label}...
    </ActionList.Item>
  )
}
