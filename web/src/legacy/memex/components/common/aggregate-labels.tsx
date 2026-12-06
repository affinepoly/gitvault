// Legacy source: packages/memex/src/client/components/common/aggregate-labels.tsx (CSS copied unchanged).
// Changed: `FieldAggregate` defined locally (field sums are not configurable here); testIdProps from the shim.
import {CounterLabel, Label} from '@primer/react'
import {clsx} from 'clsx'

import {testIdProps} from '../../../shims/test-id-props'
import styles from './aggregate-labels.module.css'

export interface FieldAggregate {
  name: string
  sum: number
}

interface AggregateLabelsProps {
  aggregates: Array<FieldAggregate>
  hideItemsCount: boolean
  itemsCount: number
  columnLimit?: number
  counterClassName?: string
}

export function getAggregateDisplayValue(aggregate: FieldAggregate): string {
  if (Number.isInteger(aggregate.sum)) return aggregate.sum.toString()
  const rounded = aggregate.sum.toFixed(2)
  // Remove trailing zeroes (e.g., 123.190 -> 123.19) after the decimal point
  return rounded.replace(/\.?0+$/, '')
}

export const AggregateLabels = ({
  aggregates,
  hideItemsCount,
  itemsCount,
  columnLimit,
  counterClassName,
}: AggregateLabelsProps) => {
  const {itemCountContent, className} = getColumnLimitAndCountState({columnLimit, itemsCount})
  return (
    <>
      {!hideItemsCount && (
        <CounterLabel className={clsx(counterClassName, className)} {...testIdProps('column-items-counter')}>
          {itemCountContent}
        </CounterLabel>
      )}
      {aggregates.map(aggregate => (
        <Label
          key={`aggregate-sum-${aggregate.name}`}
          {...testIdProps(`column-sum-${aggregate.name}`)}
          className={clsx(counterClassName, styles.Label)}
        >
          {aggregate.name}: {getAggregateDisplayValue(aggregate)}
        </Label>
      ))}
    </>
  )
}

function getColumnLimitAndCountState({
  columnLimit,
  itemsCount,
}: {
  columnLimit: number | undefined
  itemsCount: number
}): {
  itemCountContent: string | number
  className: string | undefined
} {
  if (typeof columnLimit === 'undefined') {
    return {
      itemCountContent: itemsCount,
      className: styles.default,
    }
  }

  return {
    itemCountContent: `${itemsCount} / ${columnLimit}`,
    className: columnLimit < itemsCount ? styles.danger : styles.default,
  }
}
