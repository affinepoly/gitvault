/**
 * Legacy source: packages/actions-workflows/hooks/use-workflow-disable.ts.
 * Changed: `PUT /repos/{o}/{r}/actions/workflows/{id}/disable` (REST) instead of the Rails POST;
 * the REST answer is a 204 without message, so the success banner uses the legacy fallback text.
 * `onDisabled` replaces the query invalidation.
 */
import {useCallback} from 'react'
import {useAddBanner, useFocusBanner} from '../../banner-stack'
import {useApi} from '../../../app/ApiContext'
import {disableWorkflow as disableWorkflowRequest} from '../../../api/actions'

/** Disables a workflow and refreshes the active Actions route data. */
export function useWorkflowDisable({owner, repo, onDisabled}: {owner: string; repo: string; onDisabled: () => void}) {
  const {api} = useApi()
  const addBanner = useAddBanner()
  const focusBanner = useFocusBanner()

  const disableWorkflow = useCallback(
    async (workflowId: bigint): Promise<void> => {
      try {
        await disableWorkflowRequest(api, owner, repo, Number(workflowId))
        const id = addBanner({title: 'Workflow disabled successfully.', variant: 'success', dismissible: true})
        requestAnimationFrame(() => focusBanner(id))
        onDisabled()
      } catch (error) {
        const id = addBanner({
          title: (error instanceof Error && error.message) || 'There was an error disabling this workflow.',
          variant: 'critical',
          dismissible: true,
        })
        requestAnimationFrame(() => focusBanner(id))
        throw error
      }
    },
    [addBanner, api, focusBanner, onDisabled, owner, repo],
  )

  return {disableWorkflow}
}
