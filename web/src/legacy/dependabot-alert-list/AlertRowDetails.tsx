// Ported from /work/frontend/packages/dependabot-alert-list/components/AlertRowDetails.tsx (unchanged apart from types).
import { Fragment } from 'react';
import { Stack, Text } from '@primer/react';
import { RelativeTime } from '../../components/RelativeTime';

import type { DependabotAlert, DependabotAlertListRepository } from './types';
import { ClosedReasonLink } from './ClosedReasonLink';

type AlertRowDetailsProps = Pick<DependabotAlert, 'state' | 'stateChangedAt' | 'closedReason' | 'packageName' | 'ecosystem' | 'manifestPath'> & {
  repository: DependabotAlertListRepository;
  queryString: string;
};

export const AlertRowDetails = (props: AlertRowDetailsProps) => {
  const { state, stateChangedAt, closedReason, packageName, ecosystem, manifestPath, repository, queryString } = props;

  const details = [
    {
      id: 'state',
      content: (
        <>
          {state === 'open' ? 'Opened ' : 'Closed '}
          <RelativeTime datetime={stateChangedAt} />
        </>
      ),
    },
    { id: 'package', content: `Detected in ${packageName} (${ecosystem})` },
    { id: 'manifest', content: manifestPath },
  ];

  if (closedReason) {
    details.splice(1, 0, {
      id: 'closed-reason',
      content: <ClosedReasonLink closedReason={closedReason} repository={repository} queryString={queryString} />,
    });
  }

  return (
    <Stack direction="horizontal" align="baseline" wrap="wrap" gap="tight" className="text-small fgColor-muted wb-break-all">
      {details.map(({ id, content }, index) => (
        <Fragment key={id}>
          {index > 0 ? (
            <Text aria-hidden="true" size="large" weight="semibold" className="lh-condensed-ultra">
              ·
            </Text>
          ) : null}
          <span>{content}</span>
        </Fragment>
      ))}
    </Stack>
  );
};
