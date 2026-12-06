// Ported from legacy packages/repos-rules/components/ruleset/TargetsTable.tsx (and its CSS module).
// Changed: the removed `Box-header`/`Box-row` classes -> Box.module.css.
import type React from 'react'
import {IconButton, Truncate, VisuallyHidden} from '@primer/react'
import {InfoIcon, PlusCircleIcon, TrashIcon, XCircleIcon} from '@primer/octicons-react'
import {Blankslate} from '../../components/Blankslate'
import {BorderBox} from '../../components/BorderBox'
import {RefPill} from '../RefPill'
import {partition} from '../../helpers/utils'

import styles from './TargetsTable.module.css'
import {clsx} from 'clsx'
import box from '../Box.module.css'

export type IncludeExcludeType = 'include' | 'exclude'

type Target<T> = {
  type: IncludeExcludeType
  prefix?: string
  value: T
  display?: string | string[]
  displayAsLabel?: boolean
  displayAsCode?: boolean
  removable?: boolean
  removeButtonRef?: React.Ref<HTMLButtonElement>
  onRemove?(): void
}

interface TargetsTableProps<T> {
  renderTitle: () => React.ReactElement
  renderAction?: () => React.ReactElement
  onRemove?: (type: IncludeExcludeType, value: T, prefix?: string) => void
  targets: Array<Target<T>>
  headerRowText?: string
  blankslate: {
    heading: string
    description?: React.ReactNode
  }
  readOnly?: boolean
}

export function TargetsTable<T>({
  renderTitle,
  renderAction,
  onRemove,
  targets,
  headerRowText,
  blankslate,
  readOnly,
}: TargetsTableProps<T>) {
  // Group by include / exclude
  const [include, exclude] = partition(targets, item => item.type === 'include')

  return (
    /* eslint-disable-next-line @gitvault-ui/gitvault-monorepo/no-global-classname-literals */
    <div className={clsx('settings-next', styles.TargetsTableContainer)}>
      <BorderBox>
        <div className={`${box.BoxHeader} d-flex flex-row flex-justify-between flex-items-center py-2`}>
          {renderTitle()}

          {readOnly || !renderAction ? null : renderAction()}
        </div>

        {targets.length === 0 ? (
          <Blankslate heading={blankslate.heading}>{blankslate.description}</Blankslate>
        ) : (
          <ul>
            {headerRowText && (
              <li className={clsx(box.BoxRow, styles.TargetsTableHeaderRow)}>
                <InfoIcon className="mr-2" />
                <span className={styles.TargetsTableMutedText}>{headerRowText}</span>
              </li>
            )}
            {include.length > 0 && <TargetList readOnly={readOnly} targets={include} onRemove={onRemove} />}
            {exclude.length > 0 && <TargetList readOnly={readOnly} targets={exclude} onRemove={onRemove} />}
          </ul>
        )}
      </BorderBox>
    </div>
  )
}

interface TargetListProps<T> {
  targets: Array<Target<T>>
  readOnly?: boolean
  onRemove?: (type: IncludeExcludeType, value: T, prefix?: string) => void
}

function TargetList<T>({targets, readOnly, onRemove}: TargetListProps<T>) {
  return (
    <>
      {targets?.map(target => (
        <li
          key={`${target.prefix}/${target.value}`}
          className={`${box.BoxRow} d-flex flex-row flex-items-center px-3 py-2`}
        >
          <div className="flex-1">
            <Condition target={target} />
          </div>
          {readOnly || target.removable === false ? null : (
            <div>
              <IconButton
                ref={target.removeButtonRef}
                type="button"
                aria-label={`Delete ${target.type} of ${target.display || target.value}`}
                size="small"
                variant="invisible"
                onClick={() => {
                  if (target.onRemove) {
                    target.onRemove()
                  }
                  onRemove?.(target.type, target.value, target.prefix)
                }}
                className="ml-2"
                icon={TrashIcon}
              />
            </div>
          )}
        </li>
      ))}
    </>
  )
}

function Condition<T>({target}: {target: Target<T>}) {
  return (
    /* eslint-disable-next-line @gitvault-ui/gitvault-monorepo/no-global-classname-literals */
    <div className="d-flex flex-direction-row flex-items-center">
      <VisuallyHidden>{target.type === 'include' ? 'Include: ' : 'Exclude: '}</VisuallyHidden>
      {/* eslint-disable-next-line @gitvault-ui/gitvault-monorepo/no-global-classname-literals */}
      <div className="d-flex flex-items-center flex-direction-row">
        {target.type === 'include' ? (
          <PlusCircleIcon className="color-fg-success mr-2" />
        ) : (
          <XCircleIcon className="color-fg-danger mr-2" />
        )}

        {target.prefix && (
          <>
            {target.displayAsCode ? (
              <span>{target.prefix}</span>
            ) : (
              <Truncate title={target.prefix} className={styles.TargetsTableTruncatedTextWrapper}>
                <span className={styles.TargetsTableTruncatedText}>{target.prefix}</span>
              </Truncate>
            )}
            :&nbsp;
          </>
        )}
      </div>
      <div className="flex-wrap d-flex gap-1">
        {Array.isArray(target.display) ? (
          target.display.map(d => (
            <div key={d} className={styles.TargetsTableRefPillContainer}>
              <RefPill param={d} displayAsLabel={target.displayAsLabel} />
            </div>
          ))
        ) : target.displayAsCode ? (
          <code className={styles.TargetsTableCode}>{target.display || `${target.value}`}</code>
        ) : (
          <RefPill param={target.display || `${target.value}`} displayAsLabel={target.displayAsLabel} />
        )}
      </div>
    </div>
  )
}
