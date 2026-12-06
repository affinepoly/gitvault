/**
 * Pieces shared by the Actions secrets and variables pages, from
 * /work/decoded/app/views/edit_repositories/pages/_secrets_and_variables_tabs.html.erb (Subhead,
 * description, Secrets / Variables TabNav) and the Subhead crumbs of the new/edit pages.
 */
import { Link as PrimerLink } from '@primer/react';
import type { ReactNode } from 'react';
import { Link } from 'react-router-dom';

import { ApiError, type Client } from '../../../api';
import { deleteSecret, deleteVariable, createVariable, putSecret, updateVariable, type PublicKey, type RepoLocLike } from '../../../api/settings/actions';
import { FormMode, type CrudOperations } from '../../../legacy/actions-secrets-variables-list/types';
import type { RepoLoc } from '../../../app/paths';
import { Subhead } from '../components';
import { settingsPaths } from '../paths';
import s from './actions.module.css';

export const HELP = 'https://docs.gitvault.com';
export const SECRETS_HELP = `${HELP}/actions/automating-your-workflow-with-gitvault-actions/creating-and-using-encrypted-secrets`;
export const VARIABLES_HELP = `${HELP}/actions/learn-gitvault-actions/variables`;

/** Subhead, description and Secrets / Variables tabs (both permissions granted, as for admins). */
export function SecretsVariablesHeader({ loc, selected }: { loc: RepoLoc; selected: 'secrets' | 'variables' }) {
  return (
    <>
      <Subhead as="h1">Actions secrets and variables</Subhead>
      <p>
        Secrets and variables allow you to manage reusable configuration data. Secrets are <strong>encrypted</strong> and are used for sensitive data.{' '}
        <PrimerLink inline href={SECRETS_HELP}>
          Learn more about encrypted secrets
        </PrimerLink>
        . Variables are shown as plain text and are used for <strong>non-sensitive</strong> data.{' '}
        <PrimerLink inline href={VARIABLES_HELP}>
          Learn more about variables
        </PrimerLink>
        .
      </p>
      <p>Anyone with collaborator access to this repository can use these secrets and variables for actions. They are not passed to workflows that are triggered by a pull request from a fork.</p>
      <nav className={`${s.tabnav} pt-3`} aria-label="Secrets or variables tab">
        <div className={s.tabnavTabs}>
          <Link className={s.tabnavTab} to={settingsPaths.secrets(loc)} aria-current={selected === 'secrets' ? 'page' : undefined}>
            Secrets
          </Link>
          <Link className={s.tabnavTab} to={settingsPaths.variables(loc)} aria-current={selected === 'variables' ? 'page' : undefined}>
            Variables
          </Link>
        </div>
      </nav>
    </>
  );
}

/** `<a href="...">Actions secrets</a> / New secret` subhead used by the new and edit pages. */
export function CrumbSubhead({ to, label, children }: { to: string; label: string; children: ReactNode }) {
  return (
    <Subhead>
      <Link className={s.crumbLink} to={to}>
        {label}
      </Link>{' '}
      / {children}
    </Subhead>
  );
}

/** `href` for legacy components that render plain anchors (the router path itself). */
export const hashHref = (path: string) => path;

export const errorMessage = (e: unknown, fallback: string): string => (e instanceof ApiError || e instanceof Error) && e.message ? e.message : fallback;

/** CRUD operations for the list dialogs, for repository (`env` undefined) or environment scope. */
export function secretOperations(api: Client, loc: RepoLocLike, env?: string, key?: PublicKey): CrudOperations {
  return {
    save: ({ name, value }) => putSecret(api, loc, name.toUpperCase(), value, env, key),
    remove: (name) => deleteSecret(api, loc, name, env),
  };
}

export function variableOperations(api: Client, loc: RepoLocLike, env?: string): CrudOperations {
  return {
    save: ({ name, value, formMode, originalName }) =>
      formMode === FormMode.add ? createVariable(api, loc, name.toUpperCase(), value, env) : updateVariable(api, loc, originalName ?? name, { name: name.toUpperCase(), value }, env),
    remove: (name) => deleteVariable(api, loc, name, env),
  };
}
