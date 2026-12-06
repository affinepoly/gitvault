import type { RouteObject } from 'react-router-dom';
import { ContributorsPage } from './ContributorsPage';
import { DependencyGraphPage } from './DependencyGraphPage';
import { ForksPage } from './ForksPage';
import { InsightsLayout } from './InsightsLayout';
import { NetworkPage } from './NetworkPage';
import { PulsePage } from './PulsePage';
import { CodeFrequencyPage, CommitActivityPage } from './StatsPages';
import { TrafficPage } from './TrafficPage';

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
