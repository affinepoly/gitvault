// Legacy source: packages/simple-list-view/components/SimpleListItem/Title.tsx (internal imports rewritten to local paths).
import {Link} from '@primer/react'
import {clsx} from 'clsx'

import {useLabelId} from '../LabelIdContext'
import styles from './Title.module.css'

type StaticTitleProps = {
  children: React.ReactNode
  className?: string
}

type LinkTitleProps = StaticTitleProps & {
  /** Optional URL to navigate to on click. */
  href: string
  /** Optional click handler for link titles. */
  onClick?: React.MouseEventHandler
}

type ActionTitleProps = StaticTitleProps & {
  /**
   *  Click handler to open a dialog or side panel on click. Note that this MUST NOT navigate the page: use
   * `href` instead.
   */
  onClick: React.MouseEventHandler
}

type TitleProps = LinkTitleProps | ActionTitleProps | StaticTitleProps

export default function Title({children, className, ...props}: TitleProps) {
  const id = useLabelId()
  const commonProps = {className: clsx(styles.title, className), id}
  const interactiveProps = {...commonProps, inline: true, className: clsx(styles.title, styles.link, className)}

  return 'href' in props ? (
    <Link href={props.href} onClick={props.onClick} {...interactiveProps}>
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
