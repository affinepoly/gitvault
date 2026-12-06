// Legacy source: packages/search-dropdown/SearchDropdown.tsx (internal imports rewritten to local paths).
import {TriangleDownIcon} from '@primer/octicons-react'
import {Button, SelectPanel, type SelectPanelItemInput as ItemInput} from '@primer/react'
import {useState} from 'react'

export interface SearchDropdownItem {
  id: string
  text: string
}

export interface SearchDropdownProps {
  title: string
  buttonLabel?: string
  buttonClassName?: string
  items: SearchDropdownItem[]
  selectedItem?: SearchDropdownItem
  allowNoneOption?: boolean
  onSelect: (item: SearchDropdownItem) => void
  onOpen?: () => void
  textInputProps?: React.ComponentProps<typeof SelectPanel>['textInputProps']
  anchorButtonProps?: React.ComponentProps<typeof Button>
  inputLabel: string
}

export function SearchDropdown({
  allowNoneOption = false,
  buttonLabel,
  buttonClassName,
  inputLabel,
  items,
  onOpen,
  onSelect,
  selectedItem,
  textInputProps,
  title,
  // eslint-disable-next-line @eslint-react/no-unstable-default-props
  anchorButtonProps = {},
}: SearchDropdownProps) {
  const [open, setOpen] = useState(false)

  const [searchTerm, setSearchTerm] = useState('')
  const selectableItems: SearchDropdownItem[] = allowNoneOption ? [{text: 'None', id: ''}, ...items] : items
  const filteredItems = selectableItems.filter(item => item.text.toLowerCase().includes(searchTerm.toLowerCase()))

  const buttonTitle = buttonLabel || title
  const selectedItemDisplay = selectedItem?.text || 'None'

  return (
    <SelectPanel
      title={title}
      showItemDividers
      open={open}
      inputLabel={inputLabel}
      onFilterChange={setSearchTerm}
      placeholderText="Filter…"
      onOpenChange={isOpen => {
        setOpen(isOpen)
        if (isOpen) onOpen?.()
      }}
      onSelectedChange={(item?: ItemInput) => item && onSelect(item as SearchDropdownItem)}
      items={filteredItems}
      selected={selectedItem}
      renderAnchor={({...anchorProps}) => (
        <Button
          trailingAction={TriangleDownIcon}
          {...anchorProps}
          className={buttonClassName}
          size="small"
          {...anchorButtonProps}
          aria-describedby="license-picker-label"
        >
          <span className="color-fg-muted">{buttonTitle}:</span> {selectedItemDisplay}
        </Button>
      )}
      overlayProps={{width: 'small', maxHeight: 'large'}}
      textInputProps={textInputProps}
    />
  )
}
