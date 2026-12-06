/*
 * Line range selection for the unified diff. Legacy sources:
 * packages/diff-lines/helpers/diff-row-selected-checker.ts (which rows fall inside a range),
 * helpers/line-helpers.ts `matchLine`, and the `selectLine` / `selectMultipleLines` actions of
 * stores/slices/diff-lines.ts (a drag from the add-comment button or a shift-click on a line number
 * extends the range from the first selected row; the range is ordered top to bottom).
 * Changed: plain functions over `DiffLine[]` instead of the zustand store; unified view only.
 */
import { lineOrientationFrom } from '../diffs/diff-line-helpers';
import type { DiffLine } from './types';

export type Orientation = 'left' | 'right';

/** Legacy `LineRange` (packages/diffs/types.ts). */
export interface LineRange {
  diffAnchor: string;
  startLineNumber: number;
  startOrientation: Orientation;
  endLineNumber: number;
  endOrientation: Orientation;
}

const isSelectable = (l: DiffLine) => l.type !== 'HUNK' && (l.left !== null || l.right !== null);

/** Legacy `matchLine`: a left number matches any row with that left number, a right one only right-oriented rows. */
export function matchLine(line: DiffLine, lineNumber: number, orientation: Orientation): boolean {
  if (!isSelectable(line)) return false;
  if (orientation === 'left') return line.left === lineNumber;
  return lineOrientationFrom(line.type) === 'right' && line.right === lineNumber;
}

/** The number and orientation a row is addressed by (deletions by their old line, the rest by the new one). */
export function lineAddress(line: DiffLine): { lineNumber: number; orientation: Orientation } | null {
  if (!isSelectable(line)) return null;
  const orientation = lineOrientationFrom(line.type) as Orientation;
  const lineNumber = orientation === 'left' ? line.left : line.right;
  return lineNumber === null ? null : { lineNumber, orientation };
}

/**
 * The range between two rows in display order, whichever was picked first (legacy
 * `getSelectedLineKeys` orders a drag that went upwards).
 */
export function rangeBetween(lines: DiffLine[], diffAnchor: string, from: DiffLine, to: DiffLine): LineRange | null {
  const a = lineAddress(from);
  const b = lineAddress(to);
  if (!a || !b) return null;
  const [first, last] = lines.indexOf(from) <= lines.indexOf(to) ? [a, b] : [b, a];
  return {
    diffAnchor,
    startLineNumber: first.lineNumber,
    startOrientation: first.orientation,
    endLineNumber: last.lineNumber,
    endOrientation: last.orientation,
  };
}

/** Port of `DiffRowSelectedChecker` for the unified view: the rows inside `range`. */
export function selectedLines(lines: DiffLine[], range: LineRange | null): DiffLine[] {
  if (!range) return [];
  const first = lines.findIndex((l) => matchLine(l, range.startLineNumber, range.startOrientation));
  const last = lines.findIndex((l) => matchLine(l, range.endLineNumber, range.endOrientation));
  if (first < 0 || last < 0) return [];
  return lines.slice(first, last + 1).filter(isSelectable);
}

/** A range that covers a single row. */
export function singleLineRange(diffAnchor: string, line: DiffLine): LineRange | null {
  return rangeBetween([line], diffAnchor, line, line);
}

export const isMultiLine = (r: LineRange) => r.startLineNumber !== r.endLineNumber || r.startOrientation !== r.endOrientation;

/** Legacy `addCommentDialogTitle`: "R12" or "R3 to R7". */
export function rangeLabel(r: LineRange): string {
  const s = (o: Orientation) => (o === 'left' ? 'L' : 'R');
  const end = `${s(r.endOrientation)}${r.endLineNumber}`;
  return isMultiLine(r) ? `${s(r.startOrientation)}${r.startLineNumber} to ${end}` : end;
}

/** The REST comment position for a range: `line`/`side`, plus `start_line`/`start_side` for several rows. */
export function commentTargetFrom(path: string, r: LineRange) {
  const side = (o: Orientation) => (o === 'left' ? 'LEFT' : 'RIGHT') as 'LEFT' | 'RIGHT';
  return {
    path,
    line: r.endLineNumber,
    side: side(r.endOrientation),
    ...(isMultiLine(r) ? { start_line: r.startLineNumber, start_side: side(r.startOrientation) } : {}),
  };
}
