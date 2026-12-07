/**
 * Home dashboard (`/`), legacy `dashboard/index` layout: a left sidebar with
 * "Top repositories" (imported `DashboardRepositories`), the centre column with
 * the pull request and issue lists (imported `DashboardLists`) and the feed of
 * received events, and a right column with repositories to explore.
 *
 * Signed out, or while `GET /user` is not served, the previous start page
 * (`views/Home`) is shown instead, since the dashboard is per user.
 */
import { arr, hasOwner } from '../../api/shape';
import { RepoIcon } from '@primer/octicons-react';
import { Button, Heading, Spinner } from '@primer/react';
import { useEffect } from 'react';

import { receivedEvents } from '../../api/activity';
import { searchRepositories } from '../../api/search';
import { useApi } from '../../app/ApiContext';
import { ErrorBox, useAsync } from '../../components/common';
import { DashboardLists } from '../../legacy/dashboard-lists/DashboardLists';
import { DashboardRepositories } from '../../legacy/dashboard-repositories/DashboardRepositories';
import { LanguageCircle } from '../../legacy/repos-list/components/LanguageCircle';
import { GitVaultAvatar } from '../../legacy/shims/avatar';
import { newRepoPath, repositoryPath, userPath } from '../../legacy/shims/paths';
import { languageColor } from '../shared/languages';
import { Home } from '../Home';
import styles from './DashboardPage.module.css';
import { Feed } from './Feed';

export function DashboardPage() {
  const { signedIn, user } = useApi();
  if (!signedIn || !user) return <Home />;
  return <Dashboard login={user.login} avatarUrl={user.avatar_url} />;
}

function Dashboard({ login, avatarUrl }: { login: string; avatarUrl?: string }) {
  const { api } = useApi();
  const events = useAsync(() => receivedEvents(api, login, { per_page: 30 }), [api, login]);
  useEffect(() => {
    document.title = 'GitVault';
  }, []);

  return (
    <div className={styles.layout}>
      <aside className={styles.sidebar} aria-label="Account">
        {/* Legacy dashboard context switcher row: the signed-in account and "New". */}
        <div className="d-flex flex-items-center flex-justify-between px-3 pt-3 pb-1">
          <a className={`d-flex flex-items-center ${styles.account}`} href={userPath({ login })}>
            <GitVaultAvatar src={avatarUrl ?? ''} size={20} className="mr-2" alt="" />
            {login}
          </a>
          <Button as="a" href={newRepoPath()} variant="primary" size="small" leadingVisual={RepoIcon}>
            New
          </Button>
        </div>
        <DashboardRepositories />
      </aside>

      <div className={styles.main}>
        <Heading as="h1" className={`${styles.title} f3 text-normal`}>
          Home
        </Heading>
        <DashboardLists userDisplayLogin={login} />
        <section aria-labelledby="dashboard-feed-heading" className="mt-2">
          <h2 id="dashboard-feed-heading" className="f4 text-normal mb-1">
            Feed
          </h2>
          {events.status === 'loading' ? (
            <div className="d-flex flex-justify-center py-6">
              <Spinner size="medium" />
            </div>
          ) : events.status === 'error' ? (
            <ErrorBox error={events.error} />
          ) : (
            <Feed events={events.data} />
          )}
        </section>
      </div>

      <aside className={styles.aside} aria-label="Explore">
        <ExploreRepositories />
      </aside>
    </div>
  );
}

/** Right column: popular repositories (legacy "Explore repositories" module). */
function ExploreRepositories() {
  const { api } = useApi();
  const repos = useAsync(() => searchRepositories(api, 'stars:>10', { sort: 'stars', order: 'desc', per_page: 4 }), [api]);
  return (
    <div className={styles.card}>
      <h2 className="f5 text-semibold mb-3">Explore repositories</h2>
      {repos.status === 'loading' ? <Spinner size="small" /> : null}
      {repos.status === 'error' ? <p className="color-fg-muted f6 m-0">Repository search is not available.</p> : null}
      {repos.status === 'ok'
        ? arr(repos.data.items).filter(hasOwner).map((r) => (
            <div key={r.id} className={styles.exploreItem}>
              <div className="d-flex flex-items-center">
                <GitVaultAvatar src={r.owner.avatar_url} size={16} square={r.owner.type === 'Organization'} className="mr-2" alt="" />
                <a className={`${styles.link} f6`} href={repositoryPath({ owner: r.owner.login, repo: r.name })}>
                  {r.full_name}
                </a>
              </div>
              {r.description ? <p className="color-fg-muted f6 my-1">{r.description}</p> : null}
              <div className="f6 color-fg-muted d-flex flex-items-center gap-3">
                <span>★ {r.stargazers_count.toLocaleString()}</span>
                {r.language ? (
                  <span className={styles.language}>
                    <LanguageCircle color={languageColor(r.language)} />
                    {r.language}
                  </span>
                ) : null}
              </div>
            </div>
          ))
        : null}
    </div>
  );
}
