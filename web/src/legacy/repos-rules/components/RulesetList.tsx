// Ported from legacy packages/repos-rules/components/RulesetList.tsx.
// Changed: `Box-row` -> Box.module.css; the history/import-export variant (RulesetActionMenu with
// History, Insights, Export, Delete) and the Insights link are dropped; `useTargetCount` (server
// preview counts) is computed client-side from the branch/tag names (helpers/patterns.ts);
// flash alerts are no longer threaded through (nothing here raises one).
import type {FC} from 'react'
import type {Ruleset, SourceType} from '../../repos-rules-types/rules-types'
import {RulesetEnforcement} from '../../repos-rules-types/rules-types'
import {AlertIcon} from '@primer/octicons-react'

import {PLURAL_RULESET_TARGETS} from '../helpers/constants'
import {capitalize, humanize, pluralize} from '../helpers/string'
import {Link} from 'react-router-dom'
import {useRelativeNavigation} from '../hooks/use-relative-navigation'
import {EnforcementIcon} from './EnforcementIcon'
import {useRuleFeatures} from '../hooks/use-rule-features'
import {useRuleStrings} from '../hooks/use-rule-strings'
import {useRulesContext} from '../contexts/RulesContext'
import {matchingRefs} from '../helpers/patterns'
import type {IncludeExcludeParameters} from '../../repos-rules-types/rules-types'
import box from './Box.module.css'

const RulesetListHelper: FC<{
  ruleset: Ruleset
  sourceType: SourceType
  readOnly?: boolean
  rulesetTargetCount: number | undefined
}> = ({ruleset, sourceType, rulesetTargetCount}) => {
  const {search, resolvePath} = useRelativeNavigation()

  // Port: history/import-export are off, so the legacy branch for them (kebab menu with History,
  // Insights, Export and Delete) is not ported; neither is the Insights link (rule suites).
  return (
    <>
      <div className="d-flex flex-column">
        <div className="f5 text-bold">
          <Link className="color-fg-default wb-break-word" to={{pathname: resolvePath(`${ruleset.id}`), search}}>
            {ruleset.name}
          </Link>
        </div>
        <div className="d-flex flex-row my-1 text-small color-fg-muted flex-items-center gap-1">
          <EnforcementIcon enforcement={ruleset.enforcement} />
          <Subtext ruleset={ruleset} sourceType={sourceType} targetCount={rulesetTargetCount} />
        </div>
        <MissingConditionAlert ruleset={ruleset} />
      </div>
    </>
  )
}

/**
 * Port of hooks/use-target-count.ts: legacy asked the server for a preview count per ruleset; here
 * the ref_name condition is matched against the repository's branches or tags (RulesContext).
 */
function useTargetCount(rulesets: Ruleset[]) {
  const {branches, tags, repo} = useRulesContext()
  const rulesetPreviewCounts: Record<number, number | undefined> = {}
  for (const r of rulesets) {
    const cond = r.conditions.find(c => c.target === 'ref_name')
    if (!cond) {
      rulesetPreviewCounts[r.id] = 0
      continue
    }
    const {include, exclude} = cond.parameters as IncludeExcludeParameters
    const names = r.target === 'tag' ? tags : branches
    rulesetPreviewCounts[r.id] = matchingRefs(include, exclude, names, r.target, repo.defaultBranch).length
  }
  return {rulesetPreviewCounts}
}

export const RulesetList: FC<{
  rulesets: Ruleset[]
  sourceType: SourceType
  readOnly?: boolean
}> = ({rulesets, sourceType, readOnly}) => {
  const {historyEnabled, importExportEnabled} = useRuleFeatures()
  const rulesHistory = historyEnabled
  const rulesImportExport = importExportEnabled

  const {rulesetPreviewCounts} = useTargetCount(rulesets)

  const rulesetListHelper = (ruleset: Ruleset) => (
    <RulesetListHelper
      ruleset={ruleset}
      sourceType={sourceType}
      readOnly={readOnly}
      rulesetTargetCount={rulesetPreviewCounts[ruleset.id]}
    />
  )

  return (
    <ul>
      {rulesets.map((ruleset: Ruleset) => (
        <li key={ruleset.id} className={`${box.BoxRow} d-flex px-3 py-2 flex-justify-between flex-items-center`}>
          {rulesHistory || rulesImportExport ? (
            <div className={`d-flex flex-row width-full`}>{rulesetListHelper(ruleset)}</div>
          ) : (
            rulesetListHelper(ruleset)
          )}
        </li>
      ))}
    </ul>
  )
}

const Subtext: FC<{ruleset: Ruleset; sourceType: SourceType; targetCount: number | undefined}> = ({
  ruleset,
  sourceType,
  targetCount,
}) => {
  const {ruleOrPolicy, rulesOrPolicies} = useRuleStrings()

  const ruleString = pluralize(
    ruleset.rules.length,
    `${humanize(ruleset.target)} ${ruleOrPolicy}`,
    `${humanize(ruleset.target)} ${rulesOrPolicies}`,
  )

  let targetString
  if (targetCount === undefined) {
    targetString = undefined
  } else if (sourceType === 'enterprise') {
    targetString = pluralize(targetCount, 'organization', 'organizations')
  } else if (sourceType === 'organization') {
    targetString = pluralize(targetCount, 'repository', 'repositories')
  } else if (sourceType === 'repository') {
    targetString =
      ruleset.target !== 'push'
        ? pluralize(targetCount, humanize(ruleset.target), PLURAL_RULESET_TARGETS)
        : 'all pushes'
  }

  return <span>{`${ruleString}${targetString ? ' • targeting ' : ''}${targetString || ''}`}</span>
}

const MissingConditionAlert: FC<{
  ruleset: Ruleset
}> = ({ruleset}) => {
  if (ruleset.target === 'push') {
    return null
  }

  if (ruleset.missingConditionTargets.length > 0 && ruleset.enforcement === RulesetEnforcement.Enabled) {
    let message = ''
    // eslint-disable-next-line @typescript-eslint/no-non-null-assertion
    const firstMissing = ruleset.missingConditionTargets[0]!
    if (firstMissing === 'ref') {
      message = `${capitalize(ruleset.target)} conditions missing`
    } else {
      message = `${capitalize(firstMissing)} conditions missing`
    }
    return (
      <div className="text-small color-fg-danger mt-1">
        <AlertIcon size="small" />
        <span> </span>
        <em>{message}</em>
      </div>
    )
  }

  return null
}
