/*
 * Legacy source: packages/commenting/components/CommentActions.tsx.
 * Kept: the kebab menu with Copy link, Copy Markdown, Quote reply, Edit and (review comments,
 * `onDelete`) Delete.
 * Dropped (no REST endpoints in the Rust backend yet): hide/unhide, pin/unpin, report,
 * block, "Reference in a new issue".
 */
import {copyText} from '../../components/copy'
import {KebabHorizontalIcon, LinkIcon, MarkdownIcon, PencilIcon, QuoteIcon, TrashIcon} from '@primer/octicons-react'
import {ActionList, ActionMenu, IconButton} from '@primer/react'

import styles from './CommentActions.module.css'
import {getQuotedText} from './quote'

export type CommentActionsProps = {
  url: string
  body: string
  viewerCanUpdate: boolean
  onReplySelect?: (quotedText: string) => void
  onEdit?: () => void
  onDelete?: () => void
  isDisabled?: boolean
  label?: string
}

const copyToClipboard = (text: string) => {
  void copyText(text)
}

export function CommentActions({url, body, viewerCanUpdate, onReplySelect, onEdit, onDelete, isDisabled, label = 'Comment actions'}: CommentActionsProps) {
  return (
    <ActionMenu>
      <ActionMenu.Anchor data-testid="comment-header-hamburger">
        <IconButton
          disabled={isDisabled}
          size="small"
          icon={KebabHorizontalIcon}
          variant="invisible"
          aria-label={label}
          tooltipDirection="n"
          description="More actions"
          className={styles.CommentActionsIconButton}
        />
      </ActionMenu.Anchor>
      <ActionMenu.Overlay>
        <ActionList>
          <ActionList.Item onSelect={() => copyToClipboard(url)}>
            <ActionList.LeadingVisual>
              <LinkIcon />
            </ActionList.LeadingVisual>
            Copy link
          </ActionList.Item>
          <ActionList.Item onSelect={() => copyToClipboard(body)}>
            <ActionList.LeadingVisual>
              <MarkdownIcon />
            </ActionList.LeadingVisual>
            Copy Markdown
          </ActionList.Item>
          {onReplySelect && (
            <ActionList.Item onSelect={() => onReplySelect(getQuotedText(body))}>
              <ActionList.LeadingVisual>
                <QuoteIcon />
              </ActionList.LeadingVisual>
              Quote reply
            </ActionList.Item>
          )}
          {viewerCanUpdate && onEdit && (
            <>
              <ActionList.Divider />
              <ActionList.Item onSelect={onEdit}>
                <ActionList.LeadingVisual>
                  <PencilIcon />
                </ActionList.LeadingVisual>
                Edit
              </ActionList.Item>
              {onDelete && (
                <ActionList.Item variant="danger" onSelect={onDelete}>
                  <ActionList.LeadingVisual>
                    <TrashIcon />
                  </ActionList.LeadingVisual>
                  Delete
                </ActionList.Item>
              )}
            </>
          )}
        </ActionList>
      </ActionMenu.Overlay>
    </ActionMenu>
  )
}
