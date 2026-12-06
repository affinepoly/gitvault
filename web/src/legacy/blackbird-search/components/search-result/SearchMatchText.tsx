// Legacy source: packages/blackbird-search/components/search-result/SearchMatchText.tsx (internal imports rewritten to local paths).
import type {SafeHTMLString} from '../../../shims/safe-html'
import {clsx} from 'clsx'
import {Fragment, type CSSProperties} from 'react'

import styles from './SearchMatchText.module.css'

type SearchMatchTextProps = {
  /**
   * An escaped HTML string with an <em> around the matching substring.
   */
  text: SafeHTMLString

  /**
   * Optional prop to pass into the text component for fontWeight.
   */
  fontWeight?: string

  className?: string

  /**
   * BCP 47 language tag for the text content (e.g. "zh", "ja", "fr").
   * When provided, emits a `lang` attribute on the wrapping element so screen
   * readers switch to the correct voice/language for non-English content.
   * Do not pass an empty string — omit the prop entirely when the language is unknown.
   *
   * TODO: Wire backend-provided language signals into callers (e.g. a
   * `description_language` field on the search result payload) so this prop can
   * be populated automatically.
   */
  lang?: string
}

export default function SearchMatchText({text, fontWeight, className, lang}: SearchMatchTextProps) {
  const normalizedLang = lang?.trim() || undefined

  return (
    <span
      className={clsx(styles.searchMatchText, className)}
      style={fontWeight ? ({fontWeight} as CSSProperties) : undefined}
      lang={normalizedLang}
    >
      {highlightSegments(text).map((seg, i) =>
        // eslint-disable-next-line @eslint-react/no-array-index-key
        seg.match ? <em key={i}>{seg.text}</em> : <Fragment key={i}>{seg.text}</Fragment>,
      )}
    </span>
  )
}

/**
 * Ported: instead of injecting the escaped HTML, split it on the `<em>` match
 * markers and decode each piece as text, so matches stay highlighted without
 * rendering markup.
 */
export function highlightSegments(html: string): {text: string; match: boolean}[] {
  // Entities are decoded by hand: DOMParser would drop whitespace at the edges of each piece.
  const named: Record<string, string> = {amp: '&', lt: '<', gt: '>', quot: '"', apos: "'", nbsp: '\u00a0'}
  const decode = (h: string) =>
    h
      .replace(/<[^>]*>/g, '')
      .replace(/&(#x[0-9a-f]+|#\d+|[a-z]+);/gi, (m, e: string) => {
        if (e[0] === '#') {
          const code = e[1] === 'x' || e[1] === 'X' ? parseInt(e.slice(2), 16) : parseInt(e.slice(1), 10)
          return Number.isFinite(code) ? String.fromCodePoint(code) : m
        }
        return named[e.toLowerCase()] ?? m
      })
  return html
    .split(/(<em>[\s\S]*?<\/em>)/)
    .filter(part => part !== '')
    .map(part => {
      const m = part.match(/^<em>([\s\S]*?)<\/em>$/)
      return m ? {text: decode(m[1] ?? ''), match: true} : {text: decode(part), match: false}
    })
}
