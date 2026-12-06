/**
 * Issue page (`/{owner}/{repo}/issues/{number}`), after the legacy issue-viewer IssueViewer.tsx
 * (non-sticky layout): Header, then content (IssueBody, IssueTimeline, IssueCommentComposer) beside
 * the metadata sidebar, inside the `issueViewerContainer` container query.
 *
 * Data: `GET /repos/{o}/{r}/issues/{n}`, `…/issues/{n}/timeline`, `…/labels`, `…/milestones`,
 * `…/assignees`; writes: `PATCH …/issues/{n}` (title, body, state, labels, assignees, milestone),
 * `POST …/issues/{n}/comments`, `PATCH …/issues/comments/{id}`.
 */
import { Spinner } from '@primer/react';
import { clsx } from 'clsx';
import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { Navigate, useLocation, useParams } from 'react-router-dom';

import { useApi } from '../../app/ApiContext';
import { ErrorBox } from '../../components/common';
import { ApiError } from '../../api/client';
import { NotFound } from '../NotFound';
import {
  createComment,
  getIssue,
  listAllTimeline,
  setQualifier,
  updateComment,
  updateIssue,
  type Issue,
  type IssueUpdate,
  type SimpleUser,
  type TimelineItem,
} from '../../api/issues';
import { useCurrentRepo } from '../../repos/RepoContext';
import { IssueBody } from '../../legacy/issue-body/IssueBody';
import { IssueCommentComposer, SignedOutBanner, type IssueCommentComposerHandle } from '../../legacy/commenting/IssueCommentComposer';
import { toStateReasonEnum } from '../../legacy/issue-pr-state/use-issue-pr-state';
import { ContentWrapper, Header } from '../../legacy/issue-viewer/header/Header';
import viewerStyles from '../../legacy/issue-viewer/IssueViewer.module.css';
import { IssueSidebar } from './IssueSidebar';
import { IssueTimeline } from './IssueTimeline';
import { participantsOf } from './timeline-entries';
import { useFilterData } from './IssuesListView';
import { commitPath, href, issuePath, issuesPath, newIssuePath, pullPath, userPath } from './paths';
import styles from './IssueView.module.css';
import { useLoginPath } from '../../app/useLoginPath';

export function IssueView() {
  const loginHere = useLoginPath();
  const { loc, repo: repoInfo } = useCurrentRepo();
  const { owner, repo } = loc;
  const { number: numberParam } = useParams();
  const number = Number(numberParam);
  const { api, user } = useApi();
  const location = useLocation();
  const [issue, setIssue] = useState<Issue>();
  const [timeline, setTimeline] = useState<TimelineItem[]>([]);
  const [error, setError] = useState<unknown>();
  const composerRef = useRef<IssueCommentComposerHandle>(null);
  const filterData = useFilterData(owner, repo);

  const reloadTimeline = useCallback(() => listAllTimeline(api, owner, repo, number).then(setTimeline), [api, owner, repo, number]);

  useEffect(() => {
    let live = true;
    setIssue(undefined);
    setError(undefined);
    Promise.all([getIssue(api, owner, repo, number), listAllTimeline(api, owner, repo, number)]).then(
      ([i, t]) => {
        if (!live) return;
        setIssue(i);
        setTimeline(t);
      },
      (e: unknown) => live && setError(e),
    );
    return () => {
      live = false;
    };
  }, [api, owner, repo, number]);

  // Scroll to `#issuecomment-…` deep links once the timeline is there.
  const anchor = location.hash.replace(/^#/, '');
  useEffect(() => {
    if (anchor && timeline.length) document.getElementById(anchor)?.scrollIntoView({ block: 'center' });
  }, [anchor, timeline.length]);

  const viewer: SimpleUser | null = user ? { login: user.login, id: Number(user.id ?? 0), avatar_url: user.avatar_url ?? undefined } : null;

  const update = useCallback(
    async (patch: IssueUpdate) => {
      const next = await updateIssue(api, owner, repo, number, patch);
      setIssue(next);
      await reloadTimeline();
    },
    [api, owner, repo, number, reloadTimeline],
  );

  const hrefs = useMemo(
    () => ({
      user: (login: string) => href(userPath(login)),
      issue: (n: number) => href(issuePath(owner, repo, n)),
      label: (name: string) => href(issuesPath(owner, repo, setQualifier('state:open', 'label', name))),
      query: (q: string) => href(issuesPath(owner, repo, q)),
      commit: (sha: string) => href(commitPath(owner, repo, sha)),
      milestone: (title: string) => href(issuesPath(owner, repo, setQualifier('state:open', 'milestone', title))),
    }),
    [owner, repo],
  );

  if (!Number.isInteger(number) || number <= 0) return <Navigate to={issuesPath(owner, repo)} replace />;
  // Legacy renders the full 404 page for a missing issue.
  if (error instanceof ApiError && error.status === 404) return <NotFound />;
  if (error) {
    return (
      <div className="container-xl px-3 px-md-4 px-lg-5 py-4">
        <ErrorBox error={error} />
      </div>
    );
  }
  if (!issue) {
    return (
      <div className="p-6 d-flex flex-justify-center" aria-busy="true">
        <Spinner size="large" />
      </div>
    );
  }
  // The REST list includes pull requests; their page lives under /pull/{n}.
  if (issue.pull_request) return <Navigate to={pullPath(owner, repo, number)} replace />;

  const issueUrl = href(issuePath(owner, repo, number));
  const canEdit = !!viewer;
  const repository = { isPrivate: !!repoInfo?.private, name: repo, owner: { login: owner } };
  const author = issue.user;

  return (
    <div className={clsx(viewerStyles.issueViewerContainer, styles.page)} data-testid="issue-viewer-container">
      <Header
        data={{
          title: issue.title,
          number: issue.number,
          url: issueUrl,
          state: issue.state === 'closed' ? 'CLOSED' : 'OPEN',
          stateReason: toStateReasonEnum(issue.state_reason),
          nameWithOwner: `${owner}/${repo}`,
          viewerCanUpdate: canEdit,
          assignees: issue.assignees.map((a) => ({ id: a.id, login: a.login, avatarUrl: a.avatar_url ?? '', profileHref: hrefs.user(a.login) })),
          labels: issue.labels,
          milestone: issue.milestone ? { title: issue.milestone.title, url: hrefs.milestone(issue.milestone.title) } : null,
        }}
        newIssueHref={canEdit ? href(newIssuePath(owner, repo)) : undefined}
        labelHref={hrefs.label}
        onTitleSave={(title) => update({ title })}
      />
      <ContentWrapper>
        <div className={clsx(viewerStyles.contentAndSidebarWrapper, viewerStyles.contentAndSidebarWrapper_container)}>
          <div className={clsx(viewerStyles.contentArea, viewerStyles.contentArea_container)}>
            <div data-testid="issue-viewer-issue-container">
              <IssueBody
                data={{
                  body: issue.body ?? '',
                  createdAt: issue.created_at,
                  url: issueUrl,
                  authorAssociation: String(issue.author_association),
                  viewerDidAuthor: !!viewer && viewer.login === author?.login,
                  viewerCanUpdate: canEdit,
                  author: author ? { login: author.login, avatarUrl: author.avatar_url ?? '', profileHref: hrefs.user(author.login), isBot: author.type === 'Bot' } : null,
                  repository,
                }}
                onReply={canEdit ? (q) => composerRef.current?.appendText(q) : undefined}
                onSaveBody={canEdit ? (body) => update({ body }) : undefined}
                issueHref={hrefs.issue}
                userHref={hrefs.user}
              />
            </div>
            <div data-testid="issue-viewer-comments-container">
              <div className={viewerStyles.commentsContainer}>
                <IssueTimeline
                  items={timeline}
                  issueAuthorLogin={author?.login}
                  viewer={viewer}
                  repository={repository}
                  issueUrl={issueUrl}
                  userHref={hrefs.user}
                  issueHref={hrefs.issue}
                  labelHref={hrefs.label}
                  queryHref={hrefs.query}
                  commitHref={hrefs.commit}
                  onReply={canEdit ? (q) => composerRef.current?.appendText(q) : undefined}
                  onSaveComment={
                    canEdit
                      ? async (id, body) => {
                          await updateComment(api, owner, repo, id, body);
                          await reloadTimeline();
                        }
                      : undefined
                  }
                  highlightedId={anchor}
                />
                {!viewer && <SignedOutBanner signInHref={loginHere} />}
              </div>
              {viewer && (
                <IssueCommentComposer
                  ref={composerRef}
                  viewer={{ login: viewer.login, avatarUrl: viewer.avatar_url ?? '', profileHref: hrefs.user(viewer.login) }}
                  issueState={issue.state === 'closed' ? 'CLOSED' : 'OPEN'}
                  stateReason={issue.state_reason}
                  locked={issue.locked}
                  onComment={async (body) => {
                    await createComment(api, owner, repo, number, body);
                    const [i] = await Promise.all([getIssue(api, owner, repo, number), reloadTimeline()]);
                    setIssue(i);
                  }}
                  onStateChange={async (state, reason, comment) => {
                    if (comment.trim()) await createComment(api, owner, repo, number, comment);
                    await update({ state, state_reason: reason });
                  }}
                  issueHref={hrefs.issue}
                  userHref={hrefs.user}
                />
              )}
            </div>
          </div>
          <div data-testid="issue-viewer-metadata-container" className={clsx(viewerStyles.metadataSidebar, viewerStyles.metadataSidebar_container)}>
            <div className={viewerStyles.issueViewerMetadataPane} data-testid="issue-viewer-metadata-pane">
              <h2 className={viewerStyles.metadataHeader}>Metadata</h2>
              <h2 className={`${viewerStyles.largeScreenMetadataHeader} sr-only`}>Metadata</h2>
              <IssueSidebar
                issue={issue}
                data={filterData}
                participants={participantsOf(issue, timeline)}
                viewer={viewer}
                canEdit={canEdit}
                onUpdate={update}
                labelHref={hrefs.label}
                milestoneHref={(m) => href(issuesPath(owner, repo, setQualifier('state:open', 'milestone', m.title)))}
                userHref={hrefs.user}
              />
            </div>
          </div>
        </div>
      </ContentWrapper>
    </div>
  );
}

