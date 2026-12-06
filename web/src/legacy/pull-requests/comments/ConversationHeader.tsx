/*
 * Legacy source: packages/pull-requests/components/comments/ConversationHeader.tsx.
 * ConversationHeader.module.css is imported unchanged.
 * Changed: the collapse state is owned by the caller (no shared review-thread collapse store);
 * Tooltip comes from '@primer/react' (the v2 tooltip legacy imported from '@primer/react/next').
 */
import {ChevronDownIcon, ChevronRightIcon, FileSymlinkFileIcon} from '@primer/octicons-react'
import {Heading, IconButton, Label, Link, Tooltip} from '@primer/react'
import {clsx} from 'clsx'

import styles from './ConversationHeader.module.css'

type ConversationHeaderProps = {
  href: string
  isCollapsed: boolean
  isOutdated: boolean
  isResolved: boolean
  startLine?: number | null
  line?: number | null
  onNavigateToDiffComment?: () => void
  onToggleCollapsed: () => void
  path: string
  rightSideContent?: React.ReactElement | null
  headingLevel?: 'h1' | 'h2' | 'h3' | 'h4' | 'h5' | 'h6'
}

export function ConversationHeader({
  href,
  isCollapsed,
  isOutdated,
  isResolved,
  startLine,
  line,
  onToggleCollapsed,
  onNavigateToDiffComment,
  path,
  rightSideContent,
  headingLevel = 'h3',
}: ConversationHeaderProps) {
  const lineText = startLine ? `Lines ${startLine} - ${line}` : `Line ${line}`

  return (
    <div className="d-flex flex-row flex-items-center">
      <IconButton
        aria-label={isCollapsed ? 'Open review comment' : 'Close review comment'}
        icon={isCollapsed ? ChevronRightIcon : ChevronDownIcon}
        size="small"
        variant="invisible"
        onClick={onToggleCollapsed}
        className="ml-n1"
      />
      <Heading as={headingLevel} className="d-flex flex-items-center flex-1 min-width-0 mr-2 ml-1 f6 text-semibold">
        <Tooltip direction="n" text={path} type="label">
          <Link
            className={clsx(styles['file-name-overflow'], 'd-inline text-mono no-wrap overflow-hidden direction-rtl fgColor-default')}
            onClick={onNavigateToDiffComment}
            href={href}
            muted
          >
            {/* Keeps the path left-to-right inside the right-to-left (ellipsis on the left) container. */}
            &lrm;{path}&lrm;
          </Link>
        </Tooltip>
        {!!line && <span className="f6 fgColor-muted text-normal no-wrap ml-2">{lineText}</span>}
      </Heading>
      {isResolved && (
        <Label size="large" className="mx-1" variant="secondary">
          Resolved
        </Label>
      )}
      {isOutdated && !isResolved && (
        <Label size="large" className="mx-1" variant="attention">
          Outdated
        </Label>
      )}
      <IconButton
        as="a"
        aria-label="Jump to the comment in the diff"
        tooltipDirection="se"
        icon={FileSymlinkFileIcon}
        variant="invisible"
        href={href}
        onClick={onNavigateToDiffComment}
      />
      {rightSideContent}
    </div>
  )
}
