/*
 * Ported from the legacy frontend: packages/repos-file-tree-view/components/SearchButton.tsx
 * (+ SearchButton.module.css, unchanged).
 * Changed: `CommandIconButton commandId="global-navigation:search"` becomes a Primer IconButton
 * that opens the header's quick search the same way its `/` shortcut does (we have no command
 * registry).
 */
import { SearchIcon } from '@primer/octicons-react';
import { IconButton } from '@primer/react';
import { clsx } from 'clsx';

import styles from './SearchButton.module.css';

const openGlobalSearch = () => document.dispatchEvent(new KeyboardEvent('keydown', { key: '/', bubbles: true }));

export default function SearchButton({ className, onClick }: { className?: string; onClick?: () => void }) {
  return (
    <IconButton
      aria-label="Search this repository"
      tooltipDirection="nw"
      icon={SearchIcon}
      size="medium"
      className={clsx(styles.IconButton, className)}
      onClick={() => {
        onClick?.();
        openGlobalSearch();
      }}
    />
  );
}
