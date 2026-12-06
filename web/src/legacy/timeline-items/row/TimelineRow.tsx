// Legacy source: packages/timeline-items/components/row/TimelineRow.tsx.
// Changed: no link interception (plain anchors under hash routing), no feature flags
// (`issue_inline_avatars` off, `primer_react_timeline_list_semantics` off), no passthrough context.
import type {Icon} from '@primer/octicons-react'
import {Timeline} from '@primer/react'
import {useSlots} from '@primer/react/experimental'
import {clsx} from 'clsx'
import type React from 'react'

import {Ago} from './Ago'
import {EventActor, type EventActorFragment} from './EventActor'
import styles from './row.module.css'
import timelineRowStyles from './TimelineRow.module.css'

type TimelineRowType = {
  actor: EventActorFragment | null | undefined
  highlighted: boolean
  createdAt: string
  deepLinkUrl: string
  showAgoTimestamp?: boolean
  showActorName?: boolean
  children: React.ReactNode
  leadingIcon?: Icon
  iconColoring?: {
    color?: string
    backgroundColor?: string
  }
  fillRow?: boolean
  rowClassName?: string
}

type EventRowSlotsConfig = {
  trailing: typeof Trailing
  secondary: typeof Secondary
  main: typeof Main
}

type RowSlots = ReturnType<typeof useSlots<EventRowSlotsConfig>>

const Row = ({actor, children, ...props}: TimelineRowType) => {
  const slots = useSlots<EventRowSlotsConfig>(children, {
    trailing: Trailing,
    secondary: Secondary,
    main: Main,
  })

  return <RowBase actorData={actor ?? null} slots={slots} {...props} />
}

type RowBaseType = Omit<TimelineRowType, 'children' | 'actor'> & {
  slots: RowSlots
  actorData?: EventActorFragment | null
}

export const RowBase = ({
  showActorName = true,
  showAgoTimestamp = true,
  highlighted,
  createdAt,
  deepLinkUrl,
  leadingIcon,
  iconColoring,
  slots,
  actorData,
  fillRow,
  rowClassName,
}: RowBaseType) => {
  const LeadingIconComponent = leadingIcon

  return (
    <Timeline.Item
      className={clsx(timelineRowStyles.Timeline_Item, rowClassName)}
      // Nested in the entry wrapper (the list item, utils/LayoutHelpers), not directly in a list.
      role="none"
      style={{'--timelineBadge-bgColor': iconColoring?.backgroundColor} as React.CSSProperties}
    >
      <Timeline.Badge className={clsx(highlighted && timelineRowStyles.highlightedBadge)}>
        {LeadingIconComponent && (
          <span style={{color: iconColoring?.color}} className="d-flex">
            <LeadingIconComponent className={timelineRowStyles.Octicon} />
          </span>
        )}
      </Timeline.Badge>
      <Timeline.Body className={clsx('TimelineBody', styles.body, fillRow && styles.fillRow)}>
        <div className={styles.timelineBodyRowContainer}>
          <div className={styles.timelineBodyContent}>
            <EventActor actor={actorData || null} showAvatarOnly={!showActorName} />
            {slots[0].main}
            {showAgoTimestamp && <Ago timestamp={new Date(createdAt)} linkUrl={deepLinkUrl} />}
          </div>
          <div className={styles.timelineBodyTrailingContent}>{slots[0].trailing}</div>
        </div>
        <div>{slots[0].secondary}</div>
      </Timeline.Body>
    </Timeline.Item>
  )
}

function Trailing(props: React.PropsWithChildren) {
  return <div data-trailing>{props.children}</div>
}

function Secondary(props: React.PropsWithChildren) {
  return <div data-secondary>{props.children}</div>
}

function Main(props: React.PropsWithChildren) {
  return <>{props.children}</>
}

export const TimelineRow = Object.assign(Row, {
  Trailing,
  Secondary,
  Main,
})
