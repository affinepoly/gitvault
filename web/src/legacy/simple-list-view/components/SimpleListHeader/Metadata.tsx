// Legacy source: packages/simple-list-view/components/SimpleListHeader/Metadata.tsx (internal imports rewritten to local paths).
import {Link} from '@primer/react'
import type {HTMLAttributes} from 'react'

import {useLabelId} from '../LabelIdContext'

type StaticMetadataProps = {
  children: React.ReactNode
} & HTMLAttributes<HTMLSpanElement>

type LinkMetadataProps = StaticMetadataProps & {
  /** Optional URL to navigate to on click. */
  href: string
}

type ActionMetadataProps = StaticMetadataProps & {
  /**
   * Optional click handler to open a dialog or side panel on click. Note that this MUST NOT navigate the page: use
   * `href` instead.
   */
  onClick: React.MouseEventHandler
}

type MetadataProps = LinkMetadataProps | ActionMetadataProps | StaticMetadataProps

export default function Metadata({children, className, ...props}: MetadataProps) {
  const id = useLabelId()
  const commonProps = {id, className}
  const interactiveProps = {...commonProps, inline: true}

  return 'href' in props ? (
    <Link href={props.href} {...interactiveProps}>
      {children}
    </Link>
  ) : 'onClick' in props ? (
    <Link as="button" onClick={props.onClick} {...interactiveProps}>
      {children}
    </Link>
  ) : (
    <span {...commonProps}>{children}</span>
  )
}
