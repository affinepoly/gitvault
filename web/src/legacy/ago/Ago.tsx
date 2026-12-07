// Legacy source: packages/ago/Ago.tsx (internal imports rewritten to local paths).
import {isFeatureEnabled} from '../shims/feature-flags'
import { Truncate, Link } from '@primer/react'
import { RelativeTime } from '../../components/RelativeTime'
import {clsx} from 'clsx'
import type {ComponentProps} from 'react'

import styles from './Ago.module.css'

const millisecond = 1
const second = millisecond * 1000
const minute = second * 60
const hour = minute * 60
const day = hour * 24
const month = day * 30
const timeIntervals = [
  {unit: 'month', ms: month},
  {unit: 'day', ms: day},
  {unit: 'hour', ms: hour},
  {unit: 'minute', ms: minute},
  {unit: 'second', ms: second},
]
const fullDateFormatter = new Intl.DateTimeFormat(undefined, {
  year: 'numeric',
  month: 'short',
  day: 'numeric',
  hour: 'numeric',
  minute: 'numeric',
  second: undefined,
  timeZoneName: 'short',
})
const longDateFormatter = new Intl.DateTimeFormat(undefined, {year: 'numeric', month: 'short', day: 'numeric'})
const shortDateFormatter = new Intl.DateTimeFormat(undefined, {month: 'short', day: 'numeric'})

type AgoProps = {
  timestamp: Date
  linkUrl?: string | undefined
  usePreposition?: boolean
  className?: string
}

type MicroRelativeTimeProps = Omit<ComponentProps<typeof RelativeTime>, 'format' | 'tense' | 'threshold'>

export function MicroRelativeTime(props: MicroRelativeTimeProps) {
  return <RelativeTime {...props} format="micro" tense="past" threshold="P30D" />
}

export function IssueRelativeTime({
  datetime,
  className,
  'data-testid': testId,
}: {
  datetime: string
  className?: string
  'data-testid'?: string
}) {
  const date = new Date(datetime)
  const fallbackText = `on ${date.toLocaleDateString('en-US', {month: 'short', day: 'numeric', year: 'numeric'})}`
  if (isFeatureEnabled('issue_relative_time_micro')) {
    return (
      <RelativeTime
        format="micro"
        tense="past"
        threshold="P30D"
        datetime={datetime}
        className={className}
        data-testid={testId}
      >
        {fallbackText}
      </RelativeTime>
    )
  }
  return (
    <RelativeTime date={date} className={className} data-testid={testId}>
      {fallbackText}
    </RelativeTime>
  )
}

const isValidDate = (d: unknown): d is Date => d instanceof Date && !Number.isNaN(d.getTime())

export function agoString(timestamp: Date, usePreposition = true) {
  // A malformed date from the API: no text rather than a RangeError from Intl.
  if (!isValidDate(timestamp)) return ''
  let timeString = ''
  const now = new Date()
  const difference = now.getTime() - timestamp.getTime()
  const interval = timeIntervals.find(i => i.ms < difference)

  // If the difference is greater than a month, just show the date
  if (interval && interval.unit !== 'month') {
    const ago = Math.floor(difference / interval.ms)
    if (interval.unit === 'day' && ago === 1) {
      timeString = `yesterday`
    } else {
      timeString = `${ago} ${interval.unit}${ago > 1 ? 's' : ''} ago`
    }
  } else {
    const formatter = timestamp.getFullYear() === now.getFullYear() ? shortDateFormatter : longDateFormatter
    timeString = `${usePreposition ? 'on ' : ''}${formatter.format(timestamp)}`
  }

  return timeString
}

// Primer Pattern Request: https://gitvault.com/gitvault/primer/issues/955
/**
 * @deprecated
 * use Primer's `RelativeTime` element instead
 */
export function Ago({timestamp, usePreposition = true, linkUrl, className}: AgoProps) {
  if (!isValidDate(timestamp)) return null
  const timeString = agoString(timestamp, usePreposition)
  const fullDateString = fullDateFormatter.format(timestamp)

  if (!linkUrl) {
    return (
      <Truncate inline title={fullDateString}>
        {/* eslint-disable-next-line gitvault/a11y-no-title-attribute */}
        <span title={fullDateString} className={className}>
          {timeString}
        </span>
      </Truncate>
    )
  }

  return (
    <Link href={linkUrl} target="_blank" className={clsx(styles.AgoTimestampLink, className)}>
      <Truncate inline title={fullDateString}>
        {/* eslint-disable-next-line gitvault/a11y-no-title-attribute */}
        <span title={fullDateString} className={styles.timestampText}>
          {timeString}
        </span>
      </Truncate>
    </Link>
  )
}
