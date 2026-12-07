/**
 * Primer's RelativeTime, tolerant of malformed dates: the underlying <relative-time> element calls
 * `toISOString()` on its date and throws a RangeError for an invalid one, which took the whole page
 * down (UI fuzzer rerun, compare view under API mutation). An invalid `datetime` / `date` renders
 * the fallback children (or nothing) as plain text instead.
 */
import { RelativeTime as PrimerRelativeTime } from '@primer/react';
import type { ComponentProps } from 'react';

import { isValidDateInput } from './relative-time-input';

export type RelativeTimeProps = ComponentProps<typeof PrimerRelativeTime>;

export function RelativeTime(props: RelativeTimeProps) {
  const { datetime, date } = props as { datetime?: unknown; date?: unknown };
  if (!isValidDateInput(datetime, date)) return <span className={props.className}>{props.children ?? null}</span>;
  return <PrimerRelativeTime {...props} />;
}
