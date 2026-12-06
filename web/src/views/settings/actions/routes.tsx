import type { RouteObject } from 'react-router-dom';
import { lazyPages } from '../../../components/lazy';

const page = lazyPages(() => import('../settings-pages'));
const EditSecretPage = page('EditSecretPage');
const EditVariablePage = page('EditVariablePage');
const NewSecretPage = page('NewSecretPage');
const NewVariablePage = page('NewVariablePage');
const SecretsPage = page('SecretsPage');
const VariablesPage = page('VariablesPage');

/** Actions secrets and variables (relative to `/{owner}/{repo}/settings`), legacy URL scheme. */
export const actionsRoutes: RouteObject[] = [
  { path: 'secrets/actions', element: <SecretsPage /> },
  { path: 'secrets/actions/new', element: <NewSecretPage /> },
  { path: 'secrets/actions/:name', element: <EditSecretPage /> },
  { path: 'variables/actions', element: <VariablesPage /> },
  { path: 'variables/actions/new', element: <NewVariablePage /> },
  { path: 'variables/actions/:name', element: <EditVariablePage /> },
];
