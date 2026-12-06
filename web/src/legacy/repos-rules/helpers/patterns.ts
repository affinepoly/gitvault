// Added in the port (no legacy file): client-side pattern helpers. Legacy validated condition
// targets on the server (`validate_value`, hooks/use-validate-condition-target.ts); without that
// endpoint the dialog checks the git ref-name rules a fnmatch pattern must still satisfy.
import {DEFAULT_BRANCH_PATTERN, INCLUDE_ALL_PATTERN, type RulesetTarget} from '../../repos-rules-types/rules-types'

/** `refs/heads/` or `refs/tags/` for the ruleset target. */
export const refPrefix = (target: RulesetTarget) => (target === 'tag' ? 'refs/tags/' : 'refs/heads/')

/** Qualify a user pattern for a ref_name condition (`main` -> `refs/heads/main`); `~` specials stay. */
export function qualifyPattern(pattern: string, target: RulesetTarget): string {
  const p = pattern.trim()
  if (p.startsWith('~') || p.startsWith('refs/')) return p
  return `${refPrefix(target)}${p}`
}

/**
 * Whether a ref_name pattern is acceptable: non-empty, and free of what git forbids in ref names
 * (whitespace, control characters, `~^:\`, `..`, `@{`, a leading `/` or `-`, a trailing `/` or `.lock`).
 * fnmatch wildcards (`*`, `?`, `[...]`) are allowed. `~DEFAULT_BRANCH` and `~ALL` are valid.
 */
export function isValidRefPattern(pattern: string): boolean {
  const p = pattern.trim()
  if (p === DEFAULT_BRANCH_PATTERN || p === INCLUDE_ALL_PATTERN) return true
  if (!p) return false
  // eslint-disable-next-line no-control-regex
  if (/[\s\x00-\x1f\x7f~^:\\]/.test(p)) return false
  if (p.includes('..') || p.includes('@{') || p.includes('//')) return false
  if (p.startsWith('/') || p.startsWith('-') || p.endsWith('/') || p.endsWith('.') || p.endsWith('.lock')) return false
  return true
}

/**
 * fnmatch as the ruleset engine applies it to ref names (File::FNM_PATHNAME semantics with `**`):
 * `*` matches within a path segment, `**` across segments, `?` one character, `[...]` a class.
 */
export function fnmatch(pattern: string, name: string): boolean {
  let re = ''
  for (let i = 0; i < pattern.length; i++) {
    const c = pattern[i] as string
    if (c === '*') {
      if (pattern[i + 1] === '*') {
        i++
        if (pattern[i + 1] === '/') {
          i++
          re += '(?:.*/)?'
        } else {
          re += '.*'
        }
      } else {
        re += '[^/]*'
      }
    } else if (c === '?') {
      re += '[^/]'
    } else if (c === '[') {
      const end = pattern.indexOf(']', i + 1)
      if (end < 0) {
        re += '\\['
      } else {
        const body = pattern.slice(i + 1, end).replace(/^!/, '^').replace(/\\/g, '\\\\')
        re += `[${body}]`
        i = end
      }
    } else {
      re += c.replace(/[.+^${}()|\\/]/g, '\\$&')
    }
  }
  return new RegExp(`^${re}$`).test(name)
}

/**
 * Branch (or tag) names a ref_name condition targets, as the ruleset list's
 * "targeting N branches" count: included by any include pattern and by no exclude pattern.
 */
export function matchingRefs(
  include: string[],
  exclude: string[],
  names: string[],
  target: RulesetTarget,
  defaultBranch: string,
): string[] {
  const prefix = refPrefix(target)
  const hit = (pattern: string, name: string) => {
    if (pattern === INCLUDE_ALL_PATTERN) return true
    if (pattern === DEFAULT_BRANCH_PATTERN) return target === 'branch' && name === defaultBranch
    return fnmatch(pattern.startsWith('refs/') ? pattern : `${prefix}${pattern}`, `${prefix}${name}`)
  }
  return names.filter(n => include.some(p => hit(p, n)) && !exclude.some(p => hit(p, n)))
}
