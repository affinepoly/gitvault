import type { Icon } from '@primer/octicons-react';
import { createContext, use, useLayoutEffect, useMemo, useState, type ReactNode } from 'react';

/**
 * Header slots of the app frame. A page describes its context (breadcrumbs in the top bar) and
 * its local navigation (the tab bar under the top bar) with `useShellHeader`; the frame renders
 * them with the legacy ContextRegion and LocalNavigation components. See web/README.md.
 */
export interface Crumb {
  label: string;
  /** Router path (without `#`). Omit for a static crumb. */
  href?: string;
  /** As in the legacy `ContextCrumb.crumb_type`. */
  type?: 'user' | 'organization' | 'repository' | 'unknown';
}

export interface LocalNavTab {
  id: string;
  label: string;
  /** Router path (without `#`). */
  href: string;
  icon?: Icon;
  /** Counter shown after the label; null/undefined hides it. */
  count?: number | null;
  /** Rendered but not navigable (feature not served yet). */
  disabled?: boolean;
  /** Tooltip, e.g. why the tab is disabled. */
  tooltip?: string;
}

export interface ShellHeader {
  crumbs?: Crumb[];
  localNavigation?: LocalNavTab[];
  /** `id` of the current tab. */
  selectedTab?: string;
}

type Ctx = { header: ShellHeader; setHeader: (h: ShellHeader) => void };
const ShellCtx = createContext<Ctx>({ header: {}, setHeader: () => {} });

export function ShellProvider({ children }: { children: ReactNode }) {
  const [header, setHeader] = useState<ShellHeader>({});
  const value = useMemo(() => ({ header, setHeader }), [header]);
  return <ShellCtx value={value}>{children}</ShellCtx>;
}

export function useShellState(): ShellHeader {
  return use(ShellCtx).header;
}

/**
 * Set the top bar crumbs and local tabs while the calling component is mounted.
 * Pass a memoized object: the header is replaced whenever its identity changes.
 */
export function useShellHeader(header: ShellHeader): void {
  const { setHeader } = use(ShellCtx);
  useLayoutEffect(() => {
    setHeader(header);
    return () => setHeader({});
  }, [header, setHeader]);
}
