/**
 * Collaborators and teams (repository access management), built from the server-rendered legacy
 * page /work/decoded/app/views/edit_repositories/pages/managed_access.html.erb with
 * Repositories::AccessManagement::AccessSummaryComponent, NewAddAccessComponent (Add people /
 * Add teams dialog with RoleSelectionComponent), the user-repository members table
 * (admin_screen/access_management/_members_table, _search_bar, _filter_pulldown,
 * _members_table_body, _member, _invitation, _team, _permission_select) and the bulk actions
 * (pages/_members_toolbar_actions.html.erb, _remove_member_dialog).
 *
 * Changes: rows come from REST (`collaborators?affiliation=direct`, `invitations`, `teams`) and
 * are filtered and searched in the browser instead of the Rails turbo-frame; the role menu is a
 * Primer ActionMenu (Primer::Alpha::SelectPanel in legacy); member suggestions use
 * `/search/users`; custom roles, mixed-role warnings, seat counts, the enterprise upsell and the
 * "create an organization" callout are left out (no data). The empty state uses an octicon in
 * place of the `icons/permissions.png` image.
 */
import {
  AlertIcon,
  CheckIcon,
  LockIcon,
  MailIcon,
  OrganizationIcon,
  PeopleIcon,
  PersonAddIcon,
  RepoIcon,
  SearchIcon,
  TrashIcon,
  TriangleDownIcon,
} from '@primer/octicons-react';
import { ActionList, ActionMenu, Button, Checkbox, Dialog, IconButton, Link as PrimerLink, Radio, Spinner, TextInput } from '@primer/react';
import { useEffect, useMemo, useState } from 'react';
import { Link } from 'react-router-dom';

import { useApi } from '../../../app/ApiContext';
import { ownerPath } from '../../../app/paths';
import {
  addCollaborator,
  collaborators,
  deleteInvitation,
  invitations,
  removeCollaborator,
  removeTeam,
  repoTeams,
  roleToInvitation,
  searchUsers,
  setTeamAccess,
  updateInvitation,
  ROLE_LABELS,
  type Collaborator,
  type Invitation,
  type RepoRole,
  type RepoTeam,
} from '../../../api/settings/repo';
import type { User } from '../../../api/types';
import { ErrorBox } from '../../../components/common';
import { useCurrentRepo } from '../../../repos/RepoContext';
import { UserAvatar } from '../../../shell/UserAvatar';
import { NotAvailable, SettingsAsync, isNotServed, useSettingsData } from '../components';
import { settingsPath } from '../paths';
import { accessEntries, filterEntries, ACCESS_FILTERS, type AccessEntry, type AccessFilter } from './access-entries';
import styles from './AccessPage.module.css';

const ROLE_DESCRIPTIONS: Record<RepoRole, string> = {
  pull: 'Recommended for non-code contributors who want to view or discuss your project.',
  triage: 'Recommended for contributors who need to manage issues and pull requests without write access.',
  push: 'Recommended for contributors who actively push to your project.',
  maintain: 'Recommended for project managers who need to manage the repository without access to sensitive or destructive actions.',
  admin: 'Recommended for people who need full access to the project, including sensitive and destructive actions like managing security or deleting a repository.',
};
const ROLES: RepoRole[] = ['pull', 'triage', 'push', 'maintain', 'admin'];
const plural = (n: number, one: string, many = `${one}s`) => `${n} ${n === 1 ? one : many}`;
const optional = <T,>(p: Promise<T[]>): Promise<T[]> => p.catch((e: unknown) => (isNotServed(e) ? [] : Promise.reject(e)));

interface AccessData {
  collaborators: Collaborator[];
  invitations: Invitation[];
  teams: RepoTeam[];
}

export function AccessPage() {
  const { loc, repo } = useCurrentRepo();
  const { api } = useApi();
  const [version, setVersion] = useState(0);
  const inOrg = repo.owner?.type === 'Organization';
  const state = useSettingsData<AccessData>(
    async () => {
      const [c, i, t] = await Promise.all([collaborators(api, loc), optional(invitations(api, loc)), inOrg ? optional(repoTeams(api, loc)) : Promise.resolve([])]);
      return { collaborators: c, invitations: i, teams: t };
    },
    [api, loc, inOrg, version],
  );
  const reload = () => setVersion((v) => v + 1);
  const visibility = repo.visibility ?? (repo.private ? 'private' : 'public');
  const data = state.status === 'ok' ? state.data : null;
  const entries = data ? accessEntries(data, repo.owner.login, inOrg) : [];

  return (
    <div>
      <div className="d-flex mb-3 flex-items-center">
        <h1 className="f2 text-normal flex-auto">Collaborators and teams</h1>
      </div>

      <div className={`d-flex flex-row flex-items-center mb-2 gap-3 pb-3`}>
        <div className={styles.visibilityIcon}>{visibility === 'private' ? <LockIcon className="fgColor-muted" /> : visibility === 'internal' ? <OrganizationIcon className="fgColor-muted" /> : <RepoIcon className="fgColor-muted" />}</div>
        <div>
          <h2 className="f5">{visibility.charAt(0).toUpperCase() + visibility.slice(1)} repository</h2>
          <span className="flex-1 fgColor-muted">{visibility === 'private' ? 'Only those with access to this repository can view it' : 'This repository is public and visible to anyone'}</span>
        </div>
        <div className="ml-auto">
          <Button as={Link} to={`${settingsPath(loc)}#danger-zone`}>
            Manage visibility
          </Button>
        </div>
      </div>
      <div className="d-flex flex-md-row flex-column gap-3">
        <div className={styles.card}>
          <div className="d-flex mb-3">
            <span className="flex-auto f5 text-bold">Direct access</span>
            <PeopleIcon className="fgColor-muted" />
          </div>
          <p className="f6 fgColor-muted mb-0">
            {data === null ? (
              '…'
            ) : entries.length ? (
              <>
                <strong>{plural(entries.length, 'entity', 'entities')}</strong> {entries.length === 1 ? 'has' : 'have'} access to this repository.{' '}
                {data.collaborators.filter((c) => c.login !== repo.owner.login).length ? <>{plural(data.collaborators.filter((c) => c.login !== repo.owner.login).length, 'collaborator')}. </> : null}
                {data.teams.length ? <>{plural(data.teams.length, 'team')}. </> : null}
                {data.invitations.length ? <>{plural(data.invitations.length, 'invitation')}.</> : null}
              </>
            ) : inOrg ? (
              <>
                <strong>0</strong> teams or members have access to this repository. Only Owners can contribute to this repository.
              </>
            ) : (
              <>
                <strong>0</strong> collaborators have access to this repository. Only you can contribute to this repository.
              </>
            )}
          </p>
        </div>
        {inOrg ? (
          <div className={styles.card}>
            <div className="d-flex mb-3">
              <span className="flex-auto f5 text-bold">Organization access</span>
              <OrganizationIcon className="fgColor-muted" />
            </div>
            <p className="f6 fgColor-muted mb-0">
              Members of <strong>{repo.owner.login}</strong> can access this repository through the organization base role.
            </p>
          </div>
        ) : null}
      </div>

      <SettingsAsync
        state={state}
        label="Loading collaborators…"
        notAvailable={
          <div className="mt-5">
            <NotAvailable>This GitVault server does not list repository collaborators yet.</NotAvailable>
          </div>
        }
      >
        {(d) => <ManageAccess data={d} entries={accessEntries(d, repo.owner.login, inOrg)} inOrg={inOrg} reload={reload} />}
      </SettingsAsync>
    </div>
  );
}

function ManageAccess({ data, entries, inOrg, reload }: { data: AccessData; entries: AccessEntry[]; inOrg: boolean; reload: () => void }) {
  const { repo } = useCurrentRepo();
  const [adding, setAdding] = useState<null | 'user' | 'team'>(null);
  const empty = entries.length === 0 && !inOrg;
  return (
    <>
      <div className="d-flex flex-wrap flex-justify-end mt-5 mb-3 flex-items-center">
        <h2 className="f4 flex-auto">Manage access</h2>
        {!empty ? (
          <div className="d-flex flex-items-center gap-2">
            <Button size="small" onClick={() => setAdding('user')}>
              Add people
            </Button>
            {inOrg ? (
              <Button size="small" onClick={() => setAdding('team')}>
                Add teams
              </Button>
            ) : null}
          </div>
        ) : null}
      </div>
      {empty ? (
        // Primer buttons are flex boxes, so `text-center` alone leaves the button at the left edge;
        // a centred column matches legacy's blankslate (icon, heading, button under each other).
        <div className={`${styles.box} d-flex flex-column flex-items-center text-center px-4 py-6`}>
          <PersonAddIcon size={56} className="fgColor-muted mb-3" />
          <h3 className="mb-3">You haven't invited any collaborators yet</h3>
          <Button size="small" onClick={() => setAdding('user')}>
            Add people
          </Button>
        </div>
      ) : (
        <MembersTable entries={entries} inOrg={inOrg} reload={reload} />
      )}
      {adding ? <AddAccessDialog type={adding} inOrg={inOrg} existing={data} repoName={repo.name} onClose={() => setAdding(null)} onAdded={() => (setAdding(null), reload())} /> : null}
    </>
  );
}

function MembersTable({ entries, inOrg, reload }: { entries: AccessEntry[]; inOrg: boolean; reload: () => void }) {
  const { api } = useApi();
  const { loc } = useCurrentRepo();
  const [filter, setFilter] = useState<AccessFilter>('all');
  const [query, setQuery] = useState('');
  const [selected, setSelected] = useState<Set<string>>(new Set());
  const [bulkRemove, setBulkRemove] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<unknown>(null);
  const rows = useMemo(() => filterEntries(entries, filter, query), [entries, filter, query]);
  const filters = ACCESS_FILTERS(inOrg);
  const allSelected = rows.length > 0 && rows.every((r) => selected.has(r.key));
  const toggleAll = () => setSelected(allSelected ? new Set() : new Set(rows.map((r) => r.key)));
  const toggle = (k: string) =>
    setSelected((s) => {
      const n = new Set(s);
      if (n.has(k)) n.delete(k);
      else n.add(k);
      return n;
    });

  const removeEntry = (e: AccessEntry) =>
    e.kind === 'user' ? removeCollaborator(api, loc, e.login) : e.kind === 'invitation' ? deleteInvitation(api, loc, e.invitation.id) : removeTeam(api, loc, e.team.organization?.login ?? loc.owner, e.team.slug);

  const removeSelected = () => {
    setBusy(true);
    Promise.all(entries.filter((e) => selected.has(e.key)).map(removeEntry)).then(
      () => {
        setBulkRemove(false);
        setSelected(new Set());
        setBusy(false);
        reload();
      },
      (e: unknown) => {
        setError(e);
        setBusy(false);
      },
    );
  };

  return (
    <div>
      <div className={styles.tableHeaderBox}>
        <div className={styles.tableHeader}>
          <div className="d-flex flex-items-center gap-3 flex-auto">
            <div className="d-flex flex-items-center">
              <Checkbox id="select-all-checkbox" checked={allSelected} indeterminate={!allSelected && selected.size > 0} onChange={toggleAll} />
            </div>
            <div className="flex-auto">
              {selected.size ? (
                <ActionMenu>
                  <ActionMenu.Button>{plural(selected.size, 'member')} selected…</ActionMenu.Button>
                  <ActionMenu.Overlay>
                    <ActionList>
                      <ActionList.Item variant="danger" onSelect={() => setBulkRemove(true)}>
                        Remove Access
                      </ActionList.Item>
                    </ActionList>
                  </ActionMenu.Overlay>
                </ActionMenu>
              ) : (
                <label htmlFor="select-all-checkbox" className="f5 text-semibold">
                  Select all
                </label>
              )}
            </div>
          </div>
          <ActionMenu>
            <ActionMenu.Button variant="invisible" trailingAction={TriangleDownIcon} className="fgColor-muted">
              Type
            </ActionMenu.Button>
            <ActionMenu.Overlay align="end" width="medium">
              <ActionList selectionVariant="single">
                <ActionList.GroupHeading as="h3">Filter by member type</ActionList.GroupHeading>
                {filters.map(([k, label]) => (
                  <ActionList.Item key={k} selected={filter === k} onSelect={() => setFilter(k)}>
                    {label}
                  </ActionList.Item>
                ))}
              </ActionList>
            </ActionMenu.Overlay>
          </ActionMenu>
          <TextInput
            type="search"
            leadingVisual={SearchIcon}
            className={styles.search}
            placeholder={inOrg ? 'Find people or a team…' : 'Find a collaborator…'}
            aria-label={inOrg ? 'Find people or a team…' : 'Find a collaborator…'}
            value={query}
            onChange={(e) => setQuery(e.currentTarget.value)}
          />
        </div>
      </div>
      <div className={styles.tableBody}>
        <div className="sr-only" aria-live="polite">
          {rows.length ? plural(rows.length, 'result') + ' loaded' : 'No Results'}
        </div>
        {rows.length === 0 ? (
          <div className="text-center fgColor-muted py-4">
            <p>No Results</p>
          </div>
        ) : (
          rows.map((e) => <MemberRow key={e.key} entry={e} inOrg={inOrg} checked={selected.has(e.key)} onToggle={() => toggle(e.key)} onRemove={() => removeEntry(e).then(reload)} reload={reload} />)
        )}
      </div>
      {bulkRemove ? (
        <Dialog title="Confirm you want to remove access" onClose={() => setBulkRemove(false)}>
          <p>
            Once removed, these {plural(selected.size, 'member')} will no longer have direct access to this repository. However, they may still have access to this repository if they are a member of a team that is granted access.
          </p>
          {error ? <ErrorBox error={error} /> : null}
          <Button block variant="danger" disabled={busy} onClick={removeSelected}>
            Remove access
          </Button>
        </Dialog>
      ) : null}
    </div>
  );
}

/** `_permission_select.html.erb`: "Role: write" menu, with the save check / alert indicators. */
function RoleMenu({ title, role, onChange }: { title: string; role: RepoRole; onChange: (r: RepoRole) => Promise<unknown> }) {
  const [current, setCurrent] = useState(role);
  const [status, setStatus] = useState<'idle' | 'saving' | 'ok' | 'error'>('idle');
  const select = (r: RepoRole) => {
    const prev = current;
    setCurrent(r);
    setStatus('saving');
    onChange(r).then(
      () => setStatus('ok'),
      () => (setCurrent(prev), setStatus('error')),
    );
  };
  return (
    <div className="d-flex flex-items-center flex-justify-end">
      {status === 'ok' ? <CheckIcon className="fgColor-success" aria-label="Save successful" /> : null}
      {status === 'error' ? <AlertIcon className="fgColor-danger" aria-label="Something went wrong. Try again" /> : null}
      {status === 'saving' ? <Spinner size="small" /> : null}
      <ActionMenu>
        <ActionMenu.Button variant="invisible" trailingAction={TriangleDownIcon} aria-label={title}>
          Role: {ROLE_LABELS[current].toLowerCase()}
        </ActionMenu.Button>
        <ActionMenu.Overlay align="end" width="large">
          <ActionList selectionVariant="single" aria-label="Choose role">
            {ROLES.map((r) => (
              <ActionList.Item key={r} selected={r === current} onSelect={() => select(r)}>
                {ROLE_LABELS[r]}
                <ActionList.Description variant="block">{ROLE_DESCRIPTIONS[r]}</ActionList.Description>
              </ActionList.Item>
            ))}
          </ActionList>
        </ActionMenu.Overlay>
      </ActionMenu>
    </div>
  );
}

function MemberRow({ entry, inOrg, checked, onToggle, onRemove, reload }: { entry: AccessEntry; inOrg: boolean; checked: boolean; onToggle: () => void; onRemove: () => Promise<unknown>; reload: () => void }) {
  const { api } = useApi();
  const { loc, repo } = useCurrentRepo();
  const [confirm, setConfirm] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<unknown>(null);
  const remove = () => {
    setBusy(true);
    onRemove().then(
      () => setConfirm(false),
      (e: unknown) => (setError(e), setBusy(false)),
    );
  };
  const name = entry.kind === 'team' ? entry.team.name : entry.login;
  return (
    <div className={styles.row}>
      <Checkbox checked={checked} onChange={onToggle} aria-label={`${entry.kind === 'team' ? 'team' : 'user'} ${name}`} />
      {entry.kind === 'team' ? (
        <>
          <div className="mx-3">
            <span className={styles.teamAvatar}>
              <PeopleIcon />
            </span>
          </div>
          <div className="d-flex flex-column flex-auto col-6">
            <strong>{entry.team.name}</strong>
            <span className="f6 fgColor-muted">{plural(entry.team.members_count ?? 0, 'member')}</span>
          </div>
          <div className="col-3" />
        </>
      ) : entry.kind === 'invitation' && !entry.invitation.invitee ? (
        <>
          <MailIcon size={32} className="mx-3 fgColor-muted" />
          <div className="d-flex flex-column flex-auto col-6">
            <strong>{entry.login}</strong>
          </div>
        </>
      ) : (
        <>
          <div className="mx-3">
            <Link to={ownerPath(entry.login)}>
              <UserAvatar login={entry.login} src={entry.user.avatar_url} size={32} />
            </Link>
          </div>
          <div className="d-flex flex-column flex-auto col-6">
            <Link to={ownerPath(entry.login)} className={styles.name}>
              <strong>{entry.login}</strong>
            </Link>
            {entry.kind === 'invitation' ? (
              <div className="f6 fgColor-muted">Awaiting {entry.login}’s response</div>
            ) : (
              <span className="f6 fgColor-muted">
                {entry.user.name ? <>{entry.user.name} &bull; </> : null}
                {inOrg ? 'Outside ' : ''}Collaborator
              </span>
            )}
          </div>
          {entry.kind === 'invitation' ? (
            <div className="d-flex flex-items-center col-2">
              {entry.invitation.expired ? <span className="f6 fgColor-danger">Invite expired</span> : <span className="f6 fgColor-muted">Pending Invite</span>}
            </div>
          ) : (
            <div className="d-flex flex-items-center col-3 fgColor-muted" />
          )}
        </>
      )}
      <div className="col-3 d-flex flex-justify-end mr-2">
        {inOrg && entry.kind === 'user' ? (
          <RoleMenu title={`Change the role of ${entry.login}`} role={entry.role} onChange={(r) => addCollaborator(api, loc, entry.login, r)} />
        ) : inOrg && entry.kind === 'invitation' ? (
          <RoleMenu title={`Change the role of ${entry.login}`} role={entry.role} onChange={(r) => updateInvitation(api, loc, entry.invitation.id, roleToInvitation(r))} />
        ) : entry.kind === 'team' ? (
          <RoleMenu title={`Change the role of ${entry.team.name}`} role={entry.role} onChange={(r) => setTeamAccess(api, loc, entry.team.organization?.login ?? loc.owner, entry.team.slug, r).then(reload)} />
        ) : null}
      </div>
      <div className="d-flex flex-grow-0">
        <IconButton icon={TrashIcon} variant="default" className={styles.trash} aria-label={entry.kind === 'invitation' ? 'cancel invitation for user to access this repository' : 'remove user access to this repository'} onClick={() => setConfirm(true)} />
      </div>
      {confirm ? (
        <Dialog title={entry.kind === 'invitation' ? 'Confirm you want to remove this invitation' : 'Confirm you want to remove this member'} onClose={() => setConfirm(false)}>
          {entry.kind === 'invitation' ? (
            <p>
              Once canceled, <span className="text-bold">{entry.login}</span> will no longer be invited to access the <span className="text-bold">{repo.name}</span> repository.
            </p>
          ) : (
            <p>
              Once removed, <span className="text-bold">{name}</span> will no longer have direct access to this repository. However, they may still have access to this repository if they are a member of a team that is granted access.
            </p>
          )}
          {error ? <ErrorBox error={error} /> : null}
          <Button block variant="danger" className="mt-3" disabled={busy} onClick={remove}>
            {entry.kind === 'invitation' ? `Cancel ${entry.login}'s invitation` : `Remove ${name} from this repository`}
          </Button>
        </Dialog>
      ) : null}
    </div>
  );
}

/** NewAddAccessComponent (Primer::Alpha::Dialog size large) with the role list of RoleSelectionComponent. */
function AddAccessDialog({ type, inOrg, existing, repoName, onClose, onAdded }: { type: 'user' | 'team'; inOrg: boolean; existing: AccessData; repoName: string; onClose: () => void; onAdded: () => void }) {
  const { api } = useApi();
  const { loc } = useCurrentRepo();
  const [query, setQuery] = useState('');
  const [results, setResults] = useState<User[] | null>(null);
  const [searching, setSearching] = useState(false);
  const [picked, setPicked] = useState<User | null>(null);
  const [role, setRole] = useState<RepoRole>('push');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<unknown>(null);
  const taken = new Set([...existing.collaborators.map((c) => c.login), ...existing.invitations.map((i) => i.invitee?.login ?? '')]);

  useEffect(() => {
    const q = query.trim();
    if (type !== 'user' || q.length < 1) return setResults(null);
    let live = true;
    setSearching(true);
    const t = setTimeout(() => {
      searchUsers(api, q).then(
        (r) => live && (setResults(r), setSearching(false)),
        () => live && (setResults([{ login: q, id: 0 }]), setSearching(false)),
      );
    }, 250);
    return () => {
      live = false;
      clearTimeout(t);
    };
  }, [api, query, type]);

  const add = () => {
    if (!picked) return;
    setBusy(true);
    addCollaborator(api, loc, picked.login, inOrg ? role : 'push').then(onAdded, (e: unknown) => (setError(e), setBusy(false)));
  };
  const title = `${type === 'user' ? 'Add people' : 'Add teams'} to ${repoName}`;
  return (
    <Dialog title={title} width="large" onClose={onClose}>
      {type === 'team' ? (
        <NotAvailable>Adding teams needs the organization team endpoints, which this GitVault server does not provide yet.</NotAvailable>
      ) : !picked ? (
        <>
          <label htmlFor="add-access-member" className="d-block">
            {inOrg ? 'Search by username, full name, or email' : 'Search by username, full name, or email'}
          </label>
          <TextInput
            id="add-access-member"
            block
            autoFocus
            className="mt-1 mb-3"
            leadingVisual={SearchIcon}
            trailingVisual={searching ? <Spinner size="small" /> : undefined}
            placeholder="Find people"
            aria-label="Find people"
            autoComplete="off"
            value={query}
            onChange={(e) => setQuery(e.currentTarget.value)}
          />
          {results ? (
            results.length ? (
              <ActionList className="mb-2">
                {results.map((u) => (
                  <ActionList.Item key={u.login} disabled={taken.has(u.login)} onSelect={() => setPicked(u)}>
                    <ActionList.LeadingVisual>
                      <UserAvatar login={u.login} src={u.avatar_url} size={20} />
                    </ActionList.LeadingVisual>
                    {u.login}
                    {u.name ? <ActionList.Description>{u.name}</ActionList.Description> : null}
                    {taken.has(u.login) ? <ActionList.TrailingVisual>Already a collaborator</ActionList.TrailingVisual> : null}
                  </ActionList.Item>
                ))}
              </ActionList>
            ) : (
              <p className="fgColor-muted">No matching GitVault account found</p>
            )
          ) : null}
          <div className="d-flex flex-justify-end">
            <Button className="mr-2" onClick={onClose}>
              Cancel
            </Button>
            <Button variant="primary" disabled>
              Add to repository
            </Button>
          </div>
        </>
      ) : (
        <>
          <div className="py-3 px-1 d-flex flex-items-center">
            <UserAvatar login={picked.login} src={picked.avatar_url} size={32} />
            <div className="ml-2">
              <strong>{picked.login}</strong>
              {picked.name ? <div className="f6 fgColor-muted">{picked.name}</div> : null}
            </div>
            <PrimerLink as="button" className="ml-auto f6" onClick={() => setPicked(null)}>
              Change
            </PrimerLink>
          </div>
          {inOrg ? (
            <div className="mb-3">
              <div className="mb-2">
                <span className="text-bold fgColor-muted f6 ml-3">Choose a role</span>
              </div>
              <div className={styles.roleList} role="radiogroup" aria-label="Choose a role">
                {ROLES.map((r) => (
                  <label key={r} className={styles.roleRow}>
                    <span className="mr-3">
                      <Radio name="role" value={r} checked={role === r} onChange={() => setRole(r)} />
                    </span>
                    <div>
                      <div className="text-bold">{ROLE_LABELS[r]}</div>
                      <span className="f6 text-normal fgColor-muted">{ROLE_DESCRIPTIONS[r]}</span>
                    </div>
                  </label>
                ))}
              </div>
            </div>
          ) : null}
          {error ? <ErrorBox error={error} /> : null}
          <div className="d-flex flex-justify-end">
            <Button className="mr-2" onClick={onClose}>
              Cancel
            </Button>
            <Button variant="primary" disabled={busy} onClick={add}>
              Add {picked.login} to this repository
            </Button>
          </div>
        </>
      )}
    </Dialog>
  );
}

