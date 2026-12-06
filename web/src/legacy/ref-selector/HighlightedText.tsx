/*
 * Imported from the legacy frontend: packages/ref-selector/HighlightedText.tsx
 * (+ HighlightedText.module.css, unchanged). Changes: formatting only.
 */
import styles from './HighlightedText.module.css';

function splitTextBySearchTerm(text: string, search: string) {
  if (!search) {
    return [text];
  }

  const splitLowercase = text.toLowerCase().split(search.toLowerCase());
  if (splitLowercase.length < 2) {
    return [text];
  }

  let idx = 0;
  const out = [];
  for (const component of splitLowercase) {
    out.push(text.substring(idx, idx + component.length));
    idx += component.length;
    out.push(text.substring(idx, idx + search.length));
    idx += search.length;
  }
  return out;
}

/**
 * @param text the text to highlight
 * @param search the search term to highlight within the text
 * @param hideOverflow
 * @returns the text with the search term highlighted
 */
export function HighlightedText({
  text,
  search,
  hideOverflow = false,
  overflowWidth = 0,
}: {
  text: string;
  search: string;
  hideOverflow?: boolean;
  overflowWidth?: number;
}) {
  const segments = splitTextBySearchTerm(text, search);
  const nodes = segments.map((segment, index) =>
    index % 2 === 1 ? (
      <strong className="color-fg-default" key={index}>
        {segment}
      </strong>
    ) : (
      segment
    ),
  );
  const overflowVal = hideOverflow ? 'hidden' : 'visible';
  const overflowWidthVal = overflowWidth ? `${overflowWidth}px` : undefined;

  return (
    <div
      style={{
        maxWidth: overflowWidthVal,
        overflow: overflowVal,
        color: search.length ? 'var(--fgColor-muted)' : 'var(--fgColor-default)',
      }}
      className={styles.HighlightedText}
    >
      {nodes}
    </div>
  );
}
