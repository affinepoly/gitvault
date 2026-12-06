// Ported from legacy packages/repos-branches/hooks/use-deferred-metadata.ts. Legacy POSTed the
// shown branch names to `/branches/deferred_metadata`; we call `GET /compare/{default}...{branch}`
// for each shown non-default branch instead and compute `maxDiverged` (the server did) over the
// same set. Status checks, pull requests and merge queues are not available, so those fields stay
// empty. Returns `undefined` while loading, like legacy (the table shows skeletons).
import {useEffect, useState} from 'react'
import {useApi} from '../../app/ApiContext'
import {useCurrentRepo} from '../../repos/RepoContext'
import type {BranchMetadata} from './types'

export default function useDeferredMetadata(branchNames: string[]): Map<string, BranchMetadata> | undefined {
  const {api} = useApi()
  const {loc, repo} = useCurrentRepo()
  const defaultBranch = repo.default_branch
  const [metadataMap, setMetadataMap] = useState<Map<string, BranchMetadata> | undefined>(undefined)
  // Re-run only when the set of names changes, not on every new array identity.
  const key = branchNames.join('\n')

  useEffect(() => {
    let cancelled = false
    setMetadataMap(undefined)
    const names = key ? key.split('\n') : []

    void Promise.all(
      names.map(async (name): Promise<[string, BranchMetadata]> => {
        if (name === defaultBranch) return [name, {}]
        try {
          const c = await api.compare(loc, defaultBranch, name)
          return [name, {aheadBehind: [c.ahead_by, c.behind_by]}]
        } catch {
          return [name, {}]
        }
      }),
    ).then(entries => {
      if (cancelled) return
      const maxDiverged = Math.max(0, ...entries.flatMap(([, m]) => m.aheadBehind ?? []))
      setMetadataMap(new Map(entries.map(([name, m]) => [name, m.aheadBehind ? {...m, maxDiverged} : m])))
    })

    return function cancel() {
      cancelled = true
    }
  }, [api, loc, defaultBranch, key])

  return metadataMap
}
