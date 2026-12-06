/*
 * Ported from the legacy packages/diff-lines/components/simple-diff/LineTextWrapper.tsx.
 * Changed: renders the plain line text instead of server-sanitised HTML (`VerifiedHTMLDiv`
 * with syntax highlighting), so the inner element is a <span> holding text.
 */
import { clsx } from 'clsx';
import { memo } from 'react';
import type { DiffLineType } from '../diffs/types';

// the actual diff line text itself needs to be memoized because otherwise when the parent re-renders, any
// selections (either from click dragging selection or from control+f highlighting) will be lost
export const LineTextWrapper = memo(function LineTextWrapperComponent({
  lineText,
  lineType,
  lineTypeCharacter,
}: {
  lineText: string;
  lineType: DiffLineType;
  lineTypeCharacter: string | undefined;
}) {
  return (
    <code
      className={clsx('diff-text syntax-highlighted-line', {
        addition: lineType === 'ADDITION',
        deletion: lineType === 'DELETION',
      })}
    >
      {lineTypeCharacter && <span className="diff-text-marker">{lineTypeCharacter}</span>}
      <span className="diff-text-inner">{lineText}</span>
    </code>
  );
});
