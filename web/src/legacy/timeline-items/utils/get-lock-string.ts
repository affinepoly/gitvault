// Legacy source: packages/timeline-items/utils/get-lock-string.ts and constants/values.ts
// (`lockedReasonStrings`). Changed: accepts REST spellings (`too heated`, `off-topic`) and does not throw.
const lockedReasonStrings: Record<string, string> = {
  OFF_TOPIC: 'off topic',
  RESOLVED: 'resolved',
  SPAM: 'spam',
  TOO_HEATED: 'too heated',
}

export function getLockString(lockReason: string | null | undefined): string {
  if (!lockReason) return ''
  return lockedReasonStrings[lockReason.toUpperCase().replace(/[- ]/g, '_')] ?? lockReason
}
