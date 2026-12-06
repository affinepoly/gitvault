/*
 * Reduced port of the legacy packages/diff-lines/components/simple-diff/SimpleUnifiedDiffRow.tsx.
 * Kept: the three-cell row (old number, new number, code), the legacy global class names
 * (`diff-line-row`, `new-diff-line-number`, `diff-line-number-neutral`, `empty-diff-line`,
 * `diff-text-cell`), data attributes, the `getLineBackgroundColor` colours, the trimmed
 * +/- marker and the "no newline" icon. HUNK rows render a `HunkCell` (legacy
 * ExpandableHunkHeaderDiffLine without expand buttons).
 * Dropped: the zustand diff store (selection, action bar, dialog mode), inline comment
 * threads, annotations, the comment indicator, hidden-unicode alerts and mouse handlers.
 * Clicking a line number selects that row locally (`selected` / `onSelectLine`).
 */
import { NoEntryIcon } from '@primer/octicons-react';
import { clsx } from 'clsx';
import { memo } from 'react';
import { lineAnchorFrom, lineOrientationFrom, lineIdentifierFrom } from '../diffs/diff-line-helpers';
import type { DiffLineType } from '../diffs/types';
import { HunkCell } from './HunkCell';
import { LineTextWrapper } from './LineTextWrapper';
import { calculateDiffLineCodeCellGutter, cellIdFrom, getLineBackgroundColor, rowIdFrom, trimDiffLineText } from './line-helpers';
import type { DiffLine } from './types';

const DIMMED_LINE_NUMBER_TYPES: DiffLineType[] = ['CONTEXT', 'INJECTED_CONTEXT'];
const EMPTY_CELL_CLASS_NAMES = 'focusable-grid-cell new-diff-line-number empty-diff-line left-side';
const LINE_NUMBER_CELL_CLASS_NAMES = 'focusable-grid-cell new-diff-line-number left-side';

export const SimpleUnifiedDiffRow = memo(function SimpleUnifiedDiffRowComponent({
  diffAnchor,
  diffLine,
  isSelected = false,
  onSelectLine,
}: {
  diffAnchor: string;
  diffLine: DiffLine;
  isSelected?: boolean;
  onSelectLine?: (lineAnchor: string) => void;
}) {
  const isHunkRow = diffLine.type === 'HUNK';
  const showLeftNumber = diffLine.type !== 'ADDITION';
  const showRightNumber = diffLine.type !== 'DELETION';
  const rowId = rowIdFrom(diffAnchor, diffLine);
  const lineNumberBackgroundColor = getLineBackgroundColor(diffLine.type, true, isSelected) || undefined;
  const codeBackgroundColor = getLineBackgroundColor(diffLine.type, false, isSelected) || undefined;
  const [lineText, lineTypeCharacter] = trimDiffLineText(diffLine.text, diffLine.type);
  const showLineTypeCharacter = lineTypeCharacter && ['+', '-'].includes(lineTypeCharacter);
  const isLeftSide = diffLine.type === 'DELETION';
  const lineSide = isLeftSide ? 'LEFT' : 'RIGHT';
  const commentIndicatorGutterSize = calculateDiffLineCodeCellGutter({ hasThreads: false });
  const leftLineNumberCellId = cellIdFrom(rowId, 0);
  const rightLineNumberCellId = cellIdFrom(rowId, 1);
  const codeCellId = cellIdFrom(rowId, 2);
  const lineAnchor = lineAnchorFrom(diffAnchor, lineOrientationFrom(diffLine.type), diffLine.blobLineNumber);
  const select = () => onSelectLine?.(lineAnchor);

  return (
    <tr className="diff-line-row" data-row-selected={isSelected} id={isHunkRow ? undefined : lineIdentifierFrom(lineAnchor)}>
      {isHunkRow ? (
        <HunkCell diffAnchor={diffAnchor} diffLine={diffLine} />
      ) : (
        <>
          {showLeftNumber ? (
            <td
              className={clsx(LINE_NUMBER_CELL_CLASS_NAMES, DIMMED_LINE_NUMBER_TYPES.includes(diffLine.type) && 'diff-line-number-neutral')}
              data-diff-side="left"
              data-diff-line-key={diffLine.key}
              data-first-unified-line-number-cell="true"
              data-grid-cell-id={leftLineNumberCellId}
              data-line-number={diffLine.left ?? undefined}
              data-selected={isSelected}
              role="gridcell"
              style={{ backgroundColor: lineNumberBackgroundColor }}
              tabIndex={-1}
              onClick={select}
            >
              {diffLine.left}
            </td>
          ) : (
            <td
              style={{ backgroundColor: lineNumberBackgroundColor }}
              data-grid-cell-id={leftLineNumberCellId}
              data-selected={isSelected}
              className={EMPTY_CELL_CLASS_NAMES}
              role="gridcell"
              tabIndex={-1}
            />
          )}
          {showRightNumber ? (
            <td
              className={clsx(LINE_NUMBER_CELL_CLASS_NAMES, DIMMED_LINE_NUMBER_TYPES.includes(diffLine.type) && 'diff-line-number-neutral')}
              data-diff-side="right"
              data-diff-line-key={diffLine.key}
              data-first-unified-line-number-cell="false"
              data-grid-cell-id={rightLineNumberCellId}
              data-line-number={diffLine.right ?? undefined}
              data-selected={isSelected}
              role="gridcell"
              style={{ backgroundColor: lineNumberBackgroundColor }}
              tabIndex={-1}
              onClick={select}
            >
              {diffLine.right}
            </td>
          ) : (
            <td
              style={{ backgroundColor: lineNumberBackgroundColor }}
              data-grid-cell-id={rightLineNumberCellId}
              data-selected={isSelected}
              className={EMPTY_CELL_CLASS_NAMES}
              role="gridcell"
              tabIndex={-1}
            />
          )}
          <td
            data-grid-cell-id={codeCellId}
            className="diff-text-cell focusable-grid-cell left-side"
            style={{ backgroundColor: codeBackgroundColor, paddingRight: commentIndicatorGutterSize }}
            data-diff-line-key={diffLine.key}
            data-line-anchor={lineAnchor}
            data-diff-side={lineSide.toLowerCase()}
            data-line-number={(isLeftSide ? diffLine.left : diffLine.right) ?? undefined}
            data-selected={isSelected}
            role="gridcell"
            tabIndex={-1}
          >
            <LineTextWrapper
              lineText={lineText}
              lineType={diffLine.type}
              lineTypeCharacter={showLineTypeCharacter ? lineTypeCharacter : undefined}
            />
            {diffLine.displayNoNewLineWarning && <NoEntryIcon size={16} className="fgColor-danger" aria-label="No newline at end of file" />}
          </td>
        </>
      )}
    </tr>
  );
});
