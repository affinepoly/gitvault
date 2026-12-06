/*
 * Ported from the legacy frontend: packages/global-navigation/bar/GlobalNavBar.tsx (+ GlobalNavBar.module.css, unchanged).
 * Kept: TopNav slots (logo | context crumbs + search | create menu, link items, user menu) and
 * the local navigation row. Changed: the side nav menu, Copilot/agents items, notifications
 * indicator, enterprise and transactional banners are dropped; data comes from the shell context
 * and nav-items.ts instead of a server payload.
 */
import { BellIcon } from '@primer/octicons-react';
import { Button, Stack } from '@primer/react';
import { clsx } from 'clsx';
import { Link } from 'react-router-dom';

import { GlobalCreateMenu } from '../../global-create-menu/GlobalCreateMenu';
import { globalNavLinks, withLogin } from '../../nav-items';
import { useShellState } from '../../ShellContext';
import { ItemDivider, NavLinkItem } from '../primitives/NavItemLink';
import { TopNav, TopNavProvider } from '../primitives/TopNav';
import { GlobalNavUserMenu, type UserMenuOwner } from '../user-menu/GlobalNavUserMenu';
import styles from './GlobalNavBar.module.css';
import { ContextRegion } from './items/ContextRegion';
import { HeaderLogo } from './items/HeaderLogo';
import { Search } from './items/Search';
import { LocalNavigation } from './LocalNavigation';
import { useLoginPath } from '../../../app/useLoginPath';

export interface GlobalNavBarProps {
  /** Identity for the user menu; null when signed out. */
  owner: UserMenuOwner | null;
  onSignOut: () => void;
}

export function GlobalNavBar({ owner, onSignOut }: GlobalNavBarProps) {
  const loginHere = useLoginPath();
  const header = useShellState();
  const hasLocalNavigation = !!header.localNavigation?.length;
  return (
    <TopNavProvider hasLocalNavigation={hasLocalNavigation}>
      <TopNav>
        <TopNav.Left>
          <HeaderLogo />
        </TopNav.Left>
        <TopNav.Center className={clsx(!header.crumbs?.length && styles.noBreadcrumbs)}>
          <ContextRegion crumbs={header.crumbs} />
          <Search />
        </TopNav.Center>
        <TopNav.Right>
          {owner ? (
            <>
              <Stack data-testid="top-bar-actions" direction="horizontal" align="center" gap="condensed" padding="none">
                <ItemDivider />
                <GlobalCreateMenu className="hide-sm" />
                <Stack direction="horizontal" align="center" gap="condensed" padding="none" className="hide-sm hide-md">
                  {globalNavLinks
                    .filter((item) => owner.login || !item.href.includes('{login}'))
                    .map((item) => (
                      <NavLinkItem key={item.key} href={withLogin(item.href, owner.login)} icon={item.icon} aria-label={item.label} />
                    ))}
                </Stack>
              </Stack>
              <NavLinkItem href="/notifications" icon={BellIcon} aria-label="You have no unread notifications" />
              <GlobalNavUserMenu owner={owner} onSignOut={onSignOut} />
            </>
          ) : (
            <Button as={Link} to={loginHere} variant="default">
              Sign in
            </Button>
          )}
        </TopNav.Right>
        {hasLocalNavigation ? <LocalNavigation {...header} /> : null}
      </TopNav>
    </TopNavProvider>
  );
}
