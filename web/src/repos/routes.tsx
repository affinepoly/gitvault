import type { RouteObject } from 'react-router-dom';
import { BranchesView } from '../views/BranchesView';
import { CodeView } from '../code-view/CodeView';
import { CompareView } from '../views/CompareView';
import { RefsView } from '../views/RefsView';
import { ReleasesView } from '../views/ReleasesView';
import { RepoLayout } from './RepoLayout';
import { RepoPlaceholder } from './RepoPlaceholder';
import { IssuesListView } from '../views/issues/IssuesListView';
import { IssueView } from '../views/issues/IssueView';
import { NewIssueView } from '../views/issues/NewIssueView';
import { PullsListView } from '../views/pulls/PullsListView';
import { PullView } from '../views/pulls/PullView';
import { NewPullView } from '../views/pulls/NewPullView';
import { repoTabRoutes } from '../views/repo-tabs/routes';
import { settingsRoute } from '../views/settings/routes';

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
  { path: 'issues', element: <IssuesListView /> },
  { path: 'issues/new', element: <NewIssueView /> },
  { path: 'issues/:number', element: <IssueView /> },
  { path: 'pulls', element: <PullsListView /> },
  { path: 'pull/new', element: <NewPullView /> },
  { path: 'pull/:number/:tab?', element: <PullView /> },
  ...repoTabRoutes,
  settingsRoute,
  { path: '*', element: <RepoPlaceholder /> },
];

export const repoRoutes: RouteObject[] = [{ path: '/:owner/:repo', element: <RepoLayout />, children: repoChildRoutes }];
