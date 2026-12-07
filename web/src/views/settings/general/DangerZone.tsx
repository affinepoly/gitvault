/**
 * Danger Zone of the General settings (edit_repositories/pages/options.html.erb, the
 * Primer::Beta::BorderBox with border_color :danger) and its confirmation dialogs:
 * - Change visibility: Repositories::Settings::VisibilityComponent (ActionMenu "Change to …"),
 *   Visibilities::WarningComponent / ProceedButtonComponent (3 stages)
 * - Transfer ownership: admin_screen/_transfer.html.erb (links to the transfer page)
 * - Archive / Unarchive: admin_screen/_archive.html.erb (Primer::Alpha::Dialog medium_portrait
 *   with typed `owner/name` confirmation)
 * - Delete: Repositories::Settings::DeleteComponent, Deletions::WarningComponent /
 *   ProceedButtonComponent (3 stages, typed confirmation at the last one)
 *
 * Changes: Primer React Dialog (width large = 480px, the medium_portrait size) instead of
 * Primer::Alpha::Dialog; ruleset bypass requests, billing, Codespaces, security-product and
 * self-hosted runner notices are left out (no data); "Disable branch protection rules" and
 * "anonymous Git read access" rows are omitted (no REST endpoint).
 */
import { useCurrentRepo } from '../../../repos/RepoContext';
import {
  AlertIcon,
  ChecklistIcon,
  DotFillIcon,
  EyeIcon,
  LockIcon,
  RepoLockedIcon,
  StarIcon,
  WorkflowIcon,
} from '@primer/octicons-react';
import { ActionList, ActionMenu, Banner, Button, Flash, FormControl, TextInput } from '@primer/react';
import { Dialog } from '@primer/react';
import { useState, type ReactNode } from 'react';
import { Link, useNavigate } from 'react-router-dom';

import { useApi } from '../../../app/ApiContext';
import { deleteRepo, updateRepo, type RepoSettings } from '../../../api/settings/repo';
import { ErrorBox } from '../../../components/common';
import { BorderBox, BoxRow, Subhead, settingsStyles as s } from '../components';
import { settingsPath } from '../paths';
import { confirmMatches } from './merge-messages';
import styles from './GeneralPage.module.css';

const plural = (n: number, w: string) => `${n.toLocaleString()} ${w}${n === 1 ? '' : 's'}`;
const WARNING_ALERT = 'Unexpected bad things will happen if you don’t read this!';

const VISIBILITY_WARNINGS: Record<'private' | 'public', string[]> = {
  private: [
    'Making this repository private could erase these counts by removing stars and watchers associated to users that will no longer have access to this repository:',
    'Any custom Dependabot alert rules will be disabled unless GitVault Advanced Security is enabled for this repository.',
    'Current forks will remain public and will be detached from this repository.',
  ],
  public: [
    '',
    `The code will be visible to everyone who can visit ${window.location.origin}`,
    'Anyone can fork your repository.',
    'All push rulesets will be disabled.',
    'Your changes will be published as activity.',
    'Actions history and logs will be visible to everyone.',
  ],
};

/** Repo summary at the top of the visibility and delete dialogs. */
function RepoSummary({ repo }: { repo: RepoSettings }) {
  return (
    <div className="text-center">
      <RepoLockedIcon size={24} className="fgColor-muted mt-2" />
      <p className="text-bold f3 mt-2 mb-0">{repo.full_name}</p>
      <div className="mt-2 fgColor-muted">
        <StarIcon size={16} className="mr-1" />
        {plural(repo.stargazers_count ?? 0, 'star')}
        <EyeIcon size={16} className="ml-2 mr-1" />
        {plural(repo.subscribers_count ?? repo.watchers_count ?? 0, 'watcher')}
      </div>
    </div>
  );
}

/** Condensed Primer::Beta::TimelineItem with a dot-fill badge (warning bullet). */
function Bullet({ children, bold }: { children: ReactNode; bold?: boolean }) {
  return (
    <div className={styles.bullet}>
      <DotFillIcon size={16} className="fgColor-muted flex-shrink-0" />
      <div className={bold ? 'text-bold' : undefined}>{children}</div>
    </div>
  );
}

function StarsAndWatchers({ repo }: { repo: RepoSettings }) {
  return (
    <div className="mb-3 text-center">
      <span className={styles.dangerCount}>
        <StarIcon className="mr-1" />
        {(repo.stargazers_count ?? 0).toLocaleString()}
        <span className="ml-1">{(repo.stargazers_count ?? 0) === 1 ? 'star' : 'stars'}</span>
      </span>
      <span className={`${styles.dangerCount} ml-2`}>
        <EyeIcon className="mr-1" />
        {(repo.subscribers_count ?? 0).toLocaleString()}
        <span className="ml-1">{(repo.subscribers_count ?? 0) === 1 ? 'watcher' : 'watchers'}</span>
      </span>
    </div>
  );
}

function ConfirmField({ nwo, value, onChange }: { nwo: string; value: string; onChange: (v: string) => void }) {
  return (
    <FormControl className="mb-2">
      <FormControl.Label>To confirm, type "{nwo}" in the box below</FormControl.Label>
      <TextInput block autoFocus autoComplete="off" value={value} onChange={(e) => onChange(e.currentTarget.value)} validationStatus={confirmMatches(value, nwo) ? undefined : 'error'} />
    </FormControl>
  );
}

function VisibilityDialog({ repo, to, onClose, onDone }: { repo: RepoSettings; to: 'private' | 'public'; onClose: () => void; onDone: (r: RepoSettings) => void }) {
  const { api } = useApi();
  const { loc } = useCurrentRepo();
  const [stage, setStage] = useState(1);
  const [typed, setTyped] = useState('');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<unknown>(null);
  const counts = to !== 'public' && ((repo.stargazers_count ?? 0) > 0 || (repo.subscribers_count ?? 0) > 0);
  const [main = '', ...others] = VISIBILITY_WARNINGS[to];
  const buttonText = stage === 1 ? `I want to make this repository ${to}` : stage === 2 ? 'I have read and understand these effects' : `Make this repository ${to}`;
  const proceed = () => {
    if (stage < 3) return setStage(stage + 1);
    setBusy(true);
    updateRepo(api, loc, { visibility: to }).then(onDone, (e: unknown) => {
      setError(e);
      setBusy(false);
    });
  };
  return (
    <Dialog
      title={`Make ${repo.full_name} ${to}`}
      width="large"
      onClose={onClose}
      footerButtons={[]}
      renderFooter={() => (
        <Dialog.Footer>
          <div className={styles.dialogFooter}>
          {stage === 3 ? <ConfirmField nwo={repo.full_name} value={typed} onChange={setTyped} /> : null}
          <Button block variant={stage === 3 ? 'danger' : 'default'} disabled={busy || (stage === 3 && !confirmMatches(typed, repo.full_name))} onClick={proceed}>
            {buttonText}
          </Button>
          </div>
        </Dialog.Footer>
      )}
    >
      <div role="region" tabIndex={-1} aria-label={`Effects of making this repository ${to}`}>
        {stage !== 2 ? <RepoSummary repo={repo} /> : null}
        {stage === 2 ? (
          <>
            <hr />
            <div className="mt-2">
              {counts ? (
                <>
                  <Bullet bold>{main}</Bullet>
                  <StarsAndWatchers repo={repo} />
                </>
              ) : null}
              {others.map((m) => (
                <Bullet key={m}>{m}</Bullet>
              ))}
            </div>
          </>
        ) : null}
        {stage === 3 && counts ? (
          <>
            <Flash variant="warning" className="mt-3">
              <AlertIcon /> {WARNING_ALERT}
            </Flash>
            <Bullet bold>{main}</Bullet>
            <StarsAndWatchers repo={repo} />
          </>
        ) : null}
        {error ? <ErrorBox error={error} /> : null}
      </div>
    </Dialog>
  );
}

function DeleteDialog({ repo, onClose }: { repo: RepoSettings; onClose: () => void }) {
  const { api } = useApi();
  const { loc } = useCurrentRepo();
  const navigate = useNavigate();
  const [stage, setStage] = useState(1);
  const [typed, setTyped] = useState('');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<unknown>(null);
  const inOrg = repo.owner?.type === 'Organization';
  const buttonText = ['I want to delete this repository', 'I have read and understand these effects', 'Delete this repository'][stage - 1];
  const proceed = () => {
    if (stage < 3) return setStage(stage + 1);
    setBusy(true);
    deleteRepo(api, loc).then(
      () => navigate('/'),
      (e: unknown) => {
        setError(e);
        setBusy(false);
      },
    );
  };
  return (
    <Dialog
      title={`Delete ${repo.full_name}`}
      width="large"
      onClose={onClose}
      footerButtons={[]}
      renderFooter={() => (
        <Dialog.Footer>
          <div className={styles.dialogFooter}>
          {stage === 3 ? <ConfirmField nwo={repo.full_name} value={typed} onChange={setTyped} /> : null}
          <Button block variant={stage === 3 ? 'danger' : 'default'} disabled={busy || (stage === 3 && !confirmMatches(typed, repo.full_name))} onClick={proceed}>
            {buttonText}
          </Button>
          </div>
        </Dialog.Footer>
      )}
    >
      <div role="region" tabIndex={-1} aria-label="Effects of deleting this repository">
        <RepoSummary repo={repo} />
        {stage === 2 ? (
          <>
            <hr />
            <Flash variant="warning" className="mt-3">
              <AlertIcon /> {WARNING_ALERT}
            </Flash>
            <div className="mt-2">
              <Bullet>
                This will permanently delete the <strong>{repo.full_name}</strong> repository, wiki, issues, comments, packages, secrets, workflow runs, and remove all {inOrg ? 'team' : 'collaborator'} associations.
              </Bullet>
            </div>
          </>
        ) : null}
        {error ? <ErrorBox error={error} /> : null}
      </div>
    </Dialog>
  );
}

function ArchiveDialog({ repo, onClose, onDone }: { repo: RepoSettings; onClose: () => void; onDone: (r: RepoSettings) => void }) {
  const { api } = useApi();
  const { loc } = useCurrentRepo();
  const [typed, setTyped] = useState('');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<unknown>(null);
  const archiving = !repo.archived;
  const submit = (e: React.FormEvent) => {
    e.preventDefault();
    if (!confirmMatches(typed, repo.full_name)) return;
    setBusy(true);
    updateRepo(api, loc, { archived: archiving }).then(onDone, (err: unknown) => {
      setError(err);
      setBusy(false);
    });
  };
  const verb = archiving ? 'archive' : 'unarchive';
  return (
    <Dialog title={archiving ? 'Archive repository' : 'Unarchive repository'} width="large" onClose={onClose}>
      {archiving ? (
        <>
          <Banner variant="warning" title="This repository will become read-only." hideTitle={false} description="You will still be able to fork the repository and unarchive it at any time." />
          <br />
          <div className="d-flex flex-nowrap mb-3">
            <WorkflowIcon />
            <div className="pl-3 flex-1">
              <p className="overflow-hidden">All scheduled workflows will stop running.</p>
            </div>
          </div>
          <div className="d-flex flex-nowrap">
            <ChecklistIcon />
            <div className="pl-3 flex-1">
              <p className="overflow-hidden mb-1">Before you archive, please consider:</p>
              <ul className="ml-3">
                <li>Updating any repository settings</li>
                <li>Closing all open issues and pull requests</li>
                <li>Making a note in your README</li>
              </ul>
            </div>
          </div>
        </>
      ) : (
        <>
          <Banner variant="warning" title={WARNING_ALERT} />
          <br />
          <div className="d-flex flex-nowrap">
            <LockIcon />
            <div className="pl-3 flex-1">
              <p className="overflow-hidden">
                This will make <strong>{repo.full_name}</strong> read-write.
              </p>
              <p className="overflow-hidden mb-1">Once unarchived, the following can be modified and commented on:</p>
              <ul className={`ml-3 ${styles.twoColumns}`}>
                {['Issues', 'Pull Requests', 'Labels', 'Milestones', 'Projects', 'Wiki', 'Releases'].map((x) => (
                  <li key={x}>{x}</li>
                ))}
              </ul>
            </div>
          </div>
        </>
      )}
      <hr />
      <form onSubmit={submit}>
        <p id={`${verb}-repo-name-label`}>
          Please type <strong>{repo.full_name}</strong> to confirm.
        </p>
        <p>
          <TextInput block autoFocus required autoComplete="off" aria-labelledby={`${verb}-repo-name-label`} value={typed} onChange={(e) => setTyped(e.currentTarget.value)} />
        </p>
        {error ? <ErrorBox error={error} /> : null}
        <Button type="submit" block variant="danger" disabled={busy || !confirmMatches(typed, repo.full_name)}>
          <span className="d-md-inline-block d-none">I understand the consequences, {verb} this repository</span>
          <span className="d-inline-block d-md-none">{archiving ? 'Archive' : 'Unarchive'} this repository</span>
        </Button>
      </form>
    </Dialog>
  );
}

function DangerRow({ title, description, action }: { title: string; description: ReactNode; action: ReactNode }) {
  return (
    <BoxRow className={s.dangerRow}>
      <div className={`${s.dangerText} flex-md-order-0 flex-order-1`}>
        <strong className={s.dangerTitle}>{title}</strong>
        <p className="mb-0">{description}</p>
      </div>
      <div className="flex-md-order-1 flex-order-2">{action}</div>
    </BoxRow>
  );
}

export function DangerZone({ repo, onChange }: { repo: RepoSettings; onChange: (r: RepoSettings) => void }) {
  const [dialog, setDialog] = useState<null | 'private' | 'public' | 'archive' | 'delete'>(null);
  const { loc } = useCurrentRepo();
  const visibility = repo.visibility ?? (repo.private ? 'private' : 'public');
  const close = () => setDialog(null);
  const done = (r: RepoSettings) => {
    setDialog(null);
    onChange(r);
  };
  return (
    <>
      <Subhead spacious hideBorder id="danger-zone">
        Danger Zone
      </Subhead>
      <BorderBox danger>
        <DangerRow
          title="Change repository visibility"
          description={repo.fork ? 'For security reasons, you cannot change the visibility of a fork.' : `This repository is currently ${visibility}.`}
          action={
            repo.fork ? (
              <Button variant="danger" disabled>
                Change visibility
              </Button>
            ) : (
              <ActionMenu>
                <ActionMenu.Button variant="danger">Change visibility</ActionMenu.Button>
                <ActionMenu.Overlay align="end">
                  <ActionList>
                    {(['public', 'private'] as const)
                      .filter((v) => v !== visibility)
                      .map((v) => (
                        <ActionList.Item key={v} onSelect={() => setDialog(v)}>
                          Change to {v}
                        </ActionList.Item>
                      ))}
                  </ActionList>
                </ActionMenu.Overlay>
              </ActionMenu>
            )
          }
        />
        <DangerRow
          title="Transfer ownership"
          description="Transfer this repository to another user or to an organization where you have the ability to create repositories."
          action={
            <Button as={Link} to={settingsPath(loc, 'transfer')} variant="danger">
              Transfer
            </Button>
          }
        />
        <DangerRow
          title={repo.archived ? 'Unarchive this repository' : 'Archive this repository'}
          description={repo.archived ? 'Mark this repository as unarchived and read-write.' : 'Mark this repository as archived and read-only.'}
          action={
            <Button variant="danger" onClick={() => setDialog('archive')}>
              {repo.archived ? 'Unarchive this repository' : 'Archive this repository'}
            </Button>
          }
        />
        <DangerRow
          title="Delete this repository"
          description="Once you delete a repository, there is no going back. Please be certain."
          action={
            <Button variant="danger" onClick={() => setDialog('delete')}>
              Delete this repository
            </Button>
          }
        />
      </BorderBox>
      {dialog === 'private' || dialog === 'public' ? <VisibilityDialog repo={repo} to={dialog} onClose={close} onDone={done} /> : null}
      {dialog === 'archive' ? <ArchiveDialog repo={repo} onClose={close} onDone={done} /> : null}
      {dialog === 'delete' ? <DeleteDialog repo={repo} onClose={close} /> : null}
    </>
  );
}
