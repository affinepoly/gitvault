/*
 * Reduced from the legacy packages/diff-lines/types.ts: only the `DiffLine` shape the
 * unified table needs. `html` is gone (the legacy server sent syntax-highlighted, sanitised
 * HTML per line; our REST compare only has the unified `patch` text), selection, markers and
 * conversation types are dropped.
 */
import type { DiffLineType } from '../diffs/types';

export type DiffLine = {
  readonly left: number | null;
  readonly right: number | null;
  /** Line number in the blob this row belongs to (new side, old side for deletions). */
  readonly blobLineNumber: number;
  /** Row index inside the patch (legacy `position`). */
  readonly position: number;
  readonly type: DiffLineType;
  /** Raw patch line, including the leading `+`, `-`, ` ` or the `@@ … @@` header. */
  readonly text: string;
  /** Set on the last line of a side when the patch had "\ No newline at end of file". */
  readonly displayNoNewLineWarning?: boolean;
  readonly key: string;
};
