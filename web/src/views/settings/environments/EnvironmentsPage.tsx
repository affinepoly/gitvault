/**
 * Environments list and "Add" page:
 * - /work/decoded/app/components/actions/environments/settings_environments_list_component.html.erb
 *   (Subhead with "New environment", description, `ul.Box` of rows, or a Box with a Blankslate)
 * - list_item_component.html.erb (name, protection rule count, secret and variable counts, trash
 *   button opening "Are you sure you want to delete this environment?" with the warning flash and
 *   "I understand, delete this environment")
 * - pages/environments/new.html.erb (Subhead "Environments / Add", Name, "Configure environment")
 *
 * Changes: GitVault::DialogComponent is Primer React Dialog; counts come from one secrets and one
 * variables request per environment; pagination is dropped (100 environments are loaded).
 */
import { TrashIcon } from '@primer/octicons-react';
import { Button, Flash, FormControl, IconButton, Link as PrimerLink, LinkButton, TextInput } from '@primer/react';
import { Blankslate, Dialog } from '@primer/react/experimental';
import { useState, type FormEvent } from 'react';
import { Link, useNavigate } from 'react-router-dom';

import { useApi } from '../../../app/ApiContext';
import { deleteEnvironment, listEnvironments, listSecrets, listVariables, putEnvironment, type Environment } from '../../../api/settings/actions';
import { plural } from '../../../components/common';
import { useCurrentRepo } from '../../../repos/RepoContext';
import { SettingsAsync, Subhead, isNotServed, useSettingsData } from '../components';
import { settingsPaths } from '../paths';
import { CrumbSubhead, HELP, errorMessage } from '../actions/shared';
import { LockIcon } from '@primer/octicons-react';
import s from './environments.module.css';

interface Row {
  env: Environment;
  secrets: number;
  variables: number;
}

/** Protection rules counted like `gates_size` (reviewers, wait timer and branch policy gates). */
export const gatesSize = (e: Environment) => (e.protection_rules ?? []).length;

export function EnvironmentsPage() {
  const { api } = useApi();
  const { loc } = useCurrentRepo();
  const [reload, setReload] = useState(0);
  const state = useSettingsData(async () => {
    const envs = await listEnvironments(api, loc);
    return Promise.all(
      envs.map(async (env): Promise<Row> => {
        const [secrets, variables] = await Promise.all([listSecrets(api, loc, env.name).catch(() => []), listVariables(api, loc, env.name).catch(() => [])]);
        return { env, secrets: secrets.length, variables: variables.length };
      }),
    );
  }, [api, loc, reload]);

  return (
    <>
      <Subhead
        actions={
          <LinkButton as={Link} to={settingsPaths.newEnvironment(loc)}>
            New environment
          </LinkButton>
        }
      >
        Environments
      </Subhead>
      <SettingsAsync state={state} label="Loading environments…">
        {(rows) =>
          rows.length ? (
            <>
              <p className="mb-3">
                You can configure environments with protection rules, variables, and secrets.{' '}
                <PrimerLink inline href={`${HELP}/actions/reference/environments`}>
                  Learn more about configuring environments.
                </PrimerLink>
              </p>
              <ul className={s.list}>
                {rows.map((r) => (
                  <EnvironmentRow key={r.env.name} row={r} onDeleted={() => setReload((n) => n + 1)} />
                ))}
              </ul>
            </>
          ) : (
            <div className={s.box}>
              <Blankslate>
                <Blankslate.Heading as="h2">There are no environments for this repository</Blankslate.Heading>
                <Blankslate.Description>Environments are used by your workflows for deployments.</Blankslate.Description>
              </Blankslate>
            </div>
          )
        }
      </SettingsAsync>
    </>
  );
}

function EnvironmentRow({ row, onDeleted }: { row: Row; onDeleted: () => void }) {
  const { api } = useApi();
  const { loc } = useCurrentRepo();
  const [open, setOpen] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const n = gatesSize(row.env);

  const remove = async () => {
    setBusy(true);
    setError(null);
    try {
      await deleteEnvironment(api, loc, row.env.name);
      setOpen(false);
      onDeleted();
    } catch (e) {
      setError(errorMessage(e, 'Unable to delete environment'));
    } finally {
      setBusy(false);
    }
  };

  return (
    <li className={`${s.row} d-flex flex-column flex-items-start flex-md-row flex-md-items-center`}>
      <div className={`d-flex flex-items-center mb-1 mb-md-0 flex-auto ${s.envName}`}>
        <Link to={settingsPaths.environment(loc, row.env.name)} className="mr-2 wb-break-word text-bold color-fg-default">
          {row.env.name}
        </Link>
      </div>
      <span className="color-fg-muted mb-md-0 mb-2 mr-0 mr-md-4 col-2 text-left flex-shrink-0">{plural(n, 'protection rule')}</span>
      <div className="d-flex flex-row color-fg-success col-2 text-left flex-shrink-0">
        <div className="d-flex mr-sm-2">
          <LockIcon />
        </div>
        <code className="f6">{plural(row.secrets, 'secret')}</code>
      </div>
      <div className="d-flex flex-row color-fg-default col-2 text-left flex-shrink-0">
        <code className="f6">{plural(row.variables, 'variable')}</code>
      </div>
      <div className="d-flex flex-justify-end">
        <IconButton icon={TrashIcon} variant="invisible" aria-label="Delete environment" className="mr-1" onClick={() => setOpen(true)} />
        {open ? (
          <Dialog
            title="Are you sure you want to delete this environment?"
            onClose={() => setOpen(false)}
            renderBody={() => (
              <Flash variant="warning" full>
                Deleting an environment will delete all associated secrets, variables, and protection rules.
                {error ? <div className="mt-2 fgColor-danger">{error}</div> : null}
              </Flash>
            )}
            renderFooter={() => (
              <Dialog.Footer>
                <Button variant="danger" block disabled={busy} onClick={() => void remove()}>
                  I understand, delete this environment
                </Button>
              </Dialog.Footer>
            )}
          />
        ) : null}
      </div>
    </li>
  );
}

export function NewEnvironmentPage() {
  const { api } = useApi();
  const { loc } = useCurrentRepo();
  const navigate = useNavigate();
  const [name, setName] = useState('');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const submit = async (e: FormEvent) => {
    e.preventDefault();
    const trimmed = name.trim();
    if (!trimmed) return;
    setBusy(true);
    setError(null);
    try {
      await putEnvironment(api, loc, trimmed);
      navigate(settingsPaths.environment(loc, trimmed));
    } catch (err) {
      setError(isNotServed(err) ? 'This GitVault server does not manage environments yet.' : errorMessage(err, 'Environment could not be created'));
      setBusy(false);
    }
  };

  return (
    <>
      <CrumbSubhead to={settingsPaths.environments(loc)} label="Environments">
        Add
      </CrumbSubhead>
      {error ? (
        <Flash variant="danger" className="mb-3">
          {error}
        </Flash>
      ) : null}
      <form onSubmit={(e) => void submit(e)} className="d-flex flex-column gap-3">
        <FormControl required>
          <FormControl.Label>Name</FormControl.Label>
          <TextInput value={name} onChange={(e) => setName(e.target.value)} maxLength={255} placeholder="e.g. production" autoComplete="off" className={s.nameInput} />
        </FormControl>
        <div>
          <Button type="submit" variant="primary" disabled={busy || !name.trim()}>
            Configure environment
          </Button>
        </div>
      </form>
    </>
  );
}
