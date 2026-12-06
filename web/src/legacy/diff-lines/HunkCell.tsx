/*
 * Ported from the legacy packages/diff-lines/components/grid-cells/HunkCell.tsx.
 * Changed: the hunk header is plain text (legacy rendered server HTML); grid-cell button props
 * (`useGridCellButtonProps`) are dropped with keyboard grid navigation. The legacy caller
 * (ExpandableHunkHeaderDiffLine) passes expand buttons through `renderHunkButton`; expanding
 * context needs blob loading that the compare page does not have yet, so callers leave it out
 * and the kebab icon shows, as in the legacy view with `DiffFeature.expandLines` hidden.
 */
import type { ReactNode } from 'react';
import { lineAnchorFrom, lineOrientationFrom } from '../diffs/diff-line-helpers';
import { HunkKebabIcon } from '../diffs/HunkKebabIcon';
import { cellIdFrom, rowIdFrom } from './line-helpers';
import type { DiffLine } from './types';

/**
 * Renders a hunk header cell
 */
export function HunkCell({
  diffAnchor,
  diffLine,
  renderHunkButton,
}: {
  diffAnchor: string;
  diffLine: DiffLine;
  renderHunkButton?: () => ReactNode | null;
}) {
  const rowId = rowIdFrom(diffAnchor, diffLine);
  const cellId = cellIdFrom(rowId, 0);
  const lineAnchor = lineAnchorFrom(diffAnchor, lineOrientationFrom(diffLine.type), diffLine.blobLineNumber);

  return (
    <td
      colSpan={4}
      data-grid-cell-id={cellId}
      data-line-anchor={lineAnchor}
      role="gridcell"
      style={{
        userSelect: 'none',
        position: 'relative',
        backgroundColor: 'var(--bgColor-accent-muted, var(--color-accent-subtle))',
        flexGrow: 1,
      }}
      tabIndex={-1}
      valign="top"
      className="diff-hunk-cell focusable-grid-cell left-side"
    >
      <div className="d-flex flex-row">
        {renderHunkButton?.() ?? <HunkKebabIcon />}
        <code className="diff-text-cell hunk">
          <span className="diff-text-inner color-fg-muted">{diffLine.text}</span>
        </code>
      </div>
    </td>
  );
}
