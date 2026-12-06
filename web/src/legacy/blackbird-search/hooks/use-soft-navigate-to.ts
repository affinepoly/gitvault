// Stand-in for legacy packages/blackbird-search/hooks/use-soft-navigate-to.ts (and the
// `getRelativeHref` / `useSoftNavigate` it uses): returns the hash href of the search page with the
// current URL params merged with `query` (null deletes a param), and a soft-navigation callback.
import {useCallback, useMemo} from 'react'
import {useNavigate, useSearchParams} from 'react-router-dom'

export type Query = Record<string, string | number | null | undefined>

export function mergeSearch(current: URLSearchParams, query: Query = {}): URLSearchParams {
  const next = new URLSearchParams(current)
  for (const [k, v] of Object.entries(query)) {
    if (v === null || v === undefined || v === '') next.delete(k)
    else next.set(k, String(v))
  }
  return next
}

export function useSoftNavigateTo(
  _path: unknown,
  _params: unknown,
  query?: Query,
): [string, (e?: React.SyntheticEvent) => void] {
  const [params] = useSearchParams()
  const navigate = useNavigate()
  const search = useMemo(() => mergeSearch(params, query).toString(), [params, query])
  const href = `#/search${search ? `?${search}` : ''}`
  const navigateToPath = useCallback(
    (e?: React.SyntheticEvent) => {
      navigate(`/search${search ? `?${search}` : ''}`)
      e?.preventDefault()
    },
    [navigate, search],
  )
  return [href, navigateToPath]
}
