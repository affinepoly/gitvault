/*
 * Ported from the legacy frontend: packages/repos-file-tree-view/hooks/use-tree-pane.tsx
 * (+ use-tree-pane.module.css, unchanged).
 * Changed: the expanded preference is kept in localStorage (`fileTreeExpanded`) instead of the
 * user setting / cookie; there is no symbol or Copilot panel, so the open-panel refs are gone and
 * the tree collapses below ScreenSize.xlarge only. `?search=1` opens the tree at every width
 * (legacy: below ScreenSize.large only), so the overview's "Go to file" lands in the filter.
 * Primer `Heading` is a plain h2; analytics and the first-visit indicator class are dropped.
 */
import { useCallback, useLayoutEffect, useMemo, useRef, useState } from 'react';

import safeStorage from '../../shims/safe-storage';
import { ExpandFileTreeButton, type ExpandFileTreeButtonProps } from '../ExpandFileTreeButton';
import { isSearchUrl } from '../FileResultsList';
import type { CollapseTreeFunction, ExpandTreeFunction } from '../types';
import { ScreenSize, useScreenSize } from './use-screen-size';
import styles from './use-tree-pane.module.css';

export interface TreePane {
  isTreeExpanded: boolean;
  treeToggleElement: React.ReactElement;
  treeToggleRef: React.RefObject<HTMLButtonElement | null>;
  searchBoxRef: React.RefObject<HTMLInputElement | null>;
  expandTree: ExpandTreeFunction;
  collapseTree: CollapseTreeFunction;
}

const storage = safeStorage('localStorage');

export function useTreePane(reposFileTreeId: string, storageKey = 'fileTreeExpanded', expandFileTreeButtonProps?: Partial<ExpandFileTreeButtonProps>): TreePane {
  const storedPreference = storageKey ? storage.getItem(storageKey) : null;
  const initiallyExpanded = storedPreference !== 'false';

  const treeToggleRef = useRef<HTMLButtonElement>(null);
  const searchBoxRef = useRef<HTMLInputElement>(null);
  const { screenSize } = useScreenSize();

  const [isTreeExpanded, setIsTreeExpanded] = useState(initiallyExpanded);
  // Keep track of the last state that was specifically requested by the user
  const lastStateIsExpanded = useRef(initiallyExpanded);
  const expandedAsOverlay = useRef(false);
  const hasManuallyCollapsed = useRef(false);

  const showAsOverlay = useCallback(() => !window.matchMedia(`(min-width: ${ScreenSize.xlarge}px)`).matches, []);

  /** Pick the initial state for the viewport (legacy: SSR reconciliation). */
  useLayoutEffect(() => {
    const showingAsOverlay = showAsOverlay();
    if (!showingAsOverlay) {
      expandedAsOverlay.current = false;
    }
    const shouldExpand = (isSearchUrl() && !hasManuallyCollapsed.current) || ((!showingAsOverlay || expandedAsOverlay.current) && storedPreference !== 'false');
    setIsTreeExpanded(shouldExpand);
    // Don't retrigger when the tree expanded state changes.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [storedPreference, screenSize, showAsOverlay]);

  const isTreeExpandedRef = useRef(isTreeExpanded);
  useLayoutEffect(() => {
    isTreeExpandedRef.current = isTreeExpanded;
  });

  /**
   * When the screen size shrinks below xlarge, collapse the tree if it is expanded.
   * When the screen size grows beyond xlarge, return the tree to its last state.
   */
  useLayoutEffect(() => {
    const shouldClose = screenSize < ScreenSize.xlarge;
    const shouldOpen = screenSize >= ScreenSize.xlarge;

    if (shouldClose && lastStateIsExpanded.current && !isSearchUrl() && isTreeExpandedRef.current) {
      setIsTreeExpanded(false);
    }
    if (shouldOpen && lastStateIsExpanded.current && !isTreeExpandedRef.current) {
      setIsTreeExpanded(true);
    }
  }, [screenSize]);

  const expandTree: ExpandTreeFunction = useCallback(
    (options) => {
      setIsTreeExpanded(true);
      if (showAsOverlay()) {
        expandedAsOverlay.current = true;
      }

      if (options?.setPreference) {
        lastStateIsExpanded.current = true;
        if (storageKey) storage.setItem(storageKey, 'true');
      }

      if (options?.focus === 'toggleButton') {
        requestAnimationFrame(() => treeToggleRef.current?.focus());
      } else if (options?.focus === 'search') {
        requestAnimationFrame(() => searchBoxRef.current?.focus());
      }
    },
    [storageKey, showAsOverlay],
  );

  const collapseTree: CollapseTreeFunction = useCallback(
    (options) => {
      setIsTreeExpanded(false);
      expandedAsOverlay.current = false;
      hasManuallyCollapsed.current = true;
      if (options?.setPreference) {
        lastStateIsExpanded.current = false;
        if (storageKey) storage.setItem(storageKey, 'false');
      }

      if (options?.focus === 'toggleButton') {
        requestAnimationFrame(() => treeToggleRef.current?.focus());
      }
    },
    [storageKey],
  );

  const shouldSetPreference = useCallback(() => window.matchMedia(`(min-width: ${ScreenSize.xlarge}px)`).matches, []);

  const onToggleExpanded = useCallback(() => {
    if (isTreeExpandedRef.current) {
      collapseTree({ focus: 'toggleButton', setPreference: shouldSetPreference() });
    } else {
      expandTree({ focus: 'toggleButton', setPreference: shouldSetPreference() });
    }
  }, [collapseTree, shouldSetPreference, expandTree]);

  const treeToggleElement = useMemo(
    () => (
      <h2 className={styles.Heading}>
        <ExpandFileTreeButton expanded={isTreeExpanded} ariaControls={reposFileTreeId} onToggleExpanded={onToggleExpanded} ref={treeToggleRef} {...expandFileTreeButtonProps} />
      </h2>
    ),
    [isTreeExpanded, reposFileTreeId, onToggleExpanded, expandFileTreeButtonProps],
  );

  return useMemo(
    () => ({
      isTreeExpanded,
      expandTree,
      collapseTree,
      treeToggleElement,
      treeToggleRef,
      searchBoxRef,
    }),
    [isTreeExpanded, expandTree, collapseTree, treeToggleElement],
  );
}
