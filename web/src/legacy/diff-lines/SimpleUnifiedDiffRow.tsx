/*
 * Port of the legacy packages/diff-lines/components/simple-diff/SimpleUnifiedDiffRow.tsx.
 * Kept: the three-cell row (old number, new number, code), the legacy global class names
 * (`diff-line-row`, `new-diff-line-number`, `diff-line-number-neutral`, `empty-diff-line`,
 * `diff-text-cell`), data attributes, the `getLineBackgroundColor` colours, the trimmed
 * +/- marker and the "no newline" icon. HUNK rows render a `HunkCell` (legacy
 * ExpandableHunkHeaderDiffLine without expand buttons). With review comments enabled
 * (`commenting`): the add-comment button on hover of the code cell (SimpleActionBar), drag
 * selection across rows, InlineMarkers with the row's threads and the new-comment card, and the
 * 80px code cell gutter when the row has threads.
 * Changed: selection state lives in DiffLines (props) instead of the zustand diff store; clicking a
 * line number selects the row, Shift+click extends the range. Dropped: dialog (keyboard) mode,
 * annotations, the comment indicator for minimized comments, hidden-unicode alerts, context menu.
 */
import { NoEntryIcon } from '@primer/octicons-react';
import { clsx } from 'clsx';
import { memo } from 'react';

import type { CommentTarget } from '../../api/review-comments';
import type { ReviewThread } from '../../views/pulls/review-threads';
import { lineAnchorFrom, lineOrientationFrom, lineIdentifierFrom } from '../diffs/diff-line-helpers';
import type { DiffLineType } from '../diffs/types';
import { InlineMarkers, StartConversation } from './conversations/InlineMarkers';
import { HunkCell } from './HunkCell';
import { LineTextWrapper } from './LineTextWrapper';
import { calculateDiffLineCodeCellGutter, cellIdFrom, getLineBackgroundColor, rowIdFrom, trimDiffLineText } from './line-helpers';
import { SimpleAddCommentButton } from './SimpleAddCommentButton';
import type { DiffLine } from './types';

const DIMMED_LINE_NUMBER_TYPES: DiffLineType[] = ['CONTEXT', 'INJECTED_CONTEXT'];
const EMPTY_CELL_CLASS_NAMES = 'focusable-grid-cell new-diff-line-number empty-diff-line left-side';
const LINE_NUMBER_CELL_CLASS_NAMES = 'focusable-grid-cell new-diff-line-number left-side';
const NO_THREADS: ReviewThread[] = [];

/** Review comment wiring of a row; absent in the compare view. */
export interface RowCommenting {
  canComment: boolean;
  threads: ReviewThread[];
  /** The new-comment card is open under this row. */
  newComment?: { target: CommentTarget; title: string };
  onCloseNewComment: () => void;
  onDragStart: (line: DiffLine) => void;
  onDragOver: (line: DiffLine) => void;
  onDragEnd: (line: DiffLine) => void;
  onStartComment: (line: DiffLine) => void;
  /** Legacy `useDiffLineActionBar`: one visible action bar per diff, owned by DiffLines. */
  isActionBarVisible: boolean;
  onShowActionBar: (line: DiffLine | null) => void;
}

export const SimpleUnifiedDiffRow = memo(function SimpleUnifiedDiffRowComponent({
  diffAnchor,
  diffLine,
  isSelected = false,
  onSelectLine,
  commenting,
}: {
  diffAnchor: string;
  diffLine: DiffLine;
  isSelected?: boolean;
  onSelectLine?: (line: DiffLine, extend: boolean) => void;
  commenting?: RowCommenting;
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
  const threads = commenting?.threads ?? NO_THREADS;
  const hasThreads = threads.length > 0;
  const commentIndicatorGutterSize = calculateDiffLineCodeCellGutter({ hasThreads });
  const leftLineNumberCellId = cellIdFrom(rowId, 0);
  const rightLineNumberCellId = cellIdFrom(rowId, 1);
  const codeCellId = cellIdFrom(rowId, 2);
  const lineAnchor = lineAnchorFrom(diffAnchor, lineOrientationFrom(diffLine.type), diffLine.blobLineNumber);
  const select = (e: React.MouseEvent) => onSelectLine?.(diffLine, e.shiftKey);
  const onCellEnter = () => commenting?.onDragOver(diffLine);
  const showInlineMarkers = hasThreads || !!commenting?.newComment;

  return (
    <tr
      className="diff-line-row"
      data-row-selected={isSelected}
      id={isHunkRow ? undefined : lineIdentifierFrom(lineAnchor)}
      onMouseUp={commenting ? () => commenting.onDragEnd(diffLine) : undefined}
    >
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
              onMouseEnter={onCellEnter}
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
              onMouseEnter={onCellEnter}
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
              onMouseEnter={onCellEnter}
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
              onMouseEnter={onCellEnter}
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
            onMouseEnter={() => {
              onCellEnter();
              commenting?.onShowActionBar(diffLine);
            }}
            // Only focus on the cell itself shows the button (not focus inside an inline thread).
            onFocus={(event) => event.target === event.currentTarget && commenting?.onShowActionBar(diffLine)}
          >
            <LineTextWrapper
              lineText={lineText}
              lineType={diffLine.type}
              lineTypeCharacter={showLineTypeCharacter ? lineTypeCharacter : undefined}
            />
            {diffLine.displayNoNewLineWarning && <NoEntryIcon size={16} className="fgColor-danger" aria-label="No newline at end of file" />}
            {commenting && showInlineMarkers ? (
              <InlineMarkers threads={threads} gutterSizeOffset={commentIndicatorGutterSize}>
                {commenting.newComment && (
                  <StartConversation target={commenting.newComment.target} title={commenting.newComment.title} onClose={commenting.onCloseNewComment} />
                )}
              </InlineMarkers>
            ) : null}
            {commenting?.canComment && commenting.isActionBarVisible && !commenting.newComment && (
              <SimpleAddCommentButton
                onMouseDown={(e) => {
                  e.preventDefault();
                  commenting.onDragStart(diffLine);
                }}
                onMouseUp={(e) => {
                  e.stopPropagation();
                  commenting.onDragEnd(diffLine);
                }}
                onClick={() => commenting.onStartComment(diffLine)}
              />
            )}
          </td>
        </>
      )}
    </tr>
  );
});
