/** Legacy source: packages/repos-pulse/helpers/infographic-helpers.ts (unchanged). */

export function pluralize(count: number, singular: string, plural?: string): string {
  if (count === 1) return `${singular}`;
  return `${plural || `${singular}s`}`;
}

export function hasHave(count: number): string {
  return count === 1 ? 'has' : 'have';
}

/** Full month format, e.g. "May 25, 2016" (year omitted for the current year when asked). */
export function fullMonthDate(date: Date | string, omitCurrentYear = false): string {
  const dateObj = date instanceof Date ? date : new Date(String(date));
  // A malformed date from the API shows as unknown rather than breaking the page.
  if (isNaN(dateObj.getTime())) return 'unknown date';
  const currentYear = new Date().getFullYear();
  const options: Intl.DateTimeFormatOptions = { month: 'short', day: 'numeric' };
  if (!omitCurrentYear || dateObj.getFullYear() !== currentYear) options.year = 'numeric';
  return dateObj.toLocaleDateString('en-US', options);
}

export function createRelativeTimeProps(time: Date | string, className?: string): { datetime: string; className: string; children: string } {
  const dateObj = time instanceof Date ? time : new Date(String(time));
  const displayText = fullMonthDate(dateObj);
  const isoDateTime = dateObj instanceof Date && !isNaN(dateObj.getTime()) ? dateObj.toISOString() : '';
  const classes = ['no-wrap', className].filter(Boolean).join(' ');
  return { datetime: isoDateTime, className: classes, children: displayText };
}
