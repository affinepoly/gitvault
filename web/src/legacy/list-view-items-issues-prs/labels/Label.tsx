// Legacy source: packages/list-view-items-issues-prs/components/labels/Label.tsx.
// Changed: takes the REST label instead of the Relay `Label` fragment (no `nameHTML`, no `archivedAt`).
import {Link, Tooltip} from '@primer/react'
import {clsx} from 'clsx'

import type {Label as LabelData} from '../../../api/issues'
import {RepositoryLabelToken} from '../../label-token/RepositoryLabelToken'
import styles from './Label.module.css'

type Props = {
  label: Pick<LabelData, 'id' | 'name' | 'color' | 'description'>
  hidden?: boolean
  /**
   * Href getter for the label link
   * @param name Label name
   * @returns href
   */
  getLabelHref: (name: string) => string
  fontWeight?: number
}

export function Label({label, hidden = false, getLabelHref, fontWeight}: Props) {
  const {name, description} = label
  const id = `label-${label.id}`

  return (
    <Tooltip
      text={description ?? ''}
      type="description"
      className={clsx(styles.LabelTooltip, !description && styles.tooltipHidden)}
    >
      {/*
        Remove link from layout and accessibility tree if hidden;
        display:none does not work because of label truncation calculations
      */}
      <Link
        href={getLabelHref(name)}
        className={clsx({'sr-only': hidden}, hidden && styles.linkHidden)}
        aria-describedby={`${id}-tooltip`}
      >
        <RepositoryLabelToken label={label} interactive key={id} fontWeight={fontWeight} />
        <span className="sr-only" id={`${id}-tooltip`}>
          {description ?? ''}
        </span>
      </Link>
    </Tooltip>
  )
}
