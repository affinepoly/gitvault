// Legacy source: packages/action-bar/src/VisibleItem.tsx (internal imports rewritten to local paths).
import {testIdProps} from '../shims/test-id-props'
import {type PropsWithChildren, useLayoutEffect, useRef} from 'react'

import {useActionBarResize} from './ActionBarResizeContext'
import styles from './VisibleItem.module.css'

type VisibleItemProps = PropsWithChildren<{actionKey: string}>

export const VisibleItem = ({children, actionKey: key}: VisibleItemProps) => {
  const itemRef = useRef<HTMLDivElement>(null)
  const {recalculateItemSize} = useActionBarResize()

  useLayoutEffect(() => {
    if (itemRef.current) recalculateItemSize(key, itemRef.current)
  }, [itemRef, recalculateItemSize, key])

  return (
    <div {...testIdProps(`action-bar-item-${key}`)} data-action-bar-item={key} ref={itemRef} className={styles.Box_0}>
      {children}
    </div>
  )
}
