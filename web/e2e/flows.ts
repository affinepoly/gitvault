/** Flow registry: one entry per numbered flow of the e2e pass (see e2e/README.md). */
import type { Session } from './lib.ts';
import { accountFlow, codeFlow } from './flows/browse.ts';
import { issuesFlow } from './flows/issues.ts';
import { forwardFlow } from './flows/forward.ts';
import { looksFlow } from './flows/looks.ts';
import { searchFlow, tabsFlow } from './flows/misc.ts';
import { newPullFlow } from './flows/newpull.ts';
import { pullsFlow } from './flows/pulls.ts';
import { settingsFlow } from './flows/settings.ts';

export interface Flow {
  id: string;
  name: string;
  run: (s: Session, token: string) => Promise<void>;
}

export const flows: Flow[] = [
  { id: '1', name: 'account', run: accountFlow },
  { id: '2', name: 'code', run: codeFlow },
  { id: '3', name: 'issues', run: issuesFlow },
  { id: '4', name: 'pull-request', run: pullsFlow },
  { id: '5', name: 'new-pull-request', run: newPullFlow },
  { id: '6', name: 'settings', run: settingsFlow },
  { id: '7', name: 'search', run: searchFlow },
  { id: '8', name: 'tabs', run: tabsFlow },
  { id: '9', name: 'port-forward', run: forwardFlow },
  { id: '10', name: 'themes-mobile', run: looksFlow },
];
