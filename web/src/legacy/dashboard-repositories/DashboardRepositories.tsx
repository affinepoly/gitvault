// Legacy source: packages/dashboard-repositories/DashboardRepositories.tsx (ported). Same paging
// (10 items, then 90 more, at most 2 pages) and states; data comes from REST `GET /user/repos`
// (sorted by last push, as the legacy "Top repositories") instead of `/_side-panels/global.json`.
import { hasOwner } from '../../api/shape';
import { NavList, Spinner } from '@primer/react';
import { useCallback, useEffect, useState } from 'react';

import { useApi } from '../../app/ApiContext';
import { viewerRepos, type Repository } from '../../api/users';
import { repositoryPath } from '../shims/paths';
import styles from './DashboardRepositories.module.css';
import { TopRepos, type DynamicSidePanelItem } from './dynamic-content/DynamicSidePanelItems';

// initially show 10 items
const INITIAL_ITEMS_PER_PAGE = 10;
// then load an additional 90 items
const ITEMS_PER_PAGE = 90;
// only allow the show more button to be pressed once
const MAX_PAGES = 2;

const toItem = (r: Repository): DynamicSidePanelItem => ({
  id: r.id,
  value: r.full_name,
  url: repositoryPath({ owner: r.owner.login, repo: r.name }),
  avatar_url: r.owner.avatar_url,
});

export const DashboardRepositories = () => {
  const { api } = useApi();
  const [state, setState] = useState<{ isLoading: boolean; isError: boolean; repositories: DynamicSidePanelItem[] }>({ isLoading: true, isError: false, repositories: [] });

  useEffect(() => {
    let live = true;
    viewerRepos(api, { sort: 'pushed', per_page: INITIAL_ITEMS_PER_PAGE }).then(
      (repos) => live && setState({ isLoading: false, isError: false, repositories: repos.filter(hasOwner).map(toItem) }),
      () => live && setState({ isLoading: false, isError: true, repositories: [] }),
    );
    return () => {
      live = false;
    };
  }, [api]);

  const load = useCallback(
    (page: number, perPage: number) => viewerRepos(api, { sort: 'pushed', page, per_page: Math.min(perPage, 100) }).then((rs) => rs.filter(hasOwner).map(toItem)),
    [api],
  );
  const search = useCallback(
    (term: string, limit: number) =>
      viewerRepos(api, { sort: 'pushed', per_page: 100 }).then((rs) =>
        rs
          .filter((r) => r.full_name.toLowerCase().includes(term.toLowerCase()))
          .slice(0, limit)
          .filter(hasOwner).map(toItem),
      ),
    [api],
  );

  if (!state.isError && state.isLoading) {
    return (
      <div className={`d-flex flex-justify-center width-full tmp-my-3 ${styles.delayLoader}`} data-testid="dashboard-repositories-loading" aria-live="polite" aria-busy="true">
        <Spinner size="small" />
      </div>
    );
  }

  return (
    <NavList data-testid="dashboard-repositories" aria-label="Top repositories">
      {state.isError ? (
        <NavList.Item data-testid="dashboard-repositories-error">Error loading repositories</NavList.Item>
      ) : state.repositories.length === 0 ? (
        <NavList.Item data-testid="dashboard-repositories-empty">No repositories found</NavList.Item>
      ) : (
        <TopRepos load={load} search={search} initialItems={state.repositories} itemsPerPage={ITEMS_PER_PAGE} initialItemsPerPage={INITIAL_ITEMS_PER_PAGE} maxPages={MAX_PAGES} />
      )}
    </NavList>
  );
};
