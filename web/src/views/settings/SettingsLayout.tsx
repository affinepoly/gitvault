/**
 * Repository settings frame, from /work/decoded/app/views/edit_repositories/_edit.html.erb:
 * `container-xl px-3 px-md-4 px-lg-5 mt-4`, then Primer::Alpha::Layout (gutter spacious,
 * stacking breakpoint sm) with a narrow sidebar holding the settings NavList
 * (navigation/_edit_repository.html.erb, see settings-nav.ts) and the page in the main column.
 *
 * Changes: Primer React NavList replaces the Primer ViewComponent NavList; the Layout grid is a
 * CSS module (the global `.Layout` classes were removed from @primer/css 22).
 */
import { NavList } from '@primer/react';
import { Fragment, useEffect, useMemo } from 'react';
import { Link, Outlet, useLocation } from 'react-router-dom';

import { useCurrentRepo } from '../../repos/RepoContext';
import { selectedSettingsItem, settingsNav, settingsSubPath, type SettingsNavItem } from './settings-nav';
import styles from './SettingsLayout.module.css';

export function SettingsLayout() {
  const { loc, repo } = useCurrentRepo();
  const { pathname } = useLocation();
  const groups = useMemo(() => settingsNav(loc, repo), [loc, repo]);
  const sub = settingsSubPath(pathname, loc);
  const selected = selectedSettingsItem(groups, sub);

  useEffect(() => {
    document.title = `Settings · ${repo.full_name} · GitVault`;
  }, [repo.full_name]);

  const item = (it: SettingsNavItem) => {
    if (it.children) {
      const open = it.children.some((c) => c.id === selected);
      return (
        <NavList.Item key={it.id} defaultOpen={open}>
          {it.icon ? (
            <NavList.LeadingVisual>
              <it.icon />
            </NavList.LeadingVisual>
          ) : null}
          {it.label}
          <NavList.SubNav>
            {it.children.map((c) => (
              <NavList.Item key={c.id} as={Link} to={c.href ?? ''} aria-current={c.id === selected ? 'page' : undefined}>
                {c.label}
              </NavList.Item>
            ))}
          </NavList.SubNav>
        </NavList.Item>
      );
    }
    return (
      <NavList.Item key={it.id} as={Link} to={it.href ?? ''} aria-current={it.id === selected ? 'page' : undefined}>
        {it.icon ? (
          <NavList.LeadingVisual>
            <it.icon />
          </NavList.LeadingVisual>
        ) : null}
        {it.label}
      </NavList.Item>
    );
  };

  return (
    <div className="clearfix container-xl px-3 px-md-4 px-lg-5 mt-4">
      <h1 className="sr-only">Settings: {repo.full_name}</h1>
      <div className={styles.layout}>
        <div className={styles.sidebar}>
          <NavList aria-label="General settings">
            {groups.map((g, i) =>
              g.title ? (
                <NavList.Group key={g.title} title={g.title}>
                  {g.items.map(item)}
                </NavList.Group>
              ) : (
                <Fragment key={i}>{g.items.map(item)}</Fragment>
              ),
            )}
          </NavList>
        </div>
        <div className={styles.main}>
          <Outlet />
        </div>
      </div>
    </div>
  );
}
