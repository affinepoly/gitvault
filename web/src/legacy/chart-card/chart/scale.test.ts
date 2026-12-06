import { describe, expect, test } from 'vitest';
import { csvField, dateTicks, formatDateTick, kFormat, linearScale, minGap, niceStep, project, tickCount, toCsv, weekOf, WEEK } from './scale';

describe('niceStep', () => {
  test('rounds up to 1, 2, 2.5, 5 x 10^n', () => {
    expect(niceStep(0.7)).toBe(1);
    expect(niceStep(1.3)).toBe(2);
    expect(niceStep(2.2)).toBe(2.5);
    expect(niceStep(3)).toBe(5);
    expect(niceStep(7)).toBe(10);
    expect(niceStep(130)).toBe(200);
    expect(niceStep(0)).toBe(1);
  });
});

describe('linearScale', () => {
  test('starts at zero and ends on a tick', () => {
    const s = linearScale(3, 47, 4);
    expect(s.min).toBe(0);
    expect(s.max).toBe(60);
    expect(s.ticks).toEqual([0, 20, 40, 60]);
  });
  test('an all-zero series gets a 0..1 axis', () => {
    const s = linearScale(0, 0, 4);
    expect(s.min).toBe(0);
    expect(s.max).toBe(1);
  });
  test('negative values (code frequency deletions) extend below zero', () => {
    const s = linearScale(-120, 300, 4);
    expect(s.min).toBeLessThanOrEqual(-120);
    expect(s.max).toBeGreaterThanOrEqual(300);
    expect(s.ticks).toContain(0);
  });
  test('fixed max and allowDecimals', () => {
    expect(linearScale(0, 2, 8, { allowDecimals: false }).ticks).toEqual([0, 1, 2]);
    const s = linearScale(0, 3, 4, { max: 10 });
    expect(s.max).toBe(10);
  });
});

test('tickCount and project', () => {
  expect(tickCount(216)).toBe(3);
  expect(tickCount(10)).toBe(1);
  expect(project(5, { min: 0, max: 10 }, 200)).toBe(100);
  expect(project(10, { min: 0, max: 10 }, 200, true)).toBe(0);
});

test('kFormat matches the legacy Pulse y labels', () => {
  expect(kFormat(999)).toBe('999');
  expect(kFormat(1500)).toBe('2k');
  expect(kFormat(12000)).toBe('12k');
});

describe('date ticks', () => {
  const jan1 = Date.UTC(2026, 0, 1);
  test('labels use the Highcharts default formats', () => {
    expect(formatDateTick(Date.UTC(2026, 2, 5), 'week')).toBe('5. Mar');
    expect(formatDateTick(Date.UTC(2026, 2, 5), 'month')).toBe("Mar '26");
    expect(formatDateTick(Date.UTC(2026, 2, 5), 'year')).toBe('2026');
    expect(weekOf(Date.UTC(2026, 10, 29))).toBe('Week of 29 Nov, 2026');
  });
  test('a year at 800px gets monthly ticks on the first of each month', () => {
    const ticks = dateTicks(jan1, Date.UTC(2026, 11, 20), 800);
    expect(ticks.length).toBeGreaterThan(3);
    for (const t of ticks) expect(new Date(t.t).getUTCDate()).toBe(1);
  });
  test('fourteen days at 600px get day ticks', () => {
    const ticks = dateTicks(jan1, jan1 + 13 * 86_400_000, 600);
    expect(ticks[0]?.label).toBe('1. Jan');
  });
  test('ten years get yearly ticks', () => {
    const ticks = dateTicks(Date.UTC(2015, 5, 1), Date.UTC(2025, 5, 1), 600);
    expect(ticks.every((t) => /^\d{4}$/.test(t.label))).toBe(true);
  });
  test('minGap finds the week spacing', () => {
    expect(minGap([0, WEEK, 2 * WEEK])).toBe(WEEK);
    expect(minGap([5])).toBe(WEEK);
  });
});

test('CSV escaping', () => {
  expect(csvField('a,b')).toBe('"a,b"');
  expect(csvField('say "hi"')).toBe('"say ""hi"""');
  expect(toCsv(['Week of', 'Commits'], [['2026-01-04', 3]])).toBe('Week of,Commits\n2026-01-04,3');
});
