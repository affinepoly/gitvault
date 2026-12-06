// Ported from /work/frontend/packages/dependabot-alert-list/components/ClosedReasonLink.tsx.
// Changed: react-router link; the CSS module only survived as a class map, and its one rule
// (keeping the link above the stretched row link) is the inline `position/z-index` below.
import { Link } from '@primer/react';
import { Link as RouterLink } from 'react-router-dom';

import { replaceQualifier } from '../../api/security';
import { getClosedAsLabel } from './closed-as-labels';
import { dependabotAlertListPath } from './paths';
import type { DependabotAlertListRepository } from './types';

type ClosedReasonLinkProps = { repository: DependabotAlertListRepository; queryString: string; closedReason: string };

export const ClosedReasonLink = ({ closedReason, repository, queryString }: ClosedReasonLinkProps) => {
  const label = getClosedAsLabel(closedReason);

  return (
    <Link
      as={RouterLink}
      to={dependabotAlertListPath({ repository, queryString: replaceQualifier(queryString, 'resolution', closedReason) })}
      muted
      inline
      aria-label={`Filter alerts closed as ${label}`}
      style={{ position: 'relative', zIndex: 1 }}
    >
      {label}
    </Link>
  );
};
