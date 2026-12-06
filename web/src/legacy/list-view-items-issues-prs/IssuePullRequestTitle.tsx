// Legacy source: packages/list-view-items-issues-prs/components/IssuePullRequestTitle.tsx.
// Changed: reads RowData instead of the Relay fragment; the title is plain text (REST has no `titleHTML`);
// issue fields, sub-issue summaries and hovercards are not modelled.
import {arr} from '../../api/shape'
import {clsx} from 'clsx'
import type React from 'react'
import {useCallback, type ComponentProps} from 'react'

import {ListItemTitle} from '../list-view/ListItem/Title'
import {ListItemTrailingBadge} from '../list-view/ListItem/TrailingBadge'
import styles from './IssuePullRequestTitle.module.css'
import {Label} from './labels/Label'
import type {RowData} from './types'

type IssuePullRequestTitleProps = {
  data: Pick<RowData, 'number' | 'title' | 'labels'>
  href?: string
  target?: string
  onClick?: React.MouseEventHandler<HTMLElement>
  leadingBadge?: ComponentProps<typeof ListItemTitle>['leadingBadge']
  /**
   * Href getter for the label badge links
   * @param name - name of the label
   * @returns URL to the label
   */
  getLabelHref: (name: string) => string
  headerClassName?: string
}

export function IssuePullRequestTitle({
  data,
  href,
  target,
  onClick: externalOnClick,
  leadingBadge,
  getLabelHref,
  headerClassName,
}: IssuePullRequestTitleProps) {
  const {number, labels} = data

  const onClick = useCallback(
    (event: React.MouseEvent<HTMLElement>) => {
      // shortcircuit to default link behaviors if using middle click or modifiers
      if (event.button === 1 || event.shiftKey || event.ctrlKey || event.metaKey) return
      externalOnClick?.(event)
    },
    [externalOnClick],
  )

  const trailingBadges = arr(labels).map(label => (
    <ListItemTrailingBadge key={label.id} title={label.name}>
      <Label label={label} getLabelHref={getLabelHref} fontWeight={500} />
    </ListItemTrailingBadge>
  ))

  return (
    <ListItemTitle
      value={data.title}
      onClick={onClick}
      leadingBadge={leadingBadge}
      trailingBadges={trailingBadges}
      headingClassName={clsx(headerClassName, styles.ListItemTitle_0)}
      anchorClassName={clsx(number && styles.ListItemTitle_1)}
      href={href}
      target={target}
      linkProps={{'data-testid': 'issue-pr-title-link'} as ComponentProps<typeof ListItemTitle>['linkProps']}
    />
  )
}
