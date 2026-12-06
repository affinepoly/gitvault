// Legacy source: packages/list-view/src/ListItem/Metadata.tsx (internal imports rewritten to local paths).
import {testIdProps} from '../../shims/test-id-props'
import {clsx} from 'clsx'
import type {ComponentProps, PropsWithChildren} from 'react'

import styles from './Metadata.module.css'

export type ListItemMetadataProps = PropsWithChildren<{
  /**
   * Controls how the metadata will be aligned inside the trailing content. Defaults to 'left'.
   */
  alignment?: 'left' | 'right'
  /**
   * Alter the appearance of the metadata to appear more subtle than other ListItem content ('secondary', default) or
   * comparable to other ListItem content ('primary'). Affects text color, font size, width, and distance from other
   * metadata items.
   */
  variant?: 'primary' | 'secondary'
}> &
  ComponentProps<'div'>

export function ListItemMetadata({children, alignment, variant, ...props}: ListItemMetadataProps) {
  return (
    <div
      {...testIdProps('list-view-item-metadata-item')}
      {...props}
      className={clsx(
        styles.metadata,
        variant === 'primary' ? styles.primary : styles.secondary,
        alignment === 'right' && styles.alignRight,
        props.className,
      )}
    >
      {children}
    </div>
  )
}
