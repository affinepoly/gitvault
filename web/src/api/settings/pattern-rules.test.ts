// Classic "branch protection rule" with a pattern: saved as the equivalent repository ruleset.
import { describe, expect, test } from 'vitest';

import { ruleSchemasFor } from '../../legacy/repos-rules/rule-schemas';
import { emptyProtectionForm, formToPatternRuleset, isBranchPattern, patternRulesets, type RestRuleset } from './rules';

describe('pattern rules saved as rulesets', () => {
  test('isBranchPattern spots fnmatch patterns', () => {
    for (const p of ['release/*', 'v?', 'feat-[ab]']) expect(isBranchPattern(p)).toBe(true);
    for (const p of ['main', 'release/1.0', 'a-b_c']) expect(isBranchPattern(p)).toBe(false);
  });

  test('the classic form maps to a branch ruleset with the schema fields the server requires', () => {
    const f = { ...emptyProtectionForm('release/*'), requirePullRequest: true, approvals: 2, requireStatusChecks: true, strict: true, contexts: ['ci'], linearHistory: true };
    const body = formToPatternRuleset(f);
    expect(body.name).toBe('release/*');
    expect(body.target).toBe('branch');
    expect(body.conditions.ref_name.include).toEqual(['refs/heads/release/*']);
    expect(body.rules.map((r) => r.type)).toEqual(['deletion', 'non_fast_forward', 'required_linear_history', 'pull_request', 'required_status_checks']);
    expect(body.bypass_actors).toEqual([{ actor_id: 5, actor_type: 'RepositoryRole', bypass_mode: 'always' }]);
    const schemas = ruleSchemasFor('branch');
    for (const r of body.rules) {
      const schema = schemas.find((s) => s.type === r.type);
      expect(schema, r.type).toBeDefined();
      for (const field of schema?.parameterSchema.fields ?? []) {
        if (field.required) expect(r.parameters ?? {}, `${r.type}.${field.name}`).toHaveProperty(field.name);
      }
    }
    expect(formToPatternRuleset({ ...f, enforceAdmins: true }).bypass_actors).toEqual([]);
  });

  test('patternRulesets lists repository branch rulesets named with a pattern', () => {
    const list: RestRuleset[] = [
      { id: 1, name: 'release/*', target: 'branch', source_type: 'Repository', enforcement: 'active' },
      { id: 2, name: 'Protect main', target: 'branch', enforcement: 'active' },
      { id: 3, name: 'v*', target: 'tag', enforcement: 'active' },
      { id: 4, name: 'org/*', target: 'branch', source_type: 'Organization', enforcement: 'active' },
    ];
    expect(patternRulesets(list)).toEqual([{ id: 1, pattern: 'release/*' }]);
  });
});
