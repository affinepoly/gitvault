/**
 * Actions variables, from /work/decoded/app/views/edit_repositories/pages/variables.html.erb:
 * the secrets/variables header, then the `actions-secrets-variables-list` partial for environment,
 * repository and (organization repositories) organization variables.
 *
 * Data: GET /repos/{o}/{r}/actions/variables, GET /environments + /environments/{env}/variables,
 * GET /actions/organization-variables.
 */
import { useApi } from '../../../app/ApiContext';
import { repoBase } from '../../../api/http';
import { listEnvironments, listVariables, type ActionsVariable } from '../../../api/settings/actions';
import { ActionsSecretsVariablesList } from '../../../legacy/actions-secrets-variables-list/ActionsSecretsVariablesList';
import { ItemsScope, ListMode, type Item } from '../../../legacy/actions-secrets-variables-list/types';
import { useCurrentRepo } from '../../../repos/RepoContext';
import { SettingsAsync, useSettingsData } from '../components';
import { settingsPaths } from '../paths';
import { SecretsVariablesHeader, hashHref, variableOperations } from './shared';

const toItem = (v: ActionsVariable, scope: ItemsScope, environment?: string): Item => ({ name: v.name, value: v.value, updated_at: v.updated_at, scope, environment_name: environment });

export function VariablesPage() {
  const { api } = useApi();
  const { loc, repo } = useCurrentRepo();
  const inOrg = repo.owner?.type === 'Organization';
  const state = useSettingsData(async () => {
    const [vars, envVars, orgVars] = await Promise.all([
      listVariables(api, loc),
      listEnvironments(api, loc)
        .then((envs) => Promise.all(envs.map(async (e) => (await listVariables(api, loc, e.name).catch(() => [])).map((x) => toItem(x, ItemsScope.Environment, e.name)))))
        .then((lists) => lists.flat())
        .catch(() => null),
      inOrg
        ? api
            .get<{ variables: ActionsVariable[] }>(`${repoBase(loc.owner, loc.repo)}/actions/organization-variables?per_page=30`)
            .then((r) => r.variables.map((x) => toItem(x, ItemsScope.Organization)))
            .catch(() => null)
        : Promise.resolve(null),
    ]);
    return { vars: vars.map((x) => toItem(x, ItemsScope.Repository)), envVars, orgVars };
  }, [api, loc, inOrg]);

  return (
    <>
      <SecretsVariablesHeader loc={loc} selected="variables" />
      <h2 className="sr-only">Variables</h2>
      <SettingsAsync state={state} label="Loading variables…">
        {({ vars, envVars, orgVars }) => {
          const envUrls = Object.fromEntries((envVars ?? []).map((i) => [i.environment_name ?? '', hashHref(settingsPaths.environment(loc, i.environment_name ?? ''))]));
          const urls = Object.fromEntries(vars.map((i) => [i.name, hashHref(settingsPaths.variable(loc, i.name))]));
          return (
            <>
              {envVars ? (
                <ActionsSecretsVariablesList
                  items={envVars}
                  scope={ItemsScope.Environment}
                  environmentUrls={envUrls}
                  tableActionProps={{ url: hashHref(settingsPaths.environments(loc)), message: 'Manage environment variables' }}
                  mode={ListMode.variable}
                />
              ) : null}
              <ActionsSecretsVariablesList
                items={vars}
                overrides={orgVars ?? undefined}
                scope={ItemsScope.Repository}
                crudUrls={{ editUrls: urls, deleteUrls: urls }}
                tableActionProps={{ url: hashHref(settingsPaths.newVariable(loc)), message: 'New repository variable' }}
                mode={ListMode.variable}
                operations={variableOperations(api, loc)}
              />
              {orgVars ? (
                <ActionsSecretsVariablesList items={orgVars} overrides={vars} scope={ItemsScope.Organization} tableActionProps={{ message: 'Manage organization variables' }} mode={ListMode.variable} />
              ) : null}
            </>
          );
        }}
      </SettingsAsync>
    </>
  );
}
