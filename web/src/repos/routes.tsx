import type { RouteObject } from 'react-router-dom';
import { BranchesView } from '../views/BranchesView';
import { CodeView } from '../code-view/CodeView';
import { CompareView } from '../views/CompareView';
import { RefsView } from '../views/RefsView';
import { ReleasesView } from '../views/ReleasesView';
import { RepoLayout } from './RepoLayout';
import { RepoPlaceholder } from './RepoPlaceholder';

/**
 * Pages under `/{owner}/{repo}`. They render inside RepoLayout, which loads the repository,
 * provides `useCurrentRepo()` and sets the top bar crumbs and repository tabs.
 * To add a repository page (issues, pulls, ...), add a child route here; the catch-all
 * placeholder covers tabs without a page.
 */
export const repoChildRoutes: RouteObject[] = [
  { index: true, element: <CodeView /> },
  { path: 'tree/*', element: <CodeView /> },
  { path: 'blob/*', element: <CodeView /> },
  { path: 'branches/:view?', element: <BranchesView /> },
  { path: 'refs', element: <RefsView /> },
  { path: 'compare/*', element: <CompareView /> },
  { path: 'releases', element: <ReleasesView /> },
  { path: '*', element: <RepoPlaceholder /> },
];

export const repoRoutes: RouteObject[] = [{ path: '/:owner/:repo', element: <RepoLayout />, children: repoChildRoutes }];
