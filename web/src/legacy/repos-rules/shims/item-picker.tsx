// Stand-in for the legacy @gitvault-ui/item-picker-base ItemPicker (not ported): the subset of its
// API the status-check picker uses, on a Primer SelectPanel. Selection is kept while the panel is
// open and reported through `onSelectionChange` when it closes (single selection: on select).
import {SelectPanel, type SelectPanelItemInput} from '@primer/react'
import {useMemo, useRef, useState, type HTMLAttributes, type ReactElement} from 'react'

export type ItemGroup = {groupId: string; header?: {title: string; variant: 'filled' | 'subtle'}}

export type ExtendedItemProps<T> = {
  id: string | number
  source: T
  text: string
  description?: string
  groupId?: string
  disabled?: boolean
  selected?: boolean
  leadingVisual?: () => ReactElement
  onAction?: () => void
}

type Props<T> = {
  title?: string
  items: T[]
  groups?: ItemGroup[]
  initialSelectedItems: T[]
  getItemKey: (item: T) => string
  convertToItemProps: (item: T) => ExtendedItemProps<T>
  selectionVariant: 'single' | 'multiple'
  placeholderText?: string
  filterItems: (filter: string) => void
  renderAnchor: (anchorProps: HTMLAttributes<HTMLElement>) => ReactElement
  loading?: boolean
  onSelectionChange: (selection: T[]) => void
  improvedNoMatchAccessibility?: boolean
  noMatchMessage?: {variant: 'empty'; title: string; body: string}
}

export function ItemPicker<T>({
  title,
  items,
  groups,
  initialSelectedItems,
  getItemKey,
  convertToItemProps,
  selectionVariant,
  placeholderText,
  filterItems,
  renderAnchor,
  loading,
  onSelectionChange,
  noMatchMessage,
}: Props<T>) {
  const [open, setOpen] = useState(false)
  const [filter, setFilter] = useState('')
  const [selected, setSelected] = useState<Map<string, T>>(new Map())
  const selectedRef = useRef(selected)
  selectedRef.current = selected

  const panelItems = useMemo(
    () =>
      items.map(item => {
        const key = getItemKey(item)
        const props = convertToItemProps(item)
        const entry: SelectPanelItemInput & {key: string} = {
          key,
          id: key,
          text: props.text,
          description: props.description,
          disabled: props.disabled,
          leadingVisual: props.leadingVisual,
          groupId: groups?.length ? props.groupId : undefined,
          onAction: () => {
            const next = new Map(selectedRef.current)
            props.selected = !next.has(key)
            if (selectionVariant === 'single') {
              onSelectionChange([item])
              setOpen(false)
              return
            }
            if (props.selected) next.set(key, item)
            else next.delete(key)
            setSelected(next)
            props.onAction?.()
          },
        }
        return entry
      }),
    [items, getItemKey, convertToItemProps, groups, selectionVariant, onSelectionChange],
  )

  const close = () => {
    setOpen(false)
    setFilter('')
    filterItems('')
    if (selectionVariant === 'multiple') onSelectionChange([...selectedRef.current.values()])
  }

  return (
    <SelectPanel
      title={title ?? placeholderText ?? ''}
      open={open}
      onOpenChange={next => {
        if (next) {
          setSelected(new Map(initialSelectedItems.map(i => [getItemKey(i), i])))
          setOpen(true)
        } else {
          close()
        }
      }}
      renderAnchor={renderAnchor}
      placeholderText={placeholderText}
      filterValue={filter}
      onFilterChange={f => {
        setFilter(f)
        filterItems(f)
      }}
      loading={loading}
      items={panelItems}
      groupMetadata={groups?.length ? groups : undefined}
      {...(selectionVariant === 'single'
        ? {
            selected: panelItems.find(i => selected.has(i.key)),
            onSelectedChange: () => {},
          }
        : {
            selected: panelItems.filter(i => selected.has(i.key)),
            onSelectedChange: () => {},
          })}
      message={panelItems.length === 0 ? noMatchMessage : undefined}
      overlayProps={{width: 'medium'}}
    />
  )
}
