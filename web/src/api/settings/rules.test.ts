import { describe, expect, test } from 'vitest';
import { ActorBypassMode } from '../../legacy/bypass-actors/bypass-actors-types';
import { ruleSchemasFor } from '../../legacy/repos-rules/rule-schemas';
import type { Rule } from '../../legacy/repos-rules-types/rules-types';
import {
  bypassModeToLegacy,
  bypassModeToRest,
  emptyProtectionForm,
  formToProtectionBody,
  protectionToForm,
  rulesetToLegacy,
  rulesetToRest,
  validationDetails,
  withRequiredDefaults,
  type RestRuleset,
} from './rules';

const rest: RestRuleset = {
  id: 7,
  name: 'Protect main',
  target: 'branch',
  source_type: 'Repository',
  source: 'affinepoly/gitvault',
  enforcement: 'active',
  conditions: { ref_name: { include: ['~DEFAULT_BRANCH'], exclude: ['refs/heads/tmp/*'] } },
  rules: [{ type: 'deletion' }, { type: 'pull_request', parameters: { required_approving_review_count: 2 } }],
  bypass_actors: [
    { actor_id: 5, actor_type: 'RepositoryRole', bypass_mode: 'pull_request' },
    { actor_id: null, actor_type: 'DeployKey' },
  ],
};

describe('rulesetToLegacy', () => {
  const r = rulesetToLegacy(rest);
  test('enforcement, conditions and source', () => {
    expect(r.enforcement).toBe('enabled');
    expect(r.conditions).toEqual([{ target: 'ref_name', parameters: { include: ['~DEFAULT_BRANCH'], exclude: ['refs/heads/tmp/*'] }, _dirty: false }]);
    expect(r.source.type).toBe('Repository');
    expect(r.missingConditionTargets).toEqual([]);
  });
  test('rules get ruleType and a synthetic id', () => {
    expect(r.rules.map((x) => [x.id, x.ruleType])).toEqual([
      [1, 'deletion'],
      [2, 'pull_request'],
    ]);
    expect(r.rules[1]?.parameters).toEqual({ required_approving_review_count: 2 });
  });
  test('bypass actors: modes and names', () => {
    expect(r.bypassActors?.map((a) => [a.actorType, a.actorId, a.name, a.bypassMode])).toEqual([
      ['RepositoryRole', 5, 'Repository admin', ActorBypassMode.PRS_ONLY],
      ['DeployKey', null, 'Deploy keys', ActorBypassMode.ALWAYS],
    ]);
  });
  test('a ruleset without include patterns is missing ref conditions; the list shape (no conditions) is not', () => {
    expect(rulesetToLegacy({ ...rest, conditions: { ref_name: { include: [], exclude: [] } } }).missingConditionTargets).toEqual(['ref']);
    expect(rulesetToLegacy({ ...rest, conditions: undefined }).missingConditionTargets).toEqual([]);
  });
});

describe('rulesetToRest', () => {
  test('round trip keeps the REST shape', () => {
    const body = rulesetToRest(rulesetToLegacy(rest));
    expect(body).toEqual({
      name: 'Protect main',
      target: 'branch',
      enforcement: 'active',
      conditions: rest.conditions,
      rules: rest.rules,
      bypass_actors: [
        { actor_id: 5, actor_type: 'RepositoryRole', bypass_mode: 'pull_request' },
        { actor_id: null, actor_type: 'DeployKey', bypass_mode: 'always' },
      ],
    });
  });
  test('drops disabled rules and actors, trims the name, fills required parameters', () => {
    const legacy = rulesetToLegacy(rest);
    const rules = [
      { ...legacy.rules[0], _enabled: false },
      { ruleType: 'pull_request', parameters: {}, _enabled: true },
    ] as unknown as Rule[];
    const body = rulesetToRest(
      { ...legacy, name: '  x  ', rules, bypassActors: legacy.bypassActors?.map((a, i) => ({ ...a, _enabled: i === 0 })) },
      ruleSchemasFor('branch'),
    );
    expect(body.name).toBe('x');
    expect(body.bypass_actors).toHaveLength(1);
    expect(body.rules).toEqual([
      {
        type: 'pull_request',
        parameters: {
          required_approving_review_count: 0,
          dismiss_stale_reviews_on_push: false,
          require_code_owner_review: false,
          require_last_push_approval: false,
          required_review_thread_resolution: false,
          allowed_merge_methods: ['merge', 'squash', 'rebase'],
        },
      },
    ]);
  });
  test('no ref condition -> empty include/exclude', () => {
    expect(rulesetToRest({ ...rulesetToLegacy(rest), conditions: [] }).conditions).toEqual({ ref_name: { include: [], exclude: [] } });
  });
});

describe('modes and defaults', () => {
  test('bypass modes', () => {
    expect(bypassModeToLegacy(undefined)).toBe(ActorBypassMode.ALWAYS);
    expect(bypassModeToLegacy('exempt')).toBe(ActorBypassMode.EXEMPT);
    expect(bypassModeToRest(ActorBypassMode.PRS_ONLY)).toBe('pull_request');
    expect(bypassModeToRest(ActorBypassMode.EXEMPT)).toBe('exempt');
  });
  test('withRequiredDefaults keeps set values and replaces NaN', () => {
    const schema = ruleSchemasFor('branch').find((s) => s.type === 'merge_queue');
    const p = withRequiredDefaults({ max_entries_to_build: 9, min_entries_to_merge: Number.NaN }, schema);
    expect(p.max_entries_to_build).toBe(9);
    expect(p.min_entries_to_merge).toBe(1);
    expect(p.merge_method).toBe('MERGE');
  });
  test('tag schemas exclude branch-only rules', () => {
    const types = ruleSchemasFor('tag').map((s) => s.type);
    expect(types).not.toContain('pull_request');
    expect(types).not.toContain('merge_queue');
    expect(types).toContain('tag_name_pattern');
  });
  test('validationDetails sorts messages', () => {
    const d = validationDetails('Validation Failed', ['Name must be unique', 'rules.required_status_checks must have at least 1 required status check']);
    expect(d.general.name?.[0]?.message).toBe('Name must be unique');
    expect(Object.keys(d.rules)).toEqual(['required_status_checks']);
  });
});

describe('classic protection form', () => {
  test('REST -> form -> PUT body', () => {
    const f = protectionToForm('main', {
      required_status_checks: { strict: true, contexts: ['build'], checks: [{ context: 'lint', app_id: null }] },
      required_pull_request_reviews: { dismiss_stale_reviews: true, require_code_owner_reviews: false, required_approving_review_count: 0 },
      required_linear_history: { enabled: true },
      enforce_admins: { enabled: true },
      required_signatures: { enabled: true },
    });
    expect(f).toMatchObject({ requirePullRequest: true, requireApprovals: false, approvals: 1, contexts: ['build', 'lint'], linearHistory: true, enforceAdmins: true, signedCommits: true });
    const body = formToProtectionBody(f);
    expect(body.required_pull_request_reviews?.required_approving_review_count).toBe(0);
    expect(body.required_status_checks).toEqual({ strict: true, checks: [{ context: 'build' }, { context: 'lint' }] });
    expect(body.restrictions).toBeNull();
    expect(body.enforce_admins).toBe(true);
  });
  test('an empty form sends nulls for off sections', () => {
    const body = formToProtectionBody(emptyProtectionForm('dev'));
    expect(body.required_status_checks).toBeNull();
    expect(body.required_pull_request_reviews).toBeNull();
    expect(body.allow_fork_syncing).toBe(false);
  });
});
