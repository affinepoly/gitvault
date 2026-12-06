import type { RouteObject } from 'react-router-dom';
import { lazyPages } from '../../components/lazy';

const page = lazyPages(() => import('./insights-pages'));
const ContributorsPage = page('ContributorsPage');
const DependencyGraphPage = page('DependencyGraphPage');
const ForksPage = page('ForksPage');
const InsightsLayout = page('InsightsLayout');
const NetworkPage = page('NetworkPage');
const PulsePage = page('PulsePage');
const CodeFrequencyPage = page('CodeFrequencyPage');
const CommitActivityPage = page('CommitActivityPage');
const TrafficPage = page('TrafficPage');

/**
 * Insights pages, relative to `/{owner}/{repo}` (legacy URLs): pulse, graphs/contributors,
 * graphs/traffic, graphs/commit-activity, graphs/code-frequency, network/dependencies
 * (+ dependents, dependabot), network, forks. All render inside the Insights side menu.
 */
export const insightsRoutes: RouteObject[] = [
  {
    element: <InsightsLayout />,
    children: [
      { path: 'pulse', element: <PulsePage /> },
      { path: 'graphs/contributors', element: <ContributorsPage /> },
      { path: 'graphs/traffic', element: <TrafficPage /> },
      { path: 'graphs/commit-activity', element: <CommitActivityPage /> },
      { path: 'graphs/code-frequency', element: <CodeFrequencyPage /> },
      { path: 'network/dependencies', element: <DependencyGraphPage tab="dependencies" /> },
      { path: 'network/dependents', element: <DependencyGraphPage tab="dependents" /> },
      { path: 'network/dependabot', element: <DependencyGraphPage tab="dependabot" /> },
      { path: 'network', element: <NetworkPage /> },
      { path: 'forks', element: <ForksPage /> },
    ],
  },
];
