// Legacy source: packages/list-view-items-issues-prs/components/NoResults.tsx (LABELS inlined).
export type NoResultsProps = {
  id?: string
  ariaLabel?: string
}

export const NoResults = ({id, ariaLabel}: NoResultsProps) => (
  <div id={id} className="blankslate" role="region" aria-label={ariaLabel} aria-live="polite" aria-atomic="true">
    <h3 className="blankslate-heading">No results</h3>
    <p>Try adjusting your search filters.</p>
  </div>
)
