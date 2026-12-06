/*
 * Imported from the legacy frontend: packages/ref-selector/RefItem.tsx
 * (+ RefItem.module.css, unchanged). Changes: `@gitvault-ui/use-navigate` -> react-router
 * `useNavigate` (client-side navigation; `isUIService` / `reloadDocument` dropped); `onClick` runs
 * from Primer's `onSelect` (passing it to ActionList.Item overrode Primer's click handler, so a
 * mouse click was ignored) and navigation happens once; `sx` -> `style`.
 */
import { CheckIcon } from '@primer/octicons-react';
import { ActionList, Label } from '@primer/react';
import React from 'react';
import { useNavigate } from 'react-router-dom';

import { HighlightedText } from './HighlightedText';
import styles from './RefItem.module.css';

interface RefItemProps {
  href?: string;
  isCurrent?: boolean;
  isDefault?: boolean;
  gitRef: string;
  filterText: string;
  ariaPosInSet?: number;
  ariaSetSize?: number;
  onSelect?: (gitRef: string) => void;
  onClick?: (gitRef: string) => void;
  shouldSetAsDiv?: boolean;
  isPendingTag?: boolean;
}

export const RefItem = React.memo(function RefItemInner({
  isCurrent,
  isDefault,
  href,
  gitRef,
  filterText,
  ariaPosInSet,
  ariaSetSize,
  onSelect,
  onClick,
  shouldSetAsDiv = false,
  isPendingTag = false,
}: RefItemProps) {
  const navigate = useNavigate();

  return (
    <ActionList.Item
      role="menuitemradio"
      aria-posinset={shouldSetAsDiv ? undefined : ariaPosInSet}
      aria-setsize={shouldSetAsDiv ? undefined : ariaSetSize}
      aria-checked={isCurrent}
      style={{ minWidth: 0 }}
      // Primer calls onSelect for a click and for Enter/Space. An `onClick` prop here would replace
      // Primer's own click handler (a mouse click was then ignored), so `onClick` runs from onSelect.
      onSelect={() => {
        onSelect?.(gitRef);
        onClick?.(gitRef);
        if (href) void navigate(href);
      }}
    >
      <RefItemContent gitRef={gitRef} isDefault={isDefault} isCurrent={isCurrent} filterText={filterText} isPendingTag={isPendingTag} />
      {isPendingTag && <ActionList.TrailingVisual className="fg-muted mr-1">Created on publish</ActionList.TrailingVisual>}
    </ActionList.Item>
  );
});

interface RefItemContentProps extends RefItemProps {
  showLeadingVisual?: boolean;
}

export const RefItemContent = React.memo(function RefItemInner({ isCurrent, isDefault, gitRef, filterText, showLeadingVisual = true }: RefItemContentProps) {
  return (
    <div style={{ display: 'flex', justifyContent: 'space-between' }}>
      <div style={{ display: 'flex', minWidth: 0, alignItems: 'flex-end' }}>
        {showLeadingVisual && <CheckIcon aria-hidden data-icon-visibility={isCurrent ? 'visible' : 'hidden'} className={styles.ItemIcon} />}
        <HighlightedText key={gitRef} hideOverflow search={filterText} text={gitRef} />
      </div>
      {isDefault && <Label>default</Label>}
    </div>
  );
});
