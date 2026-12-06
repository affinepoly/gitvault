/*
 * Markdown formatting applied by the toolbar buttons. Legacy: packages/markdown-editor/FormattingTools.tsx,
 * which drives @github/markdown-toolbar-element. The same styles are reproduced here as pure functions:
 * heading `### `, bold `**`, italic `_`, quote `> ` (multiline), code `` ` `` (or a fence for multiple
 * lines), link `[text](url)`, lists `- ` / `1. ` / `- [ ] `, mention `@`, reference `#`.
 */
export type FormatKind =
  | 'heading'
  | 'bold'
  | 'italic'
  | 'quote'
  | 'code'
  | 'link'
  | 'unordered-list'
  | 'ordered-list'
  | 'task-list'
  | 'mention'
  | 'reference'

export type FormatResult = {text: string; selectionStart: number; selectionEnd: number}

function wrap(text: string, start: number, end: number, prefix: string, suffix = prefix): FormatResult {
  const selected = text.slice(start, end)
  // Toggle off when the selection is already wrapped.
  if (text.slice(start - prefix.length, start) === prefix && text.slice(end, end + suffix.length) === suffix) {
    const out = text.slice(0, start - prefix.length) + selected + text.slice(end + suffix.length)
    return {text: out, selectionStart: start - prefix.length, selectionEnd: end - prefix.length}
  }
  const out = text.slice(0, start) + prefix + selected + suffix + text.slice(end)
  return {text: out, selectionStart: start + prefix.length, selectionEnd: end + prefix.length}
}

function prefixLines(text: string, start: number, end: number, prefixFor: (i: number) => string): FormatResult {
  const lineStart = text.lastIndexOf('\n', start - 1) + 1
  const nl = text.indexOf('\n', end)
  const lineEnd = end > start && text[end - 1] === '\n' ? end - 1 : nl === -1 ? text.length : nl
  const lines = text.slice(lineStart, lineEnd).split('\n')
  const prefixed = lines.map((l, i) => prefixFor(i) + l).join('\n')
  // Surround a new block with blank lines, like markdown-toolbar-element does.
  const before = lineStart > 0 && text[lineStart - 2] !== '\n' && text.slice(0, lineStart).trim() ? '\n' : ''
  const out = text.slice(0, lineStart) + before + prefixed + text.slice(lineEnd)
  const added = prefixed.length - (lineEnd - lineStart) + before.length
  const firstPrefix = prefixFor(0).length + before.length
  return start === end
    ? {text: out, selectionStart: start + firstPrefix, selectionEnd: start + firstPrefix}
    : {text: out, selectionStart: lineStart + before.length, selectionEnd: lineEnd + added}
}

export function applyFormat(text: string, start: number, end: number, kind: FormatKind): FormatResult {
  const selected = text.slice(start, end)
  switch (kind) {
    case 'heading':
      return prefixLines(text, start, end, () => '### ')
    case 'bold':
      return wrap(text, start, end, '**')
    case 'italic':
      return wrap(text, start, end, '_')
    case 'quote':
      return prefixLines(text, start, end, () => '> ')
    case 'code':
      return selected.includes('\n') ? wrap(text, start, end, '```\n', '\n```') : wrap(text, start, end, '`')
    case 'link': {
      if (/^https?:\/\//.test(selected)) {
        const out = `${text.slice(0, start)}[](${selected})${text.slice(end)}`
        return {text: out, selectionStart: start + 1, selectionEnd: start + 1}
      }
      const out = `${text.slice(0, start)}[${selected}](url)${text.slice(end)}`
      const urlStart = start + selected.length + 3
      return {text: out, selectionStart: urlStart, selectionEnd: urlStart + 3}
    }
    case 'unordered-list':
      return prefixLines(text, start, end, () => '- ')
    case 'ordered-list':
      return prefixLines(text, start, end, i => `${i + 1}. `)
    case 'task-list':
      return prefixLines(text, start, end, () => '- [ ] ')
    case 'mention':
      return wrap(text, start, end, '@', '')
    case 'reference':
      return wrap(text, start, end, '#', '')
  }
}
