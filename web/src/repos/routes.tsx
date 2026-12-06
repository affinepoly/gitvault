import type { RouteObject } from 'react-router-dom';
import { BranchesView } from '../views/BranchesView';
import { CodeView } from '../code-view/CodeView';
import { BlobEditView } from '../code-view/edit/BlobEditView';
import { CompareView } from '../views/CompareView';
import { RefsView } from '../views/RefsView';
import { ReleasesView } from '../views/ReleasesView';
import { ReleaseView } from '../views/ReleaseView';
import { RepoActivityView } from '../views/RepoActivityView';
import { CommitsView } from '../views/commits/CommitsView';
import { CommitView } from '../views/commits/CommitView';
import { RepoLayout } from './RepoLayout';
import { RepoPlaceholder } from './RepoPlaceholder';
import { repoTabRoutes } from '../views/repo-tabs/routes';
import { settingsRoute } from '../views/settings/routes';
import { lazyPages } from '../components/lazy';

// Issues and pull requests load as their own chunks; the code view and the other pages above stay
// in the main chunk.
const issuePage = lazyPages(() => import('../views/issues/issues-pages'));
const IssuesListView = issuePage('IssuesListView');
const IssueView = issuePage('IssueView');
const NewIssueView = issuePage('NewIssueView');
const pullPage = lazyPages(() => import('../views/pulls/pulls-pages'));
const PullsListView = pullPage('PullsListView');
const PullView = pullPage('PullView');
const NewPullView = pullPage('NewPullView');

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
  { path: 'edit/*', element: <BlobEditView /> },
  { path: 'new/*', element: <BlobEditView /> },
  { path: 'branches/:view?', element: <BranchesView /> },
  { path: 'refs', element: <RefsView /> },
  { path: 'compare/*', element: <CompareView /> },
  { path: 'releases', element: <ReleasesView /> },
  { path: 'releases/tag/*', element: <ReleaseView /> },
  { path: 'commits/*', element: <CommitsView /> },
  { path: 'commit/:sha', element: <CommitView /> },
  { path: 'activity', element: <RepoActivityView /> },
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
