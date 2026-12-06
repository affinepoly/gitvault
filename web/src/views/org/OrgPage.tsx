/**
 * Organisation pages: overview (`/{org}`, `/orgs/{org}`), repositories
 * (`/orgs/{org}/repositories`), people and teams. The header and overview are
 * server-rendered in legacy (orgs/_header, orgs/show), so they are our own
 * markup with the legacy sizes; the repositories tab is the legacy
 * `OrgReposPage` layout with the imported `OrgSidebar` type links and
 * `ReposList`.
 */
import { websiteUrl } from '../../components/safe-url';
import { CheckIcon, LinkIcon, LocationIcon, MailIcon, PeopleIcon, RepoIcon, TableIcon } from '@primer/octicons-react';
import { Breadcrumbs, Button, Label, Spinner } from '@primer/react';
import { Blankslate } from '@primer/react/experimental';
import { useMemo } from 'react';
import { Link, useParams } from 'react-router-dom';
import { ApiError } from '../../api/client';

import { org as getOrg, orgMembers, orgRepos, orgTeam, orgTeams, teamMembers, type Organization } from '../../api/orgs';
import type { Repository } from '../../api/users';
import { useApi } from '../../app/ApiContext';
import { ErrorBox, useAsync } from '../../components/common';
import { getOrderedTypes, getTypeFromQuery, OrgSidebar, type TypeFilter } from '../../legacy/org-repos-list/components/OrgSidebar';
import { GitVaultAvatar } from '../../legacy/shims/avatar';
import { newRepoPath, orgPeoplePath, orgReposPath, userPath } from '../../legacy/shims/paths';
import { useShellHeader, type ShellHeader } from '../../shell/ShellContext';
import { LanguageCircle } from '../../legacy/repos-list/components/LanguageCircle';
import { languageColor } from '../shared/languages';
import { loadAll } from '../shared/load-all';
import { NotFoundBlankslate } from '../shared/NotFoundBlankslate';
import { PeopleList } from '../shared/PeopleList';
import { RepoCardGrid } from '../shared/RepoCard';
import { RepositoriesPanel, useListResults } from '../shared/RepositoriesPanel';
import styles from './OrgPage.module.css';
import { TeamsList } from './TeamsList';

export type OrgTab = 'overview' | 'repositories' | 'people' | 'teams';

const ORG_TYPES: TypeFilter[] = [
  { id: 'all', text: 'All' },
  { id: 'public', text: 'Public' },
  { id: 'private', text: 'Private' },
  { id: 'source', text: 'Sources' },
  { id: 'fork', text: 'Forks' },
  { id: 'archived', text: 'Archived' },
  { id: 'template', text: 'Templates' },
];

/** Route element for `/orgs/:org/*`. */
export function OrgRoute({ tab }: { tab: OrgTab }) {
  const { org = '', team } = useParams();
  return <OrgPage org={org} tab={tab} team={team} />;
}

export function OrgPage({ org, tab, team }: { org: string; tab: OrgTab; team?: string }) {
  const { api } = useApi();
  const state = useAsync(() => getOrg(api, org), [api, org]);
  if (state.status === 'loading') {
    return (
      <div className={styles.loading}>
        <Spinner />
      </div>
    );
  }
  if (state.status === 'error') return <NotFoundBlankslate error={state.error} what={org} />;
  return <OrgFrame org={state.data} tab={tab} team={team} />;
}

function OrgFrame({ org, tab, team }: { org: Organization; tab: OrgTab; team?: string }) {
  const base = `/orgs/${encodeURIComponent(org.login)}`;
  const header = useMemo<ShellHeader>(
    () => ({
      crumbs: [{ label: org.login, href: `/${encodeURIComponent(org.login)}`, type: 'organization' }],
      localNavigation: [
        { id: 'overview', label: 'Overview', href: `/${encodeURIComponent(org.login)}`, icon: TableIcon },
        { id: 'repositories', label: 'Repositories', href: `${base}/repositories`, icon: RepoIcon, count: org.public_repos + (org.total_private_repos ?? 0) },
        { id: 'people', label: 'People', href: `${base}/people`, icon: PeopleIcon, count: org.members_count ?? null },
        { id: 'teams', label: 'Teams', href: `${base}/teams`, icon: PeopleIcon },
      ],
      selectedTab: tab,
    }),
    [org, base, tab],
  );
  useShellHeader(header);
  document.title = tab === 'overview' ? `${org.name ?? org.login} · GitVault` : `${tab[0]!.toUpperCase()}${tab.slice(1)} · ${org.name ?? org.login} · GitVault`;

  return (
    <div>
      {tab === 'overview' ? <OrgHeader org={org} /> : null}
      <div className={styles.container}>
        {tab === 'overview' ? <Overview org={org} /> : null}
        {tab === 'repositories' ? <ReposTab org={org} /> : null}
        {tab === 'people' ? <PeopleTab org={org.login} /> : null}
        {tab === 'teams' ? team ? <TeamTab org={org.login} slug={team} /> : <TeamsTab org={org.login} /> : null}
      </div>
    </div>
  );
}

/** Legacy orgs/_header: 100px square avatar, 24px name, description and details row. */
function OrgHeader({ org }: { org: Organization }) {
  return (
    <header className={styles.header}>
      <div className={styles.headerInner}>
        <GitVaultAvatar src={org.avatar_url} size={100} square alt={`@${org.login}`} className={styles.headerAvatar} />
        <div className={styles.headerText}>
          <h1 className={styles.orgName}>{org.name ?? org.login}</h1>
          {org.description ? <p className={styles.orgDesc}>{org.description}</p> : null}
          <ul className={styles.orgDetails}>
            {org.followers ? (
              <li>
                <PeopleIcon />
                <span>
                  <strong>{org.followers.toLocaleString()}</strong> followers
                </span>
              </li>
            ) : null}
            {org.location ? (
              <li>
                <LocationIcon />
                <span>{org.location}</span>
              </li>
            ) : null}
            {org.blog ? (
              <li>
                <LinkIcon />
                {websiteUrl(org.blog) ? (
                  <a href={websiteUrl(org.blog) ?? undefined} rel="nofollow noreferrer" target="_blank">
                    {org.blog}
                  </a>
                ) : (
                  <span>{org.blog}</span>
                )}
              </li>
            ) : null}
            {org.email ? (
              <li>
                <MailIcon />
                <a href={`mailto:${org.email}`}>{org.email}</a>
              </li>
            ) : null}
            {org.is_verified ? (
              <li>
                <Label variant="success">
                  <CheckIcon size={12} className={styles.verifiedIcon} />
                  Verified
                </Label>
              </li>
            ) : null}
          </ul>
        </div>
      </div>
    </header>
  );
}

function topLanguages(repos: Repository[]): string[] {
  const counts = new Map<string, number>();
  for (const r of repos) if (r.language) counts.set(r.language, (counts.get(r.language) ?? 0) + 1);
  return [...counts.entries()].sort((a, b) => b[1] - a[1]).slice(0, 5).map(([l]) => l);
}

/** Legacy orgs/show: popular repositories, recent repositories; sidebar with people and top languages. */
function Overview({ org }: { org: Organization }) {
  const { api } = useApi();
  const repos = useAsync(() => loadAll((page, per_page) => orgRepos(api, org.login, { page, per_page, sort: 'pushed' })), [api, org.login]);
  const members = useAsync(() => orgMembers(api, org.login, { per_page: 30 }), [api, org.login]);
  const popular = repos.status === 'ok' ? [...repos.data].filter((r) => !r.archived).sort((a, b) => b.stargazers_count - a.stargazers_count).slice(0, 6) : [];
  const recent = repos.status === 'ok' ? repos.data.slice(0, 5) : [];
  return (
    <div className={styles.overview}>
      <div className={styles.overviewMain}>
        <h2 className={styles.sectionTitle}>Popular repositories</h2>
        {repos.status === 'loading' ? <Spinner size="small" /> : null}
        {repos.status === 'error' ? <ErrorBox error={repos.error} /> : null}
        {repos.status === 'ok' ? popular.length ? <RepoCardGrid repos={popular} /> : <p className={styles.muted}>This organization has no public repositories.</p> : null}

        {recent.length ? (
          <>
            <div className={styles.sectionRow}>
              <h2 className={styles.sectionTitle}>Repositories</h2>
              <Button as="a" href={newRepoPath({ org: org.login })} size="small" variant="primary" leadingVisual={RepoIcon}>
                New repository
              </Button>
            </div>
            <ul className={styles.recentList}>
              {recent.map((r) => (
                <li key={r.id} className={styles.recentRow}>
                  <a className={styles.recentName} href={`/${encodeURIComponent(r.owner.login)}/${encodeURIComponent(r.name)}`}>
                    {r.name}
                  </a>
                  <Label variant="secondary">{r.private ? 'Private' : 'Public'}</Label>
                  {r.description ? <p className={styles.recentDesc}>{r.description}</p> : null}
                </li>
              ))}
            </ul>
            <a className={styles.viewAll} href={orgReposPath({ org: org.login })}>
              View all repositories
            </a>
          </>
        ) : null}
      </div>
      <aside className={styles.overviewSide}>
        {members.status === 'ok' && members.data.length ? (
          <section className={styles.sideSection}>
            <h2 className={styles.sideTitle}>
              <a href={orgPeoplePath({ org: org.login })}>People</a>
            </h2>
            <div className={styles.avatars}>
              {members.data.map((m) => (
                <a key={m.id} href={userPath({ login: m.login })} aria-label={m.login} title={m.login}>
                  <GitVaultAvatar src={m.avatar_url} size={32} alt={`@${m.login}`} />
                </a>
              ))}
            </div>
            <a className={styles.viewAll} href={orgPeoplePath({ org: org.login })}>
              View all
            </a>
          </section>
        ) : null}
        {repos.status === 'ok' && topLanguages(repos.data).length ? (
          <section className={styles.sideSection}>
            <h2 className={styles.sideTitle}>Top languages</h2>
            <div className={styles.languages}>
              {topLanguages(repos.data).map((l) => (
                <span key={l} className={styles.language}>
                  <LanguageCircle color={languageColor(l)} />
                  {l}
                </span>
              ))}
            </div>
          </section>
        ) : null}
      </aside>
    </div>
  );
}

function ReposTab({ org }: { org: Organization }) {
  const { api } = useApi();
  const { fetchedQuery, fetchResults } = useListResults();
  const types = getOrderedTypes(ORG_TYPES, false);
  const type = getTypeFromQuery(fetchedQuery, types) || (fetchedQuery ? '' : 'all');
  const title = types.find((t) => t.id === type)?.text ?? 'All';
  return (
    <div className={styles.reposLayout}>
      <nav className={styles.reposSidebar} aria-label="Repository filters">
        <OrgSidebar type={type} types={types} onQueryChanged={(q) => fetchResults({ q })} />
      </nav>
      <div className={styles.reposContent}>
        <div className={styles.sectionRow}>
          <h1 className={styles.pageTitle}>{title}</h1>
          <Button as="a" href={newRepoPath({ org: org.login })} variant="primary">
            New repository
          </Button>
        </div>
        <RepositoriesPanel
          load={() => loadAll((page, per_page) => orgRepos(api, org.login, { page, per_page, sort: 'pushed' }))}
          deps={[api, org.login]}
          placeholder="Search repositories"
          emptyMessage={{ heading: 'This organization has no repositories.' }}
        />
      </div>
    </div>
  );
}

function PeopleTab({ org }: { org: string }) {
  const { api } = useApi();
  const state = useAsync(() => loadAll((page, per_page) => orgMembers(api, org, { page, per_page })), [api, org]);
  return (
    <>
      <h1 className={styles.pageTitle}>People</h1>
      {state.status === 'loading' ? <Spinner size="small" /> : null}
      {state.status === 'error' ? <ErrorBox error={state.error} /> : null}
      {state.status === 'ok' ? <PeopleList people={state.data} empty="This organization has no public members." /> : null}
    </>
  );
}

/**
 * One team (legacy orgs/teams/show: breadcrumb "Teams / {name}", the team name, privacy label,
 * description and parent team, then its members). Members need `GET …/teams/{slug}/members`;
 * a 404 shows a calm "not available yet".
 */
function TeamTab({ org, slug }: { org: string; slug: string }) {
  const { api } = useApi();
  const state = useAsync(async () => {
    const team = await orgTeam(api, org, slug);
    const members = await teamMembers(api, org, slug).catch((e: unknown) => {
      if (e instanceof ApiError && (e.status === 404 || e.status === 501)) return null;
      throw e;
    });
    return { team, members };
  }, [api, org, slug]);
  return (
    <>
      <Breadcrumbs className="mb-2">
        <Breadcrumbs.Item as={Link} to={`/orgs/${encodeURIComponent(org)}/teams`}>
          Teams
        </Breadcrumbs.Item>
        <Breadcrumbs.Item as={Link} to={`/orgs/${encodeURIComponent(org)}/teams/${encodeURIComponent(slug)}`} selected>
          {state.status === 'ok' ? state.data.team.name : slug}
        </Breadcrumbs.Item>
      </Breadcrumbs>
      {state.status === 'loading' ? <Spinner size="small" /> : null}
      {state.status === 'error' ? <ErrorBox error={state.error} /> : null}
      {state.status === 'ok' ? (
        <>
          <h1 className={styles.pageTitle}>
            {state.data.team.name}{' '}
            <Label variant="secondary">{state.data.team.privacy === 'secret' ? 'Secret' : 'Visible'}</Label>
          </h1>
          {state.data.team.description ? <p className="color-fg-muted">{state.data.team.description}</p> : null}
          {state.data.team.parent ? (
            <p className="color-fg-muted f6">
              Parent team:{' '}
              <Link to={`/orgs/${encodeURIComponent(org)}/teams/${encodeURIComponent(state.data.team.parent.slug)}`}>{state.data.team.parent.name}</Link>
            </p>
          ) : null}
          <h2 className="f4 mt-4 mb-2">Members</h2>
          {state.data.members ? (
            <PeopleList people={state.data.members} empty="This team has no members." />
          ) : (
            <Blankslate border>
              <Blankslate.Visual>
                <PeopleIcon size={24} />
              </Blankslate.Visual>
              <Blankslate.Heading>Team members are not available yet</Blankslate.Heading>
              <Blankslate.Description>This GitVault server does not serve the team member list yet.</Blankslate.Description>
            </Blankslate>
          )}
        </>
      ) : null}
    </>
  );
}

function TeamsTab({ org }: { org: string }) {
  const { api } = useApi();
  const state = useAsync(() => loadAll((page, per_page) => orgTeams(api, org, { page, per_page })), [api, org]);
  return (
    <>
      <h1 className={styles.pageTitle}>Teams</h1>
      {state.status === 'loading' ? <Spinner size="small" /> : null}
      {state.status === 'error' ? <ErrorBox error={state.error} /> : null}
      {state.status === 'ok' ? <TeamsList org={org} teams={state.data} /> : null}
    </>
  );
}
