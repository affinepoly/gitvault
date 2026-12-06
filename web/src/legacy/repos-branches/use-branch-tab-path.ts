// Ported from legacy packages/repos-branches/hooks/use-branch-tab-path.ts: builds the hash route
// with `branchesPath` (app/paths.ts) and takes the repo from our RepoContext.
import {useCallback} from 'react'
import {branchesPath} from '../../app/paths'
import {useCurrentRepo} from '../../repos/RepoContext'
import {BRANCH_PAGES} from './constants'
import type {BranchPageType} from './types'

export default function useBranchTabPath() {
  const {loc} = useCurrentRepo()
  return useCallback(
    (branchPageType: BranchPageType | string) => {
      const page = BRANCH_PAGES.find(p => p.type === branchPageType)
      if (!page) {
        return undefined
      }
      return branchesPath(loc, page.href || undefined)
    },
    [loc],
  )
}
