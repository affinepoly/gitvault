/**
 * Settings → Rules → New ruleset / ruleset (legacy repos-rules RulesetPage). Builds the legacy
 * `RulesetRoutePayload` from REST (`/rulesets/{id}`; a blank ruleset for `new?target=`) and gives
 * the ported page a service that writes through POST/PUT/DELETE `/rulesets`.
 */
import { useMemo, useRef } from 'react';
import { useParams, useSearchParams } from 'react-router-dom';

import { ApiError } from '../../../api/client';
import { useApi } from '../../../app/ApiContext';
import { useCurrentRepo } from '../../../repos/RepoContext';
import {
  createRuleset,
  deleteRuleset,
  getRuleset,
  rulesetToLegacy,
  rulesetToRest,
  updateRuleset,
  validationDetails,
} from '../../../api/settings/rules';
import type { Rule, Ruleset, RulesetEnforcement, RulesetRoutePayload, RulesetTarget } from '../../../legacy/repos-rules-types/rules-types';
import { RulesProvider } from '../../../legacy/repos-rules/contexts/RulesContext';
import { ruleSchemasFor } from '../../../legacy/repos-rules/rule-schemas';
import { RulesetPage, RulesetValidationError, type RulesetService } from '../../../legacy/repos-rules/routes/RulesetPage';
import { NotAvailable, SettingsAsync, Subhead, useSettingsData } from '../components';
import { loadRulesEnv } from './rules-env';

/** The blank ruleset legacy's `new` action rendered: deletions and force pushes restricted. */
export function newRuleset(target: RulesetTarget, enforcement: RulesetEnforcement = 'disabled'): Ruleset {
  return {
    id: undefined as unknown as number,
    name: '',
    target,
    source: { id: 0, type: 'Repository', name: '' },
    enforcement,
    conditions: [],
    rules: [
      { ruleType: 'deletion', parameters: {} },
      { ruleType: 'non_fast_forward', parameters: {} },
    ] as unknown as Rule[],
    bypassActors: [],
    missingConditionTargets: [],
  };
}

const asValidation = (e: unknown): unknown => {
  if (e instanceof ApiError && (e.status === 422 || e.status === 400)) return new RulesetValidationError(e.message, validationDetails(e.message, [e.message]));
  return e;
};

export function RulesetEditPage() {
  const { loc, repo } = useCurrentRepo();
  const { api } = useApi();
  const { id } = useParams();
  const [search] = useSearchParams();
  const target: RulesetTarget = search.get('target') === 'tag' ? 'tag' : 'branch';
  const enforcementParam = search.get('enforcement');
  const enforcement: RulesetEnforcement = enforcementParam === 'enabled' || enforcementParam === 'evaluate' ? enforcementParam : 'disabled';

  // After "Create", the ported page navigates from `new` to `/{id}` (same route, `:id`). Keep the
  // mounted editor and its "Ruleset created" flash instead of reloading for that id.
  const savedId = useRef<number | undefined>(undefined);
  const loadedFor = useRef(id);
  if (id !== loadedFor.current && !(savedId.current !== undefined && id === String(savedId.current))) loadedFor.current = id;
  const loadId = loadedFor.current;

  const state = useSettingsData(
    async () => {
      const env = await loadRulesEnv(api, loc, repo);
      const fresh = !loadId || loadId === 'new';
      const ruleset = fresh ? newRuleset(target, enforcement) : rulesetToLegacy(await getRuleset(api, loc, Number(loadId)));
      return { env, ruleset };
    },
    [api, loc, repo, loadId, target, enforcement],
  );

  return (
    <SettingsAsync
      state={state}
      label="Loading ruleset"
      notAvailable={
        <>
          <Subhead as="h1">Rulesets</Subhead>
          <NotAvailable>This GitVault server does not serve repository rulesets yet, or this ruleset does not exist.</NotAvailable>
        </>
      }
    >
      {({ env, ruleset }) => (
        <RulesProvider value={env}>
          <Editor key={`${loadId ?? 'new'}:${target}`} ruleset={ruleset} readOnly={env.readOnly} onSaved={(n) => (savedId.current = n)} />
        </RulesProvider>
      )}
    </SettingsAsync>
  );
}

function Editor({ ruleset, readOnly, onSaved }: { ruleset: Ruleset; readOnly: boolean; onSaved: (id: number) => void }) {
  const { loc } = useCurrentRepo();
  const { api } = useApi();
  const ruleSchemas = useMemo(() => ruleSchemasFor(ruleset.target), [ruleset.target]);

  const payload: RulesetRoutePayload = useMemo(
    () => ({
      source: { id: 0, name: loc.repo, ownerLogin: loc.owner },
      sourceType: 'repository',
      ruleset,
      ruleSchemas,
      readOnly,
      baseAvatarUrl: '',
      supportedConditionTargetObjects: ['ref'],
      optionalConditionTargetObjects: [],
    }),
    [loc, ruleset, ruleSchemas, readOnly],
  );

  // The saved id lives in a ref: the service object may be rebuilt, the id must survive.
  const idRef = useRef<number | undefined>(ruleset.id);
  const onSavedRef = useRef(onSaved);
  onSavedRef.current = onSaved;
  const service: RulesetService = useMemo(() => {
    return {
      save: async (r) => {
        const body = rulesetToRest(r, ruleSchemas);
        try {
          const saved = idRef.current ? await updateRuleset(api, loc, idRef.current, body) : await createRuleset(api, loc, body);
          idRef.current = saved.id;
          onSavedRef.current(saved.id);
          return { ruleset: rulesetToLegacy(saved), ruleSchemas };
        } catch (e) {
          throw asValidation(e);
        }
      },
      load: async () => ({ ruleset: rulesetToLegacy(await getRuleset(api, loc, Number(idRef.current))), ruleSchemas }),
      remove: async () => {
        if (idRef.current) await deleteRuleset(api, loc, idRef.current);
      },
    };
  }, [api, loc, ruleSchemas]);

  return <RulesetPage payload={payload} service={service} />;
}
