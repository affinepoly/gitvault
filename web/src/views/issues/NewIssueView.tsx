/**
 * New issue page (`/{owner}/{repo}/issues/new`), after the legacy issue-create IssueCreatePage.tsx
 * (avatar + "Create new issue" heading), CreateIssueForm.tsx (title, description, metadata side
 * panel, footer), CreateIssueFormTitle.tsx and CreateIssueFooter.tsx ("Create more", Cancel,
 * Create). The metadata side panel reuses the issue sidebar pickers on a draft issue.
 *
 * Changed: no templates, issue forms, duplicate detection, Copilot description or file uploads.
 *
 * Data: `POST /repos/{o}/{r}/issues` with title, body, labels, assignees and milestone.
 */
import { Button, Checkbox, Flash, FormControl, Heading, TextInput } from '@primer/react';
import { clsx } from 'clsx';
import { useState } from 'react';
import { Navigate, useNavigate } from 'react-router-dom';

import { createIssue, type Issue, type IssueUpdate } from '../../api/issues';
import { useApi } from '../../app/ApiContext';
import { CommentBox } from '../../legacy/comment-box/CommentBox';
import { GitVaultAvatar } from '../../legacy/gitvault-avatar/GitVaultAvatar';
import footerStyles from '../../legacy/issue-create/CreateIssueFooter.module.css';
import formStyles from '../../legacy/issue-create/CreateIssueForm.module.css';
import titleStyles from '../../legacy/issue-create/CreateIssueFormTitle.module.css';
import pageStyles from '../../legacy/issue-create/IssueCreatePage.module.css';
import { useCurrentRepo } from '../../repos/RepoContext';
import { IssueSidebar } from './IssueSidebar';
import { useFilterData } from './IssuesListView';
import { href, issuePath, issuesPath, userPath } from './paths';
import { useLoginPath } from '../../app/useLoginPath';

/** Applies a sidebar update to the draft issue (labels, assignees and milestone by name or number). */
export function applyDraftUpdate(draft: Issue, patch: IssueUpdate, data: { labels: Issue['labels']; milestones: NonNullable<Issue['milestone']>[]; users: Issue['assignees'] } | undefined): Issue {
  const next = { ...draft };
  if (patch.labels) next.labels = (data?.labels ?? []).filter((l) => patch.labels?.includes(l.name));
  if (patch.assignees) next.assignees = (data?.users ?? []).filter((u) => patch.assignees?.includes(u.login));
  if (patch.milestone !== undefined) next.milestone = (data?.milestones ?? []).find((m) => m.number === patch.milestone) ?? null;
  return next;
}

const emptyDraft = (): Issue => ({ number: 0, user: null, labels: [], assignees: [], milestone: null, state: 'open' }) as unknown as Issue;

export function NewIssueView() {
  const loginHere = useLoginPath();
  const { loc } = useCurrentRepo();
  const { owner, repo } = loc;
  const { api, user } = useApi();
  const navigate = useNavigate();
  const filterData = useFilterData(owner, repo);
  const [title, setTitle] = useState('');
  const [body, setBody] = useState('');
  const [draft, setDraft] = useState<Issue>(emptyDraft);
  const [createMore, setCreateMore] = useState(false);
  const [lastCreated, setLastCreated] = useState<number>();
  const [submitting, setSubmitting] = useState(false);
  const [error, setError] = useState<string>();
  const [titleError, setTitleError] = useState<string>();

  if (!user) return <Navigate to={loginHere} replace />;

  const submit = async () => {
    if (!title.trim()) {
      setTitleError('Title can not be blank');
      return;
    }
    setSubmitting(true);
    setError(undefined);
    try {
      const issue = await createIssue(api, owner, repo, {
        title: title.trim(),
        body: body || undefined,
        labels: draft.labels.map((l) => l.name),
        assignees: draft.assignees.map((a) => a.login),
        milestone: draft.milestone?.number,
      });
      if (createMore) {
        setLastCreated(issue.number);
        setTitle('');
        setBody('');
      } else {
        void navigate(issuePath(owner, repo, issue.number));
      }
    } catch (e) {
      setError(e instanceof Error ? e.message : 'Could not create the issue');
    } finally {
      setSubmitting(false);
    }
  };

  return (
    <div className={pageStyles.createPane}>
      <a href={href(userPath(user.login))} className={pageStyles.avatarLink}>
        <span className="sr-only">{`View ${user.login}'s profile`}</span>
        <GitVaultAvatar src={user.avatar_url ?? ''} size={32} alt="" className={pageStyles.avatar} />
      </a>
      <div className={pageStyles.createPaneContainer} data-testid="issue-create-pane-container">
        <div style={{ display: 'flex', flexDirection: 'column', marginBottom: 12 }}>
          <Heading as="h1" id="issue-create-pane-title" className={pageStyles.IssueCreatePageHeading}>
            Create new issue
          </Heading>
        </div>
        <div className={pageStyles.IssueCreatePageContainer}>
          <form
            className={formStyles.CreateIssueFormWrapper}
            aria-labelledby="issue-create-pane-title"
            onSubmit={(e) => {
              e.preventDefault();
              void submit();
            }}
          >
            <div className={clsx('width-fit', formStyles.formGridContainer, formStyles.formGridWithMetadata)}>
              <div className={formStyles.mainContentSection}>
                {error && (
                  <Flash variant="danger" className={formStyles.errorBanner}>
                    {error}
                  </Flash>
                )}
                <div className={titleStyles.container}>
                  <FormControl className={titleStyles.formControl} required>
                    <FormControl.Label className={titleStyles.formControlLabel}>Add a title</FormControl.Label>
                    <div className={titleStyles.subcontainer}>
                      <TextInput
                        block
                        autoFocus
                        placeholder="Title"
                        value={title}
                        validationStatus={titleError ? 'error' : undefined}
                        onChange={(e) => {
                          setTitle(e.target.value);
                          setTitleError(undefined);
                        }}
                      />
                      {titleError && (
                        <span role="alert" aria-live="assertive">
                          <FormControl.Validation variant="error" id="title-validation">
                            {titleError}
                          </FormControl.Validation>
                        </span>
                      )}
                    </div>
                  </FormControl>
                </div>
                <div className={formStyles.commentBox}>
                  <span id="issue-create-body-label" className="d-block text-bold f5 mb-2">
                    Add a description
                  </span>
                  <CommentBox
                    value={body}
                    onChange={setBody}
                    placeholder="Type your description here…"
                    labelledBy="issue-create-body-label"
                    minHeightLines={10}
                    disabled={submitting}
                    issueHref={(n) => href(issuePath(owner, repo, n))}
                    userHref={(l) => href(userPath(l))}
                  />
                </div>
              </div>
              <div className={formStyles.metadataSection}>
                <IssueSidebar
                  issue={draft}
                  data={filterData}
                  participants={[]}
                  viewer={{ login: user.login, id: Number(user.id ?? 0), avatar_url: user.avatar_url ?? undefined }}
                  canEdit
                  onUpdate={async (patch) => setDraft((d) => applyDraftUpdate(d, patch, filterData))}
                  labelHref={() => '#'}
                  milestoneHref={() => '#'}
                  userHref={(l) => href(userPath(l))}
                  hideParticipants
                />
              </div>
              <div className={clsx(formStyles.footerArea, formStyles.footerAreaDefault)}>
                <div className={clsx(footerStyles.container, footerStyles.CreateIssueFooterContainer)}>
                  <div className={footerStyles.mainContentWrapper}>
                    <div className={clsx(footerStyles.checkboxAndLinksSection, footerStyles.checkboxMarginLeft)}>
                      <FormControl className={footerStyles.FormControl}>
                        <Checkbox checked={createMore} onChange={(e) => setCreateMore(e.target.checked)} className={footerStyles.Checkbox} />
                        <FormControl.Label>Create more</FormControl.Label>
                      </FormControl>
                      <div className="sr-only" aria-live="polite" aria-atomic="true" role="status">
                        {lastCreated ? `Issue #${lastCreated} created` : null}
                      </div>
                      {lastCreated ? (
                        <a href={href(issuePath(owner, repo, lastCreated))} className="f6">
                          #{lastCreated} created
                        </a>
                      ) : null}
                    </div>
                    <div className={footerStyles.actionButtonsContainer}>
                      <Button onClick={() => void navigate(issuesPath(owner, repo))} disabled={submitting}>
                        Cancel
                      </Button>
                      <Button type="submit" variant="primary" disabled={submitting}>
                        {submitting ? 'Creating…' : 'Create'}
                      </Button>
                    </div>
                  </div>
                </div>
              </div>
            </div>
          </form>
        </div>
      </div>
    </div>
  );
}
