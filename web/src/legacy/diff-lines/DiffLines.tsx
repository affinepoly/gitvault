/*
 * Reduced port of the legacy packages/diff-lines/components/DiffLines.tsx (and the
 * SimpleUnifiedDiffLines list it renders). DiffLines.module.css is imported unchanged.
 * Kept: the plain-text status messages (binary, renamed / copied only, mode change, whitespace
 * only), `HiddenDiffPatch` "Load Diff" for deleted files, truncated and too-big diffs, and the
 * table markup (`tab-size width-full tableLayoutFixed compact`, `role="grid"`,
 * `--line-number-cell-width[-unified]` from `getLineNumberWidth`, `UnifiedDiffTable` colgroup).
 * Dropped: split view, hidden unicode banner, the zustand line selection store (a click on a
 * line number selects that row locally instead), keyboard grid navigation, copy handling,
 * comments and analytics. Generated-file hiding needs data we do not have.
 */
import { clsx } from 'clsx';
import { memo, useCallback, useMemo, useState, type PropsWithChildren } from 'react';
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
import { getLineNumberWidth, lineAnchorFrom, lineOrientationFrom } from '../diffs/diff-line-helpers';
import { UnifiedDiffTable } from '../diffs/UnifiedDiffTable';
import HiddenDiffPatch from './HiddenDiffPatch';
import { SimpleUnifiedDiffRow } from './SimpleUnifiedDiffRow';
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
}

export const DiffLines = memo(function DiffLinesComponent({ diffEntryData, tableAriaLabel }: DiffLinesProps) {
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

  return <CodeDiffLines diffAnchor={diffAnchor} diffLines={diffEntryData.diffLines} tableAriaLabel={tableAriaLabel} />;
});

function CodeDiffLines({ diffAnchor, diffLines, tableAriaLabel }: { diffAnchor: string; diffLines: DiffLine[]; tableAriaLabel?: string }) {
  const [selectedLine, setSelectedLine] = useState<string | null>(null);
  const onSelectLine = useCallback((a: string) => setSelectedLine((cur) => (cur === a ? null : a)), []);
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
      role="grid"
      style={
        {
          '--line-number-cell-width': `${lineNumberWidth}px`,
          '--line-number-cell-width-unified': `${parseFloat(lineNumberWidth) * 2}px`,
        } as React.CSSProperties
      }
    >
      <UnifiedDiffTable lineWidth={lineNumberWidth}>
        {diffLines.map((diffLine) => {
          const lineAnchor = lineAnchorFrom(diffAnchor, lineOrientationFrom(diffLine.type), diffLine.blobLineNumber);
          return (
            <SimpleUnifiedDiffRow
              key={`unified-diff-row-l:${diffLine.left}-r:${diffLine.right}-p:${diffLine.position}`}
              diffAnchor={diffAnchor}
              diffLine={diffLine}
              isSelected={diffLine.type !== 'HUNK' && selectedLine === lineAnchor}
              onSelectLine={onSelectLine}
            />
          );
        })}
      </UnifiedDiffTable>
    </table>
  );
}

export { tableStyles as diffTableStyles };
