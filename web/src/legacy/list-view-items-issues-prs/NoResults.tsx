// Legacy source: packages/list-view-items-issues-prs/components/NoResults.tsx (LABELS inlined).
// The legacy `.blankslate` markup is rendered with Primer React's Blankslate (@primer/css 22 has no
// .blankslate classes).
import { Blankslate } from '@primer/react/experimental'

export type NoResultsProps = {
  id?: string
  ariaLabel?: string
}

export const NoResults = ({id, ariaLabel}: NoResultsProps) => (
  <div id={id} role="region" aria-label={ariaLabel} aria-live="polite" aria-atomic="true">
    <Blankslate>
      <Blankslate.Heading as="h3">No results</Blankslate.Heading>
      <Blankslate.Description>Try adjusting your search filters.</Blankslate.Description>
    </Blankslate>
  </div>
)
