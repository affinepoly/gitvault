/**
 * Settings → Rules → Rulesets (legacy repos-rules OverviewPage, repository scope). The ported page
 * renders the list; this view loads it from REST (each ruleset's detail, since the list omits
 * conditions and rules) and maps it to the legacy payload types.
 */
import { useState } from 'react';
import { useLocation } from 'react-router-dom';

import { useApi } from '../../../app/ApiContext';
import { useCurrentRepo } from '../../../repos/RepoContext';
import { listRulesetsDetailed, rulesetToLegacy } from '../../../api/settings/rules';
import { RulesProvider } from '../../../legacy/repos-rules/contexts/RulesContext';
import { OverviewPage, type FlashAlert } from '../../../legacy/repos-rules/routes/OverviewPage';
import { NotAvailable, SettingsAsync, Subhead, useSettingsData } from '../components';
import { loadRulesEnv } from './rules-env';

export function RulesetsPage() {
  const { loc, repo } = useCurrentRepo();
  const { api } = useApi();
  const location = useLocation();
  const deleted = (location.state as { flash?: string } | null)?.flash;
  const [flashAlert, setFlashAlert] = useState<FlashAlert>({ message: deleted ?? '', variant: deleted ? 'success' : 'default' });
  const state = useSettingsData(
    async () => {
      const [rulesets, env] = await Promise.all([listRulesetsDetailed(api, loc), loadRulesEnv(api, loc, repo)]);
      return { rulesets: rulesets.map((r) => rulesetToLegacy(r)), env };
    },
    [api, loc, repo],
  );
  return (
    <SettingsAsync
      state={state}
      label="Loading rulesets"
      notAvailable={
        <>
          <Subhead as="h1">Rulesets</Subhead>
          <NotAvailable>This GitVault server does not serve repository rulesets yet.</NotAvailable>
        </>
      }
    >
      {({ rulesets, env }) => (
        <RulesProvider value={env}>
          <OverviewPage rulesets={rulesets} readOnly={env.readOnly} flashAlert={flashAlert} setFlashAlert={setFlashAlert} />
        </RulesProvider>
      )}
    </SettingsAsync>
  );
}
