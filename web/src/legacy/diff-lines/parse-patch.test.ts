import { describe, expect, it } from 'vitest';
import { parsePatch } from './parse-patch';

describe('parsePatch', () => {
  it('numbers context, deletion and addition rows like the legacy diffLines', () => {
    const lines = parsePatch('@@ -3,3 +3,3 @@ fn main\n a\n-b\n+c\n d\n\\ No newline at end of file\n');
    expect(lines.map((l) => [l.type, l.left, l.right])).toEqual([
      ['HUNK', null, null],
      ['CONTEXT', 3, 3],
      ['DELETION', 4, null],
      ['ADDITION', null, 4],
      ['CONTEXT', 5, 5],
    ]);
    expect(lines[4]?.displayNoNewLineWarning).toBe(true);
  });

  it('returns no rows without a patch', () => {
    expect(parsePatch(undefined)).toEqual([]);
  });
});
