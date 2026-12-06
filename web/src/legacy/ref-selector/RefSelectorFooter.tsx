/*
 * Imported from the legacy frontend: packages/ref-selector/RefSelectorFooter.tsx
 * (+ RefSelectorFooter.module.css, unchanged). Changes: `href` is a router path rendered
 * with react-router `Link` (`ActionList.LinkItem as={Link}`).
 */
import { ActionList } from '@primer/react';
import { Link } from 'react-router-dom';

import type { RefSelectorFooterProps } from './RefSelector';
import styles from './RefSelectorFooter.module.css';

export function RefSelectorFooter({ text, onClick, href, className }: RefSelectorFooterProps) {
  const innerContent = <div className={className}>{text}</div>;

  return href ? (
    <ActionList.LinkItem as={Link} to={href} role="link" onClick={() => onClick?.()} className={styles.actionListItem}>
      {innerContent}
    </ActionList.LinkItem>
  ) : (
    <ActionList.Item role="button" onSelect={() => onClick?.()} className={styles.actionListItem}>
      {innerContent}
    </ActionList.Item>
  );
}
