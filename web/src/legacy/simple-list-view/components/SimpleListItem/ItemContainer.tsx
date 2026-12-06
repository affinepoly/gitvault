// Legacy source: packages/simple-list-view/components/SimpleListItem/ItemContainer.tsx (internal imports rewritten to local paths).
import {clsx} from 'clsx'
import {type ReactNode, useId} from 'react'

import {LabelIdProvider} from '../LabelIdContext'
import styles from './ItemContainer.module.css'

export type ContainerProps = {
  disabled?: boolean
  className?: string
  children: ReactNode
}

const Container = ({disabled = false, children, className}: ContainerProps) => {
  const labelId = useId()

  return (
    <LabelIdProvider value={labelId}>
      <li
        aria-labelledby={labelId}
        /* eslint-disable-next-line @gitvault-ui/gitvault-monorepo/no-global-classname-literals */
        className={clsx('controlBoxContainer', styles.container, disabled && styles.disabled, className)}
      >
        <div className={styles.contents}>{children}</div>
      </li>
    </LabelIdProvider>
  )
}

export default Container
