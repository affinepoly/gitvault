// Legacy source: packages/simple-list-view/components/SimpleListItem/Actions.tsx (internal imports rewritten to local paths).
import {Stack, type StackProps} from '@primer/react'
import {clsx} from 'clsx'
import type {ElementType} from 'react'

import styles from './Actions.module.css'
import itemContainerStyles from './ItemContainer.module.css'

type ActionsProp = {
  actionStyling?: StackProps<ElementType>
  children: React.ReactNode
  className?: string
}

// eslint-disable-next-line @eslint-react/no-unstable-default-props
export const Actions = ({actionStyling = {}, children, className}: ActionsProp) => {
  const {direction, gap, ...rest} = actionStyling
  return (
    <Stack
      className={clsx(styles.container, itemContainerStyles.actions, className)}
      direction={direction || 'horizontal'}
      gap={gap || 'condensed'}
      {...rest}
    >
      {children}
    </Stack>
  )
}
Actions.displayName = 'Actions'
