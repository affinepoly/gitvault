// Legacy source: packages/list-view/src/ListItem/ActionBar.tsx (internal imports rewritten to local paths).
import {ActionBar as GitVaultUiActionBar, type ActionBarProps as GitVaultUiActionBarProps} from '../../action-bar/ActionBar'
import {testIdProps} from '../../shims/test-id-props'
import type {Icon} from '@primer/octicons-react'
import {clsx} from 'clsx'
import {useEffect} from 'react'

import {useListViewItems} from '../ListView/ItemsContext'
import type {StylableProps} from '../types'
import styles from './ActionBar.module.css'

export type ListItemActionBarProps = Omit<GitVaultUiActionBarProps, 'label' | 'variant' | 'sx'> &
  StylableProps & {
    /**
     * Override the icon used in the button that opens the action menu. Defaults to KebabHorizontalIcon.
     */
    anchorIcon?: Icon
    label?: GitVaultUiActionBarProps['label']
  }

export const ListItemActionBar = ({
  anchorIcon,
  style,
  className,
  label = 'list item action bar',
  ...props
}: ListItemActionBarProps) => {
  const {setAnyItemsWithActionBar, setHasResizableActionsWithActionBar} = useListViewItems()
  useEffect(() => setAnyItemsWithActionBar(true), [setAnyItemsWithActionBar])
  useEffect(() => {
    if (props.actions) setHasResizableActionsWithActionBar(true)
  }, [props.actions, setHasResizableActionsWithActionBar])

  return (
    <div
      className={clsx(styles.container, props.actions && styles.hasActions, className)}
      style={style}
      {...testIdProps('list-view-item-action-bar-container')}
    >
      <GitVaultUiActionBar
        {...props}
        label={label}
        variant="menu"
        overflowMenuToggleProps={anchorIcon ? {icon: anchorIcon} : undefined}
      />
    </div>
  )
}
