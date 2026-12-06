/*
 * Legacy source: packages/commenting/components/CommentActions.tsx.
 * Kept: the kebab menu with Copy link, Copy Markdown, Quote reply and Edit.
 * Dropped (no REST endpoints in the Rust backend yet): hide/unhide, pin/unpin, delete, report,
 * block, "Reference in a new issue".
 */
import {KebabHorizontalIcon, LinkIcon, MarkdownIcon, PencilIcon, QuoteIcon} from '@primer/octicons-react'
import {ActionList, ActionMenu, IconButton} from '@primer/react'

import styles from './CommentActions.module.css'
import {getQuotedText} from './quote'

export type CommentActionsProps = {
  url: string
  body: string
  viewerCanUpdate: boolean
  onReplySelect?: (quotedText: string) => void
  onEdit?: () => void
  isDisabled?: boolean
  label?: string
}

const copyToClipboard = (text: string) => {
  void navigator.clipboard?.writeText(text).catch(() => undefined)
}

export function CommentActions({url, body, viewerCanUpdate, onReplySelect, onEdit, isDisabled, label = 'Comment actions'}: CommentActionsProps) {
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
            </>
          )}
        </ActionList>
      </ActionMenu.Overlay>
    </ActionMenu>
  )
}
