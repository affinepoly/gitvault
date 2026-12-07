/** Whether RelativeTime's `datetime` / `date` props can be shown (absent counts as fine). */
export function isValidDateInput(datetime: unknown, date: unknown): boolean {
  if (date !== undefined && date !== null) return date instanceof Date && !Number.isNaN(date.getTime());
  if (datetime === undefined || datetime === null) return true;
  return typeof datetime === 'string' && !Number.isNaN(Date.parse(datetime));
}
