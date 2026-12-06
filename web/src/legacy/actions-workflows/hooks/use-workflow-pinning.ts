/**
 * Legacy source: packages/actions-workflows/hooks/use-workflow-pinning.ts.
 * Changed: the Rails `pinned_workflows` endpoints have no REST equivalent, so pins are kept per
 * repository in localStorage (same API: pin/unpin by workflow id, then refresh the sidebar).
 */
import {useCallback, useSyncExternalStore} from 'react'

interface UseWorkflowPinningArgs {
  owner: string
  repo: string
  refreshWorkflows: () => void
}

type WorkflowId = number | bigint

const listeners = new Set<() => void>()
const keyFor = (owner: string, repo: string) => `gitvault:actions:pinned:${owner}/${repo}`
const cache = new Map<string, number[]>()
const EMPTY: number[] = []

function read(key: string): number[] {
  const hit = cache.get(key)
  if (hit) return hit
  let ids: number[] = []
  try {
    const raw = window.localStorage.getItem(key)
    const parsed: unknown = raw ? JSON.parse(raw) : []
    if (Array.isArray(parsed)) ids = parsed.filter((x): x is number => typeof x === 'number')
  } catch {
    ids = []
  }
  cache.set(key, ids)
  return ids
}

function write(key: string, ids: number[]) {
  cache.set(key, ids)
  try {
    window.localStorage.setItem(key, JSON.stringify(ids))
  } catch {
    /* storage unavailable: keep the in-memory value */
  }
  for (const l of listeners) l()
}

const subscribe = (l: () => void) => {
  listeners.add(l)
  return () => {
    listeners.delete(l)
  }
}

/** Pinned workflow ids of a repository (most recently pinned last). */
export function usePinnedWorkflowIds(owner: string, repo: string): number[] {
  const key = keyFor(owner, repo)
  return useSyncExternalStore(
    subscribe,
    () => read(key),
    () => EMPTY,
  )
}

export function useWorkflowPinning({owner, repo, refreshWorkflows}: UseWorkflowPinningArgs) {
  const key = keyFor(owner, repo)
  const pinWorkflow = useCallback(
    (workflowId: WorkflowId) => {
      const id = Number(workflowId)
      write(key, [...read(key).filter(x => x !== id), id])
      refreshWorkflows()
    },
    [key, refreshWorkflows],
  )
  const unpinWorkflow = useCallback(
    (workflowId: WorkflowId) => {
      const id = Number(workflowId)
      write(
        key,
        read(key).filter(x => x !== id),
      )
      refreshWorkflows()
    },
    [key, refreshWorkflows],
  )
  return {pinWorkflow, unpinWorkflow}
}
