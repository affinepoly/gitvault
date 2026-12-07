/*
 * Sidebar milestone row. Legacy sources: packages/issue-metadata/components/milestones/Milestone.tsx,
 * ProgressIcon.tsx; packages/item-picker-milestone/components/MilestoneDescription.tsx and
 * RelativeTimeDescription.tsx; packages/item-picker-base/constants/labels.ts (`milestones`).
 * Changed: takes the REST milestone (progress computed from open/closed issue counts).
 */
import { ActionList } from '@primer/react'
import { RelativeTime } from '../../components/RelativeTime'

import descriptionStyles from './MilestoneDescription.module.css'

export {milestoneProgress} from './milestone-progress'

export const MILESTONE_LABELS = {
  pastDue: 'Past due by',
  milestoneClosed: 'Closed',
  milestoneDue: 'Due by',
  noDueDate: 'No due date',
  progressPercentage: (progress: number) => (progress ? `, ${Math.round(progress)}% complete` : ', not started'),
}

export const ProgressIcon = ({progress}: {progress: number}) => (
  <svg role="presentation" width="16" height="16" style={{transform: 'rotate(-90deg)'}} data-testid="milestone-progress-icon">
    {progress < 1 ? null : (
      <path
        fillRule="evenodd"
        clipRule="evenodd"
        d="M10.0206 11.1074C9.68518 11.3949 9.18014 11.3561 8.8926 11.0206L5.8926 7.52061C5.62055 7.20322 5.63873 6.72989 5.93432 6.4343L7.43432 4.9343C7.74674 4.62188 8.25327 4.62188 8.56569 4.9343C8.87811 5.24672 8.87811 5.75325 8.56569 6.06567L7.58953 7.04182L10.1074 9.97935C10.3949 10.3148 10.3561 10.8198 10.0206 11.1074Z"
        fill="var(--fgColor-done, var(--color-done-fg))"
      />
    )}
    <circle stroke="var(--borderColor-default, var(--color-border-default))" strokeWidth="2" fill="transparent" cx="50%" cy="50%" r="6" />
    <circle
      style={{transition: 'stroke-dashoffset 0.35s'}}
      stroke="var(--fgColor-done, var(--color-done-fg))"
      strokeWidth="2"
      strokeDasharray={38}
      strokeDashoffset={38 - progress * 38}
      strokeLinecap="round"
      fill="transparent"
      cx="50%"
      cy="50%"
      r="6"
    />
  </svg>
)

const isInPreviousYears = (givenDate: Date, currentDate: Date) => givenDate.getFullYear() < currentDate.getFullYear()
const isGreaterThanAMonth = (givenDate: Date, currentDate: Date): boolean =>
  (givenDate.getFullYear() - currentDate.getFullYear()) * 12 + givenDate.getMonth() - currentDate.getMonth() >= 1

const RelativeTimeDescription = ({closed, givenDate, currentDate}: {closed: boolean; givenDate: Date; currentDate: Date}) => (
  <RelativeTime
    date={givenDate}
    day="numeric"
    month={closed ? 'short' : 'long'}
    tense={isInPreviousYears(givenDate, currentDate) ? undefined : closed && isGreaterThanAMonth(currentDate, givenDate) ? 'auto' : 'past'}
    year={closed && !isInPreviousYears(givenDate, currentDate) ? undefined : 'numeric'}
    format={closed ? 'auto' : 'elapsed'}
    precision={closed ? 'second' : isGreaterThanAMonth(givenDate, currentDate) ? 'month' : 'day'}
    data-testid="relative-time-description"
  />
)

const isToday = (givenDate: Date, currentDate: Date): boolean =>
  givenDate.getFullYear() === currentDate.getFullYear() &&
  givenDate.getMonth() === currentDate.getMonth() &&
  givenDate.getUTCDate() === currentDate.getUTCDate()

export const MilestoneDescription = ({
  closed,
  closedAt,
  dueOn,
  progressPercentage,
  showProgressPercentage = false,
}: {
  closed: boolean
  closedAt?: string | null
  dueOn?: string | null
  progressPercentage: number
  showProgressPercentage?: boolean
}) => {
  const date = closed ? closedAt : dueOn
  if (!date || isNaN(new Date(date).getTime())) return <>{MILESTONE_LABELS.noDueDate}</>
  const givenDate = new Date(date)
  const currentDate = new Date()
  const isPastDate = (dueOn ? givenDate < currentDate : false) && !isToday(givenDate, currentDate)
  const label = closed ? MILESTONE_LABELS.milestoneClosed : isPastDate ? MILESTONE_LABELS.pastDue : MILESTONE_LABELS.milestoneDue

  return (
    <div className={isPastDate && !closed ? descriptionStyles.danger : descriptionStyles.subtle}>
      {label}
      &nbsp;
      {!isPastDate && !closed ? (
        givenDate.toLocaleDateString('en-us', {month: 'long', year: 'numeric', day: 'numeric'})
      ) : (
        <RelativeTimeDescription closed={closed} givenDate={givenDate} currentDate={currentDate} />
      )}
      {progressPercentage && showProgressPercentage ? MILESTONE_LABELS.progressPercentage(progressPercentage) : ''}
    </div>
  )
}

export type SidebarMilestone = {
  id: string | number
  title: string
  url: string
  closed: boolean
  closedAt: string | null
  dueOn: string | null
  progressPercentage: number
}

export function Milestone({milestone}: {milestone: SidebarMilestone}) {
  return (
    <ActionList>
      <ActionList.LinkItem href={milestone.url} data-testid="milestone-container">
        <ActionList.LeadingVisual>
          <ProgressIcon progress={milestone.progressPercentage / 100} />
        </ActionList.LeadingVisual>
        {milestone.title}
        <ActionList.Description variant="block">
          <MilestoneDescription
            closed={milestone.closed}
            closedAt={milestone.closedAt}
            progressPercentage={milestone.progressPercentage}
            dueOn={milestone.dueOn}
            showProgressPercentage
          />
        </ActionList.Description>
      </ActionList.LinkItem>
    </ActionList>
  )
}
