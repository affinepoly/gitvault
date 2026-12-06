// Legacy source: packages/actions-workflows/components/WorkflowListControls.tsx (imports rewritten to local paths, otherwise unchanged).
import {memo, useId, type Ref} from 'react'
import {SearchIcon, XIcon} from '@primer/octicons-react'
import {FormControl, TextInput} from '@primer/react'
import styles from './WorkflowSidebar.module.css'

export interface WorkflowListControlsProps {
  filter: string
  onFilterChange: (value: string, initiatingElement: HTMLElement) => void
  inputRef?: Ref<HTMLInputElement>
}

export const WorkflowListControls = memo(function WorkflowListControlsComponent({
  filter,
  onFilterChange,
  inputRef,
}: WorkflowListControlsProps) {
  const filterId = useId()

  return (
    <div className={styles.filterBar}>
      <FormControl id={filterId} className={styles.filterControl}>
        <FormControl.Label visuallyHidden>Search workflows</FormControl.Label>
        <TextInput
          ref={inputRef}
          block
          leadingVisual={SearchIcon}
          placeholder="Search workflows"
          trailingAction={
            filter ? (
              <TextInput.Action
                type="button"
                icon={XIcon}
                aria-label="Clear search"
                onClick={event => {
                  event.stopPropagation()
                  const filterInput = event.currentTarget
                    .closest(`.${styles.filterBar}`)
                    ?.querySelector<HTMLInputElement>('input')
                  requestAnimationFrame(() => filterInput?.focus())
                  onFilterChange('', filterInput ?? event.currentTarget)
                }}
              />
            ) : undefined
          }
          value={filter}
          onChange={event => onFilterChange(event.target.value, event.currentTarget)}
        />
      </FormControl>
    </div>
  )
})
