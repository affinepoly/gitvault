/*
 * Ported from the legacy frontend: packages/global-navigation/bar/LocalNavigation.tsx (+ LocalNavigation.module.css, unchanged).
 * Changed: tabs come from the shell context; the active tab is the `selectedTab` id or, failing that,
 * the longest tab path that prefixes the current route (the legacy fallback). Live count updates
 * (Alive), Turbo attributes and the tab popover are not ported.
 */
import { Tooltip, UnderlineNav } from '@primer/react';
import { Link, useLocation } from 'react-router-dom';

import type { LocalNavTab, ShellHeader } from '../../ShellContext';
import styles from './LocalNavigation.module.css';

export function findActiveTab(tabs: LocalNavTab[], selected: string | undefined, path: string): LocalNavTab | undefined {
  if (selected) {
    const t = tabs.find((tab) => tab.id === selected);
    if (t) return t;
  }
  const p = path.toLowerCase();
  const hrefPath = (tab: LocalNavTab) => tab.href.toLowerCase().split('?')[0] ?? '';
  return tabs
    .filter((tab) => p === hrefPath(tab) || p.startsWith(`${hrefPath(tab)}/`))
    .sort((a, b) => hrefPath(b).length - hrefPath(a).length)[0];
}

/** Legacy formatNavigationTabCount: hide zero/absent, abbreviate thousands. */
export function formatCount(n: number | null | undefined): string | undefined {
  if (n == null) return undefined;
  if (n >= 1000) return `${(n / 1000).toFixed(n >= 10000 ? 0 : 1).replace(/\.0$/, '')}k`;
  return String(n);
}

export function LocalNavigation({ localNavigation, selectedTab, crumbs }: ShellHeader) {
  const { pathname } = useLocation();
  if (!localNavigation?.length) return null;
  const active = findActiveTab(localNavigation, selectedTab, pathname);
  const last = crumbs?.[crumbs.length - 1]?.type;
  const label = last === 'repository' ? 'Repository' : last === 'organization' ? 'Organization' : last === 'user' ? 'User' : 'Local';
  return (
    <UnderlineNav key={localNavigation.map((t) => t.id).join('-')} aria-label={label} className={styles.LocalNavigation}>
      {localNavigation.map((tab) => {
        const Icon = tab.icon;
        const item = (
          <UnderlineNav.Item
            key={tab.id}
            as={Link}
            to={tab.href}
            leadingVisual={Icon ? <Icon /> : undefined}
            aria-current={active?.id === tab.id ? 'page' : undefined}
            data-tab-item={tab.id}
            counter={formatCount(tab.count)}
          >
            {tab.label}
          </UnderlineNav.Item>
        );
        return tab.tooltip ? (
          <Tooltip key={tab.id} text={tab.tooltip} type="description" direction="s">
            {item}
          </Tooltip>
        ) : (
          item
        );
      })}
    </UnderlineNav>
  );
}
