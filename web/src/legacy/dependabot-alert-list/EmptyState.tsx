// Ported from /work/frontend/packages/dependabot-alert-list/components/EmptyState.tsx (malware variant dropped).
import { Blankslate } from '@primer/react/experimental';

import type { DependabotAlertState } from './types';

export const EmptyState = ({ state }: { state: DependabotAlertState }) => (
  <Blankslate spacious>
    <Blankslate.Heading as="h3">{`No ${state} alerts`}</Blankslate.Heading>
    <Blankslate.Description>{`There are no ${state} Dependabot alerts for this repository.`}</Blankslate.Description>
  </Blankslate>
);
