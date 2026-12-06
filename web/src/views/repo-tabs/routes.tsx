import type { RouteObject } from 'react-router-dom';
import { actionsRoutes } from '../actions/routes';
import { insightsRoutes } from '../insights/routes';
import { projectsRoutes } from '../projects/routes';
import { securityRoutes } from '../security/routes';
import { wikiRoutes } from '../wiki/routes';

/** Repository pages of the Actions, Projects, Wiki, Security and Insights tabs (children of RepoLayout). */
export const repoTabRoutes: RouteObject[] = [...actionsRoutes, ...insightsRoutes, ...securityRoutes, ...wikiRoutes, ...projectsRoutes];
