// Ported unchanged from legacy packages/repos-rules/helpers/string.ts (imports re-pointed to the ported packages).
export function pluralize(
  count: number,
  singular: string,
  pluralStringOrLookup: string | {[singular: string]: string},
  showCount = true,
) {
  let plural: string

  if (typeof pluralStringOrLookup === 'object') {
    // eslint-disable-next-line @typescript-eslint/no-non-null-assertion
    plural = pluralStringOrLookup[singular]!
  } else {
    plural = pluralStringOrLookup
  }

  const text = count === 1 ? singular : plural

  if (!showCount) {
    return text
  }

  return count > 100 ? `100+ ${text}` : `${count} ${text}`
}

export function capitalize(text: string) {
  // eslint-disable-next-line @typescript-eslint/no-non-null-assertion
  return text[0]!.toUpperCase() + text.slice(1)
}

export function humanize(text: string) {
  return text.replaceAll('_', ' ')
}

// Formats a duration in milliseconds into a short, human-readable string,
// e.g. 42 -> "42ms", 1234 -> "1.2s".
export function formatDuration(durationMs: number) {
  const roundedMs = Math.round(durationMs)
  if (roundedMs < 1000) {
    return `${roundedMs}ms`
  }

  return `${(durationMs / 1000).toFixed(1)}s`
}
