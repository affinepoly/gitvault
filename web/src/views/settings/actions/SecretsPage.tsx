/**
 * Actions secrets, from /work/decoded/app/views/edit_repositories/pages/secrets.html.erb: the
 * secrets/variables header, then the `actions-secrets-variables-list` React partial three times
 * (environment secrets, repository secrets, organization secrets for organization-owned
 * repositories), here the ported legacy component in src/legacy/actions-secrets-variables-list.
 *
 * Data: GET /repos/{o}/{r}/actions/secrets, GET /environments + /environments/{env}/secrets,
 * GET /actions/organization-secrets (organization repositories). Only names and dates are shown.
 */
import { useApi } from '../../../app/ApiContext';
import { listEnvironments, listSecrets, type ActionsSecret } from '../../../api/settings/actions';
import { ActionsSecretsVariablesList } from '../../../legacy/actions-secrets-variables-list/ActionsSecretsVariablesList';
import { ItemsScope, ListMode, type Item } from '../../../legacy/actions-secrets-variables-list/types';
import { useCurrentRepo } from '../../../repos/RepoContext';
import { SettingsAsync, useSettingsData } from '../components';
import { settingsPaths } from '../paths';
import { SecretsVariablesHeader, hashHref, secretOperations } from './shared';
import { repoBase } from '../../../api/http';

const toItem = (s: ActionsSecret, scope: ItemsScope, environment?: string): Item => ({ name: s.name, updated_at: s.updated_at, scope, environment_name: environment });

export function SecretsPage() {
  const { api } = useApi();
  const { loc, repo } = useCurrentRepo();
  const inOrg = repo.owner?.type === 'Organization';
  const state = useSettingsData(async () => {
    const [secrets, envSecrets, orgSecrets] = await Promise.all([
      listSecrets(api, loc),
      listEnvironments(api, loc)
        .then((envs) => Promise.all(envs.map(async (e) => (await listSecrets(api, loc, e.name).catch(() => [])).map((x) => toItem(x, ItemsScope.Environment, e.name)))))
        .then((lists) => lists.flat())
        .catch(() => null),
      inOrg
        ? api
            .get<{ secrets: ActionsSecret[] }>(`${repoBase(loc.owner, loc.repo)}/actions/organization-secrets?per_page=100`)
            .then((r) => r.secrets.map((x) => toItem(x, ItemsScope.Organization)))
            .catch(() => null)
        : Promise.resolve(null),
    ]);
    return { secrets: secrets.map((x) => toItem(x, ItemsScope.Repository)), envSecrets, orgSecrets };
  }, [api, loc, inOrg]);

  return (
    <>
      <SecretsVariablesHeader loc={loc} selected="secrets" />
      <h2 className="sr-only">Secrets</h2>
      <SettingsAsync state={state} label="Loading secrets…">
        {({ secrets, envSecrets, orgSecrets }) => {
          const envUrls = Object.fromEntries((envSecrets ?? []).map((i) => [i.environment_name ?? '', hashHref(settingsPaths.environment(loc, i.environment_name ?? ''))]));
          const urls = Object.fromEntries(secrets.map((i) => [i.name, hashHref(settingsPaths.secret(loc, i.name))]));
          return (
            <>
              {envSecrets ? (
                <ActionsSecretsVariablesList
                  items={envSecrets}
                  scope={ItemsScope.Environment}
                  environmentUrls={envUrls}
                  tableActionProps={{ url: hashHref(settingsPaths.environments(loc)), message: 'Manage environment secrets' }}
                  mode={ListMode.secret}
                />
              ) : null}
              <div>
                <ActionsSecretsVariablesList
                  items={secrets}
                  overrides={orgSecrets ?? undefined}
                  scope={ItemsScope.Repository}
                  crudUrls={{ editUrls: urls, deleteUrls: urls }}
                  tableActionProps={{ url: hashHref(settingsPaths.newSecret(loc)), message: 'New repository secret' }}
                  mode={ListMode.secret}
                  operations={secretOperations(api, loc)}
                />
              </div>
              {orgSecrets ? (
                <ActionsSecretsVariablesList items={orgSecrets} overrides={secrets} scope={ItemsScope.Organization} tableActionProps={{ message: 'Manage organization secrets' }} mode={ListMode.secret} />
              ) : null}
            </>
          );
        }}
      </SettingsAsync>
    </>
  );
}
