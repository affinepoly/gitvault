/*
 * Ported from the legacy frontend: packages/global-navigation/bar/items/Search.tsx (+ Search.module.css, unchanged).
 * Changed: the QuickSearch overlay (blackbird suggestions) is replaced by a small dialog with one
 * input that opens `#/search?q=`; the search page itself is registered by the search feature.
 * The `/` shortcut opens it, as in the legacy app.
 */
import { SearchIcon } from '@primer/octicons-react';
import { ButtonGroup, Dialog, TextInput } from '@primer/react';
import { clsx } from 'clsx';
import { useEffect, useRef, useState } from 'react';
import { useNavigate } from 'react-router-dom';

import { NavButtonItem } from '../../primitives/NavItemLink';
import styles from './Search.module.css';

const isTyping = (t: EventTarget | null) =>
  t instanceof HTMLElement && (t.isContentEditable || ['INPUT', 'TEXTAREA', 'SELECT'].includes(t.tagName));

export function Search() {
  const [open, setOpen] = useState(false);
  const [query, setQuery] = useState('');
  const navigate = useNavigate();
  const returnRef = useRef<HTMLButtonElement>(null);
  const label = 'Open quick search dialog, type / to search';

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === '/' && !e.metaKey && !e.ctrlKey && !e.altKey && !isTyping(e.target)) {
        e.preventDefault();
        setOpen(true);
      }
    };
    document.addEventListener('keydown', onKey);
    return () => document.removeEventListener('keydown', onKey);
  }, []);

  return (
    <>
      <ButtonGroup className={styles.searchButtonGroup}>
        <NavButtonItem
          ref={returnRef}
          className={styles.searchButton}
          onClick={() => setOpen(true)}
          icon={SearchIcon}
          aria-label={label}
          aria-haspopup="dialog"
          aria-expanded={open}
          linkText={
            <span className={clsx(styles.placeholder, styles.text, styles.value)}>
              Type <kbd className={styles.kbd}>/</kbd> to search
            </span>
          }
        />
      </ButtonGroup>
      <NavButtonItem icon={SearchIcon} aria-label={label} onClick={() => setOpen(true)} className={styles.smallSearchButton} />
      {open ? (
        <Dialog title="Search" onClose={() => setOpen(false)} returnFocusRef={returnRef} width="large" position="center">
          <form
            role="search"
            onSubmit={(e) => {
              e.preventDefault();
              const q = query.trim();
              if (!q) return;
              setOpen(false);
              void navigate(`/search?q=${encodeURIComponent(q)}`);
            }}
          >
            <TextInput
              autoFocus
              block
              leadingVisual={SearchIcon}
              aria-label="Search or jump to"
              placeholder="Search or jump to…"
              value={query}
              onChange={(e) => setQuery(e.target.value)}
            />
          </form>
        </Dialog>
      ) : null}
    </>
  );
}
