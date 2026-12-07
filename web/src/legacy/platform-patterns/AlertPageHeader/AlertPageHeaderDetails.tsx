// Ported from /work/frontend/packages/platform-patterns/src/components/AlertPageHeader/AlertPageHeaderDetails.tsx.
// Changed: the tracking issue token is dropped (tracking links need a backend that does not exist yet).
import { Stack, StateLabel } from '@primer/react';
import { RelativeTime } from '../../../components/RelativeTime';

import { AlertStatusLabels, StateLabelStatusMap } from './consts';
import type { AlertPageHeaderDetailsProps } from './types';

const Separator = () => <span> • </span>;

export const AlertPageHeaderDetails = ({ subtitle, status, timestamp, trailingMessage }: AlertPageHeaderDetailsProps) => {
  if (!status && !subtitle && !trailingMessage && !timestamp) return null;

  return (
    <Stack align="center" direction="horizontal" gap="condensed" wrap="wrap">
      {status && <StateLabel status={StateLabelStatusMap[status]}>{AlertStatusLabels[status]}</StateLabel>}

      {subtitle || timestamp || trailingMessage ? (
        <span className="fgColor-muted lh-condensed">
          {subtitle}
          {subtitle && timestamp ? <Separator /> : null}
          {timestamp && <RelativeTime date={timestamp} prefix="" />}
          {(subtitle || timestamp) && trailingMessage ? <Separator /> : null}
          {trailingMessage}
        </span>
      ) : null}
    </Stack>
  );
};
