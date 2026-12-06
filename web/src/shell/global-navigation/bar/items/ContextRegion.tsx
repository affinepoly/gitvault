/*
 * Ported from the legacy frontend: packages/global-navigation/bar/items/ContextRegion.tsx.
 * Changed: crumbs come from the shell context (`useShellHeader`) instead of the imperative
 * pushCrumb/popCrumb handle; the repository picker crumb is not ported (needs a repository search API).
 */
import { Breadcrumbs } from '@primer/react';
import { clsx } from 'clsx';
import { Link } from 'react-router-dom';

import type { Crumb } from '../../../ShellContext';
import { useTopNavConfig } from '../../primitives/TopNav';
import styles from './styles.module.css';

export function ContextRegion({ crumbs }: { crumbs?: Crumb[] }) {
  const { isSearchPage } = useTopNavConfig();
  if (!crumbs || crumbs.length === 0 || isSearchPage) return null;
  return (
    <Breadcrumbs className={styles.contextRegion} overflow="menu">
      {crumbs.map((crumb, index) => {
        const isLast = index === crumbs.length - 1;
        return crumb.href ? (
          <Breadcrumbs.Item key={crumb.href} as={Link} to={crumb.href} className={styles.contextCrumb}>
            <span className={isLast ? styles.contextCrumbLast : ''}>{crumb.label}</span>
          </Breadcrumbs.Item>
        ) : (
          <Breadcrumbs.Item key={crumb.label} as="span" className={clsx(styles.contextCrumb, styles.contextCrumbStatic)}>
            <span className={isLast ? styles.contextCrumbLast : ''}>{crumb.label}</span>
          </Breadcrumbs.Item>
        );
      })}
    </Breadcrumbs>
  );
}
