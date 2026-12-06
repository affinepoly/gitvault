// Ported from legacy packages/repos-branches/routes/List.tsx. Changed: the `ListPayload` is
// built by the caller (data.ts: split, search and client-side pagination) instead of the route
// payload; `announce` from the local aria-live shim; react-router `useSearchParams`; local
// screen-size hook. New: an optional empty state, used by "Yours" while the signed-in user is
// unknown (`GET /user` not served yet).
import {useEffect, useMemo} from 'react'
import {useSearchParams} from 'react-router-dom'
import {announce} from '../shims/aria-live'
import Layout from './Layout'
import BranchesTable from './BranchesTable'
import type {Branch, BranchPageType} from './types'
import useDeferredMetadata from './use-deferred-metadata'
import {ScreenSize, useScreenSize} from './screen-size'

export interface ListPayload {
  current_page: number
  per_page: number
  has_more: boolean
  branches: Branch[]
}

export function List({
  type,
  payload,
  emptyState,
}: {
  type: Exclude<BranchPageType, 'overview'>
  payload: ListPayload
  emptyState?: {heading: string; description: string}
}) {
  const [searchParams] = useSearchParams()

  const {screenSize} = useScreenSize()
  const isLarge = screenSize >= ScreenSize.xxxlarge

  const branches = useMemo(() => {
    return payload.branches.map(branch => branch.name)
  }, [payload.branches])

  const deferredMetadata = useDeferredMetadata(branches)

  useEffect(() => {
    if (searchParams.get('query')) {
      if (branches.length === 0) {
        announce(`No results found`)
      } else {
        announce(`${branches.length} result${branches.length > 1 ? 's' : ''} found`)
      }
    }
  }, [branches, searchParams])

  return (
    <Layout selectedPage={type} pagination={{currentPage: payload.current_page, hasMore: payload.has_more}}>
      <BranchesTable
        branches={payload.branches}
        deferredMetadata={deferredMetadata}
        isLarge={isLarge}
        emptyState={emptyState}
      />
    </Layout>
  )
}
