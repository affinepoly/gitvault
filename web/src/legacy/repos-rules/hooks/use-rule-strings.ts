// Ported from legacy packages/repos-rules/hooks/use-rule-strings.ts. Changed: no app payload here, so the
// legacy defaults (repository scope) are always used.
import type {PageStrings} from '../../repos-rules-types/rules-types'

export type AppPayloadWithStrings = {page_strings?: PageStrings}

export const useRuleStrings = (): PageStrings => ({
    heading: 'Rulesets',
    alphaOrBeta: '',
    headingText: "You haven't created any rulesets",
    rulesetOrPolicy: 'ruleset',
    rulesetsOrPolicies: 'rulesets',
    ruleOrPolicy: 'rule',
    rulesOrPolicies: 'rules',
    upsellHeaderText: 'Protect your most important branches',
    upsellInfoMessage:
      'whether collaborators can delete or force push and set requirements for any pushes, such as passing status checks or a linear commit history.',
  })
