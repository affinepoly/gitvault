import { describe, expect, test } from 'vitest';

import { commentTargetFrom, rangeBetween, rangeLabel, selectedLines, singleLineRange } from './line-selection';
import { parsePatch } from './parse-patch';

const lines = parsePatch('@@ -1,4 +1,4 @@\n a\n-b\n+B\n c\n d');
const row = (key: string) => lines.find((l) => l.key === key)!;

describe('line selection', () => {
  test('a range is ordered top to bottom whichever row was picked first', () => {
    const down = rangeBetween(lines, 'diff-x', row('R1'), row('R3'));
    const up = rangeBetween(lines, 'diff-x', row('R3'), row('R1'));
    expect(up).toEqual(down);
    expect(down).toMatchObject({ startLineNumber: 1, startOrientation: 'right', endLineNumber: 3, endOrientation: 'right' });
  });

  test('selectedLines returns the rows between start and end, deletions included', () => {
    const r = rangeBetween(lines, 'diff-x', row('R1'), row('R2'));
    expect(selectedLines(lines, r).map((l) => l.key)).toEqual(['R1', 'L2', 'R2']);
  });

  test('a deletion is addressed by its old line on the left side', () => {
    const r = singleLineRange('diff-x', row('L2'))!;
    expect(r).toMatchObject({ startLineNumber: 2, startOrientation: 'left' });
    expect(rangeLabel(r)).toBe('L2');
    expect(commentTargetFrom('a.ts', r)).toEqual({ path: 'a.ts', line: 2, side: 'LEFT' });
  });

  test('multi-line ranges carry start_line / start_side and read "L2 to R3"', () => {
    const r = rangeBetween(lines, 'diff-x', row('L2'), row('R3'))!;
    expect(rangeLabel(r)).toBe('L2 to R3');
    expect(commentTargetFrom('a.ts', r)).toEqual({ path: 'a.ts', line: 3, side: 'RIGHT', start_line: 2, start_side: 'LEFT' });
  });

  test('hunk headers cannot be selected and unknown ranges select nothing', () => {
    expect(singleLineRange('diff-x', lines[0]!)).toBeNull();
    expect(selectedLines(lines, { diffAnchor: 'diff-x', startLineNumber: 40, startOrientation: 'right', endLineNumber: 41, endOrientation: 'right' })).toEqual([]);
  });
});
