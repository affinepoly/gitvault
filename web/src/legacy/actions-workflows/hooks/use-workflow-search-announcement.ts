// Legacy source: packages/actions-workflows/hooks/use-workflow-search-announcement.ts (imports
// rewritten; the local useDebounce always cancels the pending call, as `onChangeBehavior: 'cancel'` did).
import {announce} from '../../shims/aria-live'
import {useDebounce} from '../../shims/use-debounce'
import {useCallback, useEffect, useEffectEvent, useRef} from 'react'

const ANNOUNCE_DELAY_MS = 150

export function useWorkflowSearchAnnouncement(filter: string, resultCount: number) {
  const announcementElementRef = useRef<HTMLElement>(null)
  const announceSearchResults = useDebounce(
    (query: string, element: HTMLElement) => {
      const count = resultCount
      const message = query
        ? `${count} matching ${count === 1 ? 'workflow' : 'workflows'}`
        : `${count} ${count === 1 ? 'workflow' : 'workflows'} available`

      announce(message, {element})
    },
    ANNOUNCE_DELAY_MS,
  )

  const announceCurrentSearchResults = useEffectEvent(() => {
    if (announcementElementRef.current) {
      announceSearchResults(filter, announcementElementRef.current)
    }
  })

  useEffect(() => {
    announceCurrentSearchResults()
  }, [filter, resultCount])

  return useCallback((element: HTMLElement) => {
    announcementElementRef.current = element
  }, [])
}
