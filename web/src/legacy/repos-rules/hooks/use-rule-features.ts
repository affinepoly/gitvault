// Ported from legacy packages/repos-rules/hooks/use-rule-features.ts. Changed: no app payload here, so the
// legacy defaults (repository scope) are always used, with the branch/tag target definitions.
import type {RuleFeatures, RulesetTarget, UITargetDefinition} from '../../repos-rules-types/rules-types'

export type AppPayloadWithFeatures = {supported_features?: RuleFeatures}

export const useRuleFeatures = (): RuleFeatures => ({
    historyEnabled: false,
    importExportEnabled: false,
    supportedTargets: ['branch', 'tag'],
    // The Rails payload supplied these per target; values as it sent them for a repository.
    targetDefinitions: {
      branch: {supportsBypass: true, beta: false, createButtonText: 'New branch ruleset'},
      tag: {supportsBypass: true, beta: false, createButtonText: 'New tag ruleset'},
    } as Record<RulesetTarget, UITargetDefinition>,
    listViewEnabled: true,
  })
