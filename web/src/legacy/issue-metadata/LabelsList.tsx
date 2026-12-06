/*
 * Legacy source: packages/labels-list/LabelsList.tsx. Changed: the label index URL is built by the
 * caller (`labelHref`) instead of being derived from the label's `url`; no analytics.
 */
import {Link, Tooltip} from '@primer/react'
import {clsx} from 'clsx'

import {RepositoryLabelToken} from '../label-token/RepositoryLabelToken'
import styles from './LabelsList.module.css'

export interface ListLabel {
  readonly id: string | number
  readonly name: string
  readonly color: string
  readonly description: string | null | undefined
}

export type LabelsListProps = {
  labels: ListLabel[]
  labelHref: (name: string) => string
  testId?: string
  emptyText?: React.ReactNode
}

export function LabelsList({labels, labelHref, testId, emptyText = 'No labels'}: LabelsListProps) {
  return (
    <div tabIndex={-1} data-testid={testId} className={styles.labelsListContainer}>
      {labels.length > 0
        ? [...labels]
            .sort((a, b) => (a.name === b.name ? 0 : a.name > b.name ? 1 : -1))
            .map(label => (
              <Tooltip
                text={label.description ?? ''}
                type="description"
                key={label.id}
                className={clsx(styles.labelDescriptionTooltip, label.description ? styles.tooltipVisible : styles.tooltipHidden)}
              >
                <Link href={labelHref(label.name)} muted aria-describedby={`label-${label.id}-tooltip`} className={styles.labelLink}>
                  <RepositoryLabelToken
                    label={label}
                    style={{overflow: 'hidden', textOverflow: 'ellipsis', cursor: 'pointer', maxWidth: '100%'}}
                  />
                  <span className="sr-only" id={`label-${label.id}-tooltip`}>
                    {label.description ?? ''}
                  </span>
                </Link>
              </Tooltip>
            ))
        : emptyText}
    </div>
  )
}
