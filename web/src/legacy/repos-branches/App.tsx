// Ported from legacy packages/repos-branches/App.tsx and its contexts/ (CurrentUserContext,
// PullRequestConfigContext, CreateBranchButtonOptionContext). Legacy read the app payload from
// Rails; here the calling view passes the signed-in user (from `GET /user`, unknown while that is
// 404) and whether it may push. Pull requests are disabled (no API), so the table hides that
// column like legacy does for repositories without pull requests. The repository comes from our
// RepoContext and the screen size from a local hook, so no providers are needed for those.
import {createContext, use, type ReactNode} from 'react'
import type {Author, PullRequestConfig} from './types'

interface BranchesAppState {
  currentUser?: Author
  currentUserCanPush: boolean
  /** Reload the branch list (after "New branch"). */
  reload: () => void
  pullRequestConfig: PullRequestConfig
}

const AppCtx = createContext<BranchesAppState>({
  currentUserCanPush: false,
  reload: () => {},
  pullRequestConfig: {enabled: false, canCreate: false},
})

/**
 * The App component is used to render content which should be present on _all_ routes within this app
 */
export function App({
  currentUser,
  currentUserCanPush,
  reload = () => {},
  children,
}: {
  currentUser?: Author
  currentUserCanPush: boolean
  reload?: () => void
  children?: ReactNode
}) {
  return (
    <AppCtx value={{currentUser, currentUserCanPush, reload, pullRequestConfig: {enabled: false, canCreate: false}}}>
      {children}
    </AppCtx>
  )
}

export function useCurrentUser(): Author | undefined {
  return use(AppCtx).currentUser
}

export function useCurrentUserCanPush(): boolean {
  return use(AppCtx).currentUserCanPush
}

export function usePullRequestConfig(): PullRequestConfig {
  return use(AppCtx).pullRequestConfig
}

export function useReloadBranches(): () => void {
  return use(AppCtx).reload
}
