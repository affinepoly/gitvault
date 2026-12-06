// Legacy source: packages/list-view/src/ListItem/MainContent.tsx (internal imports rewritten to local paths).
import {testIdProps} from '../../shims/test-id-props'
import {clsx} from 'clsx'
import type {ReactNode} from 'react'

import {useListViewVariant} from '../ListView/VariantContext'
import {useListItemAlignment} from './AlignmentContext'
import styles from './MainContent.module.css'

export function ListItemMainContent({children, className}: {children?: ReactNode; className?: string}) {
  const {variant} = useListViewVariant()
  const {alignment} = useListItemAlignment()

  return (
    <>
      <div {...testIdProps('list-view-item-main-content')} className={clsx(styles.container, className)}>
        <div
          className={clsx(
            styles.inner,
            variant === 'compact' && styles.compact,
            alignment === 'center' && styles.centerAligned,
          )}
        >
          {children}
        </div>
      </div>
    </>
  )
}
