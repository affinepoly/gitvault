/*
 * Legacy source: packages/diff-lines/components/SimpleAddCommentButton.tsx (with the
 * SimpleActionBar condition that shows it). ActionBar.module.css (legacy grid-cells) is imported
 * unchanged.
 * Kept: the 24px blue PlusIcon button at `left: -11px` on the code cell, mouse down starts a
 * multi-line drag and mouse up opens the new comment (click covers keyboard users),
 * Shift+Tab returns focus to the code cell.
 * Changed: no draft indicator (drafts are not persisted), INP metrics or analytics.
 */
import {PlusIcon} from '@primer/octicons-react'
import {Button} from '@primer/react'
import {clsx} from 'clsx'

import styles from './ActionBar.module.css'

export function SimpleAddCommentButton({
  onMouseDown,
  onMouseUp,
  onClick,
}: {
  onMouseDown: (e: React.MouseEvent) => void
  onMouseUp: (e: React.MouseEvent) => void
  onClick: () => void
}) {
  return (
    <div aria-hidden={false} className={clsx('d-flex', 'flex-row', styles.addCommentButton)}>
      <Button
        icon={PlusIcon}
        aria-label="Add comment"
        size="small"
        data-add-comment-button
        className={clsx(
          'bgColor-accent-emphasis',
          'borderColor-accent-emphasis',
          'fgColor-onEmphasis',
          'px-0',
          styles.addCommentButtonNew,
          styles.actionBarHeight,
          styles.actionBarStartCommentWidth,
        )}
        onKeyDown={e => {
          if (e.key === 'Tab' && e.shiftKey) {
            e.preventDefault()
            e.currentTarget.closest('td')?.focus()
          }
        }}
        // Mouse users open the comment on mouse up (after a possible drag); `detail === 0` is a keyboard click.
        onClick={e => {
          if (e.detail === 0) onClick()
        }}
        onMouseDown={onMouseDown}
        onMouseUp={onMouseUp}
      />
    </div>
  )
}
