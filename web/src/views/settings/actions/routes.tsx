import type { RouteObject } from 'react-router-dom';

import { EditSecretPage, EditVariablePage, NewSecretPage, NewVariablePage } from './CredentialForms';
import { SecretsPage } from './SecretsPage';
import { VariablesPage } from './VariablesPage';

/** Actions secrets and variables (relative to `/{owner}/{repo}/settings`), legacy URL scheme. */
export const actionsRoutes: RouteObject[] = [
  { path: 'secrets/actions', element: <SecretsPage /> },
  { path: 'secrets/actions/new', element: <NewSecretPage /> },
  { path: 'secrets/actions/:name', element: <EditSecretPage /> },
  { path: 'variables/actions', element: <VariablesPage /> },
  { path: 'variables/actions/new', element: <NewVariablePage /> },
  { path: 'variables/actions/:name', element: <EditVariablePage /> },
];
