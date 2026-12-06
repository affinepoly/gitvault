// Ported from /work/frontend/packages/dependabot-alert-list/components/AlertRow.tsx.
// Changed: no bulk selection checkbox (bulk dismiss needs a bulk endpoint) and no linked pull request
// (the REST alert has none); assignees render as an avatar stack. The title link uses react-router.
import { clsx } from 'clsx';
import { memo } from 'react';
import { AvatarStack, Link, Stack } from '@primer/react';
import { Link as RouterLink } from 'react-router-dom';

import { UserAvatar } from '../../shell/UserAvatar';
import type { DependabotAlert, DependabotAlertListRepository } from './types';
import { AlertLabels } from './AlertLabels';
import { AlertRowDetails } from './AlertRowDetails';

import styles from './AlertRow.module.css';

type AlertRowProps = DependabotAlert & { repository: DependabotAlertListRepository; queryString: string };

export const AlertRow = memo(({ title, url, number, severity, reachability, dependencyScope, dependencyRelationship, repository, queryString, assignees, ...alert }: AlertRowProps) => {
  const hasAssignees = assignees.length > 0;

  return (
    <Stack as="li" padding="normal" gap="cozy" direction="horizontal" wrap="wrap" className={styles.AlertRow}>
      <Stack gap="condensed" className="flex-1" wrap="wrap">
        <Link as={RouterLink} to={url} className={clsx(styles.AlertRowLink, 'lh-condensed')}>
          <span>{title}</span> <span className="color-fg-muted">#{number}</span>
        </Link>

        <Stack direction={{ narrow: 'vertical', regular: 'horizontal' }} gap="condensed" wrap="wrap">
          <AlertLabels
            severity={severity}
            reachability={reachability}
            dependencyScope={dependencyScope}
            dependencyRelationship={dependencyRelationship}
            repository={repository}
            queryString={queryString}
          />
          <AlertRowDetails {...alert} repository={repository} queryString={queryString} />
        </Stack>
      </Stack>

      {hasAssignees && (
        <Stack direction="horizontal" align="center" gap="condensed" wrap="wrap">
          <AvatarStack alignRight>
            {assignees.map((a) => (
              <UserAvatar key={a.login} login={a.login} src={a.avatarUrl} size={20} />
            ))}
          </AvatarStack>
        </Stack>
      )}
    </Stack>
  );
});

AlertRow.displayName = 'AlertRow';
