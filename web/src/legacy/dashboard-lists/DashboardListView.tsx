// Legacy source: packages/dashboard-lists/components/DashboardListView.tsx (ported; imports rewritten,
// `useFocusVisibleWithin` replaced by the CSS `:focus-within` rule in DashboardListView.module.css).
import { KebabHorizontalIcon, type Icon } from '@primer/octicons-react';
import { ActionList, ActionMenu, IconButton, Label } from '@primer/react';
import { SkeletonText } from '@primer/react/experimental';
import { clsx } from 'clsx';
import React, { createContext, use, type ReactElement } from 'react';

import { SimpleListView } from '../simple-list-view/components/SimpleListView';
import { SimpleListHeader } from '../simple-list-view/components/SimpleListHeader/SimpleListHeader';
import { SimpleListItem } from '../simple-list-view/components/SimpleListItem/SimpleListItem';
import styles from './DashboardListView.module.css';

export function DashboardListViewItemsSkeletonLoader() {
  return (
    <>
      <li className={styles.skeletonItem}>
        <SkeletonText lines={2} />
      </li>
      <li className={styles.skeletonItem}>
        <SkeletonText lines={2} />
      </li>
      <li className={styles.skeletonItem}>
        <SkeletonText lines={2} />
      </li>
    </>
  );
}

export interface DashboardSimpleListViewProps {
  children: React.ReactNode;
  className?: string;
  'data-testid'?: string;
}

export const DashboardListView = ({ className, children, ...props }: DashboardSimpleListViewProps) => (
  <div className={clsx(styles.List, className)}>
    <SimpleListView {...props}>{children}</SimpleListView>
  </div>
);

const SimpleListHeaderOverride = ({ children }: { children: React.ReactNode }) => <SimpleListHeader className={styles.Header}>{children}</SimpleListHeader>;

const SimpleListItemsOverride = ({ children }: { children: React.ReactNode }) => <SimpleListView.Items className={styles.Items}>{children}</SimpleListView.Items>;

const SimpleListEmptyState = ({ children }: { children: React.ReactNode }) => <div className={clsx(styles.Items, styles.EmptyState)}>{children}</div>;

const SimpleListEmptyStateMessage = ({ children }: { children: React.ReactNode }) => (
  <p className={clsx(styles.ItemTitle, styles.emptyTitle)}>
    <span className={clsx(styles.ItemTitleInner, styles.EmptyStateTitleInner)}>{children}</span>
  </p>
);

const SimpleListItemOverride = ({ children, className }: { children: React.ReactNode; className?: string }) => (
  <SimpleListItem className={clsx(styles.Item, className)}>{children}</SimpleListItem>
);

const SimpleListItemLeadingVisualOverride = ({ children, ...props }: { children: React.ReactNode }) => (
  <SimpleListItem.LeadingVisual className={styles.ItemLeadingVisual} {...props}>
    {children}
  </SimpleListItem.LeadingVisual>
);

// Create custom link title to allow entire list item row to be clickable
const SimpleListItemTitleOverride = ({
  children,
  className,
  href,
  as = 'a',
  onClick,
}: {
  children: React.ReactNode;
  className?: string;
  href?: string;
  as?: React.ElementType;
  onClick?: (e?: React.MouseEvent) => void;
}) => {
  const Component = as;
  return (
    <Component href={href} className={clsx(styles.ItemTitle, className)} onClick={onClick}>
      <SimpleListItem.Title className={styles.ItemTitleInner}>{children}</SimpleListItem.Title>
    </Component>
  );
};

const SimpleListItemActionsOverride = ({ children }: { children: React.ReactNode }) => (
  <SimpleListItem.Actions className={styles.ItemActions} actionStyling={{ gap: 'normal' }}>
    {children}
  </SimpleListItem.Actions>
);

const SimpleListItemDescriptionOverride = ({ children }: { children: React.ReactNode }) => (
  <SimpleListItem.Description className={styles.ItemDescription}>{children}</SimpleListItem.Description>
);

const SimpleListItemStatusOverride = ({ children }: { children: ReactElement<typeof Label> | Array<ReactElement<typeof Label>> }) => (
  <SimpleListItem.Status>{children}</SimpleListItem.Status>
);

type MenuContextType = 'actionList' | 'contextBubble';
const MenuContext = createContext<MenuContextType>('actionList');

const ListItemTrailingActionsMenu = ({
  children,
  'aria-label': ariaLabel,
  anchorRef,
}: {
  children: React.ReactNode;
  'aria-label': string;
  anchorRef?: React.RefObject<HTMLButtonElement | null>;
}) => (
  <>
    <div className={styles.touchOnly}>
      <SimpleListItem.TrailingActions className={styles.ItemTrailingActions}>
        <MenuContext value="actionList">
          <ActionMenu anchorRef={anchorRef}>
            <ActionMenu.Anchor>
              <IconButton icon={KebabHorizontalIcon} aria-label={ariaLabel} variant="invisible" />
            </ActionMenu.Anchor>
            <ActionMenu.Overlay>
              <ActionList>{children}</ActionList>
            </ActionMenu.Overlay>
          </ActionMenu>
        </MenuContext>
      </SimpleListItem.TrailingActions>
    </div>
    <div className={styles.hoverOnly}>
      <div className={styles.contextBubbleMenu}>
        <MenuContext value="contextBubble">{children}</MenuContext>
      </div>
    </div>
  </>
);

type ListItemTrailingActionsMenuItemProps = { icon: Icon; label: string; href?: string; onClick?: () => void };

const ListItemTrailingActionsMenuItem = ({ icon: Icon, label, href, onClick }: ListItemTrailingActionsMenuItemProps) => {
  const menu = use(MenuContext);
  if (menu === 'contextBubble') {
    return href ? (
      <IconButton as="a" href={href} variant="invisible" icon={Icon} className={styles.contextBubbleMenuItem} tooltipDirection="nw" aria-label={label} onClick={onClick} />
    ) : (
      <IconButton variant="invisible" icon={Icon} className={styles.contextBubbleMenuItem} tooltipDirection="nw" aria-label={label} onClick={onClick} />
    );
  }
  return href ? (
    <ActionList.LinkItem href={href} onSelect={onClick}>
      <ActionList.LeadingVisual>
        <Icon />
      </ActionList.LeadingVisual>
      {label}
    </ActionList.LinkItem>
  ) : (
    <ActionList.Item onSelect={onClick}>
      <ActionList.LeadingVisual>
        <Icon />
      </ActionList.LeadingVisual>
      {label}
    </ActionList.Item>
  );
};

export const DashboardListViewHeader = SimpleListHeaderOverride;
export const DashboardListViewHeaderTitle = SimpleListHeader.Title;
export const DashboardListViewHeaderMetadata = SimpleListHeader.Metadata;
export const DashboardListViewItems = SimpleListItemsOverride;
export const DashboardListViewEmptyState = SimpleListEmptyState;
export const DashboardListViewEmptyStateMessage = SimpleListEmptyStateMessage;

export const DashboardListItem = SimpleListItemOverride;
export const DashboardListItemLeadingVisual = SimpleListItemLeadingVisualOverride;
export const DashboardListItemTitle = SimpleListItemTitleOverride;
export const DashboardListItemStatus = SimpleListItemStatusOverride;
export const DashboardListItemDescription = SimpleListItemDescriptionOverride;
export const DashboardListItemActions = SimpleListItemActionsOverride;
export const DashboardListItemTrailingActionsMenu = Object.assign(ListItemTrailingActionsMenu, { Item: ListItemTrailingActionsMenuItem });
