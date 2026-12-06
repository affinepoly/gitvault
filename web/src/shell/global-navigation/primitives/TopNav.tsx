/*
 * Ported from the legacy frontend: packages/global-navigation/primitives/TopNav.tsx.
 * Changed: payload URLs, Copilot chat loading and the search-page auto-hide are dropped
 * (no backend for them); the slot layout, class names and CSS module are unchanged.
 */
import { Stack } from '@primer/react';
import { useSlots } from '@primer/react/experimental';
import { clsx } from 'clsx';
import { createContext, type PropsWithChildren, use, useMemo } from 'react';

import styles from './styles.module.css';

type TopNavConfigContextValue = {
  hasLocalNavigation: boolean;
  isSearchPage: boolean;
};

const TopNavConfigContext = createContext<TopNavConfigContextValue>({ hasLocalNavigation: false, isSearchPage: false });

export function TopNavProvider({ children, hasLocalNavigation, isSearchPage = false }: PropsWithChildren<{ hasLocalNavigation: boolean; isSearchPage?: boolean }>) {
  const value = useMemo(() => ({ hasLocalNavigation, isSearchPage }), [hasLocalNavigation, isSearchPage]);
  return <TopNavConfigContext value={value}>{children}</TopNavConfigContext>;
}

export function useTopNavConfig() {
  return use(TopNavConfigContext);
}

function TopNavComponent({ children, className }: PropsWithChildren<{ className?: string }>) {
  const [{ left, center, right, above }, rest] = useSlots(children, { left: Left, center: Center, right: Right, above: Above });
  return (
    <Stack as="header" className={clsx('GlobalNav', styles.appHeader, className)} role="banner" aria-label="Global navigation menu" gap="none">
      {above}
      <Stack direction="horizontal" align="center" justify="center">
        {left}
        {center}
        {right}
      </Stack>
      {rest}
    </Stack>
  );
}

function Left({ children }: PropsWithChildren) {
  const { hasLocalNavigation } = useTopNavConfig();
  return (
    <Stack data-testid="top-nav-left" direction="horizontal" className={clsx(styles.left, hasLocalNavigation && styles.withLocalNavigation)} gap="condensed" padding="normal">
      {children}
    </Stack>
  );
}

function Center({ children, className }: PropsWithChildren<{ className?: string }>) {
  const { hasLocalNavigation } = useTopNavConfig();
  return (
    <Stack data-testid="top-nav-center" direction="horizontal" gap="condensed" padding="normal" className={clsx(styles.center, hasLocalNavigation && styles.withLocalNavigation, className)}>
      {children}
    </Stack>
  );
}

function Right({ children }: PropsWithChildren) {
  const { hasLocalNavigation } = useTopNavConfig();
  return (
    <Stack
      data-testid="top-nav-right"
      direction="horizontal"
      align="center"
      gap="condensed"
      padding="normal"
      className={clsx(styles.right, hasLocalNavigation && styles.withLocalNavigation, styles.rightWithResponsiveCreateButton)}
    >
      {children}
    </Stack>
  );
}

function Above({ children }: PropsWithChildren) {
  return <>{children}</>;
}

/**
 * Structure of the top navigation bar: `TopNav.Above`, `TopNav.Left`, `TopNav.Center`, `TopNav.Right`;
 * other children (the local navigation tabs) render below the bar.
 */
export const TopNav = Object.assign(TopNavComponent, { Above, Left, Center, Right });
