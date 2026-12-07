/**
 * General repository settings, built from the server-rendered legacy page
 * /work/decoded/app/views/edit_repositories/pages/options.html.erb and its partials under
 * edit_repositories/admin_screen/: _metadata (rename), _template, _default_branch with
 * branch_protection_rules/_rename_default_branch and _switch_default_branch, _features (Wikis,
 * Issues, Discussions, Projects), _merge_button (Pull Requests), the Commits box
 * (Repositories::Settings::CommitSignoffSettingsComponent) and the Danger Zone (DangerZone.tsx).
 *
 * Changes: settings are saved with `PATCH /repos/{o}/{r}` (the Rails forms autosubmitted to
 * `update_repository_path`); the name check uses `GET /repos/{o}/{name}` instead of
 * `auto-check`; social preview, releases, sponsorships, "Preserve this repository", wiki
 * editing restrictions, issue creation policy, archives (LFS), pushes and commit comments
 * settings are not shown (no REST fields); the issue-template and discussions callouts are
 * kept as links.
 */
import { str } from '../../../api/shape';
import { ArrowSwitchIcon, PencilIcon } from '@primer/octicons-react';
import { ActionList, ActionMenu, Button, Flash, FormControl, IconButton, Link as PrimerLink, Spinner, TextInput } from '@primer/react';
import { Dialog } from '@primer/react';
import { useEffect, useState, type FormEvent } from 'react';
import { useNavigate } from 'react-router-dom';

import { useApi } from '../../../app/ApiContext';
import { repoTabPath } from '../../../app/paths';
import { ApiError } from '../../../api';
import { send, repoBase, seg } from '../../../api/http';
import { branchNames, repoSettings, updateRepo, type RepoSettings, type RepoUpdate } from '../../../api/settings/repo';
import { ErrorBox } from '../../../components/common';
import { useCurrentRepo } from '../../../repos/RepoContext';
import { BorderBox, BoxRow, SettingsAsync, Subhead, useSettingsData, settingsStyles as s } from '../components';
import { settingsPath } from '../paths';
import { AutoSaveCheckbox, StatusIndicator, type SaveStatus } from './AutoSaveCheckbox';
import { DangerZone } from './DangerZone';
import {
  MERGE_MESSAGE_OPTIONS,
  SQUASH_MESSAGE_OPTIONS,
  mergeMessageOption,
  mergeMessageUpdate,
  mergeMethodWarning,
  squashMessageOption,
  squashMessageUpdate,
} from './merge-messages';
import styles from './GeneralPage.module.css';

export function GeneralPage() {
  const { loc } = useCurrentRepo();
  const { api } = useApi();
  const [version, setVersion] = useState(0);
  const state = useSettingsData(() => repoSettings(api, loc), [api, loc, version]);
  return (
    <div id="options_bucket">
      <Subhead>General</Subhead>
      <SettingsAsync state={state} label="Loading settings…">
        {(repo) => <GeneralForm key={`${repo.full_name}:${version}`} initial={repo} reload={() => setVersion((v) => v + 1)} />}
      </SettingsAsync>
    </div>
  );
}

function GeneralForm({ initial, reload }: { initial: RepoSettings; reload: () => void }) {
  const { api } = useApi();
  const navigate = useNavigate();
  const [repo, setRepo] = useState(initial);
  // The owner comes from the route (never from response fields); the name follows a rename.
  const { loc: routeLoc } = useCurrentRepo();
  const loc = { owner: routeLoc.owner, repo: str(repo.name) || routeLoc.repo };
  const save = async (body: RepoUpdate) => {
    const next = await updateRepo(api, loc, body);
    setRepo((r) => ({ ...r, ...body, ...(next ?? {}) }));
    return next;
  };
  const archivedOrReplaced = (r: RepoSettings) => {
    setRepo(r);
    reload();
  };

  return (
    <>
      {repo.archived ? (
        <p>Most repository settings are hidden for archived repositories. This repository must be unarchived to change them.</p>
      ) : (
        <>
          <RenameForm repo={repo} onRenamed={(name) => navigate(settingsPath({ owner: repo.owner.login, repo: name }))} />
          <AutoSaveCheckbox
            label="Template repository"
            checked={!!repo.is_template}
            onSave={(v) => save({ is_template: v })}
            note={
              <>
                Template repositories let users generate new repositories with the same directory structure and files. <PrimerLink inline href="https://docs.gitvault.dev/repositories/creating-from-template">Learn more about template repositories</PrimerLink>.
              </>
            }
          />
          <DefaultBranch repo={repo} onChange={(b) => setRepo((r) => ({ ...r, default_branch: b }))} />

          <Subhead spacious hideBorder id="features">
            Features
          </Subhead>
          <Features repo={repo} save={save} />

          <PullRequests repo={repo} save={save} />

          <Subhead spacious hideBorder id="commit-settings">
            Commits
          </Subhead>
          <BorderBox>
            <BoxRow className="py-0">
              <AutoSaveCheckbox
                label="Require contributors to sign off on web-based commits"
                checked={!!repo.web_commit_signoff_required}
                onSave={(v) => save({ web_commit_signoff_required: v })}
                note={
                  <>
                    Enabling this setting will require contributors to sign off on commits made through GitVault’s web interface. Signing off is a way for contributors to affirm that their commit complies with the repository's terms, commonly the{' '}
                    <PrimerLink inline href="https://developercertificate.org" target="_blank">
                      Developer Certificate of Origin (DCO)
                    </PrimerLink>
                    .
                  </>
                }
              />
            </BoxRow>
          </BorderBox>
        </>
      )}
      <DangerZone repo={repo} onChange={archivedOrReplaced} />
    </>
  );
}

/** admin_screen/_metadata.html.erb: Repository name + Rename, with a name availability check. */
function RenameForm({ repo, onRenamed }: { repo: RepoSettings; onRenamed: (name: string) => void }) {
  const { api } = useApi();
  const [name, setName] = useState(str(repo.name));
  const [check, setCheck] = useState<{ name: string; ok: boolean; message: string } | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<unknown>(null);
  const trimmed = name.trim();
  const changed = trimmed !== '' && trimmed !== repo.name;

  useEffect(() => {
    if (!changed) return setCheck(null);
    if (!/^[A-Za-z0-9._-]+$/.test(trimmed)) {
      setCheck({ name: trimmed, ok: false, message: 'Repository names may only contain letters, numbers, hyphens, underscores and periods.' });
      return;
    }
    let live = true;
    const t = setTimeout(() => {
      api.get(repoBase(repo.owner.login, trimmed)).then(
        (found: unknown) => {
          if (!live) return;
          // A renamed repository's old name redirects (301) to the repository it became, and the
          // browser follows it: the name is taken only when the answer is a different repository
          // that really has this name.
          const r = found as { id?: number; name?: string } | null;
          const taken = r?.id !== repo.id && r?.name?.toLowerCase() === trimmed.toLowerCase();
          setCheck(taken
            ? { name: trimmed, ok: false, message: `The repository ${trimmed} already exists on this account.` }
            : { name: trimmed, ok: true, message: `${trimmed} is available.` });
        },
        (e: unknown) => live && setCheck(e instanceof ApiError && e.status === 404 ? { name: trimmed, ok: true, message: `${trimmed} is available.` } : null),
      );
    }, 300);
    return () => {
      live = false;
      clearTimeout(t);
    };
  }, [api, changed, repo.owner.login, trimmed]);

  const submit = (e: FormEvent) => {
    e.preventDefault();
    if (!changed || check?.ok === false) return;
    setBusy(true);
    setError(null);
    updateRepo(api, { owner: repo.owner.login, repo: repo.name }, { name: trimmed }).then(
      (r) => onRenamed(r?.name ?? trimmed),
      (err: unknown) => {
        setError(err);
        setBusy(false);
      },
    );
  };
  const valid = check && check.name === trimmed ? (check.ok ? 'success' : 'error') : undefined;
  return (
    <form className="d-flex" onSubmit={submit}>
      <div className={`${s.formGroup} d-inline-block my-0`}>
        <FormControl>
          <FormControl.Label>Repository name</FormControl.Label>
          <TextInput className={styles.short} value={name} maxLength={100} autoCapitalize="off" required onChange={(e) => setName(e.currentTarget.value)} validationStatus={valid} />
          {valid ? <FormControl.Validation variant={valid}>{check?.message}</FormControl.Validation> : null}
        </FormControl>
      </div>
      <Button type="submit" className={`${styles.renameButton} ml-2`} disabled={busy || !changed || valid === 'error'}>
        {busy ? 'Renaming...' : 'Rename'}
      </Button>
      {error ? (
        <div className="ml-3">
          <ErrorBox error={error} />
        </div>
      ) : null}
    </form>
  );
}

/** admin_screen/_default_branch.html.erb with the rename (pencil) and switch (arrows) dialogs. */
function DefaultBranch({ repo, onChange }: { repo: RepoSettings; onChange: (branch: string) => void }) {
  const { api } = useApi();
  const loc = { owner: repo.owner.login, repo: repo.name };
  const [dialog, setDialog] = useState<null | 'rename' | 'switch' | 'confirm'>(null);
  const [branches, setBranches] = useState<string[] | null>(null);
  const [pick, setPick] = useState(str(repo.default_branch));
  const [newName, setNewName] = useState(str(repo.default_branch));
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<unknown>(null);

  useEffect(() => {
    branchNames(api, loc).then(setBranches, () => setBranches([]));
  }, [api, loc.owner, loc.repo]);

  const close = () => {
    setDialog(null);
    setError(null);
    setBusy(false);
  };
  const run = (p: Promise<unknown>, branch: string) => {
    setBusy(true);
    p.then(
      () => {
        onChange(branch);
        close();
      },
      (e: unknown) => {
        setError(e);
        setBusy(false);
      },
    );
  };
  const others = (branches ?? []).filter((b) => b !== repo.default_branch);

  return (
    <div className={`${s.formGroup} d-inline-block my-0 mt-3`}>
      <Subhead>Default branch</Subhead>
      <p>The default branch is considered the “base” branch in your repository, against which all pull requests and code commits are automatically made, unless you specify a different branch.</p>
      <div className="d-flex">
        <span className={styles.branchBox}>
          <span className={styles.branchName}>{repo.default_branch}</span>
        </span>
        <div className="d-flex ml-1">
          <IconButton icon={PencilIcon} aria-label="Rename branch" onClick={() => (setNewName(repo.default_branch), setDialog('rename'))} />
          {others.length ? <IconButton icon={ArrowSwitchIcon} aria-label="Switch to another branch" className="ml-1" onClick={() => (setPick(repo.default_branch), setDialog('switch'))} /> : null}
        </div>
      </div>

      {dialog === 'rename' ? (
        <Dialog
          title="Rename this branch"
          width="large"
          onClose={close}
          footerButtons={[
            {
              buttonType: 'primary',
              content: busy ? 'Saving…' : 'Rename branch',
              disabled: busy || !newName.trim() || newName.trim() === repo.default_branch,
              onClick: () => run(send(api, 'POST', `${repoBase(loc.owner, loc.repo)}/branches/${seg(repo.default_branch)}/rename`, { new_name: newName.trim() }), newName.trim()),
            },
          ]}
        >
          <FormControl>
            <FormControl.Label>Rename {repo.default_branch} to:</FormControl.Label>
            <TextInput block autoFocus value={newName} onChange={(e) => setNewName(e.currentTarget.value)} />
          </FormControl>
          <p className="mt-3 mb-1">Most projects name the default branch <span className={s.ref}>main</span>.</p>
          <p className="fgColor-muted f6 mb-0">Your members will have to manually update their local environments. Open pull requests targeting this branch will be retargeted, and protection rules and links to the old name will be updated.</p>
          {error ? <ErrorBox error={error} /> : null}
        </Dialog>
      ) : null}

      {dialog === 'switch' ? (
        <Dialog
          title="Switch default branch to another branch"
          width="large"
          onClose={close}
          footerButtons={[{ buttonType: 'primary', content: 'Update', disabled: pick === repo.default_branch, onClick: () => setDialog('confirm') }]}
        >
          <p>
            Choose another branch to use as the default branch of {repo.full_name} instead of <span className={s.ref}>{repo.default_branch}</span>:
          </p>
          <ActionMenu>
            <ActionMenu.Button>{pick}</ActionMenu.Button>
            <ActionMenu.Overlay width="medium">
              <ActionList selectionVariant="single">
                {branches === null ? (
                  <ActionList.Item disabled>
                    <Spinner size="small" /> Loading
                  </ActionList.Item>
                ) : (
                  branches.map((b) => (
                    <ActionList.Item key={b} selected={b === pick} onSelect={() => setPick(b)}>
                      {b}
                      {b === repo.default_branch ? <ActionList.TrailingVisual>default</ActionList.TrailingVisual> : null}
                    </ActionList.Item>
                  ))
                )}
              </ActionList>
            </ActionMenu.Overlay>
          </ActionMenu>
        </Dialog>
      ) : null}

      {dialog === 'confirm' ? (
        <Dialog
          title="Update default branch"
          width="large"
          onClose={close}
          footerButtons={[
            {
              buttonType: 'danger',
              content: 'I understand, update the default branch.',
              disabled: busy,
              onClick: () => run(updateRepo(api, loc, { default_branch: pick }), pick),
            },
          ]}
        >
          <Flash variant="warning">
            Changing your default branch can have unintended consequences that can affect new pull requests and clones.
          </Flash>
          {error ? <ErrorBox error={error} /> : null}
        </Dialog>
      ) : null}
    </div>
  );
}

/** admin_screen/_features.html.erb */
function Features({ repo, save }: { repo: RepoSettings; save: (b: RepoUpdate) => Promise<unknown> }) {
  const loc = { owner: repo.owner.login, repo: repo.name };
  const inOrg = repo.owner?.type === 'Organization';
  return (
    <BorderBox>
      <BoxRow className="py-0">
        <AutoSaveCheckbox label="Wikis" checked={!!repo.has_wiki} onSave={(v) => save({ has_wiki: v })} note="Wikis host documentation for your repository." />
      </BoxRow>
      <BoxRow className="py-0">
        <AutoSaveCheckbox
          label="Issues"
          checked={!!repo.has_issues}
          onSave={(v) => save({ has_issues: v })}
          note="Issues integrate lightweight task tracking into your repository. Keep projects on track with issue labels and milestones, and reference them in commit messages."
        >
          {repo.has_issues ? (
            <Flash className="my-3">
              <div className="d-flex flex-md-row flex-column flex-md-items-center flex-items-start">
                <div className="mb-md-0 mb-3">
                  <h3 className="h5 mb-2">Get organized with issue templates</h3>
                  <p className="pr-6 mb-0">Give contributors issue templates that help you cut through the noise and help them push your project forward.</p>
                </div>
                <div>
                  <Button as="a" variant="primary" href={`${repoTabPath(loc, 'issues')}/templates/edit`}>
                    Set up templates
                  </Button>
                </div>
              </div>
            </Flash>
          ) : null}
        </AutoSaveCheckbox>
      </BoxRow>
      {inOrg ? (
        <BoxRow className="py-0">
          <AutoSaveCheckbox label="Allow forking" checked={repo.allow_forking !== false} onSave={(v) => save({ allow_forking: v })} note="If disabled, existing forks will be unaffected." />
        </BoxRow>
      ) : null}
      <BoxRow className="py-0">
        <AutoSaveCheckbox
          label="Discussions"
          checked={!!repo.has_discussions}
          onSave={(v) => save({ has_discussions: v })}
          note="Discussions is the space for your community to have conversations, ask questions and post answers without opening issues."
        />
      </BoxRow>
      <BoxRow className="py-0">
        <AutoSaveCheckbox
          label="Projects"
          checked={!!repo.has_projects}
          onSave={(v) => save({ has_projects: v })}
          note="Projects on GitVault are created at the repository owner's level (organization or user) and can be linked to a repository's Projects tab. Projects are suitable for cross-repository development efforts such as feature work, complex product roadmaps or even Issue triage."
        />
      </BoxRow>
    </BorderBox>
  );
}

/** The `details.select-menu` of the default commit message (Primer ActionMenu). */
function MessageMenu<T extends string>({ heading, note, options, value, onChange }: { heading: string; note: string; options: [T, string][]; value: T; onChange: (v: T) => Promise<unknown> }) {
  const [current, setCurrent] = useState(value);
  const [status, setStatus] = useState<SaveStatus>('idle');
  const select = (v: T) => {
    const prev = current;
    setCurrent(v);
    setStatus('saving');
    onChange(v).then(
      () => setStatus('ok'),
      () => {
        setCurrent(prev);
        setStatus('error');
      },
    );
  };
  return (
    <div className="mt-2 mb-3">
      <h3 className="h5">{heading}</h3>
      <p className={s.note}>{note}</p>
      <div className="mt-1 d-flex flex-items-center">
        <ActionMenu>
          <ActionMenu.Button size="small">{options.find(([k]) => k === current)?.[1]}</ActionMenu.Button>
          <ActionMenu.Overlay width="medium">
            <ActionList selectionVariant="single">
              {options.map(([k, label]) => (
                <ActionList.Item key={k} selected={k === current} onSelect={() => select(k)}>
                  {label}
                </ActionList.Item>
              ))}
            </ActionList>
          </ActionMenu.Overlay>
        </ActionMenu>
        <StatusIndicator status={status} />
      </div>
    </div>
  );
}

/** admin_screen/_merge_button.html.erb */
function PullRequests({ repo, save }: { repo: RepoSettings; save: (b: RepoUpdate) => Promise<unknown> }) {
  const [warning, setWarning] = useState<string | null>(null);
  const method = (field: 'allow_merge_commit' | 'allow_squash_merge' | 'allow_rebase_merge') => (v: boolean) => {
    const w = mergeMethodWarning(repo, { [field]: v });
    setWarning(w);
    if (w) return Promise.reject(new Error(w));
    return save({ [field]: v });
  };
  return (
    <>
      <Subhead spacious id="merge-button-settings">
        Pull Requests
      </Subhead>
      <p id="merge-button-settings-desc">
        When merging pull requests, you can allow any combination of merge commits, squashing, or rebasing. At least one option must be enabled. If you have linear history requirement enabled on any protected branch, you must enable squashing or rebasing.
      </p>
      <BorderBox>
        {warning ? (
          <Flash variant="warning" full>
            {warning}
          </Flash>
        ) : null}
        <ul className={s.boxList} aria-labelledby="merge-button-settings" aria-describedby="merge-button-settings-desc">
          <BoxRow as="li" className="py-0">
            <AutoSaveCheckbox label="Allow merge commits" checked={!!repo.allow_merge_commit} onSave={method('allow_merge_commit')} note="Add all commits from the head branch to the base branch with a merge commit.">
              {repo.allow_merge_commit ? (
                <MessageMenu heading="Default commit message" note="Presented when merging a pull request with merge." options={MERGE_MESSAGE_OPTIONS} value={mergeMessageOption(repo)} onChange={(o) => save(mergeMessageUpdate(o))} />
              ) : null}
            </AutoSaveCheckbox>
          </BoxRow>
          <BoxRow as="li" className="py-0">
            <AutoSaveCheckbox label="Allow squash merging" checked={!!repo.allow_squash_merge} onSave={method('allow_squash_merge')} note="Combine all commits from the head branch into a single commit in the base branch.">
              {repo.allow_squash_merge ? (
                <MessageMenu heading="Default commit message" note="Presented when merging a pull request with squash." options={SQUASH_MESSAGE_OPTIONS} value={squashMessageOption(repo)} onChange={(o) => save(squashMessageUpdate(o))} />
              ) : null}
            </AutoSaveCheckbox>
          </BoxRow>
          <BoxRow as="li" className="py-0">
            <AutoSaveCheckbox label="Allow rebase merging" checked={!!repo.allow_rebase_merge} onSave={method('allow_rebase_merge')} note="Add all commits from the head branch onto the base branch individually." />
          </BoxRow>
        </ul>
      </BorderBox>
      <p className="mt-3">Control how and when users are prompted to update their branches if there are new changes available in the base branch.</p>
      <BorderBox as="ul">
        <BoxRow as="li" className="py-0">
          <AutoSaveCheckbox
            label="Always suggest updating pull request branches"
            checked={!!repo.allow_update_branch}
            onSave={(v) => save({ allow_update_branch: v })}
            note="Whenever there are new changes available in the base branch, present an “update branch” option in the pull request."
          />
        </BoxRow>
      </BorderBox>
      <p className="mt-3">You can allow setting pull requests to merge automatically once all required reviews and status checks have passed.</p>
      <BorderBox as="ul">
        <BoxRow as="li" className="py-0">
          <AutoSaveCheckbox
            label="Allow auto-merge"
            checked={!!repo.allow_auto_merge}
            onSave={(v) => save({ allow_auto_merge: v })}
            note={
              <>
                Waits for merge requirements to be met and then merges automatically.{' '}
                <PrimerLink inline href="https://docs.gitvault.dev/pull-requests/automatically-merging" target="_blank" rel="noopener noreferrer" aria-label="Learn more about auto-merge">
                  Learn more
                </PrimerLink>
              </>
            }
          />
        </BoxRow>
      </BorderBox>
      <p className="mt-3">After pull requests are merged, you can have head branches deleted automatically.</p>
      <BorderBox as="ul">
        <BoxRow as="li" className="py-0">
          <AutoSaveCheckbox label="Automatically delete head branches" checked={!!repo.delete_branch_on_merge} onSave={(v) => save({ delete_branch_on_merge: v })} note="Deleted branches will still be able to be restored." />
        </BoxRow>
      </BorderBox>
    </>
  );
}
