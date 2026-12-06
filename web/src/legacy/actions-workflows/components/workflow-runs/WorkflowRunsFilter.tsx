/**
 * Legacy source: packages/actions-workflows/components/workflow-runs/WorkflowRunsFilter.tsx.
 * Changed: the legacy `@gitvault-ui/filter` component (12k lines, server suggestion providers for
 * workflow/event/status/branch/actor) is not ported. The same qualifiers are typed into a Primer
 * TextInput and parsed by `parseRunsQuery` (src/api/actions.ts); a menu next to the input inserts
 * a qualifier, standing in for the provider suggestions. Keys, labels and icons are unchanged.
 */
import {FilterIcon, GitBranchIcon, PersonIcon, PulseIcon, SearchIcon, WorkflowIcon, XCircleFillIcon, type Icon} from '@primer/octicons-react'
import {ActionList, ActionMenu, Button, TextInput} from '@primer/react'
import {useId, useImperativeHandle, useRef} from 'react'
import type React from 'react'

export type WorkflowRunsFilterKey = 'workflow' | 'event' | 'is' | 'branch' | 'actor'

/** Subset of the legacy `FilterQuery` the runs page uses. */
export interface FilterQuery {
  raw: string
}

/** Subset of the legacy `FilterRef`. */
export interface FilterRef {
  setValueAndOpenSuggestions: (value: string) => void
}

export interface WorkflowRunsFilterProps {
  owner: string
  repo: string
  filterValue: string
  onChange: (value: string) => void
  onSubmit: (query: FilterQuery) => void
  /** Imperative ref for setting the filter's value from outside the component. */
  ref?: React.Ref<FilterRef>
  'aria-describedby'?: string
}

interface FilterKey {
  key: WorkflowRunsFilterKey
  displayName: string
  description: string
  priority: number
  icon: Icon
}

const filterKeys: Record<WorkflowRunsFilterKey, FilterKey> = {
  workflow: {
    key: 'workflow',
    displayName: 'Workflow',
    description: 'Filter by workflow',
    priority: 1,
    icon: WorkflowIcon,
  },
  event: {
    key: 'event',
    displayName: 'Event',
    description: 'Filter by the event that triggered a workflow run',
    priority: 2,
    icon: WorkflowIcon,
  },
  is: {
    key: 'is',
    displayName: 'Status',
    description: 'Filter by workflow run status',
    priority: 3,
    icon: PulseIcon,
  },
  branch: {
    key: 'branch',
    displayName: 'Branch',
    description: 'Filter by the workflow run branch',
    priority: 4,
    icon: GitBranchIcon,
  },
  actor: {
    key: 'actor',
    displayName: 'Actor',
    description: 'Filter by the actor who triggered a workflow run',
    priority: 5,
    icon: PersonIcon,
  },
}

export function WorkflowRunsFilter({
  filterValue,
  onChange,
  onSubmit,
  ref,
  'aria-describedby': ariaDescribedBy,
}: WorkflowRunsFilterProps) {
  const generatedId = useId()
  const inputRef = useRef<HTMLInputElement>(null)

  useImperativeHandle(ref, () => ({
    setValueAndOpenSuggestions: (value: string) => {
      onChange(value)
      requestAnimationFrame(() => inputRef.current?.focus())
    },
  }))

  const addQualifier = (key: WorkflowRunsFilterKey) => {
    const next = `${filterValue.trimEnd()}${filterValue.trim() ? ' ' : ''}${key}:`
    onChange(next)
    requestAnimationFrame(() => {
      const input = inputRef.current
      if (!input) return
      input.focus()
      input.setSelectionRange(next.length, next.length)
    })
  }

  return (
    <form
      className="d-flex gap-2"
      role="search"
      aria-label="Filter workflow runs"
      onSubmit={event => {
        event.preventDefault()
        onSubmit({raw: filterValue})
      }}
    >
      <ActionMenu>
        <ActionMenu.Anchor>
          <Button leadingVisual={FilterIcon} trailingAction={null}>
            Filter
          </Button>
        </ActionMenu.Anchor>
        <ActionMenu.Overlay width="medium">
          <ActionList>
            <ActionList.Group>
              <ActionList.GroupHeading>Filter by</ActionList.GroupHeading>
              {Object.values(filterKeys)
                .sort((a, b) => a.priority - b.priority)
                .map(k => (
                  <ActionList.Item key={k.key} onSelect={() => addQualifier(k.key)}>
                    <ActionList.LeadingVisual>
                      <k.icon />
                    </ActionList.LeadingVisual>
                    {k.displayName}
                    <ActionList.Description variant="block">{k.description}</ActionList.Description>
                  </ActionList.Item>
                ))}
            </ActionList.Group>
          </ActionList>
        </ActionMenu.Overlay>
      </ActionMenu>
      <TextInput
        ref={inputRef}
        id={generatedId}
        block
        aria-label="Filter workflow runs"
        aria-describedby={ariaDescribedBy}
        placeholder="Search runs"
        leadingVisual={SearchIcon}
        autoComplete="off"
        spellCheck={false}
        value={filterValue}
        onChange={event => onChange(event.target.value)}
        trailingAction={
          filterValue ? (
            <TextInput.Action
              icon={XCircleFillIcon}
              aria-label="Clear filter"
              onClick={() => {
                onChange('')
                onSubmit({raw: ''})
                inputRef.current?.focus()
              }}
            />
          ) : undefined
        }
      />
    </form>
  )
}

WorkflowRunsFilter.displayName = 'WorkflowRunsFilter'
