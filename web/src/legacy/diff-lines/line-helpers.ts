/*
 * Reduced port of the legacy packages/diff-lines/helpers/line-helpers.ts. Kept unchanged:
 * `trimDiffLineText` / `trimDiffLineContent`, `getLineBackgroundColor`,
 * `calculateDiffLineCodeCellGutter`, and the row/cell id helpers used for grid cell ids.
 * Dropped: selection, markers, copy and comment helpers (no conversations here).
 */
import { DiffLineType, DiffLineTypeCharacter } from '../diffs/types';
import type { DiffLine } from './types';

/**
 * Trim the line type character from the given string if present, based on `lineType`, and return the trimmed
 * content along with the removed character (if any).
 */
export function trimDiffLineText(lineText: string, lineType: DiffLineType): [lineText: string, removedChar?: string] {
  if (lineType === DiffLineType.Empty || lineType === DiffLineType.Hunk) {
    // We don't trim empty or hunk lines
    return [lineText, undefined];
  }
  // For other line types, we trim its corresponding character
  const charToRemove = DiffLineTypeCharacter[lineType];
  return trimDiffLineContent(lineText, charToRemove);
}

function trimDiffLineContent(lineContent: string, charToRemove?: string): [lineContent: string, removedChar?: string] {
  if (!charToRemove || !lineContent.startsWith(charToRemove)) return [lineContent, undefined];

  const removedChar = lineContent[0];
  const newLineContent = lineContent.substring(1);
  return [newLineContent, removedChar];
}

export function calculateDiffLineCodeCellGutter({ hasThreads }: { hasThreads: boolean }) {
  return hasThreads ? '80px' : '24px';
}

/** Row id within a file: the file anchor plus the left/right line numbers. */
export function rowIdFrom(fileAnchor: string, line: DiffLine): string {
  return `${fileAnchor}-${line.left ?? ''}-${line.right ?? ''}-${line.position}`;
}

export function cellIdFrom(rowId: string, column: number): string {
  return `${rowId}-${column}`;
}

/**
 * Returns the background color of a diff line cell.
 * The color varies based on the type of diff line, whether it's a line number cell or content cell, and whether
 * the line is currently selected.
 */
export function getLineBackgroundColor(lineType: DiffLineType, isNumberCellOrActiveMarkersDialog = false, isRowSelected = false): string {
  if (isRowSelected) return '';

  let primaryColor: string;

  switch (lineType) {
    case 'ADDITION':
      primaryColor = isNumberCellOrActiveMarkersDialog
        ? 'var(--diffBlob-additionNum-bgColor, var(--diffBlob-addition-bgColor-num))'
        : 'var(--diffBlob-additionLine-bgColor, var(--diffBlob-addition-bgColor-line))';
      break;
    case 'DELETION':
      primaryColor = isNumberCellOrActiveMarkersDialog
        ? 'var(--diffBlob-deletionNum-bgColor, var(--diffBlob-deletion-bgColor-num))'
        : 'var(--diffBlob-deletionLine-bgColor, var(--diffBlob-deletion-bgColor-line))';
      break;
    case 'HUNK':
      primaryColor = isNumberCellOrActiveMarkersDialog
        ? 'var(--diffBlob-hunkNum-bgColor-rest, var(--diffBlob-hunk-bgColor-num))'
        : 'var(--diffBlob-hunkLine-bgColor, var(--bgColor-accent-muted))';
      break;
    case 'EMPTY':
      primaryColor = isNumberCellOrActiveMarkersDialog
        ? 'var(--diffBlob-emptyNum-bgColor, var(--diffBlob-hunk-bgColor-num))'
        : 'var(--diffBlob-emptyLine-bgColor, var(--bgColor-accent-muted))';
      break;
    default:
      primaryColor = 'var(--bgColor-default)';
  }

  return primaryColor;
}
