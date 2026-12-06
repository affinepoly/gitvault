// Legacy source: packages/repository-projects/components/projects/ProjectSearchInput.tsx.
// Changed: `useDebounce` / `useSyncedState` come from the local shims; the local debounce has no
// `.cancel()`, so clearing bumps a generation counter that makes pending debounced calls no-ops.
import {SearchIcon, XCircleFillIcon} from '@primer/octicons-react'
import {FormControl, TextInput} from '@primer/react'
import {useRef} from 'react'

import {useDebounce} from '../shims/use-debounce'
import {useSyncedState} from '../use-synced-state/use-synced-state'
import styles from './RepositoryProjects.module.css'

interface ProjectSearchInputProps {
  /** Current query value from the URL (`?q=`). */
  query: string
  /** Called with the new query, debounced while the user types. */
  onQueryChange: (query: string) => void
}

const LABEL = 'Search projects'
const PLACEHOLDER = 'Search by name…'
const DEBOUNCE_MS = 500

export function ProjectSearchInput({query, onQueryChange}: ProjectSearchInputProps) {
  // Local input value that mirrors the URL `query` prop. Resyncs when the URL changes
  // externally (e.g. back/forward navigation) without an extra render cycle.
  const [value, setValue] = useSyncedState(query)
  const generation = useRef(0)

  const debouncedOnQueryChange = useDebounce((next: string, gen: number) => {
    if (gen === generation.current) onQueryChange(next)
  }, DEBOUNCE_MS)

  const handleChange = (event: React.ChangeEvent<HTMLInputElement>) => {
    const next = event.target.value
    setValue(next)
    debouncedOnQueryChange(next, generation.current)
  }

  const handleClear = () => {
    setValue('')
    // Clear immediately, no debounce.
    generation.current += 1
    onQueryChange('')
  }

  return (
    <FormControl className={styles.searchInputWrapper}>
      <FormControl.Label visuallyHidden>{LABEL}</FormControl.Label>
      <TextInput
        block
        type="search"
        value={value}
        onChange={handleChange}
        placeholder={PLACEHOLDER}
        leadingVisual={SearchIcon}
        trailingAction={
          value ? (
            <TextInput.Action onClick={handleClear} icon={XCircleFillIcon} aria-label="Clear search query" />
          ) : undefined
        }
      />
    </FormControl>
  )
}
