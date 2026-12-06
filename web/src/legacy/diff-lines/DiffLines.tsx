/*
 * Reduced port of the legacy packages/diff-lines/components/DiffLines.tsx (and the
 * SimpleUnifiedDiffLines list it renders). DiffLines.module.css is imported unchanged.
 * Kept: the plain-text status messages (binary, renamed / copied only, mode change, whitespace
 * only), `HiddenDiffPatch` "Load Diff" for deleted files, truncated and too-big diffs, and the
 * table markup (`tab-size width-full tableLayoutFixed compact`, `role="grid"`,
 * `--line-number-cell-width[-unified]` from `getLineNumberWidth`, `UnifiedDiffTable` colgroup).
 * Review comments: with a `path` and a ReviewThreadsContext provider, rows get their inline
 * threads and the add-comment button; a drag from that button (or Shift+click on line numbers)
 * selects a range and the new-comment card opens under its last row (legacy DiffStore
 * `selectMultipleLines` + StartConversation).
 * Dropped: split view, hidden unicode banner, the zustand line selection store (selection is local
 * state here), keyboard grid navigation, copy handling and analytics. Generated-file hiding needs
 * data we do not have.
 */
import { clsx } from 'clsx';
import { memo, useCallback, useEffect, useMemo, useRef, useState, type PropsWithChildren } from 'react';
import type { CommentTarget } from '../../api/review-comments';
import {
  fileCopiedOnly,
  fileModeChangedOnlyNoOtherChanges,
  fileRenamedOnly,
  fileTruncated,
  fileWasDeleted,
  truncatedReason,
  whitespaceChangedOnly,
  type Patch,
} from '../diff-file-helpers/diff-file-helpers';
import { getLineNumberWidth } from '../diffs/diff-line-helpers';
import { UnifiedDiffTable } from '../diffs/UnifiedDiffTable';
import HiddenDiffPatch from './HiddenDiffPatch';
import { useReviewThreadsContext } from './conversations/ReviewThreadsContext';
import { commentTargetFrom, rangeBetween, rangeLabel, selectedLines, type LineRange } from './line-selection';
import { SimpleUnifiedDiffRow, type RowCommenting } from './SimpleUnifiedDiffRow';
import type { DiffLine } from './types';
import styles from './DiffLines.module.css';
import tableStyles from './DiffTable.module.css';

/** Legacy `DiffEntryData`, reduced to what the REST compare file gives us. */
export interface DiffEntryData extends Patch {
  path: string;
  /** Legacy `pathDigest`: a stable id for anchors. */
  pathDigest: string;
  diffLines: DiffLine[];
  isBinary?: boolean;
  isTooBig?: boolean;
}

function PlainTextStatus({ diffAnchor, children }: PropsWithChildren<{ diffAnchor: string }>) {
  return (
    <div className="fgColor-muted p-2" data-diff-anchor={diffAnchor}>
      {children}
    </div>
  );
}

export interface DiffLinesProps {
  diffEntryData: DiffEntryData;
  tableAriaLabel?: string;
  /** Enables review comments (with a ReviewThreadsContext provider). */
  commentable?: boolean;
}

export const DiffLines = memo(function DiffLinesComponent({ diffEntryData, tableAriaLabel, commentable = false }: DiffLinesProps) {
  const diffAnchor = `diff-${diffEntryData.pathDigest}`;
  const [diffLinesManuallyUnhidden, setDiffLinesManuallyUnhidden] = useState(false);
  const onHandleLoadDiff = () => setDiffLinesManuallyUnhidden(true);

  if (diffEntryData.isBinary) return <PlainTextStatus diffAnchor={diffAnchor}>Binary file not shown.</PlainTextStatus>;
  if (fileRenamedOnly(diffEntryData)) return <PlainTextStatus diffAnchor={diffAnchor}>File renamed without changes.</PlainTextStatus>;
  if (fileCopiedOnly(diffEntryData)) return <PlainTextStatus diffAnchor={diffAnchor}>File copied without changes.</PlainTextStatus>;
  if (fileModeChangedOnlyNoOtherChanges(diffEntryData, diffEntryData.status, diffEntryData.oldTreeEntry?.mode, diffEntryData.newTreeEntry?.mode))
    return <PlainTextStatus diffAnchor={diffAnchor}>File mode changed.</PlainTextStatus>;
  if (!diffLinesManuallyUnhidden && fileTruncated(diffEntryData))
    return (
      <HiddenDiffPatch diffAnchor={diffAnchor} onLoadDiff={onHandleLoadDiff}>
        {truncatedReason(diffEntryData.truncatedReason as string)}
      </HiddenDiffPatch>
    );
  if (whitespaceChangedOnly(diffEntryData)) return <PlainTextStatus diffAnchor={diffAnchor}>Whitespace-only changes.</PlainTextStatus>;
  if (!diffLinesManuallyUnhidden && fileWasDeleted(diffEntryData))
    return (
      <HiddenDiffPatch diffAnchor={diffAnchor} onLoadDiff={onHandleLoadDiff}>
        This file was deleted.
      </HiddenDiffPatch>
    );

  if (diffEntryData.isTooBig && diffEntryData.diffLines.length === 0) {
    return <PlainTextStatus diffAnchor={diffAnchor}>Large diffs are not rendered by default.</PlainTextStatus>;
  }

  return (
    <CodeDiffLines
      diffAnchor={diffAnchor}
      diffLines={diffEntryData.diffLines}
      tableAriaLabel={tableAriaLabel}
      path={commentable ? diffEntryData.path : undefined}
    />
  );
});

function CodeDiffLines({ diffAnchor, diffLines, tableAriaLabel, path }: { diffAnchor: string; diffLines: DiffLine[]; tableAriaLabel?: string; path?: string }) {
  const ctx = useReviewThreadsContext();
  const commentsEnabled = !!ctx && path !== undefined;
  const [range, setRange] = useState<LineRange | null>(null);
  const [newComment, setNewComment] = useState<{ position: number; target: CommentTarget; title: string } | null>(null);
  const anchorLine = useRef<DiffLine | null>(null);
  const dragging = useRef(false);
  const [actionBarAt, setActionBarAt] = useState<number | null>(null);

  const selected = useMemo(() => new Set(selectedLines(diffLines, range).map((l) => l.position)), [diffLines, range]);

  const onSelectLine = useCallback(
    (line: DiffLine, extend: boolean) => {
      if (extend && anchorLine.current) {
        setRange(rangeBetween(diffLines, diffAnchor, anchorLine.current, line));
        return;
      }
      anchorLine.current = line;
      setRange((cur) => {
        const next = rangeBetween(diffLines, diffAnchor, line, line);
        return cur && next && cur.startLineNumber === next.startLineNumber && cur.endLineNumber === next.endLineNumber && cur.startOrientation === next.startOrientation && cur.endOrientation === next.endOrientation ? null : next;
      });
    },
    [diffLines, diffAnchor],
  );

  // A drag that ends outside the table selects nothing new.
  useEffect(() => {
    const up = () => {
      dragging.current = false;
    };
    window.addEventListener('mouseup', up);
    return () => window.removeEventListener('mouseup', up);
  }, []);

  const openComment = useCallback(
    (r: LineRange | null) => {
      if (!r || path === undefined) return;
      const rows = selectedLines(diffLines, r);
      const last = rows[rows.length - 1];
      if (!last) return;
      setNewComment({ position: last.position, target: commentTargetFrom(path, r), title: rangeLabel(r) });
    },
    [diffLines, path],
  );

  const rowCommenting = (line: DiffLine): RowCommenting | undefined => {
    if (!commentsEnabled || !ctx || path === undefined) return undefined;
    const side = line.type === 'DELETION' ? 'LEFT' : 'RIGHT';
    const n = side === 'LEFT' ? line.left : line.right;
    return {
      canComment: !!ctx.viewer,
      isActionBarVisible: actionBarAt === line.position,
      onShowActionBar: (l) => setActionBarAt(l ? l.position : null),
      threads: n === null ? [] : ctx.threadsAt(path, side, n),
      newComment: newComment && newComment.position === line.position ? newComment : undefined,
      onCloseNewComment: () => {
        setNewComment(null);
        setRange(null);
      },
      onDragStart: (l) => {
        dragging.current = true;
        anchorLine.current = l;
        setRange(rangeBetween(diffLines, diffAnchor, l, l));
      },
      onDragOver: (l) => {
        if (dragging.current && anchorLine.current) setRange(rangeBetween(diffLines, diffAnchor, anchorLine.current, l));
      },
      onDragEnd: (l) => {
        if (!dragging.current || !anchorLine.current) return;
        dragging.current = false;
        const r = rangeBetween(diffLines, diffAnchor, anchorLine.current, l);
        setRange(r);
        openComment(r);
      },
      onStartComment: (l) => {
        const r = range && selectedLines(diffLines, range).includes(l) ? range : rangeBetween(diffLines, diffAnchor, l, l);
        anchorLine.current = l;
        setRange(r);
        openComment(r);
      },
    };
  };
  const lineNumberWidth = useMemo(
    () => getLineNumberWidth(diffLines.map((l) => ({ left: l.left, right: l.right, type: l.type, html: '' }))),
    [diffLines],
  );

  return (
    <table
      aria-label={tableAriaLabel}
      className={clsx('tab-size', 'width-full', styles.tableLayoutFixed, styles.compact, tableStyles.diffTable)}
      data-diff-anchor={diffAnchor}
      data-tab-size={8}
      onMouseLeave={commentsEnabled ? () => setActionBarAt(null) : undefined}
      role="grid"
      style={
        {
          '--line-number-cell-width': `${lineNumberWidth}px`,
          '--line-number-cell-width-unified': `${parseFloat(lineNumberWidth) * 2}px`,
        } as React.CSSProperties
      }
    >
      <UnifiedDiffTable lineWidth={lineNumberWidth}>
        {diffLines.map((diffLine) => (
          <SimpleUnifiedDiffRow
            key={`unified-diff-row-l:${diffLine.left}-r:${diffLine.right}-p:${diffLine.position}`}
            diffAnchor={diffAnchor}
            diffLine={diffLine}
            isSelected={diffLine.type !== 'HUNK' && selected.has(diffLine.position)}
            onSelectLine={onSelectLine}
            commenting={rowCommenting(diffLine)}
          />
        ))}
      </UnifiedDiffTable>
    </table>
  );
}

export { tableStyles as diffTableStyles };
