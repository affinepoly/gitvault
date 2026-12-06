/**
 * Pull request page (`#/{owner}/{repo}/pull/{n}[/commits|/checks|/files]`), after the legacy
 * pull-requests Layout.tsx (PullRequestHeader with TabNav) and its routes:
 * - Conversation (legacy Conversations.tsx, the issue-viewer layout): description, timeline with
 *   reviews and commits merged in, merge box, comment composer, and the metadata sidebar with
 *   Reviewers above Assignees / Labels / Milestone / Participants.
 * - Commits (legacy Commits.tsx): commits grouped by day (shared with the compare view).
 * - Checks: blankslate (legacy renders a Rails partial; check runs are not ported).
 * - Files changed (legacy FilesChanged.tsx): file tree, filter, legacy DiffFileHeader and diff
 *   lines (shared with the compare view).
 *
 * Data: `GET /repos/{o}/{r}/pulls/{n}` (full body), `…/pulls/{n}/reviews`, `…/pulls/{n}/commits`,
 * `…/pulls/{n}/files` (Files changed only), and the issue side of the pull request:
 * `GET …/issues/{n}` (labels, assignees, milestone) and `…/issues/{n}/timeline`. Writes:
 * `PATCH …/pulls/{n}` (title, body, close/reopen), `PUT …/pulls/{n}/merge`, `POST/DELETE
 * …/pulls/{n}/requested_reviewers`, `PATCH …/issues/{n}` (labels, assignees, milestone),
 * `POST …/issues/{n}/comments`, `PATCH …/issues/comments/{id}`.
 */
import { GitPullRequestClosedIcon, ChecklistIcon } from '@primer/octicons-react';
import { Button, Spinner } from '@primer/react';
import { Blankslate } from '@primer/react/experimental';
import { clsx } from 'clsx';
import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { Navigate, useLocation, useParams } from 'react-router-dom';

import { ApiError } from '../../api/client';
import { createComment, getIssue, listAllTimeline, setQualifier, updateComment, updateIssue, type Issue, type IssueUpdate, type SimpleUser, type TimelineItem } from '../../api/issues';
import {
  getPull,
  listPullCommits,
  listPullFiles,
  listReviews,
  mergePull,
  removeRequestedReviewers,
  requestReviewers,
  updatePull,
  type PullRequestFull,
  type Review,
} from '../../api/pulls';
import type { Commit, FileChange } from '../../api/types';
import { useApi } from '../../app/ApiContext';
import { ErrorBox } from '../../components/common';
import { IssueCommentComposer, SignedOutBanner, type IssueCommentComposerHandle } from '../../legacy/commenting/IssueCommentComposer';
import { IssueBody } from '../../legacy/issue-body/IssueBody';
import { ContentWrapper } from '../../legacy/issue-viewer/header/Header';
import viewerStyles from '../../legacy/issue-viewer/IssueViewer.module.css';
import { MergeBox } from '../../legacy/mergebox/MergeBox';
import { PullRequestHeader, type PullRequestTabKey } from '../../legacy/pull-requests/PullRequestHeader';
import { useCurrentRepo } from '../../repos/RepoContext';
import { ChangedFiles, CommitGroups } from '../CompareView';
import { NotFound } from '../NotFound';
import { IssueSidebar } from '../issues/IssueSidebar';
import { IssueTimeline } from '../issues/IssueTimeline';
import { useFilterData } from '../issues/IssuesListView';
import { commitPath, href, issuePath, pullPath, pullsPath, treePath, userPath, type PullTab } from '../issues/paths';
import issueStyles from '../issues/IssueView.module.css';
import pullStyles from './PullView.module.css';
import { buildPullEntries, participantsOf } from '../issues/timeline-entries';
import { latestOpinionatedReviews, latestReviews, pullState } from './pull-state';

const TAB_KEYS: PullRequestTabKey[] = ['conversation', 'commits', 'checks', 'files'];

export function PullView() {
  const { loc, repo: repoInfo } = useCurrentRepo();
  const { owner, repo } = loc;
  const { number: numberParam, tab: tabParam } = useParams();
  const number = Number(numberParam);
  const tab: PullRequestTabKey = TAB_KEYS.includes(tabParam as PullRequestTabKey) ? (tabParam as PullRequestTabKey) : 'conversation';
  const { api, user } = useApi();
  const location = useLocation();
  const [pull, setPull] = useState<PullRequestFull>();
  const [issue, setIssue] = useState<Issue>();
  const [timeline, setTimeline] = useState<TimelineItem[]>([]);
  const [reviews, setReviews] = useState<Review[]>([]);
  const [commits, setCommits] = useState<Commit[]>([]);
  const [files, setFiles] = useState<FileChange[]>();
  const [error, setError] = useState<unknown>();
  const composerRef = useRef<IssueCommentComposerHandle>(null);
  const filterData = useFilterData(owner, repo);

  const reload = useCallback(async () => {
    const soft = <T,>(p: Promise<T>, fallback: T) => p.catch(() => fallback);
    const [p, i, t, r, c] = await Promise.all([
      getPull(api, owner, repo, number),
      soft(getIssue(api, owner, repo, number), undefined),
      soft(listAllTimeline(api, owner, repo, number), [] as TimelineItem[]),
      soft(listReviews(api, owner, repo, number), [] as Review[]),
      soft(listPullCommits(api, owner, repo, number), [] as Commit[]),
    ]);
    setPull(p);
    setIssue(i);
    setTimeline(t);
    setReviews(r);
    setCommits(c);
  }, [api, owner, repo, number]);

  useEffect(() => {
    setPull(undefined);
    setFiles(undefined);
    setError(undefined);
    reload().catch(setError);
  }, [reload]);

  useEffect(() => {
    if (tab !== 'files' || files) return;
    let live = true;
    listPullFiles(api, owner, repo, number).then(
      (f) => live && setFiles(f),
      (e: unknown) => live && setError(e),
    );
    return () => {
      live = false;
    };
  }, [api, owner, repo, number, tab, files]);

  useEffect(() => {
    if (pull) document.title = `${pull.title} by ${pull.user?.login ?? 'ghost'} · Pull Request #${pull.number} · ${owner}/${repo}`;
  }, [pull, owner, repo]);

  const anchor = location.hash.replace(/^#/, '');
  const hrefs = useMemo(
    () => ({
      user: (login: string) => href(userPath(login)),
      issue: (n: number) => href(issuePath(owner, repo, n)),
      label: (name: string) => href(pullsPath(owner, repo, setQualifier('is:pr state:open', 'label', name))),
      query: (q: string) => href(pullsPath(owner, repo, q)),
      commit: (sha: string) => href(commitPath(owner, repo, sha)),
    }),
    [owner, repo],
  );

  const viewer: SimpleUser | null = user ? { login: user.login, id: Number(user.id ?? 0), avatar_url: user.avatar_url ?? undefined } : null;

  if (!Number.isInteger(number) || number <= 0) return <Navigate to={pullsPath(owner, repo)} replace />;
  if (error instanceof ApiError && error.status === 404) return <NotFound />;
  if (error) {
    return (
      <div className="container-xl px-3 px-md-4 px-lg-5 py-4">
        <ErrorBox error={error} />
      </div>
    );
  }
  if (!pull) {
    return (
      <div className="p-6 d-flex flex-justify-center" aria-busy="true">
        <Spinner size="large" />
      </div>
    );
  }

  const state = pullState(pull);
  const canEdit = !!viewer;
  const pullUrl = href(pullPath(owner, repo, number));
  const repository = { isPrivate: !!repoInfo?.private, name: repo, owner: { login: owner } };
  const author = pull.user;
  // The issue side carries labels, assignees and milestone; fall back to the pull body.
  const issueSide: Issue =
    issue ??
    ({
      number,
      user: pull.user,
      labels: pull.labels,
      assignees: pull.assignees,
      milestone: pull.milestone,
      state: pull.state,
    } as Issue);

  const updatePullAndReload = async (patch: Parameters<typeof updatePull>[4]) => {
    await updatePull(api, owner, repo, number, patch);
    await reload();
  };
  const updateIssueSide = async (patch: IssueUpdate) => {
    await updateIssue(api, owner, repo, number, patch);
    await reload();
  };
  const tabTo = (k: PullTab) => pullPath(owner, repo, number, k);

  const header = (
    <ContentWrapper>
      <PullRequestHeader
        pullRequest={{
          title: pull.title,
          number: pull.number,
          state,
          author: { login: author?.login ?? 'ghost', href: hrefs.user(author?.login ?? 'ghost') },
          mergedBy: pull.merged_by ? { login: pull.merged_by.login, href: hrefs.user(pull.merged_by.login) } : null,
          mergedTime: pull.merged_at,
          commitsCount: pull.commits ?? commits.length,
          baseBranch: pull.base.ref,
          headBranch: pull.head.ref,
          baseRepositoryOwnerLogin: owner,
          baseRepositoryName: repo,
          headRepositoryOwnerLogin: pull.head.repo?.owner?.login ?? pull.head.user?.login ?? owner,
          headRepositoryName: pull.head.repo?.name ?? repo,
          viewerCanEditTitle: canEdit,
        }}
        tabs={[
          { key: 'conversation', to: tabTo('conversation'), count: (issue?.comments ?? pull.comments ?? 0) + reviews.filter((r) => r.body.trim()).length },
          { key: 'commits', to: tabTo('commits'), count: pull.commits ?? commits.length },
          { key: 'checks', to: tabTo('checks'), count: 0 },
          { key: 'files', to: tabTo('files'), count: pull.changed_files },
        ]}
        activeTab={tab}
        branchHref={(b) => treePath(owner, repo, b)}
        onTitleSave={canEdit ? (title) => updatePullAndReload({ title }) : undefined}
        navigationTrailing={
          tab === 'files' ? (
            <span className="f6 text-mono">
              <span className="fgColor-success">+{pull.additions.toLocaleString()}</span> <span className="fgColor-danger">−{pull.deletions.toLocaleString()}</span>
            </span>
          ) : undefined
        }
      />
    </ContentWrapper>
  );

  let body: React.ReactNode;
  if (tab === 'commits') {
    body = commits.length ? <CommitGroups loc={loc} commits={commits} /> : <p className="color-fg-muted">No commits.</p>;
  } else if (tab === 'checks') {
    body = (
      <div className="border rounded-2">
        <Blankslate spacious>
          <Blankslate.Visual>
            <ChecklistIcon size={24} />
          </Blankslate.Visual>
          <Blankslate.Heading>There are no checks for this pull request</Blankslate.Heading>
          <Blankslate.Description>Check runs and statuses reported for the head commit appear here.</Blankslate.Description>
        </Blankslate>
      </div>
    );
  } else if (tab === 'files') {
    body = files ? (
      files.length ? (
        <ChangedFiles files={files} />
      ) : (
        <p className="color-fg-muted">No files changed.</p>
      )
    ) : (
      <div className="p-6 d-flex flex-justify-center" aria-busy="true">
        <Spinner />
      </div>
    );
  }

  if (tab !== 'conversation') {
    return (
      <div className={clsx(viewerStyles.issueViewerContainer, issueStyles.page)} data-testid="pull-request-container">
        {header}
        <ContentWrapper>
          <div className="width-full mt-3">{body}</div>
        </ContentWrapper>
      </div>
    );
  }

  const entries = buildPullEntries(timeline, reviews, commits);
  const opinionated = latestOpinionatedReviews(reviews);
  const closeReopen =
    canEdit && state !== 'MERGED' ? (
      <Button onClick={() => void updatePullAndReload({ state: state === 'CLOSED' ? 'open' : 'closed' })} leadingVisual={state === 'CLOSED' ? undefined : GitPullRequestClosedIcon}>
        {state === 'CLOSED' ? 'Reopen pull request' : 'Close pull request'}
      </Button>
    ) : null;

  return (
    <div className={clsx(viewerStyles.issueViewerContainer, issueStyles.page)} data-testid="pull-request-container">
      {header}
      <ContentWrapper>
        <div className={clsx(viewerStyles.contentAndSidebarWrapper, viewerStyles.contentAndSidebarWrapper_container)}>
          <div className={clsx(viewerStyles.contentArea, viewerStyles.contentArea_container)}>
            <IssueBody
              data={{
                body: pull.body ?? '',
                createdAt: pull.created_at,
                url: pullUrl,
                authorAssociation: String(pull.author_association),
                viewerDidAuthor: !!viewer && viewer.login === author?.login,
                viewerCanUpdate: canEdit,
                isPullRequest: true,
                author: author ? { login: author.login, avatarUrl: author.avatar_url ?? '', profileHref: hrefs.user(author.login), isBot: author.type === 'Bot' } : null,
                repository,
              }}
              onReply={canEdit ? (q) => composerRef.current?.appendText(q) : undefined}
              onSaveBody={canEdit ? (b) => updatePullAndReload({ body: b }) : undefined}
              issueHref={hrefs.issue}
              userHref={hrefs.user}
            />
            <div className={viewerStyles.commentsContainer}>
              <IssueTimeline
                items={timeline}
                entries={entries}
                pull={{ baseRefName: pull.base.ref, headRefName: pull.head.ref }}
                issueAuthorLogin={author?.login}
                viewer={viewer}
                repository={repository}
                issueUrl={pullUrl}
                userHref={hrefs.user}
                issueHref={hrefs.issue}
                labelHref={hrefs.label}
                queryHref={hrefs.query}
                commitHref={hrefs.commit}
                onReply={canEdit ? (q) => composerRef.current?.appendText(q) : undefined}
                onSaveComment={
                  canEdit
                    ? async (id, b) => {
                        await updateComment(api, owner, repo, id, b);
                        await reload();
                      }
                    : undefined
                }
                highlightedId={anchor}
              />
            </div>
            <div className={pullStyles.mergeBoxRow}>
              <MergeBox
                state={state === 'DRAFT' ? 'OPEN' : state}
                isDraft={pull.draft}
                mergeableState={pull.mergeable_state}
                mergeable={pull.mergeable}
                headRefName={pull.head.ref}
                baseRefName={pull.base.ref}
                title={pull.title}
                number={pull.number}
                commitMessages={commits.map((c) => c.commit.message.split('\n')[0] ?? '')}
                latestOpinionatedReviews={opinionated.map((r) => ({ login: r.user?.login ?? 'ghost', state: r.state }))}
                pendingReviewRequests={pull.requested_reviewers.map((u) => u.login)}
                viewerCanMerge={canEdit}
                onMerge={async (method, commitTitle, commitMessage) => {
                  await mergePull(api, owner, repo, number, { merge_method: method, commit_title: commitTitle, commit_message: commitMessage, sha: pull.head.sha });
                  await reload();
                }}
              />
            </div>
            {!viewer && <SignedOutBanner signInHref="#/signin" />}
            {viewer && (
              <IssueCommentComposer
                ref={composerRef}
                viewer={{ login: viewer.login, avatarUrl: viewer.avatar_url ?? '', profileHref: hrefs.user(viewer.login) }}
                locked={pull.locked}
                onComment={async (b) => {
                  await createComment(api, owner, repo, number, b);
                  await reload();
                }}
                extraActions={closeReopen}
                issueHref={hrefs.issue}
                userHref={hrefs.user}
              />
            )}
          </div>
          <div data-testid="issue-viewer-metadata-container" className={clsx(viewerStyles.metadataSidebar, viewerStyles.metadataSidebar_container)}>
            <div className={viewerStyles.issueViewerMetadataPane}>
              <h2 className={viewerStyles.metadataHeader}>Metadata</h2>
              <IssueSidebar
                issue={issueSide}
                data={filterData}
                participants={participantsOf(issueSide, timeline, reviews)}
                viewer={viewer}
                canEdit={canEdit && !!issue}
                onUpdate={updateIssueSide}
                labelHref={hrefs.label}
                milestoneHref={(m) => href(pullsPath(owner, repo, setQualifier('is:pr state:open', 'milestone', m.title)))}
                userHref={hrefs.user}
                reviewers={{
                  requested: pull.requested_reviewers,
                  reviews: latestReviews(reviews).flatMap((r) => (r.user ? [{ user: r.user, state: r.state }] : [])),
                  onChange: async (logins) => {
                    const current = pull.requested_reviewers.map((u) => u.login);
                    const add = logins.filter((l) => !current.includes(l));
                    const remove = current.filter((l) => !logins.includes(l));
                    if (add.length) await requestReviewers(api, owner, repo, number, add);
                    if (remove.length) await removeRequestedReviewers(api, owner, repo, number, remove);
                    await reload();
                  },
                }}
              />
            </div>
          </div>
        </div>
      </ContentWrapper>
    </div>
  );
}
