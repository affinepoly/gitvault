/*
 * Ported from the legacy frontend: packages/global-navigation/bar/items/HeaderLogo.tsx.
 * Changed: the product mark is our neutral GitVault mark (same as the favicon); analytics dropped.
 */
import { IconButton } from '@primer/react';
import { Link } from 'react-router-dom';

import { GitVaultMark } from '../../../GitVaultMark';
import styles from './styles.module.css';

export function HeaderLogo({ href = '/' }: { href?: string }) {
  return <IconButton as={Link} to={href} variant="invisible" className={styles.appHeaderHome} icon={() => <GitVaultMark size={32} />} aria-label="Dashboard" />;
}
