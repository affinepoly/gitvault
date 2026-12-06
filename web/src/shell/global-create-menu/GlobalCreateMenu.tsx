/*
 * Ported from the legacy frontend: packages/global-create-menu/GlobalCreateMenu.tsx
 * (+ GlobalCreateMenu.module.css, unchanged). Changed: entries come from `createMenuGroups`
 * (nav-items.ts) and link to router paths; the create-issue dialog, Copilot, Codespaces, Spark
 * and gist entries are dropped. Targets are stubs until the features exist.
 */
import { PlusIcon } from '@primer/octicons-react';
import { ActionList, ActionMenu, Tooltip } from '@primer/react';
import { clsx } from 'clsx';
import { Link } from 'react-router-dom';

import { createMenuGroups } from '../nav-items';
import styles from './GlobalCreateMenu.module.css';

export function GlobalCreateMenu({ className }: { className?: string }) {
  return (
    <ActionMenu>
      <Tooltip text="Create new…" type="label">
        <ActionMenu.Button variant="invisible" className={clsx(styles.actionMenuButton, styles.responsiveCreateMenu, className)} leadingVisual={PlusIcon} />
      </Tooltip>
      <ActionMenu.Overlay side="outside-bottom" align="end">
        <ActionList>
          {createMenuGroups.map((group, i) => (
            <ActionList.Group key={i}>
              {i > 0 ? <ActionList.Divider /> : null}
              {group.map((item) => {
                const Icon = item.icon;
                return (
                  <ActionList.LinkItem key={item.key} as={Link} to={item.href}>
                    <ActionList.LeadingVisual>
                      <Icon />
                    </ActionList.LeadingVisual>
                    {item.label}
                  </ActionList.LinkItem>
                );
              })}
            </ActionList.Group>
          ))}
        </ActionList>
      </ActionMenu.Overlay>
    </ActionMenu>
  );
}
