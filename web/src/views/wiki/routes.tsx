import type { RouteObject } from 'react-router-dom';
import { lazyPages } from '../../components/lazy';

const page = lazyPages(() => import('./wiki-pages'));
const WikiEditView = page('WikiEditView');
const WikiNewView = page('WikiNewView');
const WikiHistoryView = page('WikiHistoryView');
const WikiPagesView = page('WikiPagesView');
const WikiPageView = page('WikiPageView');

/** Repository pages of this tab, relative to `/{owner}/{repo}` (legacy `wiki#...` routes). */
export const wikiRoutes: RouteObject[] = [
  { path: 'wiki', element: <WikiPageView /> },
  { path: 'wiki/_pages', element: <WikiPagesView /> },
  { path: 'wiki/_new', element: <WikiNewView /> },
  { path: 'wiki/:page', element: <WikiPageView /> },
  { path: 'wiki/:page/_edit', element: <WikiEditView /> },
  { path: 'wiki/:page/_history', element: <WikiHistoryView /> },
  { path: 'wiki/:page/:version', element: <WikiPageView /> },
];
