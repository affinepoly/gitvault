// Ported unchanged from legacy packages/repos-rules/helpers/enforcement-label.ts (imports re-pointed to the ported packages).
import {RulesetEnforcement} from '../../repos-rules-types/rules-types'

export function enforcementLabelText(enforcementLabel: RulesetEnforcement) {
  switch (enforcementLabel) {
    case RulesetEnforcement.Enabled:
      return 'Active'
    case RulesetEnforcement.Evaluate:
      return 'Evaluate'
    case RulesetEnforcement.Disabled:
      return 'Disabled'
  }
}
