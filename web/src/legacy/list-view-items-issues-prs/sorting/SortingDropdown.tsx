// Legacy source: packages/list-view-items-issues-prs/components/sorting/SortingDropdown.tsx.
// Changed: query parsing uses src/api/issues.ts (`sort:<key>-<dir>` qualifiers); the Reactions submenu and the
// Best match option are omitted because the REST list endpoint sorts only by created, updated and comments.
import {SortAscIcon, SortDescIcon} from '@primer/octicons-react'
import {ActionList, ActionMenu} from '@primer/react'
import {useMemo} from 'react'

import {qualifierValues, setQualifier} from '../../../api/issues'
import styles from './sorting-dropdown.module.css'

const SORT_DIRECTION_ICONS = {
  asc: SortAscIcon,
  desc: SortDescIcon,
}

const sortDropdownOptionDisplayValues = {
  created: 'Created on',
  updated: 'Last updated',
  comments: 'Total comments',
}

const sortDropdownMenuButtonLabels = {
  created: {asc: 'Oldest', desc: 'Newest'},
  comments: 'Comments',
  updated: 'Updated',
}

type SortingDirection = 'asc' | 'desc'
type SortKey = keyof typeof sortDropdownOptionDisplayValues

export type SortingDropdownProps = {
  /** The current search query. */
  query: string
  /** Called with the new query when the sort changes. */
  onQueryChange: (query: string) => void
  nested?: boolean
}

export function parseSort(query: string): {key: SortKey; direction: SortingDirection} {
  const value = qualifierValues(query, 'sort')[0] ?? ''
  const m = /^(created|updated|comments)(?:-(asc|desc))?$/.exec(value)
  return {key: (m?.[1] as SortKey | undefined) ?? 'created', direction: (m?.[2] as SortingDirection | undefined) ?? 'desc'}
}

/** Label shown next to "Updated" in the row description (legacy `sortingItemSelected`). */
export function sortingItemSelected(query: string): string {
  return sortDropdownOptionDisplayValues[parseSort(query).key]
}

export function SortingDropdown({query, onQueryChange, nested = false}: SortingDropdownProps) {
  const {key: selectedOptionKey, direction} = useMemo(() => parseSort(query), [query])

  const updateQuery = (key: SortKey, sortDirection: SortingDirection) =>
    onQueryChange(setQualifier(query, 'sort', `${key}-${sortDirection}`))

  const sortingLabelKeyValuePairs = Object.entries(sortDropdownOptionDisplayValues) as Array<[SortKey, string]>

  const primaryMenu = (
    <>
      <ActionList.Group>
        <ActionList.GroupHeading>Sort by</ActionList.GroupHeading>
        {sortingLabelKeyValuePairs.map(([sortKey, displayValue]) => (
          <ActionList.Item
            key={sortKey}
            onSelect={() => updateQuery(sortKey, direction)}
            selected={selectedOptionKey === sortKey}
            role="menuitemradio"
          >
            {displayValue}
          </ActionList.Item>
        ))}
      </ActionList.Group>
      <ActionList.Divider />
      <ActionList.Group>
        <ActionList.GroupHeading>Order</ActionList.GroupHeading>
        <ActionList.Item key="ascending" selected={direction === 'asc'} onSelect={() => updateQuery(selectedOptionKey, 'asc')}>
          <ActionList.LeadingVisual>
            <SortAscIcon />
          </ActionList.LeadingVisual>
          {getDirectionLabel(selectedOptionKey, 'asc')}
        </ActionList.Item>
        <ActionList.Item key="descending" selected={direction === 'desc'} onSelect={() => updateQuery(selectedOptionKey, 'desc')}>
          <ActionList.LeadingVisual>
            <SortDescIcon />
          </ActionList.LeadingVisual>
          {getDirectionLabel(selectedOptionKey, 'desc')}
        </ActionList.Item>
      </ActionList.Group>
    </>
  )

  if (nested)
    return (
      <ActionList selectionVariant="single" aria-labelledby="" aria-label="Sort">
        {primaryMenu}
      </ActionList>
    )

  return (
    <ActionMenu>
      <ActionMenu.Button variant="invisible" className={styles.sortingMenuButton} leadingVisual={SORT_DIRECTION_ICONS[direction]}>
        <span className="sr-only">Sort by </span>
        <>{getSortOptionButtonLabel(selectedOptionKey, direction)}</>
        <span className="sr-only">{direction === 'asc' ? ', ascending' : ', descending'}</span>
      </ActionMenu.Button>
      <ActionMenu.Overlay>
        <ActionList selectionVariant="single">{primaryMenu}</ActionList>
      </ActionMenu.Overlay>
    </ActionMenu>
  )
}

function getSortOptionButtonLabel(sortKey: SortKey, direction: SortingDirection): string {
  if (sortKey === 'created') {
    return sortDropdownMenuButtonLabels[sortKey][direction]
  }
  return sortDropdownMenuButtonLabels[sortKey]
}

function getDirectionLabel(sortKey: SortKey | null, direction: SortingDirection): string {
  if (sortKey === 'created' || sortKey === 'updated') {
    return direction === 'asc' ? 'Oldest' : 'Newest'
  }
  return direction === 'asc' ? 'Ascending' : 'Descending'
}
