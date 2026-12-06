/**
 * Rows of the access management table (legacy `direct_access_results`: users, pending
 * invitations and teams) and the "Type" filter / search of _filter_pulldown.erb and
 * _search_bar.html.erb, computed in the browser from the REST lists.
 */
import { collaboratorRole, invitationRole, type Collaborator, type Invitation, type RepoRole, type RepoTeam } from '../../../api/settings/repo';
import type { User } from '../../../api/types';

export type AccessEntry =
  | { kind: 'user'; key: string; login: string; user: Collaborator; role: RepoRole }
  | { kind: 'invitation'; key: string; login: string; user: User; invitation: Invitation; role: RepoRole }
  | { kind: 'team'; key: string; login: string; team: RepoTeam; role: RepoRole };

export type AccessFilter = 'all' | 'collaborators' | 'org_members' | 'outside_collaborators' | 'teams' | 'pending_invitations';

/** VALID_USER_REPO_FILTERS / VALID_ORG_REPO_FILTERS of ManagedAccessPageView. */
export const ACCESS_FILTERS = (inOrg: boolean): [AccessFilter, string][] =>
  inOrg
    ? [
        ['all', 'All'],
        ['org_members', 'Organization Members'],
        ['outside_collaborators', 'Outside Collaborators'],
        ['teams', 'Teams'],
        ['pending_invitations', 'Pending Invitations'],
      ]
    : [
        ['all', 'All'],
        ['collaborators', 'Collaborators'],
        ['pending_invitations', 'Pending Invitations'],
      ];

const teamRole = (p: string): RepoRole => ({ pull: 'pull', read: 'pull', triage: 'triage', push: 'push', write: 'push', maintain: 'maintain', admin: 'admin' } as Record<string, RepoRole>)[p] ?? 'pull';

/**
 * Users (without the owner of a personal repository, as the ERB skips it), then invitations, then
 * teams; each group sorted by name.
 */
export function accessEntries(d: { collaborators: Collaborator[]; invitations: Invitation[]; teams: RepoTeam[] }, owner: string, inOrg: boolean): AccessEntry[] {
  const by = (a: { login: string }, b: { login: string }) => a.login.localeCompare(b.login, undefined, { sensitivity: 'base' });
  const users: AccessEntry[] = d.collaborators
    .filter((c) => inOrg || c.login.toLowerCase() !== owner.toLowerCase())
    .map((c) => ({ kind: 'user' as const, key: `user-${c.id}-${c.login}`, login: c.login, user: c, role: collaboratorRole(c) }))
    .sort(by);
  const invites: AccessEntry[] = d.invitations
    .map((i) => ({
      kind: 'invitation' as const,
      key: `invitation-${i.id}`,
      login: i.invitee?.login ?? 'email invitation',
      user: i.invitee ?? { login: 'email invitation', id: 0 },
      invitation: i,
      role: invitationRole(i.permissions),
    }))
    .sort(by);
  const teams: AccessEntry[] = d.teams.map((t) => ({ kind: 'team' as const, key: `team-${t.id}`, login: t.slug, team: t, role: teamRole(t.permission) })).sort(by);
  return [...users, ...invites, ...teams];
}

export function filterEntries(entries: AccessEntry[], filter: AccessFilter, query: string): AccessEntry[] {
  const q = query.trim().toLowerCase();
  return entries.filter((e) => {
    switch (filter) {
      case 'collaborators':
      case 'outside_collaborators':
      case 'org_members':
        if (e.kind !== 'user') return false;
        break;
      case 'teams':
        if (e.kind !== 'team') return false;
        break;
      case 'pending_invitations':
        if (e.kind !== 'invitation') return false;
        break;
      default:
        break;
    }
    if (!q) return true;
    const hay = e.kind === 'team' ? [e.team.name, e.team.slug] : [e.login, e.user.name ?? ''];
    return hay.some((h) => h.toLowerCase().includes(q));
  });
}
