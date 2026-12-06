/**
 * User profile (`#/{login}`, tabs by `?tab=`: overview, repositories, stars,
 * followers, following). Legacy renders the profile on the server
 * (`users/show`, vcard partials; only `profile-reference` and the profile
 * bundle CSS are in the dump), so the frame is our own code reproducing the
 * legacy layout: a 296px sidebar with avatar, names, bio, follow counts,
 * details and organisations, and the tab content on the right. The repository
 * list is the imported legacy `ReposList`; the owner's tabs go in the app
 * frame's local navigation (`useShellHeader`).
 *
 * `OwnerPage` decides between this page and the organisation overview from
 * the `type` of `GET /users/{login}`.
 */
import { BookIcon, PeopleIcon, RepoIcon, StarIcon } from '@primer/octicons-react';
import { Spinner } from '@primer/react';
import { useMemo } from 'react';
import { useParams, useSearchParams } from 'react-router-dom';

import { userPublicEvents } from '../../api/activity';
import { followers, following, user as getUser, userRepos, userStarred, type User } from '../../api/users';
import { useApi } from '../../app/ApiContext';
import { ErrorBox, useAsync } from '../../components/common';
import { useShellHeader, type ShellHeader } from '../../shell/ShellContext';
import { FeedItem } from '../dashboard/Feed';
import { OrgPage } from '../org/OrgPage';
import { loadAll } from '../shared/load-all';
import { NotFoundBlankslate } from '../shared/NotFoundBlankslate';
import { PeopleList } from '../shared/PeopleList';
import { RepoCardGrid } from '../shared/RepoCard';
import { RepositoriesPanel } from '../shared/RepositoriesPanel';
import { matchesType } from '../shared/repository-item';
import { TypeFilterMenu, USER_REPO_TYPES } from '../shared/TypeFilterMenu';
import styles from './ProfilePage.module.css';
import { ProfileSidebar } from './ProfileSidebar';

export type ProfileTab = 'overview' | 'repositories' | 'stars' | 'followers' | 'following';

/** `#/{login}`: a user profile or, for an organisation login, the organisation page. */
export function OwnerPage() {
  const { owner = '' } = useParams();
  const { api } = useApi();
  const state = useAsync(() => getUser(api, owner), [api, owner]);
  if (state.status === 'loading') {
    return (
      <div className="d-flex flex-justify-center py-6">
        <Spinner />
      </div>
    );
  }
  if (state.status === 'error') return <NotFoundBlankslate error={state.error} what={owner} />;
  if (state.data.type === 'Organization') return <OrgPage org={state.data.login} tab="overview" />;
  return <ProfilePage user={state.data} />;
}

function ProfilePage({ user }: { user: User }) {
  const [params] = useSearchParams();
  const raw = params.get('tab');
  const tab: ProfileTab = raw === 'repositories' || raw === 'stars' || raw === 'followers' || raw === 'following' ? raw : 'overview';
  const { api, user: viewer } = useApi();
  const stars = useAsync(() => loadAll((page, per_page) => userStarred(api, user.login, { page, per_page }), 3), [api, user.login]);

  const header = useMemo<ShellHeader>(
    () => ({
      crumbs: [{ label: user.login, href: `/${encodeURIComponent(user.login)}`, type: 'user' }],
      localNavigation: [
        { id: 'overview', label: 'Overview', href: `/${encodeURIComponent(user.login)}`, icon: BookIcon },
        { id: 'repositories', label: 'Repositories', href: `/${encodeURIComponent(user.login)}?tab=repositories`, icon: RepoIcon, count: user.public_repos + (user.total_private_repos ?? 0) },
        { id: 'stars', label: 'Stars', href: `/${encodeURIComponent(user.login)}?tab=stars`, icon: StarIcon, count: stars.status === 'ok' ? stars.data.length : null },
      ],
      selectedTab: tab === 'followers' || tab === 'following' ? 'overview' : tab,
    }),
    [user, tab, stars],
  );
  useShellHeader(header);

  const title = user.name ? `${user.login} (${user.name})` : user.login;
  document.title = tab === 'overview' ? `${title} · GitVault` : `${user.login} (${user.name ?? user.login}) / ${tab[0]!.toUpperCase()}${tab.slice(1)} · GitVault`;

  return (
    <div className={styles.container}>
      <div className={styles.layout}>
        <ProfileSidebar user={user} isViewer={viewer?.login === user.login} />
        <div className={styles.main}>
          {tab === 'overview' ? <Overview user={user} /> : null}
          {tab === 'repositories' ? <ReposTab login={user.login} isViewer={viewer?.login === user.login} /> : null}
          {tab === 'stars' ? <StarsTab login={user.login} /> : null}
          {tab === 'followers' ? <FollowTab login={user.login} kind="followers" /> : null}
          {tab === 'following' ? <FollowTab login={user.login} kind="following" /> : null}
        </div>
      </div>
    </div>
  );
}

function Overview({ user }: { user: User }) {
  const { api } = useApi();
  const repos = useAsync(() => userRepos(api, user.login, { sort: 'pushed', per_page: 100 }), [api, user.login]);
  const events = useAsync(() => userPublicEvents(api, user.login, { per_page: 10 }), [api, user.login]);
  const popular = repos.status === 'ok' ? [...repos.data].filter((r) => !r.fork && !r.private).sort((a, b) => b.stargazers_count - a.stargazers_count).slice(0, 6) : [];
  return (
    <>
      <h2 className={styles.sectionTitle}>Popular repositories</h2>
      {repos.status === 'loading' ? <Spinner size="small" /> : null}
      {repos.status === 'error' ? <ErrorBox error={repos.error} /> : null}
      {repos.status === 'ok' ? popular.length ? <RepoCardGrid repos={popular} /> : <p className={styles.muted}>{user.login} doesn’t have any public repositories yet.</p> : null}

      <h2 className={styles.sectionTitle}>Recent activity</h2>
      {events.status === 'loading' ? <Spinner size="small" /> : null}
      {events.status === 'error' ? <ErrorBox error={events.error} /> : null}
      {events.status === 'ok' ? (
        events.data.length ? (
          <div className={styles.activity}>
            {events.data.map((e) => (
              <FeedItem key={e.id} event={e} />
            ))}
          </div>
        ) : (
          <p className={styles.muted}>{user.login} has no activity yet for this period.</p>
        )
      ) : null}
    </>
  );
}

function ReposTab({ login, isViewer }: { login: string; isViewer: boolean }) {
  const { api } = useApi();
  const [params, setParams] = useSearchParams();
  const type = params.get('type') ?? 'all';
  const preFilter = useMemo(() => (type === 'all' ? undefined : (r: Parameters<typeof matchesType>[0]) => matchesType(r, type)), [type]);
  return (
    <RepositoriesPanel
      load={() => loadAll((page, per_page) => userRepos(api, login, { page, per_page, type: 'owner' }))}
      deps={[api, login]}
      preFilter={preFilter}
      filters={() => (
        <TypeFilterMenu
          types={USER_REPO_TYPES}
          selected={type}
          onSelect={(t) => {
            const next = new URLSearchParams(params);
            if (t === 'all') next.delete('type');
            else next.set('type', t);
            next.delete('page');
            setParams(next);
          }}
        />
      )}
      emptyMessage={{ heading: isViewer ? 'You don’t have any repositories yet.' : `${login} doesn’t have any public repositories yet.` }}
    />
  );
}

function StarsTab({ login }: { login: string }) {
  const { api } = useApi();
  return (
    <>
      <h2 className={styles.sectionTitle}>Stars</h2>
      <RepositoriesPanel
        load={() => loadAll((page, per_page) => userStarred(api, login, { page, per_page }))}
        deps={[api, login]}
        showNameWithOwner
        placeholder="Search stars"
        emptyMessage={{ heading: `${login} hasn’t starred any repositories yet.` }}
      />
    </>
  );
}

function FollowTab({ login, kind }: { login: string; kind: 'followers' | 'following' }) {
  const { api } = useApi();
  const state = useAsync(() => (kind === 'followers' ? followers(api, login, { per_page: 50 }) : following(api, login, { per_page: 50 })), [api, login, kind]);
  return (
    <>
      <h2 className={styles.sectionTitle}>
        <PeopleIcon className="mr-2" />
        {kind === 'followers' ? 'Followers' : 'Following'}
      </h2>
      {state.status === 'loading' ? <Spinner size="small" /> : null}
      {state.status === 'error' ? <ErrorBox error={state.error} /> : null}
      {state.status === 'ok' ? <PeopleList people={state.data} empty={kind === 'followers' ? `${login} doesn’t have any followers yet.` : `${login} isn’t following anybody.`} /> : null}
    </>
  );
}

