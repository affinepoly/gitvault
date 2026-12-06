// Ported from legacy packages/repos-branches/components/SearchInput.tsx. Changed:
// `@gitvault-ui/use-navigate` -> react-router-dom hooks; `@gitvault/mini-throttle` `debounce` ->
// a local 250 ms timer with the same cancel-on-unmount behaviour; the input refocuses itself
// after a search moves it to another tab (legacy `data-react-autofocus`). Same navigation: typing on any
// tab but "All" moves to `branches/all?query=…&lastTab=…`, clearing it there returns to the tab.
import {useEffect, useMemo, useRef, useState} from 'react'
import {useLocation, useNavigate, useSearchParams} from 'react-router-dom'
import {TextInput, FormControl} from '@primer/react'

import {SearchIcon} from '@primer/octicons-react'
import type {BranchPageType} from './types'
import useBranchTabPath from './use-branch-tab-path'

type SearchInputProps = {
  onChange?: (newValue: string) => void
  selectedPage: BranchPageType
}

/** Set by a search that navigates; read by the input mounted on the next page. */
let refocusAfterNavigation = false

function debounce<A extends unknown[]>(fn: (...args: A) => void, wait: number) {
  let timer: number | undefined
  const debounced = (...args: A) => {
    window.clearTimeout(timer)
    timer = window.setTimeout(() => fn(...args), wait)
  }
  debounced.cancel = () => window.clearTimeout(timer)
  return debounced
}

export default function SearchInput({onChange, selectedPage}: SearchInputProps) {
  const [searchParams, setSearchParams] = useSearchParams()
  const [searchFocused, setSearchFocused] = useState(false)
  const [filter, setFilter] = useState(searchParams.get('query') ?? '')
  const inputRef = useRef<HTMLInputElement>(null)
  const navigate = useNavigate()
  const getBranchTabPath = useBranchTabPath()

  // Store the full search handler in a single ref so the stable debounced function always calls the latest logic
  const handleSearchRef = useRef((_newValue: string) => {})
  useEffect(() => {
    handleSearchRef.current = (newValue: string) => {
      onChange?.(newValue)
      if (selectedPage !== 'all') {
        refocusAfterNavigation = true
        void navigate(
          `${getBranchTabPath('all')}?query=${encodeURIComponent(newValue)}&lastTab=${encodeURIComponent(
            selectedPage,
          )}`,
          {replace: true},
        )
      } else if (searchParams.get('lastTab') && !newValue) {
        refocusAfterNavigation = true
        void navigate(`${getBranchTabPath(searchParams.get('lastTab') as BranchPageType)}?query=`, {replace: true})
      } else {
        setSearchParams({query: newValue}, {replace: true})
      }
    }
  })

  const debouncedOnChange = useMemo(() => debounce((newValue: string) => handleSearchRef.current(newValue), 250), [])

  useEffect(() => {
    return () => debouncedOnChange.cancel()
  }, [debouncedOnChange])

  // Stands in for the legacy `data-react-autofocus` handling: a search that switches tabs may
  // remount this input, and the app frame moves focus to <main> on navigation, so take it back.
  const {pathname} = useLocation()
  useEffect(() => {
    if (!refocusAfterNavigation) return
    refocusAfterNavigation = false
    const t = window.setTimeout(() => inputRef.current?.focus())
    return () => window.clearTimeout(t)
  }, [pathname])

  return (
    <FormControl>
      <FormControl.Label visuallyHidden>Search</FormControl.Label>
      <TextInput
        value={filter}
        ref={inputRef}
        placeholder="Search branches..."
        leadingVisual={SearchIcon}
        onChange={event => {
          setFilter(event.target.value)
          debouncedOnChange(event.target.value)
        }}
        block
        onFocus={() => setSearchFocused(true)}
        onBlur={() => setSearchFocused(false)}
        data-react-autofocus={searchFocused}
      />
    </FormControl>
  )
}
