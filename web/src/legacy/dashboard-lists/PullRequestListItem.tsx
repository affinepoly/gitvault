// Legacy source: packages/dashboard-lists/components/PullRequestListItem.tsx (ported; Copilot chat and
// "open in VS Code" actions are out of scope and removed).
import { CommentIcon } from '@primer/octicons-react';
import { RelativeTime } from '../../components/RelativeTime';
import { useMemo } from 'react';

import {
  DashboardListItem,
  DashboardListItemActions,
  DashboardListItemDescription,
  DashboardListItemLeadingVisual,
  DashboardListItemTitle,
} from './DashboardListView';
import styles from './DashboardLists.module.css';
import viewStyles from './DashboardListView.module.css';
import { getPullRequestEntityState, getPullRequestStateIcon } from './state-icon';
import type { DashboardPullRequest } from './types';

interface PullRequestListItemProps {
  pullRequest: DashboardPullRequest;
  onTitleClick?: () => void;
}

export function PullRequestListItem({ pullRequest, onTitleClick }: PullRequestListItemProps) {
  const { ownerLogin, name } = pullRequest.repoNameWithOwner;

  const { icon: Icon, color, description } = useMemo(() => {
    // This list's base query (`is:pr is:open`) only returns open PRs and archived PRs are always closed,
    // so the state is always 'OPEN' and isArchived is always false.
    const stateKey = getPullRequestEntityState(false, pullRequest.isDraft, pullRequest.inMergeQueue, 'OPEN');
    return getPullRequestStateIcon(stateKey);
  }, [pullRequest.inMergeQueue, pullRequest.isDraft]);

  const createdTime = new Date(pullRequest.createdAt).setSeconds(0, 0);
  const updatedTime = new Date(pullRequest.updatedAt).setSeconds(0, 0);
  const timestampLabel = createdTime !== updatedTime ? 'Updated ' : 'Created ';

  return (
    <DashboardListItem className={viewStyles.fadeIn}>
      <DashboardListItemLeadingVisual>
        <div style={{ color }}>
          <Icon aria-label={description} fill={color} />
        </div>
      </DashboardListItemLeadingVisual>
      <DashboardListItemTitle href={pullRequest.permalink} onClick={onTitleClick}>
        {pullRequest.title}
      </DashboardListItemTitle>
      <DashboardListItemDescription>
        {`${ownerLogin}/${name}#${pullRequest.number} · Opened by ${pullRequest.author} · `}
        {timestampLabel}
        <RelativeTime format="relative" datetime={pullRequest.updatedAt} />
      </DashboardListItemDescription>
      <DashboardListItemActions>
        {pullRequest.commentCount > 0 && (
          <div>
            <div className={!pullRequest.readByCurrentUser ? styles.commentIconWithIndicator : styles.commentIcon} data-testid={!pullRequest.readByCurrentUser ? 'activity-indicator' : undefined}>
              <CommentIcon size={16} data-testid="comment-icon" /> <span>{pullRequest.commentCount}</span>
            </div>
            <span className="sr-only">{pullRequest.commentCount === 1 ? ' comment' : ' comments'}</span>
            {!pullRequest.readByCurrentUser && <span className="sr-only">New activity.</span>}
          </div>
        )}
      </DashboardListItemActions>
    </DashboardListItem>
  );
}
