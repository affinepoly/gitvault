// Legacy source: packages/list-view/src/ListItem/LeadingContent.tsx (internal imports rewritten to local paths).
import {testIdProps} from '../../shims/test-id-props'
import {clsx} from 'clsx'
import type {PropsWithChildren} from 'react'

import {useListViewSelection} from '../ListView/SelectionContext'
import type {StylableProps} from '../types'
import {useListItemAlignment} from './AlignmentContext'
import styles from './LeadingContent.module.css'

export const ListItemLeadingContent = ({style, className, children}: PropsWithChildren<StylableProps>) => {
  const {isSelectable} = useListViewSelection()
  const {alignment} = useListItemAlignment()

  return (
    <div
      className={clsx(
        styles.container,
        isSelectable && styles.isSelectable,
        alignment === 'center' && styles.centerAligned,
        className,
      )}
      {...testIdProps('list-view-item-leading-content')}
      style={style}
    >
      {children}
    </div>
  )
}
