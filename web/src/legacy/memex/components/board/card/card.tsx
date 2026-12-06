// Legacy sources (packages/memex/src/client/components/board/card/): index.tsx + card-base.tsx (card frame),
// card-internal-content.tsx (layout), header.tsx (HeaderInternal / IconAndTitle: state icon, "repo #n" or
// "Draft", assignee stack), title.tsx (SidePanelLink title) and card-label.tsx (field tokens). CSS modules copied
// unchanged.
// Changed: rendered from the REST item (`ProjectItem`) and its field values instead of MemexItemModel; titles
// and option names are plain text (legacy rendered sanitised HTML); read-only: no drag and drop, selection,
// keyboard moving or side panel; the context menu only offers "Move to" for the board's group field (wired
// by the caller to PATCH the item) and "Open in new tab"; agent task pills and sub-issue progress dropped.
import {KebabHorizontalIcon, LinkExternalIcon, LockIcon} from '@primer/octicons-react'
import {ActionList, ActionMenu, IconButton, Token} from '@primer/react'
import {clsx} from 'clsx'
import {Link} from 'react-router-dom'

import {
  fieldValue,
  fieldValueText,
  itemRepo,
  itemTitle,
  type IterationValue,
  type ItemLabel,
  type ItemMilestone,
  type ProjectField,
  type ProjectItem,
  type SelectOption,
} from '../../../../../api/projects'
import type {SimpleUser} from '../../../../../api/issues'
import {LabelToken} from '../../../../label-token/LabelToken'
import {SingleSelectToken} from '../../../../shared-single-select-components/SingleSelectToken'
import {isColorName} from '../../../../use-named-color/use-named-color'
import {AssigneeStack} from '../../common/assignee-stack'
import {ItemStateForTitle} from '../../item-state'
import baseStyles from './card-base.module.css'
import styles from './card-internal-content.module.css'
import headerStyles from './header.module.css'
import indexStyles from './index.module.css'
import labelStyles from './card-label.module.css'
import titleStyles from './title.module.css'

/** Field types memex shows as card labels (`isBoardLabelableColumn`). */
const LABELABLE = new Set(['labels', 'single_select', 'text', 'number', 'date', 'iteration', 'milestone', 'repository'])

export interface CardMoveTarget {
  id: string
  name: string
}

export interface CardProps {
  item: ProjectItem
  /** Fields visible in the view (Title and Assignees are shown in the header, the rest as labels). */
  visibleFields: ProjectField[]
  /** The field the board groups by (not repeated as a label). */
  groupFieldId?: number
  /** In-app route for issues / pull requests (`/owner/repo/issues/n`), or null. */
  routeFor: (item: ProjectItem) => string | null
  moveTargets?: CardMoveTarget[]
  currentColumnId?: string
  onMove?: (item: ProjectItem, target: CardMoveTarget) => void
}

export function Card({item, visibleFields, groupFieldId, routeFor, moveTargets, currentColumnId, onMove}: CardProps) {
  const isRedactedItem = item.content_type === 'RedactedItem'
  const fieldsToDisplay = visibleFields.filter(f => f.id !== groupFieldId && LABELABLE.has(f.data_type))
  const showAssignees = visibleFields.some(f => f.data_type === 'assignees')
  const assignees = (visibleFields.find(f => f.data_type === 'assignees') &&
    (fieldValue(item, visibleFields.find(f => f.data_type === 'assignees')!.id) as SimpleUser[] | null)) || []
  const labels = fieldsToDisplay.flatMap(field => cardLabels(field, item))

  return (
    <div
      className={clsx(baseStyles.CardBase, indexStyles.CardBaseWithSash, 'board-view-column-card', isRedactedItem && indexStyles.isRedacted, indexStyles.dragDisabled)}
      data-board-card-id={item.id}
    >
      <div className={clsx(styles.Box, isRedactedItem && styles.isRedacted)}>
        <div className={styles.Box_1}>
          <CardHeader
            item={item}
            assignees={showAssignees ? assignees : []}
            moveTargets={moveTargets}
            currentColumnId={currentColumnId}
            onMove={onMove}
            route={routeFor(item)}
          />
          <CardTitle item={item} route={routeFor(item)} />
        </div>
        {labels.length > 0 && (
          <ul aria-label="Fields" className={styles.Box_2}>
            {labels}
          </ul>
        )}
      </div>
    </div>
  )
}

function CardHeader({
  item,
  assignees,
  moveTargets,
  currentColumnId,
  onMove,
  route,
}: {
  item: ProjectItem
  assignees: SimpleUser[]
  moveTargets?: CardMoveTarget[]
  currentColumnId?: string
  onMove?: (item: ProjectItem, target: CardMoveTarget) => void
  route: string | null
}) {
  let icon: React.ReactNode
  let title: React.ReactNode
  if (item.content_type === 'RedactedItem') {
    icon = <LockIcon className="fgColor-muted" />
    title = (
      <>
        <div className={headerStyles.Box_1} />
        <h3 className="sr-only">Access prohibited</h3>
      </>
    )
  } else if (item.content_type === 'DraftIssue') {
    icon = <ItemStateForTitle item={item} />
    title = <span className={headerStyles.Text}>Draft</span>
  } else {
    const repo = itemRepo(item)
    icon = <ItemStateForTitle item={item} />
    title = (
      <span className={headerStyles.Text}>
        {repo?.name} #{item.content?.number}
      </span>
    )
  }
  const targets = (moveTargets ?? []).filter(t => t.id !== currentColumnId)
  const hasMenu = item.content_type !== 'RedactedItem' && (targets.length > 0 || route)

  return (
    <div className={clsx(styles.Header)}>
      <div className={headerStyles.Box_2}>
        <div className={clsx(headerStyles.Box_4, !hasMenu && 'js-disable-context-menu')}>
          <div className={headerStyles.Box_5}>{icon}</div>
          <div>{title}</div>
          {hasMenu && (
            <div className="js-context-menu-trigger">
              <ActionMenu>
                <ActionMenu.Anchor>
                  <IconButton
                    variant="invisible"
                    icon={KebabHorizontalIcon}
                    aria-label={`More actions for ${itemTitle(item)}`}
                    className={headerStyles.IconButton}
                  />
                </ActionMenu.Anchor>
                <ActionMenu.Overlay className={headerStyles.ActionMenuOverlay} anchorSide="inside-right">
                  <ActionList>
                    {route ? (
                      <ActionList.LinkItem href={`#${route}`} target="_blank" rel="noreferrer">
                        <ActionList.LeadingVisual>
                          <LinkExternalIcon />
                        </ActionList.LeadingVisual>
                        Open in new tab
                      </ActionList.LinkItem>
                    ) : null}
                    {targets.length > 0 && onMove ? (
                      <ActionList.Group>
                        <ActionList.GroupHeading>Move to column</ActionList.GroupHeading>
                        {targets.map(t => (
                          <ActionList.Item key={t.id} onSelect={() => onMove(item, t)}>
                            {t.name}
                          </ActionList.Item>
                        ))}
                      </ActionList.Group>
                    ) : null}
                  </ActionList>
                </ActionMenu.Overlay>
              </ActionMenu>
            </div>
          )}
        </div>
        <div className={headerStyles.Box_3}>{assignees.length > 0 ? <AssigneeStack assignees={assignees} alignRight /> : null}</div>
      </div>
    </div>
  )
}

function CardTitle({item, route}: {item: ProjectItem; route: string | null}) {
  if (item.content_type === 'RedactedItem') return null
  const text = itemTitle(item)
  if (route) {
    return (
      <Link to={route} className={titleStyles.Link}>
        <h3 className="d-inline f5 text-normal">
          <span className={titleStyles.SanitizedHtml_1}>{text}</span>
        </h3>
      </Link>
    )
  }
  return (
    <h3 className="d-inline f5 text-normal">
      <span className={titleStyles.SanitizedHtml}>{text}</span>
    </h3>
  )
}

/**
 * Legacy `TooltipLabel` wrapped a clickable token (click filters the view) in a Primer Tooltip. Tokens are not
 * interactive here (no filter bar), and Primer's Tooltip needs an interactive child, so the label is a `title`
 * plus an accessible name on the list item.
 */
function TooltipLabel({label, children}: {label: string; children: React.ReactElement}) {
  return (
    <li className={labelStyles.cardLabel} title={label} aria-label={label}>
      {children}
    </li>
  )
}

/** `card-label.tsx` `CardLabel`: one token (or several for labels) per labelable field with a value. */
function cardLabels(field: ProjectField, item: ProjectItem): React.ReactNode[] {
  const value = fieldValue(item, field.id)
  if (value === null || value === undefined || value === '') return []
  switch (field.data_type) {
    case 'labels':
      return (value as ItemLabel[]).map(label => (
        <li key={`${field.id}-${label.id}`} className={labelStyles.cardLabel}>
          <LabelToken text={label.name} fillColor={`#${label.color}`} aria-label={`Label: ${label.name}`} />
        </li>
      ))
    case 'single_select': {
      const option = value as SelectOption
      return [
        <TooltipLabel key={field.id} label={`${field.name}: ${option.name.raw}`}>
          <SingleSelectToken option={{name: option.name.raw, color: isColorName(option.color) ? option.color : 'GRAY'}} />
        </TooltipLabel>,
      ]
    }
    case 'milestone':
      return [
        <TooltipLabel key={field.id} label={`${field.name}: ${(value as ItemMilestone).title}`}>
          <Token text={(value as ItemMilestone).title} />
        </TooltipLabel>,
      ]
    case 'iteration':
      return [
        <TooltipLabel key={field.id} label={`${field.name}: ${(value as IterationValue).title.raw}`}>
          <Token text={(value as IterationValue).title.raw} />
        </TooltipLabel>,
      ]
    default: {
      const text = fieldValueText(value, field.data_type)
      if (!text) return []
      return [
        <TooltipLabel key={field.id} label={`${field.name}: ${text}`}>
          <Token text={field.data_type === 'number' ? `${field.name}: ${text}` : text} />
        </TooltipLabel>,
      ]
    }
  }
}
