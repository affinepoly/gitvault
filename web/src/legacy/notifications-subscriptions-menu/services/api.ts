// Legacy source: packages/notifications-subscriptions-menu/services/api.ts. Ported: the Rails
// `POST /notifications/subscribe` form becomes the REST repository subscription
// (`PUT` / `DELETE /repos/{owner}/{repo}/subscription`). REST has no per-thread-type or label
// subscriptions, so "custom" is stored as watching; the selected types and labels are kept in
// the menu's state only.
import type {Client} from '../../../api/client'
import {ApiError} from '../../../api/client'
import {deleteRepoSubscription, setRepoSubscription} from '../../../api/notifications'

export interface UpdateResult {
  ok: boolean
  errorMsg: string
}

export type SettingsUpdate = {do: 'ignore' | 'subscribed' | 'included' | 'custom'}

export async function updateSettings(api: Client, repositoryName: string, update: SettingsUpdate): Promise<UpdateResult> {
  const [owner = '', repo = ''] = repositoryName.split('/')
  try {
    if (update.do === 'included') await deleteRepoSubscription(api, owner, repo)
    else await setRepoSubscription(api, owner, repo, {subscribed: update.do !== 'ignore', ignored: update.do === 'ignore'})
    return {ok: true, errorMsg: ''}
  } catch (error) {
    if (error instanceof ApiError && error.status === 403) return {ok: false, errorMsg: 'forbidden'}
    return {ok: false, errorMsg: error instanceof Error ? error.message : 'Failed to update'}
  }
}
