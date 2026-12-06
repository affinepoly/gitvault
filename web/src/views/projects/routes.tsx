import type { RouteObject } from 'react-router-dom';
import { lazyPages } from '../../components/lazy';

const page = lazyPages(() => import('./projects-pages'));
const ProjectView = page('ProjectView');
const RepositoryProjectsView = page('RepositoryProjectsView');

/** Repository pages of this tab, relative to `/{owner}/{repo}`. */
export const projectsRoutes: RouteObject[] = [
  { path: 'projects', element: <RepositoryProjectsView /> },
  { path: 'projects/templates', element: <RepositoryProjectsView /> },
  { path: 'projects/:number', element: <ProjectView /> },
  { path: 'projects/:number/views/:view', element: <ProjectView /> },
];
