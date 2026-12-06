/*
 * Imported from the legacy frontend: packages/ref-selector/RefsList.tsx
 * (+ RefsList.module.css, unchanged). Changes: `onSelectItem` is passed as `onSelect` only
 * (not also as `onClick`), so a click calls it once; non-null assertion -> loop over entries.
 */
import { useMemo } from 'react';

import { FixedSizeVirtualList } from './FixedSizeVirtualList';
import { RefItem } from './RefItem';
import styles from './RefsList.module.css';

interface RefsListProps {
  currentCommitish: string;
  defaultBranch: string;
  filterText: string;
  pendingTag?: string | null;
  /**
   * A function to create an href to which we should navigate when a ref is selected.
   */
  getHref?: (ref: string) => string;
  refs: string[];
  onSelectItem?: (ref: string) => void;
  ariaControls?: string;
}

/**
 * The virtualized list has a fixed height. If we don't have very many refs,
 * don't virtualize the list so that the container can shrink.
 */
const virtualizationThreshold = 20;
const maxHeight = 330;

/**
 * A list of refs that is virtualized to allow very large lists.
 */
export function RefsList(props: RefsListProps) {
  return props.refs.length > virtualizationThreshold ? <VirtualRefsList {...props} /> : <FullRefsList {...props} />;
}

/**
 * Non-virtual implementation
 */
function FullRefsList({ refs, defaultBranch, currentCommitish, getHref, filterText, onSelectItem, ariaControls, pendingTag }: RefsListProps) {
  return (
    <ul style={{ maxHeight, height: '100%', overflowY: 'auto', padding: 'var(--base-size-8)' }} id={ariaControls}>
      {refs.map((gitRef, index) => (
        <RefItem
          key={gitRef}
          href={getHref?.(gitRef)}
          isCurrent={currentCommitish === gitRef}
          isDefault={defaultBranch === gitRef}
          filterText={filterText}
          gitRef={gitRef}
          onSelect={onSelectItem}
          ariaPosInSet={index + 1}
          ariaSetSize={refs.length}
          isPendingTag={pendingTag === gitRef}
        />
      ))}
    </ul>
  );
}

function VirtualRefsList({ refs, defaultBranch, currentCommitish, getHref, filterText, onSelectItem, ariaControls, pendingTag }: RefsListProps) {
  // Pre-build index map to avoid O(n) indexOf calls inside renderItem
  const indexMap = useMemo(() => {
    const map = new Map<string, number>();
    for (const [i, gitRef] of refs.entries()) {
      map.set(gitRef, i);
    }
    return map;
  }, [refs]);

  return (
    <FixedSizeVirtualList
      ariaControls={ariaControls}
      items={refs}
      itemHeight={32}
      style={{ maxHeight, height: '100%', overflowY: 'auto', padding: 'var(--base-size-8)' }}
      containerRole="group"
      makeKey={(gitRef) => gitRef}
      renderItem={(gitRef) => (
        <RefItem
          key={gitRef}
          shouldSetAsDiv
          href={getHref?.(gitRef)}
          isCurrent={currentCommitish === gitRef}
          isDefault={defaultBranch === gitRef}
          filterText={filterText}
          gitRef={gitRef}
          onSelect={onSelectItem}
          ariaPosInSet={(indexMap.get(gitRef) ?? 0) + 1}
          ariaSetSize={refs.length}
          isPendingTag={pendingTag === gitRef}
        />
      )}
      className={styles.FixedSizeVirtualList}
    />
  );
}
