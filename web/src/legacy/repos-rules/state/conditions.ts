// Ported unchanged from legacy packages/repos-rules/state/conditions.ts (imports re-pointed to the ported packages).
import type {
  Condition,
  ConditionParameters,
  IncludeExcludeParameters,
  TargetType,
} from '../../repos-rules-types/rules-types'

const mapConditionParameters = (condition: Condition) => {
  if (condition.target === 'workflow_path') {
    return condition.parameters
  }

  const parameters = condition.parameters as IncludeExcludeParameters
  return {
    ...(parameters.include ? {exclude: []} : {}),
    ...parameters,
  }
}

export const mapConditions = (conditions: Condition[] | undefined): Condition[] =>
  conditions?.map(condition => ({
    ...condition,
    parameters: mapConditionParameters(condition),
    _dirty: false,
  })) || []

export const addOrUpdateConditionFactory =
  (target: TargetType, parameters: ConditionParameters) =>
  (state: Condition[]): Condition[] => {
    const index = state.findIndex(condition => condition.target === target)
    if (index !== -1) {
      const updatedCondition = {
        // eslint-disable-next-line @typescript-eslint/no-non-null-assertion
        ...state[index]!,
        parameters,
        _dirty: true,
      }
      return [
        ...(index > 0 ? state.slice(0, index) : []),
        updatedCondition,
        ...(index < state.length ? state.slice(index + 1) : []),
      ]
    }

    const newConditions: Condition = {
      parameters,
      target,
      _dirty: true,
    }

    return [...state, newConditions]
  }

export const removeConditionFactory =
  (condition: Condition) =>
  (state: Condition[]): Condition[] => {
    return state.filter(existing => existing.target !== condition.target)
  }
