// Ported from /work/frontend/packages/dependabot-alert-list/components/NoResults.tsx (malware variant dropped).
import { AlertIcon } from '@primer/octicons-react';
import { Blankslate } from '@primer/react/experimental';
import { useEffect } from 'react';

import { announce } from '../shims/aria-live';
import { dependabotAlertListPath } from './paths';
import type { DependabotAlertListRepository, DependabotAlertState } from './types';

const NO_RESULTS_MESSAGE = 'No results matched your search.';

export const NoResults = ({ state, repository }: { state: DependabotAlertState; repository: DependabotAlertListRepository }) => {
  useEffect(() => {
    announce(NO_RESULTS_MESSAGE);
  }, []);

  return (
    <Blankslate spacious>
      <Blankslate.Visual>
        <AlertIcon size="medium" />
      </Blankslate.Visual>
      <Blankslate.Heading as="h3">{NO_RESULTS_MESSAGE}</Blankslate.Heading>
      <Blankslate.SecondaryAction href={`#${dependabotAlertListPath({ repository, state })}`}>Clear current search filters.</Blankslate.SecondaryAction>
    </Blankslate>
  );
};
