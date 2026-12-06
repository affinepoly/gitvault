// Legacy source: packages/dashboard-lists/DashboardLists.tsx, components/IssuesList.tsx and
// components/PullRequestsList.tsx (ported). Data: REST `/search/issues` (see use-dashboard-search.ts)
// instead of the Rails productivity_dashboard endpoints; analytics, local caching and the agents
// module (out of scope) are dropped. Defaults, menus and messages are unchanged.
import { AlertIcon } from '@primer/octicons-react';
import { Link, Stack } from '@primer/react';

import type { IssueSearchItem } from '../../api/search';
import { issuePath, pullRequestPath } from '../shims/paths';
import {
  DashboardListView,
  DashboardListViewEmptyState,
  DashboardListViewEmptyStateMessage,
  DashboardListViewHeader,
  DashboardListViewHeaderMetadata,
  DashboardListViewHeaderTitle,
  DashboardListViewItems,
  DashboardListViewItemsSkeletonLoader,
} from './DashboardListView';
import styles from './DashboardListView.module.css';
import { dashboardLocalStorage, useDashboardStorage } from './dashboard-local-storage';
import { IssueListItem } from './IssueListItem';
import { ListActionMenu } from './ListActionMenu';
import { PullRequestListItem } from './PullRequestListItem';
import {
  issuesBaseQuery,
  MAX_AGE_MENU_ITEMS,
  MaxAgeQualifier,
  pullRequestsBaseQuery,
  QueryQualifier,
  type DashboardIssue,
  type DashboardPullRequest,
} from './types';
import { repoOf, useDashboardSearch } from './use-dashboard-search';

const DEFAULT_RESULT_COUNT = 3;

function toIssue(i: IssueSearchItem): DashboardIssue {
  const { owner, name } = repoOf(i);
  return {
    author: i.user.login,
    id: i.id,
    title: i.title,
    number: i.number,
    permalink: issuePath({ owner, repo: name, number: i.number }),
    commentCount: i.comments,
    createdAt: i.created_at,
    updatedAt: i.updated_at,
    repository: { id: 0, isPrivate: false, name, ownerLogin: owner },
    // Read state is not part of the search body; treat items as read.
    readByCurrentUser: true,
  };
}

function toPullRequest(i: IssueSearchItem): DashboardPullRequest {
  const { owner, name } = repoOf(i);
  return {
    author: i.user.login,
    id: i.id,
    title: i.title,
    number: i.number,
    permalink: pullRequestPath({ owner, repo: name, number: i.number }),
    commentCount: i.comments,
    createdAt: i.created_at,
    updatedAt: i.updated_at,
    repoNameWithOwner: { ownerLogin: owner, name },
    isDraft: Boolean(i.draft),
    inMergeQueue: false,
    readByCurrentUser: true,
  };
}

export function PullRequestsList({ userDisplayLogin }: { userDisplayLogin: string }) {
  const { data } = useDashboardStorage();
  const queryQualifiers = data.pullRequestQueryQualifiers ?? [QueryQualifier.Authored, QueryQualifier.Mentions, QueryQualifier.ReviewRequested, QueryQualifier.ReviewedBy];
  const resultCount = data.pullRequestResultCount ?? DEFAULT_RESULT_COUNT;
  const maxAgeQualifier = data.pullRequestMaxAgeQualifier ?? MaxAgeQualifier.OneYear;
  const { isLoading, isError, data: pulls } = useDashboardSearch(pullRequestsBaseQuery, queryQualifiers, userDisplayLogin, maxAgeQualifier, resultCount, toPullRequest);

  return (
    <DashboardListView>
      <DashboardListViewHeader>
        <DashboardListViewHeaderTitle headingLevel="h2">
          <Stack direction="horizontal" gap="condensed" align="center">
            Pull requests
          </Stack>
        </DashboardListViewHeaderTitle>
        <DashboardListViewHeaderMetadata>
          <Link href="#/pulls">
            View all<span className="sr-only"> pull requests</span>
          </Link>
          <ListActionMenu
            setQueryQualifiers={dashboardLocalStorage.setPullRequestQueryQualifiers}
            queryQualifiers={queryQualifiers}
            setResultCount={dashboardLocalStorage.setPullRequestResultCount}
            resultCount={resultCount}
            label="Pull request options"
            filterGroupHeading="Pull requests to include"
            menuItems={[
              { label: 'Authored', value: QueryQualifier.Authored },
              { label: 'Mentioned', value: QueryQualifier.Mentions },
              { label: 'Review requested', value: QueryQualifier.ReviewRequested },
              { label: 'Reviewed', value: QueryQualifier.ReviewedBy },
            ]}
            selectedMaxAgeQualifier={maxAgeQualifier}
            setMaxAgeQualifier={dashboardLocalStorage.setPullRequestMaxAgeQualifier}
            maxAgeMenuItems={MAX_AGE_MENU_ITEMS}
          />
        </DashboardListViewHeaderMetadata>
      </DashboardListViewHeader>
      {isError ? (
        <DashboardListViewEmptyState>
          <AlertIcon className={styles.noItemsIcon} />
          <DashboardListViewEmptyStateMessage>Unable to load pull requests, try again later.</DashboardListViewEmptyStateMessage>
        </DashboardListViewEmptyState>
      ) : isLoading && pulls.length === 0 ? (
        <DashboardListViewItems>
          <DashboardListViewItemsSkeletonLoader />
        </DashboardListViewItems>
      ) : pulls.length === 0 ? (
        <DashboardListViewEmptyState>
          <DashboardListViewEmptyStateMessage>No pull requests found, try a different filter.</DashboardListViewEmptyStateMessage>
        </DashboardListViewEmptyState>
      ) : (
        <DashboardListViewItems>
          {pulls.map((pr) => (
            <PullRequestListItem key={pr.id} pullRequest={pr} />
          ))}
        </DashboardListViewItems>
      )}
    </DashboardListView>
  );
}

export function IssuesList({ userDisplayLogin }: { userDisplayLogin: string }) {
  const { data } = useDashboardStorage();
  const queryQualifiers = data.issueQueryQualifiers ?? [QueryQualifier.Assigned, QueryQualifier.Involves];
  const resultCount = data.issueResultCount ?? DEFAULT_RESULT_COUNT;
  const maxAgeQualifier = data.issueMaxAgeQualifier ?? MaxAgeQualifier.OneYear;
  const { isLoading, isError, data: issues } = useDashboardSearch(issuesBaseQuery, queryQualifiers, userDisplayLogin, maxAgeQualifier, resultCount, toIssue);

  return (
    <DashboardListView>
      <DashboardListViewHeader>
        <DashboardListViewHeaderTitle headingLevel="h2">
          <Stack direction="horizontal" gap="condensed" align="center">
            Issues
          </Stack>
        </DashboardListViewHeaderTitle>
        <DashboardListViewHeaderMetadata>
          <Link href="#/issues">
            View all<span className="sr-only"> issues</span>
          </Link>
          <ListActionMenu
            setQueryQualifiers={dashboardLocalStorage.setIssueQueryQualifiers}
            queryQualifiers={queryQualifiers}
            setResultCount={dashboardLocalStorage.setIssueResultCount}
            resultCount={resultCount}
            label="Issue options"
            filterGroupHeading="Issues to include"
            menuItems={[
              { label: 'Assigned to me', value: QueryQualifier.Assigned },
              { label: 'Involves me', value: QueryQualifier.Involves },
            ]}
            selectedMaxAgeQualifier={maxAgeQualifier}
            setMaxAgeQualifier={dashboardLocalStorage.setIssueMaxAgeQualifier}
            maxAgeMenuItems={MAX_AGE_MENU_ITEMS}
          />
        </DashboardListViewHeaderMetadata>
      </DashboardListViewHeader>
      {isError ? (
        <DashboardListViewEmptyState>
          <AlertIcon className={styles.noItemsIcon} />
          <DashboardListViewEmptyStateMessage>Unable to load issues, try again later.</DashboardListViewEmptyStateMessage>
        </DashboardListViewEmptyState>
      ) : isLoading && issues.length === 0 ? (
        <DashboardListViewItems>
          <DashboardListViewItemsSkeletonLoader />
        </DashboardListViewItems>
      ) : issues.length === 0 ? (
        <DashboardListViewEmptyState>
          <DashboardListViewEmptyStateMessage>No issues found, try a different filter.</DashboardListViewEmptyStateMessage>
        </DashboardListViewEmptyState>
      ) : (
        <DashboardListViewItems>
          {issues.map((issue) => (
            <IssueListItem key={issue.id} issue={issue} />
          ))}
        </DashboardListViewItems>
      )}
    </DashboardListView>
  );
}

export interface DashboardListsProps {
  userDisplayLogin: string;
}

export function DashboardLists({ userDisplayLogin }: DashboardListsProps) {
  return (
    <>
      <PullRequestsList userDisplayLogin={userDisplayLogin} />
      <IssuesList userDisplayLogin={userDisplayLogin} />
    </>
  );
}
