// Added in the port (no legacy file): stands in for the Rails route/app payloads the legacy
// package read through `useRoutePayload`, `useAppPayload` and `useCurrentRepository`. The calling
// view (web/src/views/settings/rules) fills it from REST.
import {createContext, useContext, type ReactNode} from 'react'
import type {BypassActor} from '../../bypass-actors/bypass-actors-types'
import type {HelpUrls} from '../../repos-rules-types/rules-types'

export type RulesRepository = {
  id: number
  name: string
  ownerLogin: string
  defaultBranch: string
}

export type RulesContextValue = {
  repo: RulesRepository
  /** Base URL of the avatar service (`{base}/u/{id}`, `/t/{id}`, `/in/{id}`). */
  baseAvatarUrl: string
  helpUrls: HelpUrls
  readOnly: boolean
  /** Route of the ruleset list, e.g. `/owner/repo/settings/rules`. */
  rulesetsUrl: string
  /** Branch names of the repository (target previews). */
  branches: string[]
  /** Tag names of the repository (tag ruleset target counts). */
  tags: string[]
  /** Bypass list suggestions (legacy: `bypass_suggestions` JSON endpoint). */
  getBypassSuggestions: (query: string) => Promise<BypassActor[]>
  /** Deployment environment names (legacy: `deployment_environments` JSON endpoint). */
  deploymentEnvironments: string[]
  /** Status check contexts seen on the default branch (legacy: `status_check_suggestions` endpoint). */
  statusCheckSuggestions: string[]
}

const RulesContext = createContext<RulesContextValue | null>(null)

export function RulesProvider({value, children}: {value: RulesContextValue; children: ReactNode}) {
  return <RulesContext.Provider value={value}>{children}</RulesContext.Provider>
}

export function useRulesContext(): RulesContextValue {
  const v = useContext(RulesContext)
  if (!v) throw new Error('useRulesContext outside RulesProvider')
  return v
}

const DOCS = 'https://docs.gitvault.com/repositories/configuring-branches-and-merges-in-your-repository'
export const DEFAULT_HELP_URLS: HelpUrls = {
  fnmatch: `${DOCS}/managing-rulesets/creating-rulesets-for-a-repository#using-fnmatch-syntax`,
  statusChecks: 'https://docs.gitvault.com/pull-requests/collaborating-with-pull-requests/collaborating-on-repositories-with-code-quality-features/about-status-checks',
  deploymentEnvironments: 'https://docs.gitvault.com/actions/deployment/targeting-different-environments/using-environments-for-deployment',
  commitMetadataRules: `${DOCS}/managing-rulesets/available-rules-for-rulesets#metadata-restrictions`,
}
