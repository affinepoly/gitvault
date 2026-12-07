// Legacy source: packages/dashboard-lists/components/IssueListItem.tsx (ported; the Copilot assignment
// modal and chat actions are out of scope and removed).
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
import { getIssueStateIcon } from './state-icon';
import type { DashboardIssue } from './types';

interface IssueListItemProps {
  issue: DashboardIssue;
  onTitleClick?: () => void;
}

export function IssueListItem({ issue, onTitleClick }: IssueListItemProps) {
  const repoNameWithOwner = `${issue.repository.ownerLogin}/${issue.repository.name}`;
  const { icon: Icon, color, description } = useMemo(() => getIssueStateIcon('OPEN'), []);

  const createdTime = new Date(issue.createdAt).setSeconds(0, 0);
  const updatedTime = new Date(issue.updatedAt).setSeconds(0, 0);
  const timestampLabel = createdTime !== updatedTime ? 'Updated ' : 'Created ';

  return (
    <DashboardListItem className={viewStyles.fadeIn}>
      <DashboardListItemLeadingVisual>
        <div style={{ color }}>
          <Icon aria-label={description} fill={color} />
        </div>
      </DashboardListItemLeadingVisual>
      <DashboardListItemTitle href={issue.permalink} onClick={onTitleClick}>
        {issue.title}
      </DashboardListItemTitle>
      <DashboardListItemDescription>
        {`${repoNameWithOwner}#${issue.number} · Opened by ${issue.author} · `}
        {timestampLabel}
        <RelativeTime format="relative" datetime={issue.updatedAt} />
      </DashboardListItemDescription>
      <DashboardListItemActions>
        {issue.commentCount > 0 && (
          <div>
            <div className={!issue.readByCurrentUser ? styles.commentIconWithIndicator : styles.commentIcon} data-testid={!issue.readByCurrentUser ? 'activity-indicator' : undefined}>
              <CommentIcon size={16} data-testid="comment-icon" /> <span>{issue.commentCount}</span>
            </div>
            <span className="sr-only">{issue.commentCount === 1 ? ' comment' : ' comments'}</span>
            {!issue.readByCurrentUser && <span className="sr-only">New activity.</span>}
          </div>
        )}
      </DashboardListItemActions>
    </DashboardListItem>
  );
}
