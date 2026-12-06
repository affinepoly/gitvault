// Ported from legacy packages/repos-rules/components/ruleset/LegacyBypassListPanel.tsx.
// Changed: `useRoutePayload` -> RulesContext (repository scope); suggestions come from
// `getBypassSuggestions` instead of the `bypass_suggestions` URL; `Box` -> Box.module.css;
// BypassListPanelProps moved here from BypassListPanel.tsx (that file's ActorListEditor variant
// is behind a flag and not ported).
import {Blankslate} from '../Blankslate'
import {BypassList} from '../../../bypass-actors/components/bypassList/BypassList'
import {BypassSelectPanel} from '../../../bypass-actors/components/bypassSelectPanel/BypassSelectPanel'
import {ActorBypassMode, type BypassActor, type SupportedBypassMode} from '../../../bypass-actors/bypass-actors-types'
import type {RulesetTarget} from '../../../repos-rules-types/rules-types'
import type {FC} from 'react'
import {useMemo, useRef} from 'react'

import {capitalize} from '../../helpers/string'
import {useRulesContext} from '../../contexts/RulesContext'
import {useRuleStrings} from '../../hooks/use-rule-strings'

// From legacy BypassListPanel.tsx (the ActorListEditor variant behind a feature flag is not ported).
export type BypassListPanelProps = {
  readOnly?: boolean
  bypassActors: BypassActor[]
  setBypassActors: (bypassActors: BypassActor[]) => void
  addBypassActor: (
    actorId: BypassActor['actorId'],
    actorType: BypassActor['actorType'],
    preferredAvatarUrl: BypassActor['preferredAvatarUrl'],
    name: BypassActor['name'],
    bypassMode: BypassActor['bypassMode'],
    owner: BypassActor['owner'],
  ) => void
  rulesetTarget: RulesetTarget
  removeBypassActor: (bypassActor: BypassActor) => void
  updateBypassActor: (bypassActor: BypassActor) => void
}
import {PanelHeader} from './conditions/PanelHeader'
import box from '../Box.module.css'

export const LegacyBypassListPanel: FC<BypassListPanelProps> = ({
  readOnly,
  bypassActors,
  addBypassActor,
  removeBypassActor,
  rulesetTarget,
  updateBypassActor,
}: BypassListPanelProps) => {
  const {baseAvatarUrl, getBypassSuggestions} = useRulesContext()
  const sourceType: string = 'repository'
  const {rulesetOrPolicy} = useRuleStrings()

  const supportedBypassModes: SupportedBypassMode[] = [
    {
      mode: ActorBypassMode.ALWAYS,
      description: `The ${rulesetOrPolicy} will be evaluated and the selected actor(s) will be prompted to bypass`,
    },
    {
      mode: ActorBypassMode.EXEMPT,
      description: `The ${rulesetOrPolicy} will not be evaluated and no bypass prompt will be shown`,
    },
  ]
  if (rulesetTarget === 'branch') {
    supportedBypassModes.push({
      mode: ActorBypassMode.PRS_ONLY,
      description: `The ${rulesetOrPolicy} will be enforced on command line changes and the selected actor(s) will be prompted to bypass only in a pull request`,
    })
  }

  const enabledBypassActors = useMemo(() => {
    const isAdminRole = (actor: BypassActor) => actor.name === 'admin' && actor.actorType === 'RepositoryRole'
    const enabled = bypassActors.filter(({_enabled}) => _enabled)
    return [...enabled.filter(isAdminRole), ...enabled.filter(actor => !isAdminRole(actor))]
  }, [bypassActors])

  const bypassSelectPanelAnchorRef = useRef<HTMLButtonElement>(null)

  let listName = 'bypass list'
  let bypassTitle = 'Add bypass'
  let reviewerGroup = 'roles, teams, agents, apps, and users'

  if (rulesetTarget === 'repository') {
    listName = 'allow list'
    bypassTitle = 'Add actors'
  }
  if (sourceType === 'enterprise') {
    reviewerGroup = 'roles'
  }

  let subtext = `Exempt ${reviewerGroup} from this ${rulesetOrPolicy} by adding them to the ${listName}.`

  if (rulesetTarget === 'push') {
    if (sourceType === 'enterprise') {
      subtext = 'Select the roles that can bypass and also approve bypass requests.'
    } else {
      subtext = `Select the roles and teams that can bypass and also approve bypass requests. Add the bots and agents that can bypass this ${rulesetOrPolicy}.`
    }
  }

  return (
    <div>
      <div className="mb-3">
        <PanelHeader
          title={capitalize(listName)}
          subtitle={subtext}
          trailing={
            !readOnly && (
              <div className="ml-auto">
                <BypassSelectPanel
                  title={bypassTitle}
                  baseAvatarUrl={baseAvatarUrl}
                  enabledBypassActors={enabledBypassActors}
                  addBypassActor={addBypassActor}
                  removeBypassActor={removeBypassActor}
                  getSuggestions={getBypassSuggestions}
                  addReviewerSubtitle={`Choose which ${reviewerGroup} can bypass this ${rulesetOrPolicy}`}
                  bypassSelectPanelAnchorRef={bypassSelectPanelAnchorRef}
                />
              </div>
            )
          }
        />
      </div>
      <div className={`${box.Box}`}>
        {enabledBypassActors.length > 0 ? (
          <ul>
            <BypassList
              readOnly={readOnly}
              removeBypassActor={removeBypassActor}
              refocusOnRemoval={() => {
                setTimeout(() => {
                  bypassSelectPanelAnchorRef.current?.focus()
                })
              }}
              supportedBypassModes={supportedBypassModes}
              updateBypassActor={updateBypassActor}
              enabledBypassActors={enabledBypassActors}
              baseAvatarUrl={baseAvatarUrl}
            />
          </ul>
        ) : (
          <Blankslate heading={`${capitalize(listName)} is empty`} />
        )}
      </div>
    </div>
  )
}
