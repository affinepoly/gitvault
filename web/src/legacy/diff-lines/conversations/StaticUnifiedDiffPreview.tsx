/*
 * Legacy source: packages/diff-lines/components/conversations/StaticUnifiedDiffPreview.tsx.
 * StaticUnifiedDiffPreview.module.css is imported unchanged.
 * Changed: rows are plain-text `StaticDiffLine`s (from the REST `diff_hunk`), not server HTML.
 */
import {clsx} from 'clsx'

import {getLineNumberWidth} from '../../diffs/diff-line-helpers'
import {UnifiedDiffLines, type StaticDiffLine} from '../../diffs/UnifiedDiffLines'
import styles from './StaticUnifiedDiffPreview.module.css'

type StaticUnifiedDiffPreviewProps = {
  diffLines?: StaticDiffLine[]
  tabSize: number
  className?: string
  diffTableClassName?: string
}

export function StaticUnifiedDiffPreview({diffLines, tabSize, className, diffTableClassName}: StaticUnifiedDiffPreviewProps) {
  if (!diffLines || diffLines.length < 1) return null
  const lineWidth = getLineNumberWidth(diffLines.map(l => ({left: l.left, right: l.right, type: l.type, html: ''})))
  // Copy events stay inside the preview (legacy: the outer DiffLines onCopy filters by class names).
  return (
    <div className={clsx(styles.StaticDiffPreview, className)} onCopy={e => e.stopPropagation()}>
      <UnifiedDiffLines lineWidth={lineWidth} lines={diffLines} tabSize={tabSize} className={diffTableClassName} />
    </div>
  )
}
