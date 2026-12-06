// Legacy source: app/assets/modules/gitvault/workflow-runs/log-viewer/model/ansi-runs.ts (imports point at the ported parser).
import type {IParsedFindResult} from './parser-types'
import {getText, maxLineMatchesToParse, URLRegex} from './parser'
import type {IAnsiEscapeCodeState} from './parser'

const URL_PUNCTUATION = {'(': ')', '[': ']', '{': '}'} as const
const URL_CLOSING_PUNCTUATION = /[)\]}>]/
const MAX_MATCHES = 50

type TextRange = Readonly<{start: number; end: number}>
type LinkRange = Readonly<{start: number; end: number; href: string}>

export type AnsiColor = Readonly<{kind: 'palette' | 'rgb'; value: string}>

export type AnsiTextStyle = Readonly<{
  foreground?: AnsiColor
  background?: AnsiColor
  bold: boolean
  italic: boolean
  underline: boolean
}>

export type AnsiTextPart = Readonly<{
  text: string
  highlighted: boolean
  selected: boolean
}>

export type AnsiTextSection = Readonly<{
  href?: string
  parts: readonly AnsiTextPart[]
}>

export type AnsiTextRun = Readonly<{
  style: AnsiTextStyle
  sections: readonly AnsiTextSection[]
}>

export function createAnsiTextRuns(
  states: readonly IAnsiEscapeCodeState[],
  lineNumber: number,
  findResult?: IParsedFindResult,
): AnsiTextRun[] {
  const selected = findResult?.selectedLine === lineNumber
  const highlighted =
    selected || !!findResult?.lines.slice(0, maxLineMatchesToParse).some(line => line.line === lineNumber)
  const highlights = highlighted && findResult ? findHighlightRanges(states, findResult.text) : []
  const runs: AnsiTextRun[] = []
  let textOffset = 0

  for (const state of states) {
    const links = findLinkRanges(state.output)
    const sections: AnsiTextSection[] = []
    let cursor = 0
    for (const link of links) {
      if (cursor < link.start) {
        sections.push(createSection(state.output, cursor, link.start, textOffset, highlights, !!selected))
      }
      sections.push(createSection(state.output, link.start, link.end, textOffset, highlights, !!selected, link.href))
      cursor = link.end
    }
    if (cursor < state.output.length || sections.length === 0) {
      sections.push(createSection(state.output, cursor, state.output.length, textOffset, highlights, !!selected))
    }
    runs.push({style: ansiStyle(state), sections})
    textOffset += state.output.length
  }

  return runs
}

function createSection(
  text: string,
  start: number,
  end: number,
  textOffset: number,
  highlights: readonly TextRange[],
  selected: boolean,
  href?: string,
): AnsiTextSection {
  const boundaries = new Set([start, end])
  for (const highlight of highlights) {
    const highlightStart = Math.max(start, highlight.start - textOffset)
    const highlightEnd = Math.min(end, highlight.end - textOffset)
    if (highlightStart < highlightEnd) {
      boundaries.add(highlightStart)
      boundaries.add(highlightEnd)
    }
  }

  const points = [...boundaries].sort((left, right) => left - right)
  const parts: AnsiTextPart[] = []
  for (let index = 0; index < points.length - 1; index++) {
    const partStart = points[index]
    const partEnd = points[index + 1]
    if (partStart === undefined || partEnd === undefined || partStart === partEnd) continue
    const absoluteStart = textOffset + partStart
    const absoluteEnd = textOffset + partEnd
    const match = highlights.some(range => range.start < absoluteEnd && range.end > absoluteStart)
    parts.push({text: text.slice(partStart, partEnd), highlighted: match, selected: match && selected})
  }
  return {href, parts}
}

function ansiStyle(state: IAnsiEscapeCodeState): AnsiTextStyle {
  const style = state.style
  return {
    foreground: style?.fg ? {kind: style.isFgRGB ? 'rgb' : 'palette', value: style.fg} : undefined,
    background: style?.bg ? {kind: style.isBgRGB ? 'rgb' : 'palette', value: style.bg} : undefined,
    bold: !!style?.bold,
    italic: !!style?.italic,
    underline: !!style?.underline,
  }
}

function findHighlightRanges(states: readonly IAnsiEscapeCodeState[], textToFind: string): TextRange[] {
  const query = getText(textToFind)
  if (!query) return []
  const text = getText(states.map(state => state.output).join(''))
  const ranges: TextRange[] = []
  let matchIndex = -1
  while (ranges.length < MAX_MATCHES - 1 && (matchIndex = text.indexOf(query, matchIndex + 1)) !== -1) {
    ranges.push({start: matchIndex, end: matchIndex + textToFind.length})
  }
  return ranges
}

function findLinkRanges(text: string): LinkRange[] {
  const ranges: LinkRange[] = []
  for (const match of text.matchAll(URLRegex)) {
    const entry = match[0]
    const matchIndex = match.index ?? 0
    const prefix = entry.match(/^[([{]*/)?.[0] ?? ''
    const suffix = enclosingURLSuffix(entry, prefix)
    const href = entry.slice(prefix.length, entry.length - suffix.length)
    if (!isSafeHttpUrl(href)) continue
    ranges.push({start: matchIndex + prefix.length, end: matchIndex + entry.length - suffix.length, href})
  }
  return ranges
}

function enclosingURLSuffix(entry: string, prefix: string) {
  if (!prefix) return ''
  const expectedClosing = [...prefix]
    .map(character => URL_PUNCTUATION[character as keyof typeof URL_PUNCTUATION])
    .reverse()
    .join('')
  for (let index = prefix.length; index <= entry.length - expectedClosing.length; index++) {
    if (!entry.startsWith(expectedClosing, index)) continue
    if (URL_CLOSING_PUNCTUATION.test(entry.slice(index + expectedClosing.length))) continue
    return entry.slice(index)
  }
  return ''
}

function isSafeHttpUrl(value: string) {
  const url = URL.parse(value)
  return url?.protocol === 'http:' || url?.protocol === 'https:'
}
