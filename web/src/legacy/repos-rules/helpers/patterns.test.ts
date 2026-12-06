import { describe, expect, test } from 'vitest';
import { fnmatch, isValidRefPattern, matchingRefs, qualifyPattern } from './patterns';

describe('fnmatch', () => {
  test('* stays within a segment, ** crosses segments', () => {
    expect(fnmatch('refs/heads/release/*', 'refs/heads/release/v1')).toBe(true);
    expect(fnmatch('refs/heads/release/*', 'refs/heads/release/v1/hotfix')).toBe(false);
    expect(fnmatch('refs/heads/release/**/*', 'refs/heads/release/v1/hotfix')).toBe(true);
    expect(fnmatch('refs/heads/release/**/*', 'refs/heads/release/v1')).toBe(true);
    expect(fnmatch('refs/heads/**', 'refs/heads/a/b/c')).toBe(true);
  });
  test('? and character classes', () => {
    expect(fnmatch('refs/tags/v?.0', 'refs/tags/v1.0')).toBe(true);
    expect(fnmatch('refs/tags/v?.0', 'refs/tags/v10.0')).toBe(false);
    expect(fnmatch('refs/tags/v[12]*', 'refs/tags/v2.0.0')).toBe(true);
    expect(fnmatch('refs/tags/v[!12]*', 'refs/tags/v2.0.0')).toBe(false);
  });
  test('regex metacharacters are literal', () => {
    expect(fnmatch('refs/heads/a.b', 'refs/heads/aXb')).toBe(false);
    expect(fnmatch('refs/heads/a+b', 'refs/heads/a+b')).toBe(true);
  });
});

describe('matchingRefs', () => {
  const branches = ['main', 'develop', 'release/v1', 'feature/settings'];
  test('~DEFAULT_BRANCH and ~ALL', () => {
    expect(matchingRefs(['~DEFAULT_BRANCH'], [], branches, 'branch', 'main')).toEqual(['main']);
    expect(matchingRefs(['~ALL'], ['refs/heads/feature/*'], branches, 'branch', 'main')).toEqual(['main', 'develop', 'release/v1']);
  });
  test('unqualified patterns get the target prefix', () => {
    expect(matchingRefs(['release/*'], [], branches, 'branch', 'main')).toEqual(['release/v1']);
    expect(matchingRefs(['refs/tags/v*'], ['refs/tags/*-beta'], ['v1.0.0', 'v2.0.0-beta'], 'tag', 'main')).toEqual(['v1.0.0']);
  });
  test('~DEFAULT_BRANCH does not match tags', () => {
    expect(matchingRefs(['~DEFAULT_BRANCH'], [], ['main'], 'tag', 'main')).toEqual([]);
  });
});

describe('qualifyPattern / isValidRefPattern', () => {
  test('qualify', () => {
    expect(qualifyPattern(' main ', 'branch')).toBe('refs/heads/main');
    expect(qualifyPattern('v*', 'tag')).toBe('refs/tags/v*');
    expect(qualifyPattern('~ALL', 'branch')).toBe('~ALL');
    expect(qualifyPattern('refs/heads/x', 'tag')).toBe('refs/heads/x');
  });
  test('validity follows git ref-name rules', () => {
    for (const ok of ['main', 'releases/**/*', 'v*', '*-beta', '~DEFAULT_BRANCH', 'users/[ab]*']) expect(isValidRefPattern(ok)).toBe(true);
    for (const bad of ['', '   ', 'a b', 'a..b', '/main', 'main/', 'x.lock', 'a~b', 'a^b', 'a:b', 'a\\b', '-x', 'a@{1}', 'a//b']) expect(isValidRefPattern(bad)).toBe(false);
  });
});
