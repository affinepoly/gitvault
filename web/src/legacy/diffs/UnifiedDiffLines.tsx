/*
 * Legacy source: packages/diffs/components/UnifiedDiffLines.tsx (non-interactive unified rows used
 * by thread previews and outdated threads). UnifiedDiffLines.module.css is imported unchanged.
 * Changed: the legacy rows carried server-rendered, sanitised HTML per line; here each row is the
 * plain patch text (rendered as text, never as HTML), with the +/- marker stripped like legacy did.
 */
import {clsx} from 'clsx'

import {getBackgroundColor} from './diff-line-helpers'
import {HunkKebabIcon} from './HunkKebabIcon'
import type {DiffLineType} from './types'
import {UnifiedDiffTable} from './UnifiedDiffTable'
import styles from './UnifiedDiffLines.module.css'

export type StaticDiffLine = {left: number | null; right: number | null; type: DiffLineType; text: string}

function LineNumberCell({line, children}: {line: StaticDiffLine; children: React.ReactNode}) {
  return (
    <td className={styles.diffLineNumber} style={{backgroundColor: getBackgroundColor(line.type, true), textAlign: 'center'}}>
      <code>{children}</code>
    </td>
  )
}

function HunkCell({line, showLineNumbers}: {line: StaticDiffLine; showLineNumbers: boolean}) {
  return (
    <td colSpan={showLineNumbers ? 4 : 2} className={styles.diffHunkCell} valign="top">
      <div className="d-flex flex-row">
        <HunkKebabIcon />
        <code className={styles.diffHunkText}>
          <div className={clsx(styles.diffTextInner, 'color-fg-muted')}>{line.text}</div>
        </code>
      </div>
    </td>
  )
}

function UnifiedDiffRow({line, showLineNumbers}: {line: StaticDiffLine; showLineNumbers: boolean}) {
  const isHunkRow = line.type === 'HUNK'
  const showLeftNumber = line.type !== 'ADDITION'
  const showRightNumber = line.type !== 'DELETION'
  const lineMarker = line.type === 'ADDITION' ? '+' : line.type === 'DELETION' ? '-' : undefined
  let text = line.text
  if (lineMarker && text[0] === lineMarker) text = text.slice(1)
  else if (!isHunkRow && text[0] === ' ') text = text.slice(1)

  return (
    <tr>
      {isHunkRow && <HunkCell line={line} showLineNumbers={showLineNumbers} />}
      {!isHunkRow && (
        <>
          {showLineNumbers && <LineNumberCell line={line}>{showLeftNumber && line.left}</LineNumberCell>}
          {showLineNumbers && <LineNumberCell line={line}>{showRightNumber && line.right}</LineNumberCell>}
          <td className={styles.diffTextCell} style={{backgroundColor: getBackgroundColor(line.type, false)}}>
            <code
              className={clsx(
                line.type === 'ADDITION' && styles.syntaxHighlightedAdditionLine,
                line.type === 'DELETION' && styles.syntaxHighlightedDeletionLine,
              )}
            >
              {lineMarker && <span className={styles.diffTextMarker}>{lineMarker}</span>}
              <div className={styles.diffTextInner} style={{backgroundColor: getBackgroundColor(line.type, false)}}>
                {text}
              </div>
            </code>
          </td>
        </>
      )}
    </tr>
  )
}

export function UnifiedDiffLines({
  className,
  lines,
  lineWidth,
  tabSize,
}: {
  className?: string
  lines: StaticDiffLine[]
  lineWidth: string
  tabSize: number
}) {
  const hasLineNumbers = lines.some(line => line.left !== null || line.right !== null)
  return (
    <table className={clsx(styles.unifiedDiffLines, className, 'tab-size')} data-tab-size={tabSize}>
      <UnifiedDiffTable lineWidth={lineWidth} showLineNumbers={hasLineNumbers}>
        {lines.map((line, index) => (
          <UnifiedDiffRow key={index} line={line} showLineNumbers={hasLineNumbers} />
        ))}
      </UnifiedDiffTable>
    </table>
  )
}
