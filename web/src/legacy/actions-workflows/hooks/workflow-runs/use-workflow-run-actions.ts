/**
 * Legacy source: packages/actions-workflows/hooks/workflow-runs/use-workflow-run-actions.ts.
 * Changed: react-query mutations replaced by a small local mutation state; the action URLs are
 * REST paths (`POST .../actions/runs/{id}/cancel`, `DELETE .../actions/runs/{id}`) sent with the
 * shared client; REST answers 202/204 without a message, so the success banners use fixed text.
 * `onChanged` replaces the query invalidation.
 */
import {useCallback, useState} from 'react'
import {useAddBanner, useFocusBanner} from '../../../banner-stack'
import {useApi} from '../../../../app/ApiContext'
import {send} from '../../../../api/http'

interface WorkflowRunActionOptions {
  onDeleteError?: (error: Error) => boolean
  onDeleteSuccess?: () => void
}

export interface MutationLike {
  isPending: boolean
  mutate: (path: string) => void
}

function useRunAction(
  method: 'POST' | 'DELETE',
  onSuccess: () => void,
  onError: (error: Error) => void,
): MutationLike {
  const {api} = useApi()
  const [isPending, setPending] = useState(false)
  const mutate = useCallback(
    (path: string) => {
      setPending(true)
      send(api, method, path).then(
        () => {
          setPending(false)
          onSuccess()
        },
        (e: unknown) => {
          setPending(false)
          onError(e instanceof Error ? e : new Error('The workflow run action could not be completed.'))
        },
      )
    },
    [api, method, onSuccess, onError],
  )
  return {isPending, mutate}
}

export function useWorkflowRunActions(onChanged: () => void, {onDeleteError, onDeleteSuccess}: WorkflowRunActionOptions = {}) {
  const addBanner = useAddBanner()
  const focusBanner = useFocusBanner()

  const showBanner = useCallback(
    (title: string, variant: 'success' | 'critical') => {
      const id = addBanner({title, variant, dismissible: true})
      requestAnimationFrame(() => focusBanner(id))
    },
    [addBanner, focusBanner],
  )

  const cancelMutation = useRunAction(
    'POST',
    useCallback(() => {
      showBanner('Workflow run cancellation requested.', 'success')
      onChanged()
    }, [onChanged, showBanner]),
    useCallback((error: Error) => showBanner(error.message, 'critical'), [showBanner]),
  )

  const deleteMutation = useRunAction(
    'DELETE',
    useCallback(() => {
      onDeleteSuccess?.()
      showBanner('Workflow run deleted.', 'success')
      onChanged()
    }, [onChanged, onDeleteSuccess, showBanner]),
    useCallback(
      (error: Error) => {
        if (!onDeleteError?.(error)) showBanner(error.message, 'critical')
      },
      [onDeleteError, showBanner],
    ),
  )

  return {cancelMutation, deleteMutation}
}
